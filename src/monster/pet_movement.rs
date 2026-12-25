// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dogmove.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! How pets move (`dogmove.c`): hunger, carrying things about, choosing where
//! to go and whom to attack.
//!
//! C: dogmove.c

use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{COLNO, ROWNO};
use crate::game::{Catalog, Game, MonsterId, ObjectId};
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::monster::movement::{
    ACCFOOD, APPORT, CADAVER, DOGFOOD, MANFOOD, MonsterMove, NEED_HTH_WEAPON, NEED_WEAPON, UNDEF,
};
use crate::monster::names::species_name;
use crate::monster::positions::*;
use crate::monster::traits::Creature;
use crate::monster::{MTSZ, MonsterStore, PetMemory};
use crate::object::names::grammar::{an, verb_tense};
use nethack_data::support::coord::Coord;
use nethack_data::support::util::{chebyshev_distance, distance_squared, sign_of};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// C: FULL_MOON
pub(super) const FULL_MOON: i32 = 4;

/// Turns past its hungry time.
/// C: DOG_HUNGRY, DOG_WEAK, DOG_STARVE
const PET_HUNGRY: i64 = 300;
const PET_WEAK: i64 = 500;
const PET_STARVE: i64 = 750;

/// What a pet heads for, and why (`DOGFOOD` and the like).
/// C: gg.gx
#[derive(Clone, Copy, Debug)]
struct PetGoal {
    x: i16,
    y: i16,
    kind: i32,
}

/// The compass directions, clockwise.
/// C: xdir[], ydir[]
const COMPASS: [(i16, i16); 8] = [
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
];

impl Game {
    /// The next thing monster `monster` would drop: anything but what it
    /// wears or wields, one digging tool, one unicorn horn and one key.
    /// C: dogmove.c:droppables()
    pub(super) fn pet_droppable(&self, monster: MonsterId) -> Option<ObjectId> {
        /// What it keeps of one kind: nothing yet, something, or C's `dummy`,
        /// which says that it has no use for one.
        #[derive(Clone, Copy, PartialEq)]
        enum Kept {
            Nothing,
            Useless,
            Object(ObjectId),
        }
        let m = self.monsters.get(monster);
        let t = &self.catalog.monster_types[m.species.index()];
        let wielded = m.weapon;
        let (mut pick, mut horn, mut key) = (Kept::Nothing, Kept::Nothing, Kept::Nothing);
        if t.is_animal() || t.mindless() {
            // Won't hang on to any objects of these types.
            (pick, horn, key) = (Kept::Useless, Kept::Useless, Kept::Useless);
        } else {
            // Don't hang on to pick-axe if can't use one or don't need one.
            if !t.tunnels() || !t.needs_pick() {
                pick = Kept::Useless;
            }
            // Don't hang on to key if can't open doors.
            if t.has_no_hands() || t.is_very_small() {
                key = Kept::Useless;
            }
        }
        if let Some(w) = wielded {
            if self.objects.is_pick(&self.catalog, w) {
                pick = Kept::Object(w);
            }
            if self.objects.get(w).kind == UNICORN_HORN {
                horn = Kept::Object(w);
            }
            // Don't need any wielded check for keys.
        }
        // C's dummy is an artifact, so nothing is better than it.
        let is_artifact = |k: Kept| match k {
            Kept::Object(o) => self.objects.get(o).artifact != 0,
            Kept::Useless => true,
            Kept::Nothing => false,
        };
        let kind_of = |k: Kept| match k {
            Kept::Object(o) => Some(self.objects.get(o).kind),
            _ => None,
        };
        // Keeps `object` if it is the first of its kind or a better one, and
        // then gives the one it replaces; `Err` if it is not kept.
        let keep = |slot: &mut Kept, object: ObjectId| -> Result<Option<ObjectId>, ()> {
            let artifact = self.objects.get(object).artifact != 0;
            match *slot {
                Kept::Nothing => {
                    *slot = Kept::Object(object);
                    Ok(None)
                }
                Kept::Object(old) if artifact && !is_artifact(*slot) => Ok(Some(old)),
                _ => Err(()),
            }
        };
        for object in self.objects.object_chain(m.inventory) {
            let o = self.objects.get(object);
            let artifact = o.artifact != 0;
            let replaces = |slot: Kept, kind: ObjectTypeId| -> Option<ObjectId> {
                match slot {
                    Kept::Object(old)
                        if kind_of(slot) == Some(kind) && (!is_artifact(slot) || artifact) =>
                    {
                        Some(old)
                    }
                    _ => None,
                }
            };
            let kept = match o.kind {
                DWARVISH_MATTOCK
                    if self
                        .monsters
                        .which_armor(&self.objects, monster, W_ARMS)
                        .is_some() =>
                {
                    Err(())
                }
                DWARVISH_MATTOCK | PICK_AXE => {
                    // Keep mattock in preference to pick-axe.
                    if o.kind == DWARVISH_MATTOCK
                        && pick != wielded.map_or(Kept::Nothing, Kept::Object)
                        && let Some(old) = replaces(pick, PICK_AXE)
                    {
                        return Some(old); // Drop the one we earlier decided to keep.
                    }
                    keep(&mut pick, object)
                }
                // Reject cursed unicorn horns.
                UNICORN_HORN if o.cursed => Err(()),
                // Keep artifact unihorn in preference to ordinary one.
                UNICORN_HORN => keep(&mut horn, object),
                SKELETON_KEY | LOCK_PICK | CREDIT_CARD => {
                    // Keep key in preference to lock-pick, and that to a card.
                    if o.kind == SKELETON_KEY
                        && let Some(old) = replaces(key, LOCK_PICK)
                    {
                        return Some(old);
                    }
                    if o.kind != CREDIT_CARD
                        && let Some(old) = replaces(key, CREDIT_CARD)
                    {
                        return Some(old);
                    }
                    keep(&mut key, object)
                }
                _ => Err(()),
            };
            match kept {
                Ok(Some(old)) => return Some(old),
                Ok(None) => continue,
                Err(()) => {}
            }
            if o.worn_mask.is_empty() && Some(object) != wielded {
                return Some(object);
            }
        }
        None // Don't drop anything.
    }

    /// How much eating `object` nourishes pet `monster`, and sets how long it
    /// takes.
    /// C: dogmove.c:dog_nutrition()
    pub(crate) fn pet_nutrition(&mut self, monster: MonsterId, object: ObjectId) -> i32 {
        // It is arbitrary that the pet takes the same length of time to eat
        // as a human, but gets more nutritional value.
        let o = self.objects.get(object);
        let (class, kind, quantity, weight) = (o.class, o.kind, o.quantity, o.weight as i32);
        let object_type = &self.catalog.object_types.types[kind.index()];
        let (mut time, mut nutrition);
        if class == FOOD_CLASS {
            if kind == CORPSE {
                let corpse = &self.catalog.monster_types[o.corpse_species as usize];
                time = 3 + (corpse.corpse_weight >> 6) as i32;
                nutrition = i32::from(corpse.corpse_nutrition);
            } else {
                time = i32::from(object_type.delay);
                nutrition = i32::from(object_type.nutrition);
            }
            nutrition *= match self.monsters.monster_type_of(&self.catalog, monster).size {
                MZ_TINY => 8,
                MZ_SMALL => 6,
                MZ_LARGE => 4,
                MZ_HUGE => 3,
                MZ_GIGANTIC => 2,
                _ => 5,
            };
            if self.objects.get(object).nutrition_left != 0 {
                time = self.objects.eaten_portion(&self.catalog, time, object);
                nutrition = self.objects.eaten_portion(&self.catalog, nutrition, object);
            }
        } else if class == COIN_CLASS {
            time = ((quantity / 2000) as i32 + 1).max(1);
            nutrition = ((quantity / 20) as i32).max(0);
        } else {
            // Unusual pet such as gelatinous cube eating odd stuff. meating
            // made consistent with wild monsters in mon.c, nutrit made
            // consistent with polymorphed player nutrit in eat.c.
            time = weight / 20 + 1;
            nutrition = 5 * i32::from(object_type.nutrition);
        }
        self.monsters.get_mut(monster).eating_timeout = time;
        nutrition
    }

    /// Pet `monster` eats `object`, found at (`x`, `y`) before it moved, fast
    /// if `devour`; true if it died.
    /// C: dogmove.c:dog_eat()
    pub(super) fn pet_eats(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        x: i16,
        y: i16,
        devour: bool,
    ) -> bool {
        let moves = self.clock.moves;
        let memory = self
            .monsters
            .tame_pet_memory_mut(monster)
            .expect("only a pet with its memory eats: callers see to it");
        memory.hungry_time = memory.hungry_time.max(moves);
        let mut nutrition = self.pet_nutrition(monster, object);
        if devour {
            let m = self.monsters.get_mut(monster);
            if m.eating_timeout > 1 {
                m.eating_timeout /= 2;
            }
            if nutrition > 1 {
                nutrition = nutrition * 3 / 4;
            }
        }
        let memory = self
            .monsters
            .tame_pet_memory_mut(monster)
            .expect("only a pet with its memory eats: callers see to it");
        memory.hungry_time += i64::from(nutrition);
        let penalty = std::mem::take(&mut memory.max_hit_points_penalty);
        let m = self.monsters.get_mut(monster);
        m.confused = false;
        // No longer starving.
        m.max_hit_points += penalty;
        if m.fleeing && m.flee_timeout > 1 {
            m.flee_timeout /= 2;
        }
        if m.tameness < 20 {
            m.tameness += 1;
        }
        let (monster_x, monster_y, species) = (m.position.x, m.position.y, m.species);
        if (x, y) != (monster_x, monster_y) {
            // Moved & ate on same turn.
            self.update_location(x, y);
            self.update_location(monster_x, monster_y);
        }
        let mut object = object;
        // Unlike hungry, stuck-in-a-box hero, a bee becomes a queen.
        if species == PM_KILLER_BEE
            && self.objects.get(object).kind == LUMP_OF_ROYAL_JELLY
            && let Some(died) = self.bee_eats_jelly(monster, object)
        {
            return died;
        }
        // Food items are eaten one at a time; entire stack for other stuff.
        let o = self.objects.get(object);
        if o.quantity > 1 && o.class == FOOD_CLASS {
            object = self.split_object(object, 1);
        }
        // If unpaid, then thrown or kicked by hero.
        let unpaid = self.objects.get(object).unpaid;
        self.options.instance_flags.suppress_price += i32::from(unpaid);
        if !(self.is_pool(monster_x, monster_y) && !self.underwater()) {
            let sees_object = self.display.vision.can_see_location(monster_x, monster_y);
            let saw_pet = self.display.vision.can_see_location(x, y)
                && self.monsters.monster_visible(&self.hero, monster);
            let verb = if devour { "devours" } else { "eats" };
            // Observe the action if either new location is in view and
            // monster is visible, or old location was.
            if saw_pet || (sees_object && self.can_spot_monster(monster)) {
                // Call distant_name() for possible side-effects even if the
                // result won't be printed.
                let what = self.distant_name(object, Game::full_object_name);
                let name = if devour
                    && !self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .tunnels()
                {
                    self.monster_name_never_it_never_your_upper(monster)
                } else {
                    self.monster_name_never_it_upper(monster)
                };
                let line = if self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .tunnels()
                {
                    format!("{name} digs in.")
                } else {
                    format!("{name} {verb} {what}.")
                };
                self.print_monster_message(Some(monster), &line);
            } else if sees_object {
                let what = self.distant_name(object, Game::full_object_name);
                self.print_message(&format!("It {verb} {what}."));
            }
        }
        let name = if unpaid {
            self.options.instance_flags.suppress_price -= 1;
            self.object_name(object)
        } else {
            String::new()
        };
        if species == PM_RUST_MONSTER && self.objects.get(object).erosion_proof {
            // The object's rustproofing is gone now.
            if unpaid {
                self.pay_for_alteration(object, crate::shop::goods::Alteration::Degrade);
            }
            self.objects.get_mut(object).erosion_proof = false;
            self.monsters.get_mut(monster).stunned = true;
            if self.can_see_monster(monster) {
                let what = self.distant_name(object, Game::full_object_name);
                if self.flags.verbose {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} spits {what} out in disgust!"));
                }
            }
        } else {
            // It's a reward if it's DOGFOOD and the player dropped or threw
            // it.
            if self.pet_food_quality(monster, object) == DOGFOOD
                && self.objects.get(object).inventory_letter != 0
            {
                let memory = self
                    .monsters
                    .tame_pet_memory_mut(monster)
                    .expect("only a pet with its memory eats: callers see to it");
                let since = i64::from(memory.drop_distance) + moves - memory.drop_time;
                memory.training += (200 / since) as i32;
                if memory.training <= 0 {
                    self.impossible("dog_eat: pet apport <= 0");
                    let memory = self
                        .monsters
                        .tame_pet_memory_mut(monster)
                        .expect("only a pet with its memory eats: callers see to it");
                    memory.training = 1;
                }
            }
            if unpaid {
                // Edible item owned by shop has been thrown or kicked by hero
                // and caught by tame or food-tameable monster.
                let price =
                    self.unpaid_price(object, crate::shop::goods::UnpaidPrice::WithContents);
                let zorkmids = self.hero.currency(&mut self.rng, price);
                self.print_message(&format!("That {name} will cost you {price} {zorkmids}."));
            }
            // M_consume_obj() can be fatal.
            self.monster_consumes(monster, object);
        }
        self.monsters.get(monster).is_dead()
    }

    /// Pet `monster` starves to death.
    /// C: dogmove.c:dog_starve()
    fn pet_starves(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        if m.leashed && self.hero.steed != Some(monster) {
            self.your("leash goes slack.");
        } else if self
            .display
            .vision
            .can_see_location(m.position.x, m.position.y)
        {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} starves."));
        } else {
            let how = if self.hero.hallucination() {
                "bummed"
            } else {
                "sad"
            };
            self.you_feel(&format!("{how} for a moment."));
        }
        self.monster_dies(monster);
    }

    /// Hungry pet `monster` weakens, and starves in the end; true if it died.
    /// C: dogmove.c:dog_hunger()
    fn pet_gets_hungry(&mut self, monster: MonsterId) -> bool {
        let moves = self.clock.moves;
        let Some(memory) = self.monsters.tame_pet_memory(monster).copied() else {
            return false;
        };
        if moves <= memory.hungry_time + PET_WEAK {
            return false;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !t.carnivorous() && !t.herbivorous() {
            // But not too high; it might polymorph.
            self.monsters
                .tame_pet_memory_mut(monster)
                .expect("the start returned unless the pet has its memory")
                .hungry_time = moves + PET_WEAK;
        } else if memory.max_hit_points_penalty == 0 {
            // Starving pets are limited in healing.
            let m = self.monsters.get_mut(monster);
            let new_maximum = m.max_hit_points / 3;
            let penalty = m.max_hit_points - new_maximum;
            m.confused = true;
            m.max_hit_points = new_maximum;
            m.hit_points = m.hit_points.min(new_maximum);
            let (x, y, dead) = (m.position.x, m.position.y, m.is_dead());
            self.monsters
                .tame_pet_memory_mut(monster)
                .expect("the start returned unless the pet has its memory")
                .max_hit_points_penalty = penalty;
            if dead {
                self.pet_starves(monster);
                return true;
            }
            if self.display.vision.can_see_location(x, y) {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} is confused from hunger."),
                );
            } else if self.display.vision.could_see(x, y) {
                self.pet_begs(monster);
            } else {
                let name = self.monster_name_your(monster);
                self.you_feel(&format!("worried about {name}."));
            }
            self.stop_occupation();
        } else if moves > memory.hungry_time + PET_STARVE || self.monsters.get(monster).is_dead() {
            self.pet_starves(monster);
            return true;
        }
        false
    }

    /// Pet `monster` drops what it carries, or eats or picks up what lies
    /// where it is: `Some(true)` if it ate and died, `Some(false)` if it ate.
    /// C: dogmove.c:dog_invent()
    fn pet_handles_objects(&mut self, monster: MonsterId, hero_distance: i32) -> Option<bool> {
        let m = self.monsters.get(monster);
        if m.is_helpless() || m.eating_timeout != 0 {
            return None;
        }
        let (x, y, invisible) = (m.position.x, m.position.y, m.invisible);
        let memory = *self
            .monsters
            .tame_pet_memory(monster)
            .expect("move_pet() calls this only for a pet with its memory");
        // If we are carrying something then we drop it (perhaps near you).
        // Note: if apport == 1 then our behavior is independent of udist.
        // Use udist+1 so steed won't cause divide by zero.
        if self.pet_droppable(monster).is_some() {
            if (self.rng.below(hero_distance + 1) == 0 || self.rng.below(memory.training) == 0)
                && self.rng.below(10) < memory.training
            {
                self.monster_drops_all(monster, invisible, true);
                let moves = self.clock.moves;
                let memory = self
                    .monsters
                    .tame_pet_memory_mut(monster)
                    .expect("move_pet() calls this only for a pet with its memory");
                if memory.training > 1 {
                    memory.training -= 1;
                }
                memory.drop_distance = hero_distance as u32; // hpscdi!jon
                memory.drop_time = moves;
            }
            return None;
        }
        let object = self.level.objects_at[x as usize * ROWNO + y as usize]?;
        if matches!(
            self.objects.get(object).class,
            BALL_CLASS | CHAIN_CLASS | ROCK_CLASS
        ) || self.objects.is_branch_prize(&self.context, object)
        {
            return None;
        }
        let edible = self.pet_food_quality(monster, object);
        // Starving pet is more aggressive about eating.
        if (edible <= CADAVER || (memory.max_hit_points_penalty != 0 && edible == ACCFOOD))
            && self.could_reach_item(monster, x, y)
        {
            return Some(self.pet_eats(monster, object, x, y, false));
        }
        let amount = self.monster_can_carry(monster, object);
        if amount > 0
            && !self.objects.get(object).cursed
            && self.could_reach_item(monster, x, y)
            && self.rng.below(20) < memory.training + 3
            && (self.rng.below(hero_distance) != 0 || self.rng.below(memory.training) == 0)
        {
            let object = if i64::from(amount) != self.objects.get(object).quantity {
                self.split_object(object, i64::from(amount))
            } else {
                object
            };
            if self.display.vision.can_see_location(x, y) {
                // Call distant_name() for possible side-effects even if the
                // result won't be printed.
                let what = self.distant_name(object, Game::full_object_name);
                if self.flags.verbose {
                    let name = self.monster_name_upper(monster);
                    self.print_message_at(x, y, &format!("{name} picks up {what}."));
                }
            }
            self.extract_object(object);
            self.update_location(x, y);
            self.monster_pick_up(monster, object);
            if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .has_attack_type(AT_WEAP)
                && self.monsters.get(monster).weapon_check == NEED_WEAPON
            {
                self.monsters.get_mut(monster).weapon_check = NEED_HTH_WEAPON;
                self.monster_wields_item(monster);
            }
            // Let it put on something better next turn.
            self.monsters.check_gear_next_turn(monster);
        }
        None
    }

    /// Where pet `monster` wants to go, and whether it approaches (1), does
    /// not care (0) or flees (-1); `None` if it stays where it is.
    /// C: dogmove.c:dog_goal()
    /// C: dogmove.c:wantdoor()
    fn choose_pet_goal(
        &mut self,
        monster: MonsterId,
        after: bool,
        hero_distance: i32,
        whistled: bool,
    ) -> Option<(PetGoal, i32)> {
        const SEARCH_RADIUS: i16 = 5;
        // Steeds don't move on their own will.
        if self.hero.steed == Some(monster) {
            return None;
        }
        let m = self.monsters.get(monster).clone();
        let (old_x, old_y) = (m.position.x, m.position.y);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let in_sight = self.display.vision.could_see(old_x, old_y);
        let has_belongings = self.pet_droppable(monster).is_some();
        let memory = self.monsters.tame_pet_memory(monster).copied();
        let lit = |g: &Game, x: i16, y: i16| g.level.cell(Coord { x, y }).is_ok_and(|c| c.lit);
        let mut goal = PetGoal {
            x: 0,
            y: 0,
            kind: UNDEF, // No goal as yet.
        };
        if let Some(memory) = memory.filter(|_| !m.leashed) {
            let min_x = (old_x - SEARCH_RADIUS).max(1);
            let max_x = (old_x + SEARCH_RADIUS).min(COLNO as i16 - 1);
            let min_y = (old_y - SEARCH_RADIUS).max(0);
            let max_y = (old_y + SEARCH_RADIUS).min(ROWNO as i16 - 1);
            // Nearby food is the first choice, then other objects.
            for object in self.objects.object_chain(self.level.floor_objects) {
                let o = self.objects.get(object);
                let (x, y) = (o.position.x, o.position.y);
                if !(min_x..=max_x).contains(&x) || !(min_y..=max_y).contains(&y) {
                    continue;
                }
                let kind = self.pet_food_quality(monster, object);
                // Skip inferior goals.
                if kind > goal.kind || kind == UNDEF {
                    continue;
                }
                // Avoid cursed items unless starving.
                if self.level.cursed_object_at(&self.objects, x, y)
                    && !(memory.max_hit_points_penalty != 0 && kind < MANFOOD)
                {
                    continue;
                }
                // Skip completely unreachable goals.
                if !self.could_reach_item(monster, x, y)
                    || !self.can_reach_location(monster, old_x, old_y, x, y)
                {
                    continue;
                }
                if kind < MANFOOD {
                    let distance =
                        |x, y| distance_squared(Coord { x, y }, Coord { x: old_x, y: old_y });
                    if kind < goal.kind || distance(x, y) < distance(goal.x, goal.y) {
                        goal = PetGoal { x, y, kind };
                    }
                } else if goal.kind == UNDEF
                    && in_sight
                    && !has_belongings
                    && (!lit(self, old_x, old_y) || lit(self, hero_x, hero_y))
                    && (kind == MANFOOD
                        || self
                            .monsters
                            .monster_sees_location(&self.display, monster, x, y))
                    && memory.training > self.rng.below(8)
                    && self.monster_can_carry(monster, object) > 0
                {
                    goal = PetGoal { x, y, kind: APPORT };
                }
            }
        } else {
            goal = PetGoal {
                x: hero_x,
                y: hero_y,
                kind: APPORT,
            };
        }

        let mut approach;
        // Follow the hero if appropriate.
        if goal.kind == UNDEF
            || (goal.kind != DOGFOOD
                && goal.kind != APPORT
                && memory.is_some_and(|p| self.clock.moves < p.hungry_time))
        {
            (goal.x, goal.y) = (hero_x, hero_y);
            if after && hero_distance <= 4 {
                return None;
            }
            approach = if hero_distance >= 9 {
                1
            } else if m.fleeing {
                -1
            } else {
                0
            };
            if hero_distance > 1
                && (!self.level.terrain_at(hero_x, hero_y).is_room()
                    || self.rng.below(4) == 0
                    || whistled
                    || (has_belongings && {
                        let training = memory.map_or(1, |p| p.training);
                        self.rng.below(training) != 0
                    }))
            {
                approach = 1;
            }
            // If you have dog food it'll follow you more closely; if you are
            // on stairs, or near a portal, it'll stay close too.
            if approach == 0 {
                let carries_treat = |g: &mut Game| {
                    g.objects
                        .object_chain(g.hero_extras.inventory)
                        .into_iter()
                        .any(|o| g.pet_food_quality(monster, o) == DOGFOOD)
                };
                let portal_near = |g: &Game| {
                    g.level
                        .traps
                        .iter()
                        .find(|t| i32::from(t.kind) == MAGIC_PORTAL)
                        .is_some_and(|t| g.hero.distance_to(t.position.x, t.position.y) <= 2)
                };
                if self.level.stairway_at(hero_x, hero_y).is_some()
                    || carries_treat(self)
                    || portal_near(self)
                {
                    approach = 1;
                }
            }
        } else {
            approach = 1; // GTYP != UNDEF.
        }
        if m.confused {
            approach = 0;
        }

        // The hero is out of its sight: follow the trail, or look for a way.
        if (goal.x, goal.y) == (hero_x, hero_y) && !in_sight {
            let trail = self.hero_extras.trail_near(Coord { x: old_x, y: old_y });
            let previous = memory.map(|p| p.previous_goal).filter(|p| p.x != 0);
            let mut new_previous = None;
            if let Some(spot) = trail {
                (goal.x, goal.y) = (spot.x, spot.y);
                new_previous = Some(0);
            } else if let Some(previous) = previous.filter(|p| (p.x, p.y) != (old_x, old_y)) {
                // Assume master hasn't moved far, and reuse previous goal.
                (goal.x, goal.y) = (previous.x, previous.y);
                new_previous = Some(0);
            } else {
                const FAR_AWAY: i16 = COLNO as i16 + 2; // Position outside screen.
                let mut far = i32::from(FAR_AWAY) * i32::from(FAR_AWAY);
                let mut best = (FAR_AWAY, FAR_AWAY);
                self.do_clear_area(old_x, old_y, 9, false, |g, x, y| {
                    let distance = g.hero.distance_to(x, y);
                    if far > distance {
                        best = (x, y);
                        far = distance;
                    }
                });
                // Here gx == FARAWAY e.g. when dog is in a vault.
                if best.0 == FAR_AWAY || best == (old_x, old_y) {
                    (goal.x, goal.y) = (hero_x, hero_y);
                } else {
                    (goal.x, goal.y) = best;
                    if let Some(p) = self.monsters.pet_memory_mut(monster) {
                        p.previous_goal = Coord {
                            x: best.0,
                            y: best.1,
                        };
                    }
                }
            }
            if new_previous.is_some()
                && let Some(p) = self.monsters.pet_memory_mut(monster)
            {
                p.previous_goal.x = 0;
            }
        } else if let Some(p) = self.monsters.pet_memory_mut(monster) {
            p.previous_goal.x = 0;
        }
        Some((goal, approach))
    }

    /// The first creature that pet `monster` sees within `max_distance` in
    /// direction (`dx`, `dy`).
    /// C: dogmove.c:find_targ()
    fn find_pet_target(
        &self,
        monster: MonsterId,
        dx: i16,
        dy: i16,
        max_distance: i32,
    ) -> Option<Creature> {
        let m = self.monsters.get(monster);
        let (mut x, mut y) = (m.position.x, m.position.y);
        let perceives = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .perceives();
        for _ in 0..max_distance {
            x += dx;
            y += dy;
            if !is_on_map(x, y)
                || !self
                    .monsters
                    .monster_sees_location(&self.display, monster, x, y)
            {
                break;
            }
            if (x, y) == (m.believed_hero_position.x, m.believed_hero_position.y) {
                return Some(Creature::Hero);
            }
            if let Some(target) = self.level.monster_at_position(x, y) {
                let t = self.monsters.get(target);
                // If the pet can't see it, it assumes it aint there.
                if (!t.invisible || perceives) && !t.undetected && t.position == (Coord { x, y }) {
                    return Some(Creature::Monster(target));
                }
            }
        }
        None
    }

    /// Whether a friend may be behind `target` in pet `monster`'s line of
    /// fire.
    /// C: dogmove.c:find_friends()
    fn friend_behind_target(
        &self,
        monster: MonsterId,
        target: MonsterId,
        max_distance: i32,
    ) -> bool {
        let m = self.monsters.get(monster);
        let t = self.monsters.get(target);
        let dx = sign_of(i32::from(t.position.x - m.position.x)) as i16;
        let dy = sign_of(i32::from(t.position.y - m.position.y)) as i16;
        let (mut x, mut y) = (t.position.x, t.position.y);
        let perceives = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .perceives();
        for _ in chebyshev_distance(t.position, m.position)..=max_distance {
            x += dx;
            y += dy;
            // Off the map, or vision is blocked beyond.
            if !is_on_map(x, y)
                || !self
                    .monsters
                    .monster_sees_location(&self.display, monster, x, y)
            {
                return false;
            }
            if m.believed_hero_position == (Coord { x, y }) {
                return true;
            }
            if let Some(pal) = self.level.monster_at_position(x, y) {
                let p = self.monsters.get(pal);
                if p.tameness != 0 {
                    // Pet won't notice invisible pets.
                    if !p.invisible || perceives {
                        return true;
                    }
                } else if matches!(
                    self.monsters.monster_type_of(&self.catalog, pal).sound,
                    MS_LEADER | MS_GUARDIAN
                ) {
                    return true; // Quest leaders and guardians are always seen.
                }
            }
        }
        false
    }

    /// How much pet `monster` wants to attack `target` from afar.
    /// C: dogmove.c:score_targ()
    fn score_pet_target(&mut self, monster: MonsterId, target: Creature) -> i64 {
        let mut score = 0;
        let m = self.monsters.get(monster).clone();
        let quest_start = self.topology.is_named(self.hero.level, "x-strt");
        // If the monster is confused, normal scoring is disrupted.
        if !m.confused || self.rng.below(3) == 0 || quest_start {
            let Creature::Monster(target_id) = target else {
                // C reads youmonst, which no test below counts as a friend
                // before its position, which is never set: the hero.
                return -3000;
            };
            let t = self.monsters.get(target_id).clone();
            let target_type = self.monsters.monster_type_of(&self.catalog, target_id);
            let faith = |m: &crate::monster::Monster| {
                let x = m.extensions.as_ref();
                if m.is_minion {
                    x.and_then(|x| x.minion.as_ref()).map(|e| e.alignment)
                } else if m.is_priest {
                    x.and_then(|x| x.priest.as_ref())
                        .map(|e| e.shrine_alignment)
                } else {
                    None
                }
            };
            // Never target quest friendlies.
            if matches!(target_type.sound, MS_LEADER | MS_GUARDIAN) {
                return -5000;
            }
            // D: fixed angelic beings using gaze attacks on coaligned
            // priests.
            if let (Some(a), Some(b)) = (faith(&m), faith(&t))
                && a == b
                && t.peaceful
            {
                return -5000;
            }
            // Is monster adjacent?
            if chebyshev_distance(m.position, t.position) <= 1 {
                return -3000;
            }
            // Is the monster peaceful or tame?
            if t.tameness != 0 {
                return -3000;
            }
            // Is master/pet behind monster?
            if self.friend_behind_target(monster, target_id, 15) {
                return -3000;
            }
            // Target hostile monsters in preference to peaceful ones.
            if !t.peaceful {
                score += 10;
            }
            // Is the monster passive? Don't waste energy on it, if so.
            if target_type.attacks[0].kind == AT_NONE {
                score -= 1000;
            }
            // Even weak pets with breath attacks shouldn't take on very
            // low-level monsters. Wasting breath on lichens is ridiculous.
            let (level, target_level) = (i32::from(m.level), i32::from(t.level));
            let hero_level = self.hero.experience_level;
            if (target_level < 2 && level > 5)
                || (level > 12
                    && target_level < level - 9
                    && hero_level > 8
                    && target_level < hero_level - 7)
            {
                score -= 25;
            }
            // For strength purposes, a vampshifter in weak form (vampire bat,
            // fog cloud, maybe wolf) will attack as if in vampire form.
            let mut strength = level;
            if m.is_vampire_shapeshifter()
                && self.monsters.monster_type_of(&self.catalog, monster).symbol != S_VAMPIRE
            {
                strength =
                    i32::from(self.catalog.monster_types[m.shapeshifter_species.index()].level);
                // Actual vampire level would range from 1.0*mlvl to
                // 1.5*mlvl.
                strength += self.rng.below(strength / 2 + 1);
                // We don't expect actual level in weak form to exceed base
                // level of strong form, but handle that if it happens.
                strength = strength.max(level);
            }
            // And pets will hesitate to attack vastly stronger foes. This
            // penalty will be discarded if master's in trouble.
            if target_level > strength + 4 {
                score -= i64::from(target_level - strength) * 20;
            }
            // All things being the same, go for the beefiest monster. This
            // bonus should not be large enough to override the pet's aversion
            // to attacking much stronger monsters.
            score += i64::from(target_level * 2 + t.hit_points / 3);
        }
        // Fuzz factor to make things less predictable when very similar
        // targets are abundant.
        score += i64::from(self.rng.roll(5));
        // Pet may decide not to use ranged attack when confused.
        if m.confused && self.rng.below(3) == 0 {
            score -= 1000;
        }
        score
    }

    /// The best target for a ranged attack by pet `monster`, even a bad one if
    /// `forced`.
    /// C: dogmove.c:best_target()
    fn best_pet_target(&mut self, monster: MonsterId, forced: bool) -> Option<Creature> {
        // If the pet is blind, it's not going to see any target.
        if !self.monsters.get(monster).can_see {
            return None;
        }
        let mut best_score = -40000;
        let mut best = None;
        // Search for any monsters lined up with the pet, within an arbitrary
        // distance from the pet (7 squares, even along diagonals). Monsters
        // are assigned scores and the best score is chosen.
        for dy in -1..2 {
            for dx in -1..2 {
                if (dx, dy) == (0, 0) {
                    continue;
                }
                let Some(target) = self.find_pet_target(monster, dx, dy, 7) else {
                    continue;
                };
                let score = self.score_pet_target(monster, target);
                if score > best_score {
                    best_score = score;
                    best = Some(target);
                }
            }
        }
        // Filter out targets the pet doesn't like.
        if !forced && best_score < 0 {
            return None;
        }
        best
    }

    /// Pet `monster` may attack from afar; [`MonsterMove::Nothing`] if it does
    /// not.
    /// C: dogmove.c:pet_ranged_attk()
    pub(crate) fn pet_attacks_from_afar(
        &mut self,
        monster: MonsterId,
        forced: bool,
    ) -> MonsterMove {
        // How hungry is the pet?
        let hungry = self
            .monsters
            .tame_pet_memory(monster)
            .is_some_and(|p| self.clock.moves > p.hungry_time + PET_HUNGRY);
        // Identify the best target in a straight line from the pet; if there
        // is such a target, we'll let the pet attempt an attack.
        let target = self.best_pet_target(monster, forced);
        // Hungry pets are unlikely to use breath/spit attacks.
        let Some(target) = target.filter(|_| !hungry || self.rng.below(5) == 0) else {
            if target.is_none() && forced {
                self.monster_makes_noise(monster);
            }
            return MonsterMove::Nothing;
        };
        let result = match target {
            Creature::Hero => {
                if self.monster_attacks_hero(monster) {
                    return MonsterMove::Died;
                }
                // Treat this as the pet having initiated an attack even if it
                // missed; same outcome as for attacking another monster.
                AttackOutcome::HIT
            }
            Creature::Monster(target) => {
                let m = self.monsters.get(monster);
                self.context.projectile_position = m.position;
                self.context.not_on_head = false;
                let result = self.monster_attacks_monster(monster, target);
                // Shouldn't happen, really.
                if result.contains(AttackOutcome::AGGRESSOR_DIED) {
                    return MonsterMove::Died;
                }
                // Allow the targeted nasty to strike back - if the targeted
                // beast doesn't have a ranged attack, nothing will happen.
                if result.contains(AttackOutcome::HIT)
                    && !result.contains(AttackOutcome::DEFENDER_DIED)
                    && self.rng.below(4) != 0
                {
                    // Can monster see? If it can, it can retaliate even if the
                    // pet is invisible, since it'll see the direction from
                    // which the ranged attack came.
                    if self.monsters.get(target).can_see
                        && self
                            .monsters
                            .monster_type_of(&self.catalog, target)
                            .has_eyes()
                    {
                        let m = self.monsters.get(monster);
                        self.context.projectile_position = m.position;
                        self.context.not_on_head = false;
                        let response = self.monster_attacks_monster(target, monster);
                        if response.contains(AttackOutcome::DEFENDER_DIED) {
                            return MonsterMove::Died;
                        }
                    }
                }
                result
            }
        };
        // Only return Done if the pet attacked: otherwise it may still move.
        if result != AttackOutcome::MISSED {
            MonsterMove::Done
        } else {
            MonsterMove::Nothing
        }
    }

    /// Whether pet `monster` is wary enough of `other` not to attack it.
    /// C: dogmove.c:dog_move()
    fn pet_shuns_enemy(&mut self, monster: MonsterId, other: MonsterId) -> bool {
        let m = self.monsters.get(monster).clone();
        let o = self.monsters.get(other).clone();
        let other_type = self.monsters.monster_type_of(&self.catalog, other);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Weight the pet's strength by how healthy it is:
        // level -1 at 20%, level +3 at 100%.
        let balk = i32::from(m.level) + 5 * m.hit_points / m.max_hit_points - 2;
        if i32::from(o.level) >= balk
            || (o.tameness != 0 && m.tameness != 0 && !self.hero.conflict())
            || self.max_passive_damage(other, monster) >= m.hit_points
            || ((m.hit_points * 4 < m.max_hit_points
                || matches!(other_type.sound, MS_GUARDIAN | MS_LEADER))
                && o.peaceful
                && !self.hero.conflict())
        {
            return true;
        }
        let eye_danger = o.species == PM_FLOATING_EYE
            && self.rng.below(10) != 0
            && m.can_see
            && t.has_eyes()
            && o.can_see
            && (!o.invisible || t.perceives())
            && !self.monster_reflects(monster);
        if eye_danger
            || (o.species == PM_GELATINOUS_CUBE && self.rng.below(10) != 0)
            || (other_type.touch_petrifies() && !self.resists_stoning(Creature::Monster(monster)))
        {
            // C works out here whether a ranged attack would do, with random
            // draws, but then skips the enemy all the same.
            if distance_squared(m.position, o.position) > 2 {
                self.best_pet_target(monster, false);
            }
            return true;
        }
        false
    }

    /// Moves pet `monster`; with `after`, it has just followed the hero and
    /// does not attack.
    /// C: dogmove.c:dog_move()
    pub(super) fn move_pet(&mut self, monster: MonsterId, after: bool) -> MonsterMove {
        let m = self.monsters.get(monster);
        let (old_x, old_y, is_minion) = (m.position.x, m.position.y, m.is_minion);
        let has_memory = self.monsters.tame_pet_memory(monster).is_some();
        // Tame Angels have isminion set and an ispriest structure instead of
        // an edog structure. Fortunately, guardian Angels need not worry
        // about mundane things like eating and fetching objects, and can
        // spend all their energy defending the player.
        if !has_memory && !is_minion {
            self.impossible("dog_move for non-pet?");
            return MonsterMove::Nothing;
        }
        if has_memory && self.pet_gets_hungry(monster) {
            return MonsterMove::Died; // Starved.
        }
        let mut hero_distance = self.hero.distance_to(old_x, old_y);
        // Let steeds eat and maybe throw rider during Conflict.
        if self.hero.steed == Some(monster) {
            if self.hero.conflict() && !self.resists_conflict(monster) {
                self.dismount(crate::monster::death::DismountReason::Thrown);
                return MonsterMove::Moved;
            }
            hero_distance = 1;
        } else if hero_distance == 0 {
            // Maybe we tamed him while being swallowed --jgm.
            return MonsterMove::Nothing;
        }
        let mut whistled = false;
        if has_memory {
            match self.pet_handles_objects(monster, hero_distance) {
                Some(true) => return MonsterMove::Died,
                _ if self.monsters.get(monster).is_off_map() => {
                    return if self.monsters.get(monster).is_dead() {
                        MonsterMove::Died
                    } else {
                        MonsterMove::Done
                    };
                }
                // Eating something; it stays where it is.
                Some(false) => return self.finish_pet_move(monster, None, None),
                None => {}
            }
            let memory = self
                .monsters
                .tame_pet_memory(monster)
                .expect("has_memory says the pet has its memory");
            whistled = self.clock.moves - memory.whistle_time < 5;
        }
        let Some((goal, approach)) = self.choose_pet_goal(monster, after, hero_distance, whistled)
        else {
            return MonsterMove::Nothing;
        };
        if self.hero.conflict() && !self.resists_conflict(monster) && !has_memory {
            // Guardian angel refuses to be conflicted; rather, it disappears,
            // angrily, and sends in some nasties.
            self.lose_guardian_angel(Some(monster));
            return MonsterMove::Died; // Current monster is gone.
        }
        let flags = self.monster_allow_flags(monster);
        let positions = self.find_monster_positions(monster, flags);

        // Normally dogs don't step on cursed items, but if they have no other
        // choice they will. This requires checking ahead of time to see how
        // many uncursed item squares are around.
        let uncursed = positions
            .iter()
            .filter(|p| {
                !(self.level.monster_at_position(p.at.x, p.at.y).is_some()
                    && !p.info.intersects(ALLOW_M | ALLOW_MDISP))
                    && !self.level.cursed_object_at(&self.objects, p.at.x, p.at.y)
            })
            .count() as i32;
        let better_with_displacing = self.should_displace(
            monster,
            &positions,
            Coord {
                x: goal.x,
                y: goal.y,
            },
        );
        let distance_to_goal = |x: i16, y: i16| {
            distance_squared(
                Coord { x, y },
                Coord {
                    x: goal.x,
                    y: goal.y,
                },
            )
        };
        let mut choices = 0;
        // Not chosen yet: it stays.
        let mut chosen: Option<(MonsterPosition, bool)> = None;
        let mut meal = None;
        let mut nearest = distance_to_goal(old_x, old_y);

        'positions: for p in &positions {
            let (x, y) = (p.at.x, p.at.y);
            let leashed = self.monsters.get(monster).leashed;
            // If leashed, we drag him along.
            if leashed && self.hero.distance_to(x, y) > 4 {
                continue;
            }
            // If a guardian, try to stay close by choice.
            if !has_memory {
                let distance = self.hero.distance_to(x, y);
                if distance > 16 && distance >= hero_distance {
                    continue;
                }
            }
            let here = self.level.monster_at_position(x, y);
            if let Some(other) = here.filter(|_| p.info.contains(ALLOW_M)) {
                if self.pet_shuns_enemy(monster, other) {
                    continue;
                }
                if after {
                    return MonsterMove::Nothing; // Hit only once each move.
                }
                return self.pet_fights(monster, other, Coord { x, y });
            }
            if let Some(other) = here.filter(|_| p.info.contains(ALLOW_MDISP))
                && better_with_displacing
                && !self.is_undesirable_displacement(monster, Coord { x, y })
            {
                let result = self.displace_monster(monster, other, false);
                return if result.contains(AttackOutcome::DEFENDER_DIED) {
                    MonsterMove::Died
                } else {
                    MonsterMove::Nothing
                };
            }
            if self.avoids_kicked_location(monster, Coord { x, y })
                || self.avoids_sokoban_push(monster, x, y)
            {
                continue;
            }
            // Dog avoids harmful traps, but perhaps it has to pass one in
            // order to follow player. (Non-harmful traps do not have
            // ALLOW_TRAPS in info[].)
            if p.info.contains(ALLOW_TRAPS)
                && let Some(trap) = self.level.trap_at(Coord { x, y })
            {
                if leashed {
                    if !self.hero.deaf() {
                        self.pet_whimpers(monster);
                    }
                } else if self.level.traps[trap].seen && self.rng.below(40) != 0 {
                    // 1/40 chance of stepping on it anyway, in case it has to
                    // pass one to follow the player...
                    continue;
                }
            }
            // Dog eschews cursed objects, but likes dog food. (Minion isn't
            // interested; `cursed` stays false.)
            let mut cursed = false;
            if has_memory {
                let reachable = self.could_reach_item(monster, x, y);
                let floor = self.level.objects_at[x as usize * ROWNO + y as usize];
                for object in self.objects.next_here_chain(floor) {
                    if self.objects.get(object).cursed {
                        cursed = true;
                    } else if reachable {
                        let food = self.pet_food_quality(monster, object);
                        let hungry_time = self
                            .monsters
                            .tame_pet_memory(monster)
                            .expect("has_memory says the pet has its memory")
                            .hungry_time;
                        if food < MANFOOD && (food < ACCFOOD || hungry_time <= self.clock.moves) {
                            // Note: our dog likes the food so much that he
                            // might eat it even when it conceals a cursed
                            // object.
                            chosen = Some((*p, false));
                            meal = Some(object);
                            break 'positions;
                        }
                    }
                }
            }
            // Didn't find something to eat; if we saw a cursed item and
            // aren't being forced to walk on it, usually keep looking.
            if cursed && !leashed && uncursed > 0 && self.rng.below(13 * uncursed) != 0 {
                continue;
            }
            // Lessen the chance of backtracking to previous position(s). This
            // causes unintended issues for pets trying to follow the hero.
            // Thus, only run it if not leashed and >5 tiles away.
            let hero = self.hero.position;
            let m = self.monsters.get(monster);
            if !leashed && chebyshev_distance(m.position, hero) > 5 {
                let track = m.track;
                let k = if has_memory {
                    uncursed
                } else {
                    positions.len() as i32
                };
                for (j, spot) in track.iter().enumerate().take((k - 1).max(0) as usize) {
                    if (x, y) == (spot.x, spot.y)
                        && self.rng.below(MTSZ as i32 * (k - j as i32)) != 0
                    {
                        continue 'positions;
                    }
                }
            }
            let distance = distance_to_goal(x, y);
            let change = (distance - nearest) * approach;
            let tie = change == 0 && {
                choices += 1;
                self.rng.below(choices) == 0
            };
            let staying = chosen.is_none();
            if tie
                || change < 0
                || (change > 0
                    && !whistled
                    && ((staying && self.rng.below(3) == 0) || self.rng.below(12) == 0))
            {
                nearest = distance;
                if change < 0 {
                    choices = 0;
                }
                chosen = Some((*p, cursed));
            }
        }
        if meal.is_none() {
            // Pet hasn't attacked anything but is considering moving -- now
            // it's time for ranged attacks. Note that the pet can move after
            // it performs its ranged attack. Should it be changed?
            let ranged = self.pet_attacks_from_afar(monster, false);
            if ranged != MonsterMove::Nothing {
                return ranged;
            }
        }
        self.finish_pet_move(monster, chosen, meal)
    }

    /// Pet `monster` attacks `other` at `at`, which may strike back.
    /// C: dogmove.c:dog_move()
    fn pet_fights(&mut self, monster: MonsterId, other: MonsterId, at: Coord) -> MonsterMove {
        let Coord { x, y } = at;
        let o = self.monsters.get(other);
        let on_head = o.position == (Coord { x, y });
        self.context.projectile_position = Coord { x, y };
        self.context.not_on_head = !on_head;
        let result = self.monster_attacks_monster(monster, other);
        // Aggressor (pet) died.
        if result.contains(AttackOutcome::AGGRESSOR_DIED) {
            return MonsterMove::Died;
        }
        if result & (AttackOutcome::HIT | AttackOutcome::DEFENDER_DIED) == AttackOutcome::HIT
            && self.rng.below(4) != 0
            && self.monsters.get(other).last_move != self.clock.moves
        {
            let m = self.monsters.get(monster);
            let (monster_x, monster_y) = (m.position.x, m.position.y);
            if !self.is_scary_square(monster_x, monster_y, other)
                // Monnear check needed: long worms hit on tail.
                && self.monsters.is_near_monster(other, Coord { x: monster_x, y: monster_y })
            {
                self.context.projectile_position = Coord {
                    x: monster_x,
                    y: monster_y,
                };
                self.context.not_on_head = false;
                let result = self.monster_attacks_monster(other, monster);
                if result.contains(AttackOutcome::DEFENDER_DIED) {
                    return MonsterMove::Died;
                }
            }
        }
        MonsterMove::Done
    }

    /// Takes pet `monster` to the position it has `chosen`, where it may eat
    /// `meal`, or drags it along by its leash.
    /// C: dogmove.c:dog_move()
    fn finish_pet_move(
        &mut self,
        monster: MonsterId,
        chosen: Option<(MonsterPosition, bool)>,
        meal: Option<ObjectId>,
    ) -> MonsterMove {
        let m = self.monsters.get(monster);
        let (old_x, old_y, leashed) = (m.position.x, m.position.y, m.leashed);
        let Some((p, cursed)) = chosen else {
            if leashed && self.hero.distance_to(old_x, old_y) > 4 {
                // An incredible kluge, but the only way to keep pooch near
                // after he spends time eating or in a trap, etc.
                return self.drag_leashed_pet(monster);
            }
            return MonsterMove::Moved;
        };
        if p.info.contains(ALLOW_U) {
            if leashed {
                // Play it safe.
                let name = self.monster_name_upper(monster);
                let his = self.monster_his(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} breaks loose of {his} leash!"),
                );
                self.unleash_monster(monster, false);
            }
            self.monster_attacks_hero(monster);
            return MonsterMove::Done;
        }
        if !self
            .level
            .monster_crosses_regions(&self.monsters, monster, p.at.x, p.at.y)
        {
            return MonsterMove::Moved;
        }
        if self.wields_digging_tool(monster, p.at) {
            return MonsterMove::Nothing;
        }
        // Insert a worm_move() if worms ever begin to eat things.
        let was_seen = self.can_see_monster(monster);
        self.level.take_monster_off_map(old_x, old_y);
        self.monsters
            .place_monster(&mut self.level, monster, p.at.x, p.at.y);
        if cursed && (was_seen || self.can_see_monster(monster)) {
            // Describe top item of pile, not necessarily cursed item itself;
            // don't use glyph_at() here--it would return the pet but we want
            // to know whether an object is remembered at this map location.
            let remembered =
                self.level.memory[crate::dungeon::level::cell_index(p.at.x, p.at.y)].glyph;
            let object = if !self.hero.hallucination()
                && self.level.hero_memory
                && crate::interface::pick_position::glyph_is_object(remembered)
            {
                self.level.objects_at[p.at.x as usize * ROWNO + p.at.y as usize]
            } else {
                None
            };
            let what = match object {
                Some(object) => self.distant_name(object, Game::full_object_name),
                None => "something".to_owned(),
            };
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            let name = self.monster_name_never_it_upper(monster);
            let verb = verb_tense(None, t.locomotion("step"));
            let onto = if t.is_flyer() || t.is_floater() {
                "over"
            } else {
                "onto"
            };
            self.print_monster_message(
                Some(monster),
                &format!("{name} {verb} reluctantly {onto} {what}."),
            );
        }
        self.monsters
            .add_monster_track(monster, Coord { x: old_x, y: old_y });
        // We have to know if the pet's going to do a combined eat and move
        // before moving it, but it can't eat until after being moved. Thus the
        // `meal`.
        if let Some(meal) = meal
            && self.pet_eats(monster, meal, old_x, old_y, false)
        {
            return MonsterMove::Died;
        }
        MonsterMove::Moved
    }

    /// Pulls leashed pet `monster` next to the hero.
    /// C: dogmove.c:dog_move()
    fn drag_leashed_pet(&mut self, monster: MonsterId) -> MonsterMove {
        let m = self.monsters.get(monster).clone();
        let hero = self.hero.position;
        let dx = sign_of(i32::from(m.position.x - hero.x)) as i16;
        let dy = sign_of(i32::from(m.position.y - hero.y)) as i16;
        let direction = COMPASS
            .iter()
            .position(|&d| d == (dx, dy))
            .expect("the caller drags only a pet more than two squares from the hero");
        // Right beside the hero on the pet's side, or else where it is.
        let mut candidates = vec![(hero.x + dx, hero.y + dy)];
        // Upstream bug UB-030 (docs/upstream-bugs.md): bug-compatible with C,
        // which takes the offsets of the directions nearby for positions, and
        // whose loops do nothing when the directions wrap around.
        for turn in [1, 2] {
            let (first, end) = ((direction + 8 - turn) % 8, (direction + turn) % 8);
            candidates.extend((first..end).map(|d| COMPASS[d]));
        }
        let mut spot = m.position;
        for (x, y) in candidates {
            if self.good_position(x, y, Some(&m), NO_MM_FLAGS) {
                spot = Coord { x, y };
                break;
            }
        }
        if !self
            .level
            .monster_crosses_regions(&self.monsters, monster, m.position.x, m.position.y)
        {
            return MonsterMove::Moved;
        }
        self.level.take_monster_off_map(m.position.x, m.position.y);
        self.monsters
            .place_monster(&mut self.level, monster, spot.x, spot.y);
        self.update_location(spot.x, spot.y);
        self.set_believed_hero_position(monster);
        MonsterMove::Moved
    }

    /// Whether monster `monster` can reach things at (`x`, `y`).
    /// C: dogmove.c:could_reach_item()
    pub(super) fn could_reach_item(&self, monster: MonsterId, x: i16, y: i16) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        (!self.is_pool(x, y) || t.is_swimmer())
            && (!self.level.is_lava(x, y) || t.likes_lava())
            && (!self.level.object_kind_at(&self.objects, BOULDER, x, y) || t.throws_rocks())
    }

    /// Whether monster `monster` can get from (`x`, `y`) to (`goal_x`,
    /// `goal_y`) by steps that each take it nearer. Hack to prevent a dog
    /// being endlessly stuck near an object that it can't reach, such as caught
    /// in a teleport scroll niche.
    /// C: dogmove.c:can_reach_location()
    fn can_reach_location(
        &self,
        monster: MonsterId,
        x: i16,
        y: i16,
        goal_x: i16,
        goal_y: i16,
    ) -> bool {
        if (x, y) == (goal_x, goal_y) {
            return true;
        }
        if !is_on_map(x, y) {
            return false; // Should not happen.
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let rogue_level = self.topology.is_named(self.hero.level, "rogue");
        let distance = distance_squared(
            Coord { x, y },
            Coord {
                x: goal_x,
                y: goal_y,
            },
        );
        for i in x - 1..=x + 1 {
            for j in y - 1..=y + 1 {
                if !is_on_map(i, j)
                    || distance_squared(
                        Coord { x: i, y: j },
                        Coord {
                            x: goal_x,
                            y: goal_y,
                        },
                    ) >= distance
                {
                    continue;
                }
                if self.level.terrain_at(i, j).is_obstructed()
                    && !t.passes_walls()
                    && (!self.level.may_dig(i, j) || !t.tunnels() || rogue_level)
                {
                    continue;
                }
                if self.level.closed_door(i, j) || !self.could_reach_item(monster, i, j) {
                    continue;
                }
                if self.can_reach_location(monster, i, j, goal_x, goal_y) {
                    return true;
                }
            }
        }
        false
    }

    /// Monster `monster` stops eating, and posing as something because of
    /// what it ate.
    /// C: dogmove.c:finish_meating()
    pub(crate) fn finish_monster_meal(&mut self, monster: MonsterId) {
        let mimic = self.monsters.monster_type_of(&self.catalog, monster).symbol == S_MIMIC;
        let m = self.monsters.get_mut(monster);
        m.eating_timeout = 0;
        if m.appearance_kind() != APPEARANCE_NOTHING && !mimic {
            // Was eating a mimic and now appearance needs resetting.
            m.appearance_type = APPEARANCE_NOTHING;
            m.appearance = 0;
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
        }
    }

    /// Pet `monster` has eaten a mimic, and poses as something.
    /// C: dogmove.c:quickmimic()
    pub(super) fn pet_mimics(&mut self, monster: MonsterId) {
        /// What a pet poses as: its type or class (0 for any), then what.
        const POSES: [(Species, i8, u32, u8); 9] = [
            // Things that some pets might be thinking about at the time.
            (PM_LITTLE_DOG, 0, PM_KITTEN.0 as u32, APPEARANCE_MONSTER),
            (PM_DOG, 0, PM_HOUSECAT.0 as u32, APPEARANCE_MONSTER),
            (PM_LARGE_DOG, 0, PM_LARGE_CAT.0 as u32, APPEARANCE_MONSTER),
            (PM_KITTEN, 0, PM_LITTLE_DOG.0 as u32, APPEARANCE_MONSTER),
            (PM_HOUSECAT, 0, PM_DOG.0 as u32, APPEARANCE_MONSTER),
            (PM_LARGE_CAT, 0, PM_LARGE_DOG.0 as u32, APPEARANCE_MONSTER),
            (PM_HOUSECAT, 0, PM_GIANT_RAT.0 as u32, APPEARANCE_MONSTER),
            // Sorry, no fire hydrants in NetHack.
            (Species(0), S_DOG, S_sink, APPEARANCE_FURNITURE),
            (Species(0), 0, TRIPE_RATION.0 as u32, APPEARANCE_OBJECT), // Leave this at end.
        ];
        let m = self.monsters.get(monster);
        let (x, y, species, was_leashed) = (m.position.x, m.position.y, m.species, m.leashed);
        if self.hero.protected_from_shape_changers() || m.eating_timeout == 0 {
            return;
        }
        // With polymorph, the steed's equipment would be re-checked and its
        // saddle would come off, triggering DISMOUNT_FELL, but mimicking
        // doesn't impact monster's equipment.
        if self.hero.steed == Some(monster) {
            self.dismount(crate::monster::death::DismountReason::Polymorph);
        }
        let symbol = self.catalog.monster_types[species.index()].symbol;
        let mut pose = POSES[POSES.len() - 1];
        for _ in 0..5 {
            let p = POSES[self.rng.below(POSES.len() as i32) as usize];
            if (p.0 != Species(0) && species == p.0)
                || (p.1 != 0 && symbol == p.1)
                || (p.0 == Species(0) && p.1 == 0)
            {
                pose = p;
                break;
            }
        }
        let name = self.monster_name_your(monster); // "your <pet>" or "Fang"
        let spotted = self.can_spot_monster(monster);
        let sees_place = self.display.vision.can_see_location(x, y);
        let m = self.monsters.get_mut(monster);
        m.appearance_type = pose.3;
        m.appearance = pose.2;
        let female = m.female;
        if !(spotted || sees_place || self.can_spot_monster(monster)) {
            return;
        }
        let glyph_before = self.glyph_at(x, y);
        let what = match pose.3 {
            APPEARANCE_FURNITURE => nethack_data::tables::DEFSYMS[pose.2 as usize]
                .explanation
                .unwrap_or("something"),
            APPEARANCE_OBJECT => self
                .catalog
                .object_types
                .description(pose.2 as usize)
                .or(self.catalog.object_types.types[pose.2 as usize].name)
                .unwrap_or("something"),
            _ => species_name(&self.catalog.monster_types[pose.2 as usize], female),
        };
        self.update_location(x, y);
        if was_leashed
            && (pose.3 != APPEARANCE_MONSTER
                || !self.catalog.is_leashable_species(Species(pose.2 as i16)))
        {
            self.your("leash goes slack.");
            self.unleash_monster(monster, false);
        }
        if self.glyph_at(x, y) != glyph_before {
            let (see, appear) = if sees_place {
                ("see", "appear")
            } else {
                ("sense that", "has appeared")
            };
            let what = if what == "something" {
                what.to_owned()
            } else {
                an(what)
            };
            self.you(&format!("{see} {what} {appear} where {name} was!"));
        } else {
            self.you(&format!("sense that {name} feels rather {what}-ish."));
        }
        let map = self.interface.windows.map;
        self.window.display_window(map, true);
    }
}

impl MonsterStore {
    /// What pet `monster` remembers, if it is a tame pet and not a minion.
    /// C macro: mextra.h:EDOG(), for a tame monster with one
    pub(crate) fn tame_pet_memory(&self, monster: MonsterId) -> Option<&PetMemory> {
        let m = self.get(monster);
        if m.tameness == 0 || m.is_minion {
            return None;
        }
        m.extensions.as_ref().and_then(|x| x.pet.as_ref())
    }

    /// See [`MonsterStore::tame_pet_memory`].
    pub(crate) fn tame_pet_memory_mut(&mut self, monster: MonsterId) -> Option<&mut PetMemory> {
        let m = self.get_mut(monster);
        if m.tameness == 0 || m.is_minion {
            return None;
        }
        m.extensions.as_mut().and_then(|x| x.pet.as_mut())
    }

    fn pet_memory_mut(&mut self, monster: MonsterId) -> Option<&mut PetMemory> {
        self.tame_pet_memory_mut(monster)
    }
}

impl Catalog {
    /// Whether monsters of type `species` can be leashed.
    /// C: dogmove.c:mnum_leashable()
    pub(super) fn is_leashable_species(&self, species: Species) -> bool {
        (LOW_PM.0..NUMMONS).contains(&species.0)
            && species != PM_LONG_WORM
            && !self.monster_types[species.index()].unsolid()
            && (!self.monster_types[species.index()].has_no_limbs()
                || self.monster_types[species.index()].has_head())
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mon.c, hack.c and steal.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What monsters eat off the floor, pick up and can carry (`mon.c`).
//!
//! C: mon.c

use crate::dungeon::level::{ROWNO, RoomKind};
use crate::game::Catalog;
use crate::game::Context;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::movement::MonsterMeal;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::grammar::make_plural;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// C: MAX_CARR_CAP, WT_HUMAN
const MAX_CARRYING_CAPACITY: i64 = 1000;
const HUMAN_WEIGHT: u32 = 1450;

impl Game {
    /// What was in container `container`, which monster `monster` has eaten,
    /// spills out, or into a gelatinous cube.
    /// C: mon.c:meatbox()
    fn monster_empties_container(&mut self, monster: MonsterId, container: ObjectId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let engulfs = m.species == PM_GELATINOUS_CUBE;
        if self.objects.get(container).contents.is_none() || !crate::dungeon::level::is_on_map(x, y)
        {
            return;
        }
        if !engulfs && self.display.vision.can_see_location(x, y) {
            let name = self.distant_name(container, Game::object_name);
            let name = self.catalog.the_upper(&mut self.program, &name);
            let name = crate::object::names::grammar::possessive(&name);
            let floor = self.surface(x, y);
            self.print_message(&format!("{name} contents spill out onto the {floor}."));
        }
        while let Some(object) = self.objects.get(container).contents {
            self.extract_object(object);
            if self.objects.get(container).kind == ICE_BOX {
                self.removed_from_icebox(object);
            }
            if engulfs {
                self.monster_pick_up(monster, object);
            } else if !self.floor_effects_with(object, x, y, "") {
                self.place_object(object, x, y);
            }
        }
    }

    /// Monster `monster` finishes eating `object`, which is used up.
    /// C: mon.c:m_consume_obj()
    /// C macro: obj.h:polyfood()
    /// C macro: obj.h:mlevelgain()
    /// C macro: obj.h:mhealup()
    pub(super) fn monster_consumes(&mut self, monster: MonsterId, object: ObjectId) {
        let creature = Creature::Monster(monster);
        let m = self.monsters.get(monster);
        let is_pet = m.tameness != 0;
        // Non-pet: heal up to the object's weight in hp.
        if !is_pet && m.hit_points < m.max_hit_points {
            let kind = self.objects.get(object).kind;
            let amount = self.catalog.object_types.types[kind.index()].weight as i32;
            self.monsters.heal_monster(monster, amount, 0);
        }
        if self.objects.get(object).contents.is_some() {
            self.monster_empties_container(monster, object);
        }
        if Some(object) == self.hero_extras.worn.ball {
            self.unpunish();
            self.destroy_object(object);
            return;
        }
        if Some(object) == self.hero_extras.worn.chain {
            self.unpunish(); // Frees the chain.
            return;
        }
        let seen = self.can_see_monster(monster);
        let o = self.objects.get(object);
        let (kind, species) = (o.kind, Species(o.corpse_species as i16));
        let corpse = kind == CORPSE;
        let dead_mimic =
            corpse && matches!(species, PM_SMALL_MIMIC | PM_LARGE_MIMIC | PM_GIANT_MIMIC);
        let slimer = kind == GLOB_OF_GREEN_SLIME;
        let pyrolisk_egg = kind == EGG && species == PM_PYROLISK;
        let of_species = |wanted: Species| matches!(kind, CORPSE | TIN | EGG) && species == wanted;
        let polymorphs = matches!(kind, CORPSE | TIN | EGG)
            && species >= LOW_PM
            && (crate::monster::shapechange::shapeshifter_of(species).is_some()
                || self.catalog.monster_types[species.index()].has_damage_type(AD_POLY));
        let grows = of_species(PM_WRAITH);
        let heals = of_species(PM_NURSE);
        let restores_sight = kind == CARROT;
        let petrifies = self.objects.is_petrifying_food(&self.catalog, object);
        self.destroy_object(object); // Munch.
        if polymorphs || slimer {
            let form = slimer.then_some(PM_GREEN_SLIME);
            self.change_shape(monster, form, seen, false);
        }
        if grows {
            let level = i32::from(self.monsters.get(monster).level);
            if !is_pet
                || level
                    < i32::from(self.monsters.monster_type_of(&self.catalog, monster).level) + 15
            {
                self.grow_up_monster(monster, None);
            }
        }
        if petrifies {
            let genocided = self.catalog.monster_vitals[PM_STONE_GOLEM.index()]
                .flags
                .intersects(G_GENOD);
            if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .polymorphs_when_stoned(genocided)
            {
                self.golem_turns_to_stone(monster);
            } else if !self.resists_stoning(creature) {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} turns to stone!"));
                }
                self.monster_turns_to_stone(monster);
            }
        }
        if heals {
            let maximum = self.monsters.get(monster).max_hit_points;
            self.monsters.heal_monster(monster, maximum, 0);
        }
        if (restores_sight || heals) && !self.monsters.get(monster).can_see {
            let seen = self.can_see_monster(monster);
            self.cure_monster_blindness(monster, seen);
        }
        if is_pet && dead_mimic {
            self.pet_mimics(monster);
        }
        if pyrolisk_egg {
            let (x, y) = {
                let m = self.monsters.get(monster);
                (m.position.x, m.position.y)
            };
            let damage = self.rng.dice(3, 6);
            self.explode(
                x,
                y,
                -11,
                damage,
                crate::combat::explosions::BlastSource::Magic,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
        }
        if corpse {
            self.monster_gains_from_corpse(monster, species);
        }
    }

    /// Monster `monster` gains what eating a corpse of type `species` gives.
    /// C: mon.c:mon_givit()
    pub(crate) fn monster_gains_from_corpse(&mut self, monster: MonsterId, species: Species) {
        let property = self.catalog.corpse_intrinsic(&mut self.rng, species);
        let seen = self.can_see_monster(monster);
        if self.monsters.get(monster).is_dead() {
            return;
        }
        if species == PM_STALKER {
            // Invisible stalker: turn invisible, and stunned.
            let m = self.monsters.get(monster);
            if !m.permanently_invisible || m.invisibility_blocked {
                let name = self.monster_name_upper(monster);
                self.make_monster_invisible(monster, false);
                if seen {
                    let how = if !self.can_spot_monster(monster) {
                        "vanishes"
                    } else if self.monsters.get(monster).invisibility_blocked {
                        "seems to flicker"
                    } else {
                        "becomes invisible"
                    };
                    self.print_monster_message(Some(monster), &format!("{name} {how}."));
                }
            }
            self.monsters.get_mut(monster).stunned = true;
            return;
        }
        let Some(property) = property else {
            return; // No intrinsic from this corpse.
        };
        // C draws for a giant's strength too, though it gives a monster none.
        let strength = 0;
        if self
            .catalog
            .should_give_intrinsic(&mut self.rng, property.unwrap_or(strength), species)
            && let Some(property) = property
        {
            self.give_monster_property(monster, property);
        }
    }

    /// Gives monster `monster` resistance `property`, with a message.
    /// C: mon.c:mon_give_prop()
    pub(crate) fn give_monster_property(&mut self, monster: MonsterId, property: u8) {
        // Pets don't have all the fields that the hero does, so they can't
        // get all the same intrinsics.
        let message = match property {
            FIRE_RES => "shivers slightly.",
            COLD_RES => "looks quite warm.",
            SLEEP_RES => "looks wide awake.",
            DISINT_RES => "looks very firm.",
            SHOCK_RES => "crackles with static electricity.",
            POISON_RES => "looks healthy.",
            _ => return,
        };
        let bit = crate::object::worn::resistance_to_monster_resistance(property);
        // Don't give message if it already had this property intrinsically.
        let innate = u16::from(
            self.monsters
                .monster_type_of(&self.catalog, monster)
                .resists,
        );
        let had = (innate | self.monsters.get(monster).intrinsics) & bit != 0;
        self.monsters.get_mut(monster).intrinsics |= bit;
        if !had && self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} {message}"));
        }
    }

    fn report_monster_eats(&mut self, monster: MonsterId, object: ObjectId) {
        // Naming an object from afar may teach the hero its type, so C does
        // it even when it says nothing.
        let what = self.distant_name(object, Game::full_object_name);
        if self.flags.verbose {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} eats {what}!"));
        }
    }

    /// Monster `monster` may eat metal where it is.
    /// C: mon.c:meatmetal()
    pub(super) fn monster_eats_metal(&mut self, monster: MonsterId) -> MonsterMeal {
        let creature = Creature::Monster(monster);
        let m = self.monsters.get(monster);
        // If a pet, eating is handled separately, in dog.c.
        if m.tameness != 0 {
            return MonsterMeal::Nothing;
        }
        let (x, y) = (m.position.x, m.position.y);
        let rust_monster = m.species == PM_RUST_MONSTER;
        let seen = self.can_see_monster(monster);
        let here = self.level.objects_at[x as usize * ROWNO + y as usize];
        // Eats topmost metal object if there is one.
        for object in self.objects.next_here_chain(here) {
            let o = self.objects.get(object);
            // Don't eat indigestible/choking/inappropriate objects.
            if (rust_monster && !self.objects.is_rust_prone(&self.catalog, object))
                || matches!(o.kind, AMULET_OF_STRANGULATION | RIN_SLOW_DIGESTION)
                || (o.poisoned() && !self.resists_poison(creature))
            {
                continue;
            }
            if !self.objects.is_metallic(&self.catalog, object)
                || self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 5, 95)
                || !self.monster_can_touch_artifact(monster, object)
            {
                continue;
            }
            if rust_monster && self.objects.get(object).erosion_proof {
                if seen {
                    self.report_monster_eats(monster, object);
                }
                // The object's rustproofing is gone now.
                self.objects.get_mut(object).erosion_proof = false;
                self.monsters.get_mut(monster).stunned = true;
                if seen {
                    let what = self.distant_name(object, Game::full_object_name);
                    if self.flags.verbose {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} spits {what} out in disgust!"),
                        );
                    }
                }
                continue;
            }
            if self.display.vision.can_see_location(x, y) {
                self.report_monster_eats(monster, object);
            } else if self.flags.verbose {
                self.you_hear("a crunching sound.");
            }
            let weight = self.objects.get(object).weight;
            self.monsters.get_mut(monster).eating_timeout = weight as i32 / 2 + 1;
            self.monster_consumes(monster, object);
            let m = self.monsters.get(monster);
            if m.is_dead() {
                return MonsterMeal::Died;
            }
            // Left behind a pile?
            let (x, y) = (m.position.x, m.position.y);
            if self.rng.roll(25) < 3 {
                self.make_object_at(ROCK, x, y, true, false);
            }
            self.update_location(x, y);
            return MonsterMeal::Ate;
        }
        MonsterMeal::Nothing
    }

    /// Gelatinous cube `monster` eats and engulfs what lies where it is.
    /// C: mon.c:meatobj()
    pub(super) fn monster_eats_objects(&mut self, monster: MonsterId) -> MonsterMeal {
        let creature = Creature::Monster(monster);
        let m = self.monsters.get(monster);
        if m.tameness != 0 {
            return MonsterMeal::Nothing;
        }
        let (x, y, old_species) = (m.position.x, m.position.y, m.species);
        let (mut eaten, mut engulfed) = (0, 0);
        let mut message = String::new();
        // Eat organic objects, including cloth and wood, if there is one.
        // Engulf others, except huge rocks and metal attached to the hero.
        let mut next = self.level.objects_at[x as usize * ROWNO + y as usize];
        while let Some(object) = next {
            next = self.objects.get(object).next_here;
            if self.objects.is_branch_prize(&self.context, object) {
                continue;
            }
            let o = self.objects.get(object);
            let (kind, class) = (o.kind, o.class);
            // Touch sensitive items.
            if kind == CORPSE
                && self
                    .objects
                    .species_of_corpse(&self.catalog, object)
                    .is_rider()
            {
                // Rider corpse isn't just inedible; can't engulf it either.
                let revived = self.revive_corpse(object);
                self.update_location(x, y);
                if !revived {
                    continue;
                }
                break;
            } else if (kind == CORPSE
                && self.objects.species_of_corpse(&self.catalog, object).touch_petrifies()
                && !self.resists_stoning(creature))
                // Don't engulf boulders and statues or ball and chain.
                || class == ROCK_CLASS
                || Some(object) == self.hero_extras.worn.ball
                || Some(object) == self.hero_extras.worn.chain
                || kind == SCR_SCARE_MONSTER
            {
                // Do nothing -- neither eaten nor engulfed.
                continue;
            } else if !self.objects.is_organic(&self.catalog, object)
                || self.objects.object_resists(&self.catalog, &mut self.rng, object, 5, 95)
                || !self.monster_can_touch_artifact(monster, object)
                // Redundant due to non-organic composition but included for
                // emphasis.
                || matches!(kind, AMULET_OF_STRANGULATION | RIN_SLOW_DIGESTION)
                || (self.objects.get(object).poisoned() && !self.resists_poison(creature))
                || (self.objects.is_petrifying_food(&self.catalog, object) && !self.resists_stoning(creature))
                || (kind == GLOB_OF_GREEN_SLIME
                    && !self.monsters.monster_type_of(&self.catalog, monster).slimeproof())
            {
                // Engulf.
                engulfed += 1;
                let what = self.distant_name(object, Game::full_object_name);
                if engulfed == 1 {
                    let name = self.monster_name_upper(monster);
                    message = format!("{name} engulfs {what}.");
                } else if engulfed == 2 {
                    let name = self.monster_name_upper(monster);
                    message = format!("{name} engulfs several objects.");
                }
                self.extract_object(object);
                self.monster_pick_up(monster, object);
            } else {
                // Devour.
                let pyrolisk_egg = kind == EGG
                    && self.objects.get(object).corpse_species == i32::from(PM_PYROLISK.0);
                eaten += 1;
                if self.display.vision.can_see_location(x, y) {
                    self.report_monster_eats(monster, object);
                    // Give this one even if !verbose.
                    if class == SCROLL_CLASS
                        && self.catalog.object_types.description(kind.index()) == Some("YUM YUM")
                    {
                        let mark = if self.objects.get(object).blessed {
                            '!'
                        } else {
                            '.'
                        };
                        self.print_message(&format!("Yum{mark}"));
                    }
                } else if self.flags.verbose {
                    self.you_hear("a slurping sound.");
                }
                self.monster_consumes(monster, object);
                // In case it polymorphed or died.
                if self.monsters.get(monster).species != old_species {
                    return MonsterMeal::Ate;
                }
                // A pyrolisk egg's explosion can burn up the next object, so
                // stop.
                if pyrolisk_egg {
                    next = None;
                }
            }
            // Engulf & devour is instant, so don't set meating.
            if self.monsters.get(monster).invisible {
                self.update_location(x, y);
            }
        }
        if engulfed > 0 {
            if self.display.vision.can_see_location(x, y)
                && self.flags.verbose
                && !message.is_empty()
            {
                self.print_message(&message);
            } else if self.flags.verbose {
                self.you_hear(if engulfed == 1 {
                    "a slurping sound."
                } else {
                    "several slurping sounds."
                });
            }
        }
        if eaten > 0 || engulfed > 0 {
            MonsterMeal::Ate
        } else {
            MonsterMeal::Nothing
        }
    }

    /// Corpse eater `monster` may eat a corpse where it is.
    /// C: mon.c:meatcorpse()
    pub(super) fn monster_eats_corpse(&mut self, monster: MonsterId) -> MonsterMeal {
        let m = self.monsters.get(monster);
        if m.tameness != 0 {
            return MonsterMeal::Nothing;
        }
        let (x, y, old_species) = (m.position.x, m.position.y, m.species);
        let here = self.level.objects_at[x as usize * ROWNO + y as usize];
        for object in self.objects.next_here_chain(here) {
            if self.objects.get(object).kind != CORPSE {
                continue;
            }
            let corpse = *self.objects.species_of_corpse(&self.catalog, object);
            // Skip some corpses.
            if corpse.vegan()
                || (corpse.flesh_petrifies() && !self.resists_stoning(Creature::Monster(monster)))
            {
                continue;
            }
            if corpse.is_rider() {
                let revived = self.revive_corpse(object);
                self.update_location(x, y);
                if !revived {
                    continue;
                }
                break;
            }
            let mut object = object;
            if self.objects.get(object).quantity > 1 {
                object = self.split_object(object, 1);
            }
            if self.display.vision.can_see_location(x, y) && self.can_see_monster(monster) {
                self.report_monster_eats(monster, object);
            } else if self.flags.verbose {
                self.you_hear("a masticating sound.");
            }
            self.monster_consumes(monster, object);
            // In case it polymorphed or died.
            if self.monsters.get(monster).species != old_species {
                return MonsterMeal::Ate;
            }
            // Engulf & devour is instant, so don't set meating.
            if self.monsters.get(monster).invisible {
                self.update_location(x, y);
            }
            return MonsterMeal::Ate;
        }
        MonsterMeal::Nothing
    }

    /// Monster `monster` picks up the gold where it is.
    /// C: mon.c:mpickgold()
    pub(super) fn monster_picks_up_gold(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y, is_guard) = (m.position.x, m.position.y, m.is_guard);
        let Some(gold) = self.level.gold_at(&self.objects, x, y) else {
            return;
        };
        let is_gold = self.objects.material(&self.catalog, gold) == GOLD;
        self.extract_object(gold);
        self.add_to_monster_inventory(monster, gold);
        if self.display.vision.can_see_location(x, y) {
            if self.flags.verbose && !is_guard {
                let name = self.monster_name_upper(monster);
                let what = if is_gold { "gold" } else { "money" };
                self.print_monster_message(Some(monster), &format!("{name} picks up some {what}."));
            }
            self.update_location(x, y);
        }
    }

    /// Monster `monster` picks up something it wants where it is; true if it
    /// did.
    /// C: mon.c:mpickstuff()
    pub(super) fn monster_picks_up(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        // Prevent shopkeepers from leaving the door of their shop.
        if m.is_shopkeeper && self.in_own_shop(monster) {
            return false;
        }
        // Non-tame monsters normally don't go shopping.
        if m.tameness == 0
            && self.level.first_room_at(x, y, RoomKind::Shop) != 0
            && self.rng.below(25) != 0
        {
            return false;
        }
        // Item in a pool, a monster that cannot reach it.
        if !self.could_reach_item(monster, x, y) {
            return false;
        }
        let here = self.level.objects_at[x as usize * ROWNO + y as usize];
        for object in self.objects.next_here_chain(here) {
            // Avoid special items; once hero picks them up, they'll cease
            // being special, becoming eligible for normal pickup.
            if self.objects.is_branch_prize(&self.context, object)
                || !self.monster_wants_item(monster, object)
            {
                continue;
            }
            let o = self.objects.get(object);
            if o.kind == CORPSE
                && self.monsters.monster_type_of(&self.catalog, monster).symbol != S_NYMPH
                // Let a handful of corpse types thru to can_carry().
                && !self.objects.species_of_corpse(&self.catalog, object).touch_petrifies()
                && o.corpse_species != i32::from(PM_LIZARD.0)
                && !self.objects.species_of_corpse(&self.catalog, object).acidic()
            {
                continue;
            }
            if !self.can_touch_safely(monster, object) {
                continue;
            }
            let amount = self.monster_can_carry(monster, object);
            if amount == 0 {
                continue;
            }
            // Handle cases where the monster can only get some.
            let taken = if i64::from(amount) != self.objects.get(object).quantity {
                self.split_object(object, i64::from(amount))
            } else {
                object
            };
            if self.display.vision.can_see_location(x, y) {
                // Call distant_name() for its possible side-effects even if
                // the result won't be printed.
                let what = self.distant_name(taken, Game::full_object_name);
                if self.flags.verbose {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} picks up {what}."));
                }
            }
            self.extract_object(taken); // Remove from floor.
            self.monster_pick_up(monster, taken); // May merge and free it.
            // Let it put on something better next turn.
            self.monsters.check_gear_next_turn(monster);
            self.update_location(x, y);
            return true; // Pick only one object.
        }
        false
    }

    /// The weight monster `monster` carries.
    /// C: mon.c:curr_mon_load()
    pub(crate) fn monster_load(&self, monster: MonsterId) -> i32 {
        let m = self.monsters.get(monster);
        let throws_rocks = self.catalog.monster_types[m.species.index()].throws_rocks();
        self.objects
            .object_chain(m.inventory)
            .into_iter()
            .map(|o| self.objects.get(o))
            .filter(|o| o.kind != BOULDER || !throws_rocks)
            .map(|o| o.weight as i32)
            .sum()
    }

    /// Whether touching `object` does not harm monster `monster`.
    /// C: mon.c:can_touch_safely()
    pub(super) fn can_touch_safely(&mut self, monster: MonsterId, object: ObjectId) -> bool {
        let m = self.monsters.get(monster);
        let o = self.objects.get(object);
        if o.kind == CORPSE {
            let corpse = self.objects.species_of_corpse(&self.catalog, object);
            if corpse.is_rider()
                || (corpse.touch_petrifies()
                    && !m.worn_mask.contains(W_ARMG)
                    && !self.resists_stoning(Creature::Monster(monster)))
            {
                return false;
            }
        }
        if self.objects.material(&self.catalog, object) == SILVER
            && self.monsters.get(monster).hates_silver()
            && (o.kind != BELL_OF_OPENING
                || !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .is_covetous())
        {
            return false;
        }
        self.monster_can_touch_artifact(monster, object)
    }

    /// How many of `object` monster `monster` can carry, 0 for none.
    /// C: mon.c:can_carry()
    pub(crate) fn monster_can_carry(&mut self, monster: MonsterId, object: ObjectId) -> i32 {
        const LARGEST_INT: i32 = 32767;
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.cant_pick_up() || !self.can_touch_safely(monster, object) {
            return 0;
        }
        let o = self.objects.get(object);
        let (kind, class, weight) = (o.kind, o.class, o.weight as i32);
        // Hostile monsters who like gold will pick up the whole stack; tame
        // monsters with hands will pick up 1 if they like gold.
        let quantity = if o.quantity > i64::from(LARGEST_INT) {
            20000 + self.rng.below(LARGEST_INT - 20000 + 1)
        } else {
            o.quantity as i32
        };
        // Monsters without hands can't pick up multiple objects at once
        // unless they have an engulfing attack; ... dragons can.
        if quantity > 1 {
            let gulps = (t.symbol == S_DRAGON && matches!(class, COIN_CLASS | GEM_CLASS))
                || t.has_attack_type(AT_ENGL);
            if t.flags1.intersects(M1_NOHANDS) && !gulps {
                return 1;
            }
        }
        // Steeds don't pick up stuff (to avoid shop abuse).
        if self.hero.steed == Some(monster) {
            return 0;
        }
        let m = self.monsters.get(monster);
        if m.is_shopkeeper {
            return quantity; // No limit.
        }
        if m.peaceful && m.tameness == 0 {
            return 0;
        }
        // Otherwise players might find themselves obligated to violate their
        // alignment if the monster takes something they need.
        // Special--boulder throwers carry unlimited amounts of boulders.
        if t.throws_rocks() && kind == BOULDER {
            return quantity;
        }
        // Nymphs deal in stolen merchandise, but not boulders or statues.
        if t.symbol == S_NYMPH {
            return if class == ROCK_CLASS { 0 } else { quantity };
        }
        if self.monster_load(monster) + weight
            > self.monsters.monster_max_load(&self.catalog, monster)
        {
            return 0;
        }
        quantity
    }

    /// Why monster `monster` cannot fit through a tight diagonal gap, if it
    /// cannot.
    /// C: hack.c:cant_squeeze_thru(), for a monster
    pub(super) fn monster_cant_squeeze_through(&self, monster: MonsterId) -> bool {
        const TOO_MUCH_FOR_DIAGONAL: i32 = 600;
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.passes_walls() {
            return false;
        }
        let too_big = t.is_big()
            && !(t.amorphous()
                || t.is_whirly()
                || t.noncorporeal()
                || t.slithy()
                || self.can_turn_to_fog(monster));
        too_big || self.monster_load(monster) > TOO_MUCH_FOR_DIAGONAL
    }

    /// Monster `monster` drops `object`, with a message if `verbosely`.
    /// C: steal.c:mdrop_obj()
    pub(crate) fn monster_drops(
        &mut self,
        monster: MonsterId,
        mut object: ObjectId,
        verbosely: bool,
    ) {
        let m = self.monsters.get(monster);
        let (x, y, tame) = (m.position.x, m.position.y, m.tameness != 0);
        let worn = self.objects.get(object).worn_mask;
        // Call distant_name() for its possible side-effects even if the
        // result might not be printed, and do it before extracting object
        // from minvent so that it has worn-object info.
        let what = self.distant_name(object, Game::full_object_name);
        self.extract_from_monster_inventory(monster, object, false);
        // Don't charge for an owned saddle on dead steed (provided that the
        // hero is within the same shop at the time).
        if worn.contains(W_SADDLE)
            && tame
            && !self.objects.get(object).unpaid
            && self.is_costly_spot(x, y)
        {
            let room = self
                .level
                .cell(nethack_data::support::coord::Coord { x, y })
                .map_or(0, |c| c.room_no);
            let hero = self.hero.position;
            if self
                .level
                .in_rooms(hero.x, hero.y, Some(RoomKind::Shop))
                .contains(&room)
            {
                self.objects.get_mut(object).no_charge = true;
            }
        }
        // Obj_no_longer_held(obj); -- done by place_object.
        if verbosely && self.display.vision.can_see_location(x, y) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} drops {what}."));
        }
        if !self.floor_effects_with(object, x, y, "fall") {
            self.place_object(object, x, y);
            object = self.stack_object(object);
        }
        // Do this last, after placing obj on floor; removing steed's saddle
        // throws rider, possibly inflicting fatal damage and producing bones.
        if !self.monsters.get(monster).is_dead()
            && !worn.is_empty()
            && self.objects.contains(object)
        {
            self.update_monster_extrinsics(monster, object, false, true);
        }
    }

    /// Monster `monster` drops everything it carries, or, as a pet, what it
    /// has no use for; with `show`, the hero sees the spot change.
    /// C: steal.c:relobj()
    pub(super) fn monster_drops_all(&mut self, monster: MonsterId, show: bool, is_pet: bool) {
        let m = self.monsters.get(monster);
        let (x, y, is_guard) = (m.position.x, m.position.y, m.is_guard);
        // Vault guard's gold goes away rather than be dropped...
        if is_guard && let Some(gold) = self.objects.gold_in(m.inventory) {
            if self.can_spot_monster(monster) {
                let name =
                    crate::object::names::grammar::possessive(&self.monster_name_upper(monster));
                let how = if self.can_see_monster(monster) {
                    "vanishes"
                } else {
                    "seems to vanish"
                };
                self.print_message(&format!("{name} gold {how}."));
            }
            self.extract_object(gold);
            self.free_object_tree(gold);
        }
        loop {
            let next = if is_pet {
                self.pet_droppable(monster)
            } else {
                self.monsters.get(monster).inventory
            };
            let Some(object) = next else { break };
            let verbose = is_pet && self.flags.verbose;
            self.monster_drops(monster, object, verbose);
        }
        if show && self.display.vision.can_see_location(x, y) {
            self.update_location(x, y);
        }
    }
}

impl MonsterStore {
    /// The most that monster `monster` can carry.
    /// C: mon.c:max_mon_load()
    pub(super) fn monster_max_load(&self, catalog: &Catalog, monster: MonsterId) -> i32 {
        let t = self.monster_type_of(catalog, monster);
        // Base monster carrying capacity is equal to human maximum carrying
        // capacity, or half human maximum if not strong. (For a polymorphed
        // player, the value used would be the non-polymorphed carrying
        // capacity instead of max/half max).
        let mut load = if t.corpse_weight == 0 {
            MAX_CARRYING_CAPACITY * i64::from(t.size) / i64::from(MZ_HUMAN)
        } else if !t.is_strong() || t.corpse_weight > HUMAN_WEIGHT {
            MAX_CARRYING_CAPACITY * i64::from(t.corpse_weight) / i64::from(HUMAN_WEIGHT)
        } else {
            MAX_CARRYING_CAPACITY // Strong monsters w/ cwt <= WT_HUMAN.
        };
        if !t.is_strong() {
            load /= 2;
        }
        load.max(1) as i32
    }

    /// The name of monster `monster`'s body part `part`, in the plural.
    pub(super) fn monster_body_parts(
        &self,
        catalog: &Catalog,
        monster: MonsterId,
        part: usize,
    ) -> String {
        let part = self.monster_body_part(catalog, monster, part);
        String::from_utf8_lossy(&make_plural(part.as_bytes())).into_owned()
    }
}

impl ObjectStore {
    /// Whether `object` is the prize of the Gnomish Mines or Sokoban, which
    /// monsters leave alone.
    /// C macro: obj.h:is_mines_prize()
    /// C macro: obj.h:is_soko_prize()
    pub(super) fn is_branch_prize(&self, context: &Context, object: ObjectId) -> bool {
        let id = self.get(object).id;
        let prizes = &context.action.achievements;
        id == prizes.mines_prize_id || id == prizes.sokoban_prize_id
    }

    /// C macro: objclass.h:is_organic()
    pub(crate) fn is_organic(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.material(catalog, object) <= WOOD
    }

    /// Whether eating `object` would change the eater's shape.
    /// C macro: obj.h:polyfood()
    pub(crate) fn is_polymorphing_food(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        let species = o.corpse_species;
        matches!(o.kind, CORPSE | EGG | TIN)
            && species >= i32::from(LOW_PM.0)
            && (crate::monster::shapechange::shapeshifter_of(Species(species as i16)).is_some()
                || catalog.monster_types[species as usize].has_damage_type(AD_POLY))
    }

    /// C macro: objclass.h:is_metallic()
    pub(crate) fn is_metallic(&self, catalog: &Catalog, object: ObjectId) -> bool {
        (IRON..=MITHRIL).contains(&self.material(catalog, object))
    }

    fn species_of_corpse<'a>(
        &self,
        catalog: &'a Catalog,
        object: ObjectId,
    ) -> &'a nethack_data::tables::MonsterType {
        &catalog.monster_types[self.get(object).corpse_species as usize]
    }

    /// Whether eating `object` turns the eater to stone.
    /// C macro: mon.c:mstoning()
    fn is_petrifying_food(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        matches!(o.kind, CORPSE | TIN | EGG)
            && o.corpse_species >= i32::from(LOW_PM.0)
            && self.species_of_corpse(catalog, object).flesh_petrifies()
    }

    /// The gold pieces in the list from `head`.
    /// C: steal.c:findgold()
    pub(crate) fn gold_in(&self, head: Option<ObjectId>) -> Option<ObjectId> {
        self.object_chain(head)
            .into_iter()
            .find(|&o| self.get(o).kind == GOLD_PIECE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    /// C's max_mon_load() in mon.c: 1000 scaled by corpse weight against a
    /// human's 1450 (or by size when there is no corpse), the full 1000 for
    /// a strong monster no heavier than a human, halved if not strong, and
    /// never under 1.
    #[test]
    fn monsters_carry_by_weight_and_strength() {
        let catalog = Catalog::default();
        for (species, expected) in [
            (PM_JACKAL, 103),
            (PM_NEWT, 3),
            (PM_HILL_ORC, 1000),
            (PM_HUMAN, 1000),
            (PM_ETTIN_ZOMBIE, 1172),
            (PM_BABY_RED_DRAGON, 1034),
            (PM_ENERGY_VORTEX, 1000),
            (PM_YELLOW_LIGHT, 250),
            (PM_AIR_ELEMENTAL, 2000),
            (PM_LONG_WORM_TAIL, 1),
        ] {
            let mut monsters = MonsterStore::default();
            let id = monsters.insert(Monster {
                id: 1,
                species,
                ..Monster::default()
            });
            assert_eq!(
                monsters.monster_max_load(&catalog, id),
                expected,
                "{species:?}"
            );
        }
    }
}

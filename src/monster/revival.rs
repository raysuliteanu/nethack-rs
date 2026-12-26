// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, do.c, timeout.c, mkobj.c,
// read.c, eat.c, makemon.c, mon.c, pickup.c and sounds.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) 1989 Janet Walz, Mike Threepoint
// NetHack may be freely redistributed.  See license for details.

//! Corpses that come back to life, and eggs that hatch.
//!
//! C: zap.c
//! C: do.c
//! C: timeout.c
//! C: mkobj.c
//! C: read.c

use crate::dungeon::level::{Level, Terrain};
use crate::dungeon::teleport::RLOC_NOMSG;
use crate::end_of_game::game_panic;
use crate::game::Catalog;
use crate::game::{Game, MonsterId, ObjectId};
use crate::interface::message::PLNMSG_OBJ_GLOWS;
use crate::monster::MonsterStore;
use crate::object::names::formatting::{CXN_NO_PFX, CXN_NORMAL, CXN_PFX_THE, CXN_SINGULAR};
use crate::object::names::grammar::{an, capitalized};
use crate::object::{
    OBJ_BURIED, OBJ_CONTAINED, OBJ_FLOOR, OBJ_INVENT, OBJ_MINVENT, ObjectExtensions, ObjectStore,
};
use crate::timer::{HATCH_EGG, REVIVE_MON, ROT_CORPSE, TIMER_OBJECT, TimerArg};
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::ids::*;

/// What a corpse of `species` revives as, if not as that: guards, priests and
/// angels become zombies, and the unique are played by doppelgangers unless
/// the corpse remembers its monster (`has_traits`).
/// C: read.c:cant_revive()
pub(crate) fn revives_as_other(
    types: &[nethack_data::tables::MonsterType],
    species: Species,
    revival: bool,
    has_traits: bool,
) -> Option<Species> {
    // Shopkeepers can be revived now.
    if species == PM_GUARD
        || (species == PM_SHOPKEEPER && !revival)
        || species == PM_HIGH_CLERIC
        || species == PM_ALIGNED_CLERIC
        || species == PM_ANGEL
    {
        Some(PM_HUMAN_ZOMBIE)
    } else if species == PM_LONG_WORM_TAIL {
        Some(PM_LONG_WORM)
    } else if types[species.index()].unique_corpse_statue() && !has_traits {
        Some(PM_DOPPELGANGER)
    } else {
        None
    }
}

impl Game {
    /// The hero stops eating `corpse`, which is about to revive.
    /// C: eat.c:cant_finish_meal()
    fn interrupt_meal_of(&mut self, corpse: ObjectId) {
        if !self.context.eating_now() || self.context.action.meal.piece != Some(corpse) {
            return;
        }
        // Keeps stop_occupation() from using up the corpse.
        self.context.clear_victual();
        let o = self.objects.get_mut(corpse);
        o.nutrition_left = o.nutrition_left.max(1);
        self.stop_occupation();
        self.update_hunger_state(false);
    }

    /// One level's worth of hit points for monster `monster`.
    /// C: makemon.c:monhp_per_lvl()
    pub(crate) fn monster_level_hit_points(
        &mut self,
        creature: crate::monster::traits::Creature,
    ) -> i32 {
        let t = self.creature_type(creature);
        // For the hero, the level of the form taken.
        let level = match creature.monster() {
            Some(m) => i32::from(self.monsters.get(m).level),
            None => i32::from(t.level),
        };
        let hit_points = self.rng.roll(8);
        if t.is_golem() {
            // Draining usually won't be applicable for these critters.
            crate::monster::creation::golem_hit_points(Species(t.index as i16)) / i32::from(t.level)
        } else if t.level > 49 {
            4 + self.rng.roll(4)
        } else if t.symbol == S_DRAGON && t.index >= i32::from(PM_GRAY_DRAGON.0) {
            4 + self.rng.below(5) // Adult dragons.
        } else if level == 0 {
            self.rng.roll(4)
        } else {
            hit_points
        }
    }

    /// Brings back the very monster that `corpse` (or a statue) was, at
    /// `position`, or near with `near`.
    /// C: zap.c:montraits()
    /// C: mkobj.c:get_mtraits()
    /// C: mon.c:replmon()
    pub(crate) fn revive_remembered_monster(
        &mut self,
        corpse: ObjectId,
        position: Coord,
        near: bool,
    ) -> Option<MonsterId> {
        let extensions = self.objects.get(corpse).extensions.as_ref()?;
        let mut old = extensions.monster.as_ref()?.as_ref().clone();
        old.species = old.species_index;
        let t = self.catalog.monster_types[old.species.index()];
        if old.max_hit_points <= 0 && !t.is_rider() {
            return None;
        }
        let flags = NO_MINVENT
            | MM_NOWAIT
            | MM_NOCOUNTBIRTH
            | MM_NOTAIL
            | MM_NOMSG
            | if near { MM_ADJACENTOK } else { NO_MM_FLAGS };
        let id = self.make_monster(Some(old.species), position, flags)?;
        // Heal the monster; lower than normal level might come from its being
        // level drained before finally killed; give a chance to restore some
        // levels so that trolls and Riders can't be drained to level 0 and
        // then trivially killed repeatedly.
        let normal = self.monsters.monster_type_of(&self.catalog, id).level;
        if i32::from(self.monsters.get(id).level) < i32::from(normal) {
            let level = self.rng.roll(i32::from(normal) + 1);
            if level > i32::from(self.monsters.get(id).level) {
                while i32::from(self.monsters.get(id).level) < level {
                    self.monsters.get_mut(id).level += 1;
                    let more = self
                        .monster_level_hit_points(crate::monster::traits::Creature::Monster(id));
                    self.monsters.get_mut(id).max_hit_points += more;
                }
                old.level = self.monsters.get(id).level;
            }
        }
        let new = self.monsters.get(id).clone();
        old.max_hit_points = old.max_hit_points.max(new.max_hit_points);
        old.hit_points = old.max_hit_points;
        old.inventory = new.inventory;
        old.id = new.id;
        // Might be bringing quest leader back to life.
        if self.hero_extras.quest_status.leader_is_dead
            && old.id == self.hero_extras.quest_status.leader_id
        {
            self.hero_extras.quest_status.leader_is_dead = false;
        }
        old.position = new.position;
        old.believed_hero_position.x = new.believed_hero_position.x;
        old.believed_hero_position.y = new.believed_hero_position.y;
        old.weapon = new.weapon;
        old.worm_number = new.worm_number;
        old.worn_mask = new.worn_mask;
        old.weapon_check = new.weapon_check;
        old.traps_seen = new.traps_seen;
        old.fleeing = new.fleeing;
        old.buried = new.buried;
        old.undetected = new.undetected;
        old.flee_timeout = new.flee_timeout;
        old.last_move = new.last_move;
        old.appearance_type = new.appearance_type;
        // Set these ones explicitly.
        old.revived = true;
        old.deserves_retaliation = false;
        old.eating_timeout = 0;
        old.leashed = false;
        old.trapped = false;
        old.sleeping = false;
        old.frozen_timeout = 0;
        old.can_move = true;
        // Most cancelled monsters return to normal, but some need to stay
        // cancelled.
        if !t.has_damage_type(AD_SEDU)
            && (!self.options.system.seduce || !t.has_damage_type(AD_SSEX))
        {
            old.cancelled = false;
        }
        old.can_see = true; // Set like in makemon.
        old.blinded_timeout = 0;
        old.stunned = false;
        old.confused = false;
        let (x, y) = (old.position.x, old.position.y);
        self.release_monster(id);
        old.next = self.level.monsters;
        *self.monsters.get_mut(id) = old;
        self.level.monsters = Some(id);
        self.monsters.place_monster(&mut self.level, id, x, y);
        self.update_location(x, y); // Might now be invisible.
        // In case protection from shape changers is different now than it was
        // when the traits were stored.
        self.restore_shapeshifter(id);
        Some(id)
    }

    /// Brings `corpse` back to life, if it can be: the monster, with the
    /// corpse used up. `by_hero` says whether the hero did it.
    /// C: zap.c:revive()
    pub(crate) fn revive(&mut self, corpse: ObjectId, by_hero: bool) -> Option<MonsterId> {
        let mut corpse = corpse;
        if self.objects.get(corpse).kind != CORPSE {
            // A revival timer of a damaged file can be on another object.
            let name = self.object_name(corpse);
            self.impossible(&format!("Attempting to revive {name}?"));
            return None;
        }
        let o = self.objects.get(corpse);
        let species = Species(o.corpse_species as i16);
        let location = o.location;
        let container = o.container.filter(|_| location == OBJ_CONTAINED);
        let t = self.catalog.monster_types[species.index()];
        // Treat buried auto-reviver (troll, Rider?) like a zombie so that it
        // can dig itself out of the ground if it revives.
        let zombie = t.symbol == S_ZOMBIE || (location == OBJ_BURIED && t.is_reviver());
        // If this corpse is being eaten, stop doing that.
        self.interrupt_meal_of(corpse);
        let mut nesting = 0;
        let place = if let Some(container) = container {
            let (outer, depth) = self.objects.outermost_container(container);
            nesting = depth;
            match self.objects.get(outer).location {
                OBJ_INVENT | OBJ_FLOOR | OBJ_MINVENT => self.object_location(outer),
                _ => None,
            }
        } else if location == OBJ_BURIED {
            let o = self.objects.get(corpse);
            zombie.then_some((o.position.x, o.position.y))
        } else {
            self.object_location(corpse)
        };
        // Rules for revival from containers: the container cannot be locked,
        // heavily nested, a statue or (but in very rare cases) a bag of
        // holding.
        let (mut x, mut y) = place.filter(|&(x, _)| x != 0)?;
        let o = self.objects.get_mut(corpse);
        o.position = Coord { x, y };
        if let Some(container) = container {
            let c = self.objects.get(container);
            let bag = c.kind == BAG_OF_HOLDING;
            if c.locked || nesting > 2 || c.kind == STATUE || (bag && self.rng.below(40) != 0) {
                return None;
            }
        }
        // If buried zombie cannot dig itself out, do not revive.
        if zombie && location == OBJ_BURIED && !self.level.zombie_can_dig(x, y) {
            return None;
        }
        // Prepare for the monster.
        if self.level.monster_at_position(x, y).is_some()
            && let Some(near) = self.nearby_position(Coord { x, y }, species)
        {
            (x, y) = (near.x, near.y);
        }
        let never = self.objects.get(corpse).corrosion != 0; // Marked so.
        if never
            || (t.symbol == S_EEL
                && !(Terrain::Pool..=Terrain::DrawbridgeUp).contains(&self.level.terrain_at(x, y)))
        {
            if self.display.vision.can_see_location(x, y) {
                let name =
                    capitalized(
                        self.objects
                            .corpse_name(&self.catalog, corpse, None, CXN_PFX_THE),
                    );
                self.print_message(&format!("{name} twitches feebly."));
            }
            return None;
        }
        let mut flags = NO_MINVENT | MM_NOWAIT | MM_NOMSG;
        match self.objects.get(corpse).special & CORPSTAT_GENDER {
            CORPSTAT_MALE => flags |= MM_MALE,
            CORPSTAT_FEMALE => flags |= MM_FEMALE,
            _ => {}
        }
        let has_traits = self
            .objects
            .get(corpse)
            .extensions
            .as_ref()
            .is_some_and(|e| e.monster.is_some());
        let monster = if let Some(other) =
            revives_as_other(&self.catalog.monster_types, species, true, has_traits)
        {
            // Make a zombie or doppelganger instead.
            let monster = self.make_monster(Some(other), Coord { x, y }, flags)?;
            // Skip ghost handling.
            self.objects.forget_corpse_identity(corpse);
            if self.monsters.get(monster).shapeshifter_species == PM_DOPPELGANGER {
                self.change_shape(monster, Some(species), false, false); // To match the corpse.
            } else if self.monsters.monster_type_of(&self.catalog, monster).symbol == S_ZOMBIE {
                let m = self.monsters.get_mut(monster);
                m.hit_points = 100;
                m.max_hit_points = 100;
                self.monster_changes_speed(monster, 2, None, false); // MFAST
            }
            monster
        } else if has_traits {
            let monster = self.revive_remembered_monster(corpse, Coord { x, y }, false)?;
            let m = self.monsters.get(monster);
            if m.tameness != 0 && !m.is_minion {
                self.make_pet_wary(monster, true);
            }
            monster
        } else {
            self.make_monster(Some(species), Coord { x, y }, flags | MM_NOCOUNTBIRTH)?
        };
        // Hiders shouldn't already be re-hidden when they revive.
        if std::mem::take(&mut self.monsters.get_mut(monster).undetected) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
        }
        if self.monsters.get(monster).appearance_kind() != 0 {
            self.reveal_mimic(monster);
        }
        let one_of = self.objects.get(corpse).quantity > 1;
        if one_of {
            corpse = self.split_object(corpse, 1);
        }
        if by_hero {
            self.report_revival_by_hero(corpse, monster, one_of);
        }
        let use_corpse_name = self.reunite_ghost(corpse, monster);
        // Monster retains its name.
        let name = self.objects.get(corpse).given_name().map(str::to_owned);
        if let Some(name) = name
            && use_corpse_name
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .unique_corpse_statue()
        {
            self.monsters.name_monster(monster, &name);
        }
        // Partially eaten corpse yields wounded monster.
        if self.objects.get(corpse).nutrition_left != 0 {
            let left = self.objects.eaten_portion(
                &self.catalog,
                self.monsters.get(monster).hit_points,
                corpse,
            );
            self.monsters.get_mut(monster).hit_points = left;
        }
        // Track that this monster was revived at least once.
        self.monsters.get_mut(monster).revived = true;
        // Finally, get rid of the corpse--it's gone now.
        let o = self.objects.get(corpse);
        let (x, y, carrier) = (o.position.x, o.position.y, o.carrier);
        match o.location {
            OBJ_INVENT => self.use_up(corpse),
            OBJ_FLOOR => {
                // Not destroy_object(), which leaves a Rider's corpse.
                self.extract_object(corpse);
                self.maybe_unhide_at(x, y);
                self.update_location(x, y);
                self.delete_object(corpse, None);
            }
            OBJ_MINVENT => self.monster_uses_up(
                carrier.expect("an object in a monster's inventory knows its carrier"),
                corpse,
            ),
            OBJ_CONTAINED => {
                self.extract_object(corpse);
                self.delete_object(corpse, None);
            }
            OBJ_BURIED if zombie => {
                self.extract_object(corpse);
                self.delete_object(corpse, None);
            }
            other => game_panic(format_args!("revive default case {other}")),
        }
        Some(monster)
    }

    /// Says that the hero revived `corpse` as `monster`, and a shop may charge
    /// for it.
    /// C: zap.c:revive()
    fn report_revival_by_hero(&mut self, corpse: ObjectId, monster: MonsterId, one_of: bool) {
        let o = self.objects.get(corpse);
        let (x, y) = (o.position.x, o.position.y);
        let for_sale = if self.objects.carried(corpse) {
            o.unpaid
        } else {
            !o.no_charge
        };
        let shopkeeper = if self.is_costly_spot(x, y) && for_sale {
            let room = self.level.shop_room_at(x, y);
            self.shopkeeper_of(room)
        } else {
            None
        };
        if self.display.vision.can_see_location(x, y) {
            let whose = self.shopkeeper_your(corpse);
            if one_of {
                self.objects.get_mut(corpse).quantity += 1; // Force plural.
            }
            let name = self
                .objects
                .corpse_name(&self.catalog, corpse, None, CXN_NO_PFX);
            if one_of {
                self.objects.get_mut(corpse).quantity -= 1;
            }
            let one = if one_of { "one of " } else { "" };
            let what = capitalized(format!("{one}{whose}{name}"));
            self.print_message(&format!("{what} glows iridescently."));
            self.options.instance_flags.last_msg = PLNMSG_OBJ_GLOWS;
        } else if shopkeeper.is_some() {
            // Need some prior description of the corpse since stolen_value()
            // will refer to the object as "it".
            self.print_message("A corpse is resuscitated.");
        }
        // Don't charge for shopkeeper's own corpse if we just revived him.
        if let Some(shopkeeper) = shopkeeper
            && shopkeeper != monster
        {
            let peaceful = self.monsters.get(shopkeeper).peaceful;
            self.steal_from_shop(corpse, x, y, peaceful, false);
        }
    }

    /// An active ghost returns to the body it had, `corpse`, now `monster`:
    /// false if `monster` took the ghost's name, which the name on the
    /// corpse must not override.
    /// C: zap.c:revive()
    fn reunite_ghost(&mut self, corpse: ObjectId, monster: MonsterId) -> bool {
        let id = self
            .objects
            .get(corpse)
            .extensions
            .as_ref()
            .map_or(0, |e| e.monster_id);
        if id == 0 {
            return true;
        }
        let mut use_corpse_name = true;
        let ghost = self
            .monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&m| !self.monsters.get(m).is_dead() && self.monsters.get(m).id == id)
            .filter(|&m| self.monsters.get(m).species == PM_GHOST);
        if let Some(ghost) = ghost {
            if self.can_see_monster(ghost) {
                let name = self.monster_name_upper(ghost);
                self.print_message(&format!("{name} is suddenly drawn into its former body!"));
            }
            // Transfer the ghost's inventory along with it.
            while let Some(object) = self.monsters.get(ghost).inventory {
                self.extract_object(object);
                self.add_to_monster_inventory(monster, object);
            }
            // Tame the revived monster if its ghost was tame.
            let tameness = self.monsters.get(ghost).tameness;
            if tameness != 0
                && self.monsters.get(monster).tameness == 0
                && self.tame_monster(monster, None, false)
            {
                self.monsters.get_mut(monster).tameness = tameness;
            }
            // Copy over the ghost's name and remnant record to the newly
            // revived "hero". A ghost always has a name, as it cannot be
            // renamed, but check it just to be sure.
            let ghost_extensions = self.monsters.get(ghost).extensions.clone();
            if let Some(name) = ghost_extensions.as_ref().and_then(|x| x.given_name.clone()) {
                self.monsters.name_monster(monster, &name);
                use_corpse_name = false;
            }
            // Copy what the ghost has, as mon.c:copy_mextra() does.
            if let Some(from) = ghost_extensions {
                let to = self
                    .monsters
                    .get_mut(monster)
                    .extensions
                    .get_or_insert_with(Default::default);
                if from.given_name.is_some() {
                    to.given_name = from.given_name;
                }
                if from.guard.is_some() {
                    to.guard = from.guard;
                }
                if from.priest.is_some() {
                    to.priest = from.priest;
                }
                if from.shopkeeper.is_some() {
                    to.shopkeeper = from.shopkeeper;
                }
                if from.minion.is_some() {
                    to.minion = from.minion;
                }
                if from.pet.is_some() {
                    to.pet = from.pet;
                }
                if from.remnant.is_some() {
                    to.remnant = from.remnant;
                }
                if from.corpse_species != i32::from(NON_PM.0) {
                    to.corpse_species = from.corpse_species;
                }
            }
            // Was ghost, now alive, it's all very confusing.
            self.monsters.get_mut(monster).confused = true;
            self.remove_monster(ghost);
        }
        if let Some(e) = self.objects.get_mut(corpse).extensions.as_mut() {
            e.monster_id = 0;
        }
        use_corpse_name
    }

    /// `corpse` comes back to life by itself, if it can: whether it did.
    /// C: do.c:revive_corpse()
    pub(crate) fn revive_corpse(&mut self, corpse: ObjectId) -> bool {
        let o = self.objects.get(corpse);
        let location = o.location;
        let chewed = o.nutrition_left != 0;
        let wielded = self.hero_extras.worn.weapon == Some(corpse);
        let mut carrier = o.carrier.filter(|_| location == OBJ_MINVENT);
        let t = self.catalog.monster_types[o.corpse_species as usize];
        let zombie = t.symbol == S_ZOMBIE || (location == OBJ_BURIED && t.is_reviver());
        let container = o.container.filter(|_| location == OBJ_CONTAINED);
        let adjective = chewed.then_some("bite-covered");
        let name = self
            .objects
            .corpse_name(&self.catalog, corpse, adjective, CXN_SINGULAR);
        let outer = self.objects.outermost_container(corpse).0;
        let position = match self.objects.get(outer).location {
            OBJ_BURIED => {
                let o = self.objects.get(outer);
                Some((o.position.x, o.position.y))
            }
            _ => self.object_location(outer),
        };
        let container_place = self.objects.get(outer).location;
        if container.is_some() && container_place == OBJ_MINVENT {
            carrier = self.objects.get(outer).carrier;
        }
        // The corpse is gone if successful.
        let Some(monster) = self.revive(corpse, false) else {
            return false;
        };
        let m = self.monsters.get(monster);
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        let sees = |g: &Game, p: Option<(i16, i16)>| {
            p.is_some_and(|(x, y)| g.display.vision.can_see_location(x, y))
        };
        let carrier_seen = carrier.filter(|&c| self.can_see_monster(c));
        match location {
            OBJ_INVENT => {
                if wielded {
                    self.print_message_the(&format!("{name} writhes out of your grasp!"));
                } else {
                    self.you_feel("squirming in your backpack!");
                }
            }
            OBJ_FLOOR => {
                let seen = self.can_see_monster(monster);
                if sees(self, position) || seen {
                    let effect = match species {
                        PM_DEATH => " in a whirl of spectral skulls",
                        PM_PESTILENCE => " in a churning pillar of flies",
                        PM_FAMINE => " in a ring of withered crops",
                        _ => "",
                    };
                    if seen {
                        let who = self.revived_monster_name(monster, chewed);
                        self.print_message(&format!("{who} rises from the dead{effect}!"));
                    } else {
                        let the = capitalized(self.catalog.the(&mut self.program, &name));
                        self.print_message(&format!("{the} disappears{effect}!"));
                    }
                }
                self.maybe_set_terrain_effects(monster, None);
            }
            OBJ_MINVENT => {
                // Probably a nymph's.
                if self.display.vision.can_see_location(x, y) {
                    if let Some(carrier) = carrier_seen {
                        let who = self.monster_name(carrier);
                        let how = if self.can_spot_monster(monster) {
                            "revives"
                        } else {
                            "disappears"
                        };
                        let what = an(&name);
                        self.print_message(&format!("Startled, {who} drops {what} as it {how}!"));
                    } else if self.can_spot_monster(monster) {
                        let who = self.revived_monster_name(monster, chewed);
                        self.print_message(&format!("{who} suddenly appears!"));
                    }
                }
            }
            OBJ_CONTAINED => {
                let container = container.expect("a contained object knows its container");
                let who = if self.can_spot_monster(monster) {
                    self.a_monster_name_upper(monster)
                } else {
                    "Something".to_owned()
                };
                if carrier_seen.is_some() {
                    let what = self.your_object_name(container);
                    self.print_message(&format!("{who} writhes out of {what}!"));
                } else if container_place == OBJ_INVENT {
                    let what = an(&self.object_name(container));
                    let how = self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .locomotion("writhes");
                    self.print_message(&format!("{who} {how} out of {what} in your pack!"));
                } else if container_place == OBJ_FLOOR && sees(self, position) {
                    let what = an(&self.object_name(container));
                    self.print_message(&format!("{who} escapes from {what}!"));
                }
            }
            OBJ_BURIED if zombie => {
                self.make_trap(Coord { x, y }, PIT);
                if self.display.vision.can_see_location(x, y) {
                    if let Some(trap) = self.level.trap_at(Coord { x, y }) {
                        self.level.traps[trap].seen = true;
                    }
                    let who = if self.can_spot_monster(monster) {
                        self.a_monster_name_upper(monster)
                    } else {
                        "Something".to_owned()
                    };
                    self.print_message(&format!("{who} claws itself out of the ground!"));
                    self.update_location(x, y);
                } else if self.hero.distance_to(x, y) < 5 * 5 {
                    self.you_hear("scratching noises.");
                }
                self.fill_pit(x, y);
            }
            other => unreachable!(
                "revive_corpse: lost corpse @ {other}: revive() takes corpses only from these places"
            ),
        }
        true
    }

    /// Revived `monster`'s name, bite-covered if its corpse was `chewed`.
    fn revived_monster_name(&mut self, monster: MonsterId, chewed: bool) -> String {
        if chewed {
            self.monster_name_with_adjective(monster, "bite-covered")
        } else {
            self.monster_name_upper(monster)
        }
    }

    /// Touching `corpse`, or trying to get it `remotely`, revives a Rider:
    /// whether it did.
    /// C: pickup.c:rider_corpse_revival()
    pub(crate) fn riders_corpse_revives(&mut self, corpse: ObjectId, remotely: bool) -> bool {
        let o = self.objects.get(corpse);
        if o.kind != CORPSE || !self.catalog.monster_types[o.corpse_species as usize].is_rider() {
            return false;
        }
        let how = if remotely {
            "attempted acquisition"
        } else {
            "touch"
        };
        self.print_message(&format!("At your {how}, the corpse suddenly moves..."));
        self.revive_corpse(corpse);
        self.exercise(A_WIS, false);
        true
    }

    /// The timer of `corpse`, a troll's or a Rider's, goes off.
    /// C: do.c:revive_mon()
    /// C: timeout.c:obj_has_timer()
    pub(crate) fn corpse_timer_revives(&mut self, corpse: ObjectId) {
        let o = self.objects.get(corpse);
        // A damaged file can put this timer on an object that is not a
        // corpse, whose field is no species (C indexes its monsters with
        // it, here and in naming it): nothing revives.
        if !(i32::from(LOW_PM.0)..i32::from(NUMMONS)).contains(&o.corpse_species) {
            return;
        }
        let t = self.catalog.monster_types[o.corpse_species as usize];
        // Corpse will revive somewhere else if there is a monster in the way;
        // Riders get a chance to try to bump the obstacle out of their way.
        if t.is_displacer()
            && o.location == OBJ_FLOOR
            && let (x, y) = (o.position.x, o.position.y)
            && let Some(other) = self.level.monster_at_position(x, y)
            && self.level.stasis_until < self.clock.moves
        {
            let noticed = self.can_see_monster(other); // Before rloc().
            let name = self.monster_name_upper(other);
            if self.relocate_monster_with(other, RLOC_NOMSG) {
                let seen = self.can_see_monster(other);
                let m = self.monsters.get(other);
                let distance =
                    (i32::from(m.position.x - x)).pow(2) + i32::from(m.position.y - y).pow(2);
                if noticed && !seen {
                    self.print_message(&format!("{name} vanishes."));
                } else if !noticed && seen {
                    let name = self.monster_name_upper(other);
                    self.print_message(&format!("{name} appears."));
                } else if noticed && distance > 2 {
                    self.print_message(&format!("{name} teleports."));
                }
            }
        }
        // If we succeed, the corpse is gone.
        if self.revive_corpse(corpse) {
            return;
        }
        let arg = TimerArg::Object(corpse);
        let (action, when) = if t.is_rider() && self.rng.below(99) != 0 {
            // Rider usually tries again.
            (
                REVIVE_MON,
                self.objects.rider_revival_time(&mut self.rng, corpse, true),
            )
        } else {
            // Rot this corpse away.
            if self.level_extras.peek_timer(ROT_CORPSE, arg) == 0 {
                let much = if t.is_rider() { "much " } else { "" };
                self.you_feel(&format!("{much}less hassled."));
            }
            let age = self.clock.moves - self.objects.get(corpse).age;
            let when = i64::from(self.rng.dice(5, 50)) - age;
            (ROT_CORPSE, when.max(1))
        };
        if self.level_extras.peek_timer(action, arg) == 0 {
            self.start_timer(when, TIMER_OBJECT, action, arg);
        }
    }

    /// `corpse`'s timer makes it rise as a zombie.
    /// C: do.c:zombify_mon()
    pub(crate) fn corpse_timer_zombifies(&mut self, corpse: ObjectId) {
        let species = self.objects.get(corpse).corpse_species;
        // On an object of no species, from a damaged file, nothing rises
        // (C indexes its monsters with it).
        if !(i32::from(LOW_PM.0)..i32::from(NUMMONS)).contains(&species) {
            return;
        }
        let zombie =
            crate::object::creation::zombie_form(&self.catalog.monster_types[species as usize]);
        if zombie != i32::from(NON_PM.0)
            && !self.catalog.monster_vitals[zombie as usize]
                .flags
                .intersects(G_GENOD)
        {
            self.objects.forget_corpse_identity(corpse);
            self.set_corpse_species(corpse, zombie);
            self.corpse_timer_revives(corpse);
        } else {
            self.rot_corpse(corpse);
        }
    }

    /// Egg `egg` hatches, its timer having been set for `timeout`.
    /// C: timeout.c:hatch_egg()
    pub(crate) fn hatch_egg(&mut self, egg: ObjectId, timeout: i64) {
        let o = self.objects.get(egg);
        // Sterilized while waiting; or, from a damaged file, of no species
        // at all, which C indexes its monsters with.
        if !(i32::from(LOW_PM.0)..i32::from(NUMMONS)).contains(&o.corpse_species) {
            return;
        }
        let species = crate::monster::monster_type::big_to_little(o.corpse_species);
        let (quantity, laid_by_hero) = (o.quantity, o.special != 0);
        let carried = self.objects.carried(egg);
        // The identity of one's father is learned, not innate.
        let yours = laid_by_hero || (!self.flags.female && carried && self.rng.below(2) == 0);
        let silent = timeout != self.clock.moves; // Hatched while away.
        let mut hatched = 0;
        let mut monster = None;
        let mut sees_spot = false;
        // Only can hatch when in INVENT, FLOOR, MINVENT.
        let place = self.object_location(egg);
        if let Some((x, y)) = place {
            hatched = self.rng.roll(quantity as i32);
            sees_spot = self.display.vision.can_see_location(x, y) && !silent;
            let unique = self.catalog.monster_types[species as usize]
                .generation_flags
                .intersects(G_UNIQ);
            let gone = |g: &Game, what: SpeciesStatus| {
                g.catalog.monster_vitals[species as usize]
                    .flags
                    .intersects(what)
            };
            if !unique && !gone(self, G_GENOD | G_EXTINCT) {
                let mut left = hatched;
                while left > 0 {
                    let made = self
                        .nearby_position(Coord { x, y }, Species(species as i16))
                        .and_then(|c| {
                            self.make_monster(
                                Some(Species(species as i16)),
                                c,
                                NO_MINVENT | MM_NOMSG,
                            )
                        });
                    let Some(made) = made else { break };
                    monster = Some(made);
                    // Tame if your own egg hatches while you're on the same
                    // dungeon level, or any dragon egg which hatches while
                    // it's in your inventory.
                    let dragon =
                        self.monsters.monster_type_of(&self.catalog, made).symbol == S_DRAGON;
                    if ((yours && !silent) || (carried && dragon))
                        && self.tame_monster(made, None, false)
                        && carried
                        && !dragon
                    {
                        self.monsters.get_mut(made).tameness = 20;
                    }
                    if gone(self, G_EXTINCT) {
                        break; // Just made last one.
                    }
                    left -= 1;
                }
                hatched -= left;
                self.objects.get_mut(egg).quantity -= i64::from(hatched);
            }
        }
        let Some(monster) = monster else { return };
        let (x, y) = place.expect("an egg hatches only where it has a place");
        let location = self.objects.get(egg).location;
        let knows = self.report_hatching(egg, monster, hatched > 1, yours, sees_spot);
        let mut redraw = location == OBJ_FLOOR && sees_spot;
        if sees_spot && knows {
            self.learn_egg_type(species);
        }
        if self.objects.get(egg).quantity > 0 {
            // Still some eggs left; for remainder of stack, add a new, short
            // hatch timer.
            let when = i64::from(self.rng.roll(12));
            self.attach_egg_hatch_timeout(egg, when);
            self.objects.container_weight(&self.catalog, egg);
        } else if self.objects.carried(egg) {
            self.use_up(egg);
        } else {
            self.extract_object(egg);
            self.delete_object(egg, None);
            if let Some(hider) = self.level.monster_at_position(x, y)
                && !self.hide_under(hider)
                && self.display.vision.can_see_location(x, y)
            {
                redraw = true;
            }
        }
        if redraw {
            self.update_location(x, y);
        }
    }

    /// Says that `egg` hatched as `monster`, and siblings: whether the hero
    /// knows which egg it was.
    /// C: timeout.c:hatch_egg()
    fn report_hatching(
        &mut self,
        egg: ObjectId,
        monster: MonsterId,
        siblings: bool,
        yours: bool,
        sees_spot: bool,
    ) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let name = if sees_spot {
            let name = self.monster_exact_name(monster);
            if siblings {
                format!("some {}", crate::object::names::grammar::plural(&name))
            } else {
                an(&name)
            }
        } else {
            String::new()
        };
        let drop = t.locomotion("drop");
        match self.objects.get(egg).location {
            OBJ_INVENT => {
                if sees_spot {
                    self.you_see(&format!("{name} {drop} out of your pack!"));
                } else {
                    self.you_feel(&format!("something {drop} from your pack!"));
                }
                if yours {
                    let whose = if siblings { "Their" } else { "Its" };
                    let cry = String::from_utf8_lossy(&nethack_data::support::util::ing_suffix(
                        self.monsters.cry_verb(&self.catalog, monster).as_bytes(),
                    ))
                    .into_owned();
                    let seems = if t.is_silent() || self.hero.deaf() {
                        "seems"
                    } else {
                        "sounds"
                    };
                    let parent = if self.flags.female { "mommy" } else { "daddy" };
                    let end = if self.objects.get(egg).special != 0 {
                        "."
                    } else {
                        "?"
                    };
                    self.print_message(&format!("{whose} {cry} {seems} like \"{parent}{end}\""));
                } else if t.symbol == S_DRAGON && !self.hero.deaf() {
                    self.verbalize("Gleep!"); // Mything eggs :-)
                }
                true // Even if you are blind.
            }
            OBJ_FLOOR => {
                if sees_spot {
                    self.you_see(&format!("{name} hatch."));
                }
                sees_spot
            }
            OBJ_MINVENT if sees_spot => {
                // Egg carrying monster might be invisible.
                let carrier = self
                    .objects
                    .get(egg)
                    .carrier
                    .expect("an object in a monster's inventory knows its carrier");
                let c = self.monsters.get(carrier);
                let (corpse_x, corpse_y, worm) = (c.position.x, c.position.y, c.worm_number != 0);
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                let mut knows = false;
                let from = if self.can_see_monster(carrier)
                    && (!worm || self.display.vision.can_see_location(corpse_x, corpse_y))
                {
                    knows = true;
                    let who = self.a_monster_name(carrier);
                    format!("{} pack", crate::object::names::grammar::possessive(&who))
                } else if self.is_pool(x, y) {
                    "empty water".to_owned()
                } else {
                    "thin air".to_owned()
                };
                self.you_see(&format!("{name} {drop} out of {from}!"));
                knows
            }
            _ => false,
        }
    }

    /// Undead turning acts on what the hero carries, or monster `monster`:
    /// corpses come alive, and eggs get ready to hatch. How many revived.
    /// C: zap.c:unturn_dead()
    pub(crate) fn unturn_dead(&mut self, monster: Option<MonsterId>) -> i32 {
        let seen = monster.is_none_or(|m| self.can_see_monster(m));
        let head = match monster {
            Some(m) => self.monsters.get(m).inventory,
            None => self.hero_extras.inventory,
        };
        let mut revived = 0;
        for object in self.objects.object_chain(head) {
            match self.objects.get(object).kind {
                EGG => {
                    self.revive_egg(object);
                    continue;
                }
                CORPSE => {}
                _ => continue,
            }
            // Save the name; the object is liable to go away.
            let (mut owner, mut name) = (String::new(), String::new());
            if seen {
                name = self
                    .objects
                    .corpse_name(&self.catalog, object, None, CXN_NORMAL);
                let whose = self.shopkeeper_your(object);
                owner = if self.objects.get(object).quantity > 1 {
                    format!("One of {whose}")
                } else {
                    capitalized(whose)
                };
            }
            let o = self.objects.get_mut(object);
            let species = Species(o.corpse_species as i16);
            // Norevive applies to revive timer, not to explicit undead turning.
            let never = std::mem::take(&mut o.corrosion);
            let by_hero = !self.context.action.monster_moving;
            let Some(risen) = self.revive(object, by_hero) else {
                self.objects.get_mut(object).corrosion = u8::from(never != 0);
                continue;
            };
            revived += 1;
            let t = self.monsters.monster_type_of(&self.catalog, risen);
            if self.options.instance_flags.last_msg == PLNMSG_OBJ_GLOWS {
                name = "It".to_owned();
                owner.clear();
            }
            if seen {
                let how = if t.nonliving() {
                    "reanimates"
                } else {
                    "comes alive"
                };
                // Might get revived as a zombie rather than corpse's monster.
                let what = if Species(t.index as i16) == species {
                    String::new()
                } else {
                    format!(
                        " as {}",
                        an(self.monsters.monster_species_name(&self.catalog, risen))
                    )
                };
                self.print_message(&format!("{owner}{name} suddenly {how}{what}!"));
            } else if self.can_see_monster(risen) {
                let who = self.a_monster_name_upper(risen);
                self.print_message(&format!("{who} suddenly appears!"));
            }
        }
        if monster.is_none() && revived != 0 {
            self.encumbrance_message();
        }
        revived
    }

    /// Undead turning hits `corpse` on the floor: whether that shows what the
    /// wand is, or `None` if the corpse stays.
    /// C: zap.c:bhito()
    /// C: mkobj.c:corpse_revive_type()
    pub(crate) fn zap_revives_corpse(&mut self, corpse: ObjectId) -> Option<bool> {
        let o = self.objects.get(corpse);
        let (x, y) = self
            .object_location(corpse)
            .unwrap_or((o.position.x, o.position.y));
        let by_hero = !self.context.action.monster_moving;
        // The monster that it will be, if the corpse has its traits.
        let traits = o.extensions.as_ref().and_then(|x| x.monster.as_ref());
        let species = traits.map_or(Species(o.corpse_species as i16), |m| m.species);
        let t = self.catalog.monster_types[species.index()];
        let name = self
            .objects
            .corpse_name(&self.catalog, corpse, None, CXN_SINGULAR);
        // Explicit revival magic overrides timer-based no-revive.
        let never = std::mem::take(&mut self.objects.get_mut(corpse).corrosion);
        let Some(monster) = self.revive(corpse, true) else {
            self.objects.get_mut(corpse).corrosion = never;
            return None;
        };
        let mut learn = false;
        if self.display.vision.can_see_location(x, y) {
            if self.can_spot_monster(monster) {
                let who = if self.monsters.get(monster).tameness != 0 {
                    self.monster_name_your_upper(monster)
                } else {
                    self.monster_name_upper(monster)
                };
                self.print_message(&format!("{who} is resurrected!"));
                learn = by_hero || self.context.fight_state.zap_seen;
            } else {
                let name = if t.type_is_proper_name() {
                    name
                } else {
                    capitalized(self.catalog.the(&mut self.program, &name))
                };
                self.print_message(&format!("{name} disappears."));
            }
        } else {
            // Couldn't see corpse's location.
            if self.hero_extras.role.species == PM_HEALER && !self.hero.deaf() && !t.nonliving() {
                if self.hero.hallucination() {
                    self.you_hear("a defibrillator.");
                } else {
                    let name = if t.type_is_proper_name() {
                        name
                    } else {
                        an(&name)
                    };
                    self.you_hear(&format!("{name} reviving."));
                }
                learn = by_hero || self.context.fight_state.zap_seen;
            }
            if self.can_spot_monster(monster) {
                let who = self.monster_name_upper(monster);
                self.print_message(&format!("{who} appears."));
            }
        }
        Some(learn)
    }

    /// Stops egg `egg` from hatching.
    /// C: timeout.c:kill_egg()
    pub(crate) fn kill_egg(&mut self, egg: ObjectId) {
        self.stop_timer(HATCH_EGG, TimerArg::Object(egg));
    }
}

impl MonsterStore {
    /// The noise that hatchling `monster` makes.
    /// C: sounds.c:cry_sound()
    fn cry_verb(&self, catalog: &Catalog, monster: MonsterId) -> &'static str {
        let t = self.monster_type_of(catalog, monster);
        match t.sound {
            MS_HISS => "hiss",
            MS_ROAR | MS_GROWL => "growl",
            MS_CHIRP => "chirp",
            MS_BUZZ => "buzz",
            MS_SQAWK => "screech",
            MS_GRUNT => "grunt",
            MS_MUMBLE => "mumble",
            _ if t.symbol == S_EEL => "gurgle",
            _ => "chitter",
        }
    }
}

impl ObjectStore {
    /// The outermost object that holds `object`, and how deep it is nested.
    /// C: zap.c:get_container_location()
    fn outermost_container(&self, object: ObjectId) -> (ObjectId, i32) {
        let (mut outer, mut nesting) = (object, 0);
        while self.get(outer).location == OBJ_CONTAINED {
            nesting += 1;
            outer = self
                .get(outer)
                .container
                .expect("a contained object knows its container");
        }
        (outer, nesting)
    }

    /// `corpse` forgets whose it was.
    /// C: mkobj.c:free_omid()
    /// C: mkobj.c:free_omonst()
    fn forget_corpse_identity(&mut self, corpse: ObjectId) {
        if let Some(ObjectExtensions {
            monster,
            monster_id,
            ..
        }) = self.get_mut(corpse).extensions.as_deref_mut()
        {
            *monster = None;
            *monster_id = 0;
        }
    }
}

impl Level {
    /// Whether a zombie buried at (`x`, `y`) can dig itself out.
    /// C: zap.c:zombie_can_dig()
    fn zombie_can_dig(&self, x: i16, y: i16) -> bool {
        if !crate::dungeon::level::is_on_map(x, y) || self.trap_at(Coord { x, y }).is_some() {
            return false;
        }
        matches!(
            self.terrain_at(x, y),
            Terrain::Room | Terrain::Corridor | Terrain::Grave
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::tables::MONSTERS;

    /// C's cant_revive() in read.c: guards, priests and angels come back as
    /// human zombies (shopkeepers too, unless revived), a worm's tail as
    /// the worm, and a unique type without its monster as a doppelganger.
    #[test]
    fn some_corpses_revive_as_something_else() {
        for (species, revival, has_traits, expected) in [
            (PM_GUARD, true, false, Some(PM_HUMAN_ZOMBIE)),
            (PM_SHOPKEEPER, false, false, Some(PM_HUMAN_ZOMBIE)),
            (PM_SHOPKEEPER, true, false, None),
            (PM_HIGH_CLERIC, true, true, Some(PM_HUMAN_ZOMBIE)),
            (PM_ALIGNED_CLERIC, true, false, Some(PM_HUMAN_ZOMBIE)),
            (PM_ANGEL, true, false, Some(PM_HUMAN_ZOMBIE)),
            (PM_LONG_WORM_TAIL, false, false, Some(PM_LONG_WORM)),
            (PM_MEDUSA, true, false, Some(PM_DOPPELGANGER)),
            (PM_MEDUSA, true, true, None),
            (PM_NEWT, true, false, None),
        ] {
            assert_eq!(
                revives_as_other(&MONSTERS, species, revival, has_traits),
                expected,
                "{species:?} {revival} {has_traits}"
            );
        }
    }
}

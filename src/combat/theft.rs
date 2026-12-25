// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from steal.c, do_wear.c and uhitm.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Monsters that steal from the hero.
//!
//! C: steal.c

use crate::dungeon::teleport::RLOC_MSG;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Context, Game, MonsterId, ObjectId};
use crate::game_loop::AfterMove;
use crate::monster::body_parts::FOOT;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ids::*;

/// C: PLNMSG_MON_TAKES_OFF_ITEM
const PLNMSG_MON_TAKES_OFF_ITEM: i32 = 11;

/// What became of an attempt to steal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Theft {
    /// The thief died of it.
    ThiefDied,
    /// It failed, or is not over yet; the thief stays.
    Stays,
    /// The thief should run off now, with what it took, if anything.
    Leaves(Option<String>),
}

impl Game {
    /// Monster `monster` steals gold from the hero, or from under them.
    /// C: steal.c:stealgold()
    pub(super) fn monster_steals_gold(&mut self, monster: MonsterId) {
        let hero = self.hero.position;
        // Look for gold on the floor.
        let index = crate::dungeon::level::cell_index(hero.x, hero.y);
        let on_floor = self
            .objects
            .next_here_chain(self.level.objects_at[index])
            .into_iter()
            .find(|&o| self.objects.get(o).kind == GOLD_PIECE);
        let carried = self.objects.gold_in(self.hero_extras.inventory);
        let more = |g: &Game, floor: ObjectId| match carried {
            Some(carried) => g.objects.get(floor).quantity > g.objects.get(carried).quantity,
            None => true,
        };
        if let Some(gold) = on_floor.filter(|&gold| more(self, gold) || self.rng.below(5) == 0) {
            self.extract_object(gold);
            self.add_to_monster_inventory(monster, gold);
            self.update_location(hero.x, hero.y);
            let (who, whose, foot) = match self.hero.steed {
                Some(steed) => {
                    let name = self.monster_name_your(steed);
                    (
                        Creature::Monster(steed),
                        crate::object::names::grammar::possessive(&name),
                        self.monsters.monster_body_part(&self.catalog, steed, FOOT),
                    )
                }
                None => (
                    Creature::Hero,
                    "your".to_owned(),
                    self.hero.body_part(&self.catalog, FOOT),
                ),
            };
            let feet = crate::object::names::grammar::plural(foot);
            let feet = if self.creature_type(who).slithy() {
                "coils"
            } else {
                // Avoid "rear regions".
                feet.strip_prefix("rear ").unwrap_or(&feet)
            };
            let name = self.monster_name_upper(monster);
            let where_ = if self.hero.levitation() || self.flying() {
                "beneath"
            } else {
                "between"
            };
            self.print_message(&format!(
                "{name} quickly snatches some gold from {where_} {whose} {feet}!"
            ));
            if carried.is_none() || self.rng.below(5) == 0 {
                self.thief_vanishes(monster);
                self.monster_flees(monster, 0, false, false);
            }
        } else if let Some(mut gold) = carried {
            let price = i64::from(self.catalog.object_types.types[GOLD_PIECE.index()].cost);
            let money = self.hero_extras.money_count(&self.objects);
            let amount = (some_gold(&mut self.rng, money) + price - 1) / price;
            let quantity = self.objects.get(gold).quantity;
            if amount < quantity {
                gold = self.split_object(gold, amount);
            } else {
                self.set_not_worn(Some(gold));
            }
            self.remove_from_inventory(gold);
            self.add_to_monster_inventory(monster, gold);
            self.your("purse feels lighter.");
            self.thief_vanishes(monster);
            self.monster_flees(monster, 0, false, false);
            self.display.state.update_status = true;
        }
    }

    /// Thief `monster` teleports away, if it can here.
    fn thief_vanishes(&mut self, monster: MonsterId) {
        if !self.teleport_restricted(monster) {
            self.relocate_monster_with(monster, RLOC_MSG);
        }
    }

    /// The hero has taken off the armor they were to give to a thief that died.
    /// C: steal.c:unstolenarm()
    pub(crate) fn finish_keeping_armor(&mut self) {
        let wanted = std::mem::take(&mut self.context.loop_state.stolen_object_id);
        let found = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| self.objects.get(o).id == wanted);
        if let Some(object) = found {
            let what = self.armor_simple_name(object);
            self.you(&format!("finish taking off your {what}."));
        }
    }

    /// The hero has taken off armor for a thief, who takes it.
    /// C: steal.c:stealarm()
    pub(crate) fn finish_giving_armor(&mut self) {
        let wanted = std::mem::take(&mut self.context.loop_state.stolen_object_id);
        let thief = std::mem::take(&mut self.context.loop_state.thief_id);
        if wanted == 0 || thief == 0 {
            return;
        }
        let object = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| self.objects.get(o).id == wanted);
        let monster = self
            .monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&m| self.monsters.get(m).id == thief);
        let (Some(object), Some(monster)) = (object, monster) else {
            return;
        };
        let m = self.monsters.get(monster);
        let near = self.hero.distance_to_hero(m.position.x, m.position.y) <= 2;
        // Maybe the thief polymorphed into something without a steal attack,
        // or perhaps while stealing hero's suit the thief took away amulet of
        // life saving.
        if !near
            || !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .has_damage_type(AD_SITM)
        {
            return;
        }
        self.take_stolen_off_bill(object);
        self.remove_from_inventory(object);
        let name = self.monster_name_upper(monster);
        let what = self.full_object_name(object);
        self.print_message(&format!("{name} steals {what}!"));
        self.monster_pick_up(monster, object); // May free it.
        // Implies seduction, "you gladly hand over ..." so we don't set the
        // avenge bit here.
        self.monster_flees(monster, 0, false, false);
        self.thief_vanishes(monster);
    }

    /// A shop doesn't charge the hero for what a thief takes.
    fn take_stolen_off_bill(&mut self, object: ObjectId) {
        if self.objects.get(object).unpaid
            && let Some(shopkeeper) = self.shopkeeper_of(self.hero.shops[0])
        {
            self.take_off_bill(object, shopkeeper);
        }
    }

    /// Monster `monster` takes `object` off the hero, and says so.
    /// C: steal.c:worn_item_removal()
    fn monster_takes_off(&mut self, monster: MonsterId, object: ObjectId) {
        let name = self.full_object_name(object);
        // Massage the object description, "a thing" into "your thing".
        let mut what = name;
        for article in ["the ", "an ", "a "] {
            if let Some(rest) = what.strip_prefix(article) {
                // "An iron chain (attached to you)" is not "your".
                let whose = if Some(object) == self.hero_extras.worn.chain {
                    "the"
                } else {
                    "your"
                };
                what = format!("{whose} {rest}");
                break;
            }
        }
        // These ought to be guarded against matching user-supplied name.
        what = what.replacen(" (being worn)", "", 1).replacen(
            " (alternate weapon; not wielded)",
            "",
            1,
        );
        // Convert "ring (on left hand)" to "ring (from left hand)".
        for hand in ["left ", "right "] {
            what = what.replacen(&format!(" (on {hand}"), &format!(" (from {hand}"), 1);
        }
        let mask = self.objects.get(object).worn_mask;
        let verb = if mask.intersects(W_WEAPONS) {
            "disarms"
        } else if mask.intersects(W_ACCESSORY) {
            "removes"
        } else {
            "takes off"
        };
        let who = self.monster_name_or_someone_upper(monster);
        self.print_message(&format!("{who} {verb} {what}."));
        self.options.instance_flags.last_msg = PLNMSG_MON_TAKES_OFF_ITEM;
        // Removal might trigger more messages (due to loss of Lev|Fly; descend
        // happens before the theft in progress finishes).
        self.remove_worn_item_or_chain(object, true);
    }

    /// The hero stops putting on or taking off armor, silently if it is
    /// `stolen` that they are taking off: how much longer that would have
    /// taken.
    /// C: do_wear.c:stop_donning()
    pub(crate) fn stop_dressing(&mut self, stolen: Option<ObjectId>) -> i32 {
        // At most one item will pass donning() test at any given time.
        let Some(object) = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| {
                self.objects.get(o).worn_mask.intersects(W_ARMOR)
                    && self.hero_extras.donning(&self.context, o)
            })
        else {
            return 0;
        };
        // donning() returns True when doffing too; doffing() is more specific.
        let putting_on = !self.hero_extras.doffing(&self.context, object);
        // This also keeps the item's effects from coming about.
        self.context.cancel_don();
        let mut left = 0;
        let message = if putting_on || Some(object) != stolen {
            let what = self.the_simple_object_name(object);
            let how = if putting_on {
                "putting on"
            } else {
                "taking off"
            };
            format!("You stop {how} {what}.")
        } else {
            // Upstream bug UB-037 (docs/upstream-bugs.md): bug-compatible with
            // C, which reads this only after cancel_don() has cleared it.
            left = -self.context.multi_turn;
            String::new()
        };
        self.end_multi_turn(Some(&message));
        // While putting on, item becomes worn immediately but side-effects are
        // deferred until the delay expires; when interrupted, make it unworn.
        if putting_on {
            self.remove_worn_item(object);
        }
        left
    }

    /// Monster `monster` finds nothing to steal.
    /// C: steal.c:steal()
    fn nothing_to_steal(&mut self, monster: MonsterId, monkey: bool, name: &str) -> Theft {
        if let Some(chain) = self
            .hero_extras
            .worn
            .chain
            .filter(|_| !monkey && self.rng.below(4) != 0)
        {
            // The hero becomes unpunished but nymph ends up empty handed.
            self.monster_takes_off(monster, chain);
            return Theft::Leaves(None);
        }
        if self.hero.trap_turns != 0
            && self.hero.trap_type == crate::dungeon::trap::TT_BURIEDBALL
            && !monkey
            && self.rng.below(4) == 0
        {
            // Buried ball is not tracked as worn and there is no chain at all
            // (hence nothing to take off).
            self.print_message(&format!("{name} takes off your unseen chain."));
            self.holding_trap_frees_hero();
            return Theft::Leaves(None);
        }
        // Nymphs might target uchain if hero has no other items.
        if self.hero.blind() {
            self.print_message("Somebody tries to rob you, but finds nothing to steal.");
        } else if self.hero_extras.inventory_count(&self.objects, true)
            > self.hero_extras.inventory_count(&self.objects, false)
        {
            self.print_message(&format!(
                "{name} tries to rob you, but isn't interested in gold."
            ));
        } else {
            self.print_message(&format!(
                "{name} tries to rob you, but there is nothing to steal!"
            ));
        }
        Theft::Leaves(None) // Let her flee.
    }

    /// The thief, called `name`, cannot take `object`.
    /// C: steal.c:steal()
    fn gives_up_stealing(&mut self, name: &str, object: ObjectId) -> Theft {
        const HOW: [&str; 4] = ["steal", "snatch", "grab", "take"];
        let how = HOW[self.rng.below(4) as usize];
        let what = if self.objects.get(object).worn_mask.intersects(W_ARMOR) {
            format!("your {}", self.armor_simple_name(object))
        } else {
            self.your_object_name(object)
        };
        self.print_message(&format!("{name} tries to {how} {what} but gives up."));
        // The fewer items you have, the less likely the thief is going to
        // stick around to try again (0) instead of running away (1).
        let count = self.hero_extras.inventory_count(&self.objects, false) as i32;
        if self.rng.below(count / 5 + 2) == 0 {
            Theft::Leaves(None)
        } else {
            Theft::Stays
        }
    }

    /// Whether `object` is stuck to the hero, for a monkey.
    /// C: steal.c:steal()
    fn loot_is_stuck(&mut self, object: ObjectId) -> bool {
        let worn = self.hero_extras.worn;
        if Some(object) == worn.quiver
            || (Some(object) == worn.swap_weapon && !self.hero.two_weapon)
        {
            return false; // Not really worn; curse doesn't matter.
        }
        let o = self.objects.get(object);
        if o.cursed && !o.worn_mask.is_empty() {
            return true;
        }
        let Some(weapon) = worn.weapon else {
            return false;
        };
        // Nymphs can steal rings from under cursed weapon but animals can't.
        let (main, other) = if self.hero.handedness == crate::hero::new_hero::RIGHT_HANDED {
            (worn.right_ring, worn.left_ring)
        } else {
            (worn.left_ring, worn.right_ring)
        };
        (Some(object) == main && self.welded(weapon))
            || (Some(object) == other
                && self.welded(weapon)
                && self.objects.bimanual(&self.catalog, weapon))
    }

    /// Monster `monster` steals something from the hero.
    /// C: steal.c:steal()
    pub(super) fn monster_steals(&mut self, monster: MonsterId) -> Theft {
        let monkey = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_animal();
        let seen = self.can_spot_monster(monster);
        let hero = self.hero.position;
        // The following is true if successful on first of two attacks.
        if !self.monsters.is_near_monster(monster, hero) {
            return Theft::Stays;
        }
        // Stealing a worn item might drop hero into water or lava where
        // teleporting to safety could result in a previously visible thief
        // no longer being visible; it could also be a case of a blinded hero
        // being able to see via wearing the Eyes of the Overworld and having
        // those stolen; remember the name as it is now.
        let mut name = self.monster_name_or_someone_upper(monster);
        // Food being eaten might already be used up but will not have been
        // removed from inventory yet; we don't want to steal that.
        if self.context.loop_state.occupation.is_some() {
            self.maybe_finished_meal(false);
        }
        let count = self.hero_extras.inventory_count(&self.objects, false);
        if count == 0 || (count == 1 && self.hero_extras.worn.skin.is_some()) {
            return self.nothing_to_steal(monster, monkey, &name);
        }
        let worn = self.hero_extras.worn;
        let adorned = self.hero.properties[ADORNED].extrinsic;
        let mut retried = false;
        let mut object = if monkey || worn.gloves.is_some() {
            None // Skip ring special cases.
        } else if adorned.contains(W_RINGL) {
            worn.left_ring
        } else if adorned.contains(W_RINGR) {
            worn.right_ring
        } else {
            None
        };
        let object = loop {
            let Some(loot) = object
                .take()
                .or_else(|| self.hero_extras.choose_loot(&self.objects, &mut self.rng))
            else {
                return self.nothing_to_steal(monster, monkey, &name);
            };
            // Animals can't overcome curse stickiness nor unlock chains.
            if self.objects.get(loot).id == self.context.loop_state.stolen_object_id {
                return Theft::Stays; // Already being given.
            }
            let boulder = self.objects.get(loot).kind == BOULDER
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .throws_rocks();
            if !boulder {
                break loot;
            }
            if retried {
                return self.gives_up_stealing(&name, loot);
            }
            retried = true;
        };
        if monkey && (self.loot_is_stuck(object) || self.monster_can_carry(monster, object) == 0) {
            return self.gives_up_stealing(&name, object);
        }
        let o = self.objects.get(object);
        if o.kind == LEASH && o.corpse_species != 0 {
            self.release_leash(object);
        }
        let was_doffing = self.hero_extras.doffing(&self.context, object);
        // Stop donning/doffing now so that afternmv won't be clobbered below;
        // stop_occupation doesn't handle donning/doffing.
        let old_delay = self.stop_dressing(Some(object));
        // You're going to notice the theft...
        self.stop_occupation();
        let o = self.objects.get(object);
        let (class, kind, mask) = (o.class, o.kind, o.worn_mask);
        if mask.intersects(W_ARMOR | W_ACCESSORY) {
            if class != ARMOR_CLASS {
                self.monster_takes_off(monster, object);
            } else {
                let mut delay = i32::from(self.catalog.object_types.types[kind.index()].delay);
                if old_delay > 0 && old_delay < delay {
                    delay = old_delay;
                }
                if monkey || self.hero.hero_is_unresponsive(&self.context) {
                    // Animals usually don't have enough patience to take off
                    // items which require extra time; unconscious or paralyzed
                    // hero can't be charmed into taking off his own armor.
                    if delay >= 1 && old_delay == 0 && self.rng.below(10) != 0 {
                        return self.gives_up_stealing(&name, object);
                    }
                    self.monster_takes_off(monster, object);
                } else if self.hero_undresses_for(monster, object, &name, seen, was_doffing, delay)
                {
                    return Theft::Stays;
                } else {
                    name = "She".to_owned();
                }
            }
            // Hero's blindfold might have just been stolen; if so, replace
            // cached "Someone" or "Something" with Monnam.
            if !seen && self.can_spot_monster(monster) && name != "She" {
                name = self.monster_name_upper(monster);
            }
        } else if !mask.is_empty() {
            // Weapon or ball&chain.
            self.monster_takes_off(monster, object);
        }
        // Do this before removing it from inventory.
        let what = self.your_object_name(object);
        // Set mavenge bit so knights won't suffer an alignment penalty during
        // retaliation; not applicable for removing attached iron ball.
        if !self.hero.has_property(CONFLICT) {
            self.monsters.get_mut(monster).deserves_retaliation = true;
        }
        self.take_stolen_off_bill(object);
        self.remove_from_inventory(object);
        // If we just gave a message about removing a worn item and there have
        // been no intervening messages, shorten '<mon> stole <item>' message.
        if self.options.instance_flags.last_msg == PLNMSG_MON_TAKES_OFF_ITEM
            && self.monsters.monster_type_of(&self.catalog, monster).symbol == S_NYMPH
        {
            name = "She".to_owned();
        }
        let full = self.full_object_name(object);
        self.urgent_message(&format!("{name} stole {full}."));
        self.encumbrance_message();
        let o = self.objects.get_mut(object);
        o.how_lost = LOST_STOLEN;
        let deadly = o.kind == CORPSE
            && self.catalog.monster_types[o.corpse_species as usize].touch_petrifies();
        self.monster_pick_up(monster, object); // May free it.
        if deadly && !self.monsters.get(monster).worn_mask.contains(W_ARMG) {
            self.petrify_monster(monster, true);
            return Theft::ThiefDied;
        }
        if self.context.multi_turn < 0 {
            Theft::Stays
        } else {
            Theft::Leaves(Some(what))
        }
    }

    /// A nymph, called `name`, gets the hero to take off `object`, which takes
    /// `delay` turns: true if it is not off yet.
    /// C: steal.c:steal()
    fn hero_undresses_for(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        name: &str,
        seen: bool,
        was_doffing: bool,
        delay: i32,
    ) -> bool {
        // Can't charm you without first waking you; ignoring curse.
        let cursed = std::mem::take(&mut self.objects.get_mut(object).cursed);
        let slowly = delay >= 1 || self.context.multi_turn < 0;
        let what = self.armor_simple_name(object);
        if self.flags.female {
            let who = if seen { name } else { "She" };
            let how = match (cursed, slowly, was_doffing) {
                (true, ..) => "let her take",
                (_, false, _) => "hand over",
                (_, _, true) => "continue removing",
                _ => "start removing",
            };
            self.urgent_message(&format!("{who} charms you.  You gladly {how} your {what}."));
        } else {
            let who = if seen {
                self.monster_name_with_adjective(monster, "beautiful")
            } else {
                "She".to_owned()
            };
            let how = match (cursed, slowly, was_doffing) {
                (true, ..) => "helps you to take",
                (_, false, _) => "you take",
                (_, _, true) => "you continue taking",
                _ => "you start taking",
            };
            self.urgent_message(&format!("{who} seduces you and {how} off your {what}."));
        }
        // The following is to set multi for later on.
        self.set_multi_turn(-delay);
        self.context.loop_state.multi_reason = Some("taking off clothes".to_owned());
        self.context.loop_state.can_move_message = None;
        self.remove_worn_item_or_chain(object, true);
        self.objects.get_mut(object).cursed = cursed;
        if self.context.multi_turn >= 0 {
            return false;
        }
        // Multi will be 0 when the armor is off, and then it is stolen.
        self.context.loop_state.stolen_object_id = self.objects.get(object).id;
        self.context.loop_state.thief_id = self.monsters.get(monster).id;
        self.context.loop_state.after_move = Some(AfterMove::ArmorStolen);
        true
    }

    /// Monster `monster` steals the Amulet or another special item.
    /// C: steal.c:stealamulet()
    pub(super) fn monster_steals_special_item(&mut self, monster: MonsterId) {
        let Some(target) = self.special_item_to_steal(monster) else {
            return;
        };
        let worn = self.hero_extras.worn;
        let is = |o: Option<ObjectId>| o == Some(target);
        let take_off = |g: &mut Self, o: Option<ObjectId>| {
            if let Some(o) = o {
                g.monster_takes_off(monster, o);
            }
        };
        if is(worn.body_armor) || is(worn.shirt) {
            take_off(self, worn.cloak);
        }
        if is(worn.shirt) {
            take_off(self, worn.body_armor);
        }
        let ring = is(worn.right_ring) || is(worn.left_ring);
        if is(worn.gloves) || (ring && worn.gloves.is_some()) {
            // Gloves are about to be unworn; unwield weapon(s) first.
            if worn.weapon.is_some() && self.hero.two_weapon {
                take_off(self, worn.swap_weapon);
            }
            take_off(self, worn.weapon);
        }
        if ring {
            take_off(self, worn.gloves);
        }
        // Finally, steal the target item.
        if !self.objects.get(target).worn_mask.is_empty() {
            self.monster_takes_off(monster, target);
        }
        if self.objects.get(target).unpaid
            && let Some(shopkeeper) = self.shopkeeper_of(self.hero.shops[0])
        {
            self.take_off_bill(target, shopkeeper);
        }
        self.remove_from_inventory(target);
        let what = self.full_object_name(target);
        self.monster_pick_up(monster, target);
        let who = self.monster_name_or_someone_upper(monster);
        self.print_message(&format!("{who} steals {what}!"));
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .can_teleport()
            && !self.teleport_restricted(monster)
        {
            self.relocate_monster_with(monster, crate::dungeon::teleport::RLOC_MSG);
        }
        self.encumbrance_message();
    }

    /// The artifact or other special thing that `monster` steals from the hero.
    /// C: steal.c:stealamulet()
    fn special_item_to_steal(&mut self, monster: MonsterId) -> Option<ObjectId> {
        // Any quest artifact, not just the hero's own.
        let wanted = |g: &Self, wants: &dyn Fn(&crate::object::Object) -> bool| {
            g.objects
                .object_chain(g.hero_extras.inventory)
                .into_iter()
                .filter(|&o| wants(g.objects.get(o)))
                .collect::<Vec<_>>()
        };
        let mut found = wanted(self, &|o| {
            ArtifactNumber(i16::from(o.artifact)) >= ART_ORB_OF_DETECTION
        });
        if found.is_empty() {
            // If we didn't find any quest artifact, find another valuable item.
            let items = self.hero.special_items;
            let (real, fake) = if items.amulet {
                (AMULET_OF_YENDOR, FAKE_AMULET_OF_YENDOR)
            } else if items.bell {
                (BELL_OF_OPENING, BELL)
            } else if items.book {
                (SPE_BOOK_OF_THE_DEAD, STRANGE_OBJECT)
            } else if items.menorah {
                (CANDELABRUM_OF_INVOCATION, STRANGE_OBJECT)
            } else {
                return None; // You have nothing of special interest.
            };
            let wizard = self.monsters.get(monster).is_wizard;
            found = wanted(self, &|o| o.kind == real || (o.kind == fake && !wizard));
        }
        match found[..] {
            [] => None,
            [only] => Some(only),
            _ => Some(found[self.rng.roll(found.len() as i32) as usize - 1]),
        }
    }

    /// Monster `monster`, a mimic say, may absorb `object` the hero touched it
    /// with.
    /// C: steal.c:maybe_absorb_item()
    pub(crate) fn monster_may_absorb(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        chance: i32,
        artifact_chance: i32,
    ) {
        if [self.hero_extras.worn.ball, self.hero_extras.worn.chain].contains(&Some(object))
            || self.objects.get(object).class == ROCK_CLASS
            || self.objects.object_resists(
                &self.catalog,
                &mut self.rng,
                object,
                100 - chance,
                100 - artifact_chance,
            )
            || !self.monster_can_touch_artifact(monster, object)
        {
            return;
        }
        let quantity = self.objects.get(object).quantity;
        if self.objects.carried(object) {
            if !self.objects.get(object).worn_mask.is_empty() {
                self.remove_worn_item_or_chain(object, true);
            }
            self.take_stolen_off_bill(object);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let what = self.your_object_name(object);
            if self.display.vision.can_see_location(x, y) {
                let name = self.monster_name_or_someone_upper(monster);
                let them = if quantity > 1 { "them" } else { "it" };
                self.print_message(&format!(
                    "{name} pulls {what} away from you and absorbs {them}!"
                ));
            } else {
                let mut hands = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::HAND)
                    .to_owned();
                if self.objects.bimanual(&self.catalog, object) {
                    hands = crate::object::names::grammar::plural(&hands);
                }
                let are = self.objects.object_tense(&self.catalog, object, "are");
                let what = crate::object::names::grammar::capitalized(what);
                self.print_message(&format!("{what} {are} pulled from your {hands}!"));
            }
            self.remove_from_inventory(object);
            self.encumbrance_message();
        } else if self.can_spot_monster(monster) {
            // Not carried; presumably thrown or kicked.
            let name = self.monster_name_upper(monster);
            let what = self.your_object_name(object);
            self.print_message(&format!("{name} absorbs {what}!"));
        }
        self.monster_pick_up(monster, object);
    }

    /// `name`'s attack steals from the hero, and the thief runs off with it.
    /// C: uhitm.c:mhitm_ad_sedu()
    pub(super) fn thief_runs_off(&mut self, monster: MonsterId, what: Option<String>) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !t.is_animal() {
            self.thief_vanishes(monster);
        } else if let Some(what) = what
            && self.can_see_monster(monster)
        {
            let name = self.monster_name_upper(monster);
            let run = t.locomotion("run");
            self.print_monster_message(
                Some(monster),
                &format!("{name} tries to {run} away with {what}."),
            );
        }
        self.monster_flees(monster, 0, false, false);
    }
}

impl Hero {
    /// Whether the hero is out, so that one can take what they wear.
    /// C: steal.c:unresponsive()
    pub(super) fn hero_is_unresponsive(&self, context: &Context) -> bool {
        if context.multi_turn >= 0 {
            return false;
        }
        self.unconscious(context)
            || self.hunger_state == FAINTED
            || context
                .loop_state
                .multi_reason
                .as_deref()
                .is_some_and(|why| why.starts_with("frozen") || why.starts_with("paralyzed"))
    }
}

impl HeroExtras {
    /// What monster thieves go for, by weight, if anything.
    /// C: steal.c:steal()
    fn choose_loot(&self, objects: &ObjectStore, rng: &mut GameRng) -> Option<ObjectId> {
        let worn = self.worn;
        let candidates: Vec<(ObjectId, i32)> = objects
            .object_chain(self.inventory)
            .into_iter()
            .filter(|&o| {
                (worn.body_armor.is_none() || Some(o) != worn.cloak)
                    && objects.get(o).class != COIN_CLASS
            })
            .map(|o| {
                let mask = objects.get(o).worn_mask;
                let weight = if mask.intersects(W_ARMOR | W_ACCESSORY) {
                    5
                } else {
                    1
                };
                (o, weight)
            })
            .collect();
        let total: i32 = candidates.iter().map(|c| c.1).sum();
        if total == 0 {
            return None;
        }
        let mut pick = rng.below(total);
        let mut loot = candidates
            .into_iter()
            .find(|&(_, weight)| {
                pick -= weight;
                pick < 0
            })
            .map(|(o, _)| o)?;
        // Can't steal ring(s) while wearing gloves.
        if worn.gloves.is_some() && (Some(loot) == worn.left_ring || Some(loot) == worn.right_ring)
        {
            loot = worn.gloves?;
        }
        // Can't steal gloves while wielding - so steal the wielded item.
        // Can't steal armor while wearing cloak - so steal the cloak.
        // Can't steal shirt while wearing cloak or suit.
        loot = if Some(loot) == worn.gloves {
            worn.weapon.unwrap_or(loot)
        } else if Some(loot) == worn.body_armor {
            worn.cloak.unwrap_or(loot)
        } else if Some(loot) == worn.shirt {
            worn.cloak.or(worn.body_armor).unwrap_or(loot)
        } else {
            loot
        };
        Some(loot)
    }
}

/// How much of `gold` a thief takes.
/// C: steal.c:somegold()
pub(crate) fn some_gold(rng: &mut GameRng, gold: i64) -> i64 {
    let gold = gold.min(i64::from(i32::MAX)) as i32;
    let least = match gold {
        ..50 => return i64::from(gold), // All gold.
        50..100 => 25,
        100..500 => 50,
        500..1000 => 100,
        1000..5000 => 500,
        5000..10000 => 1000,
        _ => 5000,
    };
    i64::from(rng.range(gold - least + 1, least))
}

impl Context {
    /// The monster that the hero gives their armor to died.
    /// C: steal.c:thiefdead()
    pub(crate) fn thief_is_dead(&mut self) {
        // Hero is busy taking off an item of armor which takes multiple
        // turns.
        self.loop_state.thief_id = 0;
        if self.loop_state.after_move == Some(AfterMove::ArmorStolen) {
            self.loop_state.after_move = Some(AfterMove::ArmorKept);
            self.loop_state.can_move_message = None;
        }
    }
}

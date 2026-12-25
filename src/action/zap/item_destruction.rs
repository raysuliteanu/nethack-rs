// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, trap.c, apply.c and mthrowu.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Pasi Kallinen, 2016.
// NetHack may be freely redistributed.  See license for details.

//! Fire, cold and lightning destroying objects on the floor, in
//! inventories and worn armor.
//! C: zap.c
//! C: trap.c
//! C: apply.c
//! C: mthrowu.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::traits::Creature;
use crate::object::OBJ_INVENT;
use crate::object::erosion::{EF_GREASE, ErosionOutcome, ErosionType};
use nethack_data::support::coord::Coord;
use nethack_data::tables::DamageType;
use nethack_data::tables::ids::*;

/// How one thing and several are destroyed, and what that kills.
/// C: destroy_strings[]
pub(crate) const DESTROY_STRINGS: [[&str; 3]; 7] = [
    [
        "freezes and shatters",
        "freeze and shatter",
        "shattered potion",
    ],
    ["boils and explodes", "boil and explode", "boiling potion"],
    [
        "ignites and explodes",
        "ignite and explode",
        "exploding potion",
    ],
    [
        "catches fire and burns",
        "catch fire and burn",
        "burning scroll",
    ],
    ["catches fire and burns", "", "burning book"],
    ["turns to dust and vanishes", "", ""],
    ["breaks apart and explodes", "", "exploding wand"],
];

/// C: materialnm[]
const MATERIALNM: [&str; 22] = [
    "mysterious",
    "liquid",
    "wax",
    "organic",
    "flesh",
    "paper",
    "cloth",
    "leather",
    "wooden",
    "bone",
    "dragonhide",
    "iron",
    "metal",
    "copper",
    "silver",
    "gold",
    "platinum",
    "mithril",
    "plastic",
    "glass",
    "gemstone",
    "stone",
];

impl Game {
    /// Fire burns paper on the floor at `at`, which the hero is told
    /// `with_message` and pays for if `by_hero`: whether any burned.
    /// C: zap.c:burn_floor_objects()
    pub(crate) fn burn_floor_objects(
        &mut self,
        at: Coord,
        with_message: bool,
        by_hero: bool,
    ) -> bool {
        let Coord { x, y } = at;
        let index = crate::dungeon::level::cell_index(x, y);
        let here = self.hero.hero_at(x, y);
        let mut burned = false;
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            let o = self.objects.get(object);
            let (object_type, count) = (o.kind, o.quantity);
            if !(matches!(o.class, SCROLL_CLASS | SPBOOK_CLASS)
                || object_type == GLOB_OF_GREEN_SLIME)
                || object_type == SCR_FIRE
                || object_type == SPE_FIREBALL
                || self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 2, 100)
            {
                continue;
            }
            let mut destroyed_count = 0;
            for _ in 0..count {
                if self.rng.below(3) == 0 {
                    destroyed_count += 1;
                }
            }
            if destroyed_count == 0 {
                continue;
            }
            burned = true;
            // Save name before potential deletion.
            let mut names = [String::new(), String::new()];
            if with_message {
                for (name, quantity) in names.iter_mut().zip([1, 2]) {
                    self.objects.get_mut(object).quantity = quantity;
                    *name = if here {
                        self.object_name(object)
                    } else {
                        self.distant_name(object, Game::object_name)
                    };
                }
                self.objects.get_mut(object).quantity = count;
            }
            // It charges, only if hero caused damage.
            if by_hero {
                self.use_up_count(object, destroyed_count);
            } else if destroyed_count < count {
                self.objects.get_mut(object).quantity -= destroyed_count;
                let weight = self.objects.weight(&self.catalog, object) as u32;
                self.objects.get_mut(object).weight = weight;
            } else {
                self.destroy_object(object);
            }
            if with_message {
                if destroyed_count > 1 {
                    let name = &names[1];
                    self.print_message(&format!("{destroyed_count} {name} burn."));
                } else {
                    let name = crate::object::names::grammar::an_upper(&names[0]);
                    self.print_message(&format!("{name} burns."));
                }
            }
        }
        // This also ignites floor items, but does not count them because they
        // weren't consumed.
        self.ignite_floor(index);
        burned
    }

    /// Things on the floor at cell `index` that can burn catch fire.
    fn ignite_floor(&mut self, index: usize) {
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            self.catch_lit_if_free(object);
        }
    }

    /// Things in the list from `head` that can burn catch fire.
    /// C: trap.c:ignite_items()
    pub(crate) fn ignite_items(&mut self, head: Option<ObjectId>) {
        for object in self.objects.object_chain(head) {
            self.catch_lit_if_free(object);
        }
    }

    fn catch_lit_if_free(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if !o.lit && !o.in_use {
            self.catch_lit(object);
        }
    }

    /// Lamp, candle or oil `object` catches fire: whether it does.
    /// C: apply.c:catch_lit()
    pub(crate) fn catch_lit(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (object_type, special, age, cursed) = (o.kind, o.special, o.age, o.cursed);
        let carried = o.location == OBJ_INVENT;
        let fueled = matches!(
            object_type,
            OIL_LAMP | CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE | POT_OIL
        );
        if o.lit || !(fueled || (object_type == MAGIC_LAMP && special > 0)) {
            return false;
        }
        let Some((x, y)) = self.object_location(object) else {
            return false;
        };
        if (object_type == CANDELABRUM_OF_INVOCATION && (special == 0 || cursed))
            || (fueled && age == 0)
        {
            return false;
        }
        if matches!(object_type, OIL_LAMP | MAGIC_LAMP) && cursed && self.rng.below(2) == 0 {
            return false;
        }
        if carried || self.display.vision.can_see_location(x, y) {
            let name = self.your_object_name_capitalized(object);
            let msg = if self.hero.blind() {
                format!(
                    "{name} {} warm.",
                    self.objects.object_tense(&self.catalog, object, "feel")
                )
            } else {
                format!(
                    "{name} {} light!",
                    self.objects.object_tense(&self.catalog, object, "catch")
                )
            };
            self.print_message(&msg);
        }
        if object_type == POT_OIL {
            self.make_known(POT_OIL);
        }
        let hero = self.hero.position;
        if carried && self.objects.get(object).unpaid && self.is_costly_spot(hero.x, hero.y) {
            // If it catches while you have it, then it's your tough luck.
            self.charge_for_use(object, false);
            let name = self.my_your_name(object);
            let itself = if self.objects.get(object).quantity == 1 {
                "itself"
            } else {
                "themselves"
            };
            self.verbalize(&format!(
                "That's in addition to the cost of {name} {itself}, of course."
            ));
            self.bill_dummy_object(object);
        }
        self.begin_burn(object, false);
        true
    }

    /// Fire burns `victim`'s armor: whether it gets at what they carry.
    /// C: trap.c:burnarmor()
    pub(crate) fn burn_armor(&mut self, victim: Creature) -> bool {
        let carried = match victim {
            Creature::Hero => self.hero_extras.inventory,
            Creature::Monster(monster) => self.monsters.get(monster).inventory,
        };
        // It may dry a wet towel.
        for towel in self.objects.object_chain(carried) {
            let o = self.objects.get(towel);
            if o.kind == TOWEL && o.special > 0 {
                let old = o.special;
                let n = self.rng.below(i32::from(old) + 1);
                self.dry_a_towel(towel, n as i8, true);
                if self.objects.get(towel).special != old {
                    break;
                }
            }
        }
        loop {
            let worn = |g: &Game, mask| g.creature_armor(victim, mask);
            let (item, name) = match self.rng.below(5) {
                0 => {
                    let helmet = worn(self, W_ARMH);
                    let name = helmet.map_or_else(String::new, |h| {
                        let object_type = self.objects.get(h).kind;
                        let material =
                            self.catalog.object_types.types[object_type.index()].material;
                        let helm = self.armor_simple_name(h);
                        format!("{} {helm}", MATERIALNM[material as usize])
                    });
                    (helmet, name)
                }
                1 => {
                    if let Some(cloak) = worn(self, W_ARMC) {
                        let name = self.armor_simple_name(cloak);
                        self.erode_object(cloak, Some(&name), ErosionType::Burn, EF_GREASE);
                    } else if let Some(suit) = worn(self, W_ARM) {
                        let name = self.object_name(suit);
                        self.erode_object(suit, Some(&name), ErosionType::Burn, EF_GREASE);
                    } else if let Some(shirt) = worn(self, W_ARMU) {
                        self.erode_object(shirt, Some("shirt"), ErosionType::Burn, EF_GREASE);
                    }
                    return true;
                }
                2 => (worn(self, W_ARMS), "wooden shield".to_owned()),
                3 => (worn(self, W_ARMG), "gloves".to_owned()),
                _ => (worn(self, W_ARMF), "boots".to_owned()),
            };
            let hit = item.is_some_and(|o| {
                self.erode_object(o, Some(&name), ErosionType::Burn, EF_GREASE)
                    != ErosionOutcome::Nothing
            });
            if hit {
                return false;
            }
        }
    }

    /// Damage `damage` of kind `damage_type` destroys some of what the hero
    /// carries.
    pub(crate) fn destroy_items(&mut self, damage_type: DamageType, damage: i32) {
        self.destroy_carried_items(Creature::Hero, damage_type, damage);
    }

    /// Damage `damage` of kind `damage_type` destroys some of what `monster`
    /// carries; what more that hurts them.
    pub(crate) fn destroy_monster_items(
        &mut self,
        monster: MonsterId,
        damage_type: DamageType,
        damage: i32,
    ) -> i32 {
        self.destroy_carried_items(Creature::Monster(monster), damage_type, damage)
    }

    /// C: zap.c:destroy_items()
    /// C: zap.c:destroyable()
    pub(crate) fn destroy_carried_items(
        &mut self,
        carrier: Creature,
        damage_type: DamageType,
        damage: i32,
    ) -> i32 {
        const DMG_DESTROY_SCALE: i32 = 5;
        const MAX_ITEMS_DESTROYED: i32 = 20;
        let mut limit = damage / DMG_DESTROY_SCALE;
        if damage % DMG_DESTROY_SCALE > self.rng.below(DMG_DESTROY_SCALE) {
            limit += 1;
        }
        let limit = limit.min(MAX_ITEMS_DESTROYED) as usize;
        if limit < 1 {
            return 0;
        }
        let carried = |g: &Game| {
            let head = match carrier {
                Creature::Hero => g.hero_extras.inventory,
                Creature::Monster(m) => g.monsters.get(m).inventory,
            };
            g.objects.object_chain(head)
        };
        let is_hero = carrier == Creature::Hero;
        let mut doomed: Vec<ObjectId> = Vec::new();
        let mut eligible = 0;
        for object in carried(self) {
            // The zap that causes this won't hit what falls, nor the corpses
            // it leaves.
            self.objects.bypass_object(&mut self.context, object);
            let o = self.objects.get(object);
            if o.artifact != 0 || (o.in_use && o.quantity == 1) {
                continue;
            }
            let destroyable = match damage_type {
                AD_FIRE => {
                    o.kind != SCR_FIRE
                        && o.kind != SPE_FIREBALL
                        && (o.kind == GLOB_OF_GREEN_SLIME
                            || matches!(o.class, POTION_CLASS | SCROLL_CLASS | SPBOOK_CLASS))
                }
                AD_COLD => o.class == POTION_CLASS && o.kind != POT_OIL,
                AD_ELEC => {
                    matches!(o.class, RING_CLASS | WAND_CLASS)
                        && o.kind != RIN_SHOCK_RESISTANCE
                        && o.kind != WAN_LIGHTNING
                }
                _ => false,
            };
            if !destroyable {
                continue;
            }
            let i = if eligible < limit {
                eligible
            } else {
                self.rng.below(eligible as i32) as usize
            };
            eligible += 1;
            if i < doomed.len() {
                doomed[i] = object;
            } else if i < limit {
                doomed.push(object);
            }
        }
        // What keeps the hero up or changes their form goes last.
        let deferred = |g: &Game, object: ObjectId| {
            let o = g.objects.get(object);
            let prop = g.catalog.object_types.types[o.kind.index()].property;
            let turns_lycanthrope = o.kind == POT_WATER
                && g.hero.lycanthropy >= LOW_PM
                && if g.hero.hero_polymorphed() {
                    o.blessed
                } else {
                    o.cursed
                };
            let keeps_up = !o.worn_mask.is_empty() && (prop == LEVITATION || prop == FLYING);
            is_hero && (keeps_up || turns_lycanthrope)
        };
        let (last, first): (Vec<_>, Vec<_>) = doomed.into_iter().partition(|&o| deferred(self, o));
        let mut hurt = 0;
        for object in first.into_iter().chain(last) {
            if carried(self).contains(&object) {
                hurt += self.maybe_destroy_item(carrier, object, damage_type);
            }
        }
        for object in carried(self) {
            self.objects.get_mut(object).bypass = false;
        }
        hurt
    }

    /// Damage of kind `damage_type` may destroy some of `object`, which `carrier`
    /// has; how much that hurts them.
    /// C: zap.c:maybe_destroy_item()
    fn maybe_destroy_item(
        &mut self,
        carrier: Creature,
        object: ObjectId,
        damage_type: DamageType,
    ) -> i32 {
        let is_hero = carrier == Creature::Hero;
        let seen = match carrier {
            Creature::Hero => false,
            Creature::Monster(m) => self.can_see_monster(m),
        };
        // Does an external worn item protect the inventory?
        if is_hero && self.inventory_resistance_check(damage_type) {
            return 0;
        }
        let o = self.objects.get(object);
        let (object_type, class, worn) = (o.kind, o.class, o.worn_mask);
        let mut quantity = o.quantity;
        let mut extra_resistance = false;
        let (description_index, damage) = match (damage_type, class) {
            (AD_COLD, _) => (0, self.rng.roll(4)),
            (AD_FIRE, _) => {
                extra_resistance = class != POTION_CLASS
                    && object_type != GLOB_OF_GREEN_SLIME
                    && self.resists_fire(carrier);
                match class {
                    _ if object_type == SPE_BOOK_OF_THE_DEAD => {
                        if if is_hero { !self.hero.blind() } else { seen } {
                            let name = if is_hero {
                                self.object_name(object)
                            } else {
                                self.distant_name(object, Game::object_name)
                            };
                            let name = self.catalog.the_upper(&mut self.program, &name);
                            let color = self
                                .hero
                                .hallucination_color(&mut self.rng, Some("dark red"));
                            self.print_message(&format!(
                                "{name} glows a strange {color}, but remains intact."
                            ));
                        }
                        return 0;
                    }
                    POTION_CLASS => (if object_type == POT_OIL { 2 } else { 1 }, self.rng.roll(6)),
                    SCROLL_CLASS => (3, 1),
                    SPBOOK_CLASS => (4, 1),
                    _ => (1, (self.objects.get(object).weight as i32 + 19) / 20),
                }
            }
            (_, RING_CLASS) => {
                let shielded = worn.intersects(W_RING)
                    && self.hero_extras.worn.gloves.is_some_and(|g| {
                        let object_type = self.objects.get(g).kind;
                        let material =
                            self.catalog.object_types.types[object_type.index()].material;
                        !(IRON..=MITHRIL).contains(&material)
                    });
                if shielded || object_type == RIN_SHOCK_RESISTANCE {
                    return 0;
                }
                if self.catalog.object_types.types[object_type.index()].charged
                    && self.rng.below(3) != 0
                {
                    if is_hero {
                        self.recharge(object, 0); // C only handles the hero's.
                    }
                    return 0;
                }
                (5, 0)
            }
            _ => {
                extra_resistance = self.resists_shock(carrier);
                (6, self.rng.roll(10))
            }
        };
        if self.objects.get(object).in_use {
            quantity -= 1;
        }
        let mut count = 0;
        for _ in 0..quantity {
            if self.rng.below(3) == 0 {
                count += 1;
            }
        }
        if count == 0 {
            return 0;
        }
        if is_hero || seen {
            let multiplier = match (count, quantity) {
                (1, 1) => "",
                (1, _) => "One of ",
                _ if count < quantity => "Some of ",
                (_, 2) => "Both of ",
                _ => "All of ",
            };
            let name = if multiplier.is_empty() {
                self.your_object_name_capitalized(object)
            } else {
                self.your_object_name(object)
            };
            let how = DESTROY_STRINGS[description_index][usize::from(count > 1)];
            self.print_message(&format!("{multiplier}{name} {how}!"));
        }
        let Creature::Monster(monster) = carrier else {
            return self.hero_item_destroyed(
                object,
                damage_type,
                description_index,
                damage,
                count,
                extra_resistance,
            );
        };
        for _ in 0..count {
            self.monster_uses_up(monster, object);
        }
        if damage != 0 && extra_resistance {
            0
        } else {
            damage
        }
    }

    /// The rest of what happens to the hero as `count` of `object` are
    /// destroyed, as `DESTROY_STRINGS[kind]` tells.
    /// C: zap.c:maybe_destroy_item()
    fn hero_item_destroyed(
        &mut self,
        object: ObjectId,
        damage_type: DamageType,
        description_index: usize,
        damage: i32,
        count: i64,
        extra_resistance: bool,
    ) -> i32 {
        let o = self.objects.get(object);
        let (class, worn) = (o.class, o.worn_mask);
        let t = self.creature_type(crate::monster::traits::Creature::Hero);
        if class == POTION_CLASS && damage_type != AD_COLD && (!t.breathless() || t.has_eyes()) {
            self.potion_vapors(object);
        }
        if !worn.is_empty() {
            if worn.intersects(W_RING) {
                self.ring_off(object, true);
            } else {
                self.set_not_worn(Some(object));
            }
        }
        if self.context.loop_state.current_wand == Some(object) {
            self.context.loop_state.current_wand = None;
        }
        for _ in 0..count {
            self.use_up(object);
        }
        if damage != 0 {
            if extra_resistance {
                self.you("aren't hurt!");
            } else {
                let what = if damage_type == AD_FIRE && class == FOOD_CLASS {
                    "exploding glob of slime"
                } else {
                    DESTROY_STRINGS[description_index][2]
                };
                if count == 1 {
                    self.lose_hit_points(damage, what);
                } else {
                    let what = crate::object::names::grammar::make_plural(what.as_bytes());
                    let what = String::from_utf8_lossy(&what).into_owned();
                    self.lose_hit_points(damage, crate::end_of_game::Killer::By(&what));
                }
                self.exercise(A_STR, false);
            }
        }
        damage
    }

    /// Monster `monster` uses up one of `object`, which they carry.
    /// C: mthrowu.c:m_useup()
    /// C: mthrowu.c:m_useupall()
    pub(crate) fn monster_uses_up(&mut self, monster: MonsterId, object: ObjectId) {
        if self.objects.get(object).quantity > 1 {
            self.objects.get_mut(object).quantity -= 1;
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
        } else {
            self.extract_from_monster_inventory(monster, object, true);
            self.delete_object(object, None);
        }
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from shk.c, zap.c, shknam.c, objnam.c,
// mkobj.c, artifact.c and invent.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! What things cost in a shop, and the shopkeeper's bill for what the hero
//! takes, uses up or steals.
//!
//! C: shk.c

use crate::dungeon::level::Level;
use crate::end_of_game::game_panic;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Catalog, Game, MonsterId, ObjectId};
use crate::monster::traits::Creature;
use crate::monster::{BILLSZ, BillEntry, BillState, MonsterStore};
use crate::object::creation::is_candle;
use crate::object::names::grammar::possessive;
use crate::object::{
    OBJ_BURIED, OBJ_CONTAINED, OBJ_FLOOR, OBJ_FREE, OBJ_INVENT, OBJ_MINVENT, OBJ_ONBILL,
    ObjectStore,
};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SHTYPES;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// Why an object changes for the worse.
/// C: COST_CANCEL and others
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Alteration {
    Cancel,
    Drain,
    Uncharge,
    Unbless,
    Uncurse,
    Disenchant,
    Degrade,
    #[expect(dead_code, reason = "a value of C's set that nothing makes yet")]
    Dilute,
    #[expect(dead_code, reason = "a value of C's set that nothing makes yet")]
    Erase,
    Burn,
    Neutralize,
    Destroy,
    Splatter,
    Bite,
    Open,
    BreakLock,
    Rust,
    Rot,
    Corrode,
    Crack,
}

impl Alteration {
    /// C: alteration_verbs[]
    fn verb(self) -> &'static str {
        match self {
            Alteration::Cancel => "cancel",
            Alteration::Drain => "drain",
            Alteration::Uncharge => "uncharge",
            Alteration::Unbless => "unbless",
            Alteration::Uncurse => "uncurse",
            Alteration::Disenchant => "disenchant",
            Alteration::Degrade => "degrade",
            Alteration::Dilute => "dilute",
            Alteration::Erase => "erase",
            Alteration::Burn => "burn",
            Alteration::Neutralize => "neutralize",
            Alteration::Destroy => "destroy",
            Alteration::Splatter => "splatter",
            Alteration::Bite => "bite",
            Alteration::Open => "open",
            Alteration::BreakLock => "break the lock on",
            Alteration::Rust => "rust",
            Alteration::Rot => "rot",
            Alteration::Corrode => "tarnish",
            Alteration::Crack => "crack",
        }
    }
}

/// Multiplies `price` by a ratio, rounded as C does with integers.
fn scale_price(price: i64, multiplier: i64, divisor: i64) -> i64 {
    let price = price * multiplier;
    if divisor > 1 {
        (price * 10 / divisor + 5) / 10
    } else {
        price
    }
}

impl Game {
    /// Who owns `object`, which is at (`x`, `y`): the shopkeeper with it on
    /// their bill, or the first one whose shop it is in.
    /// C: shk.c:find_objowner()
    pub(crate) fn owner_of(&mut self, object: ObjectId, x: i16, y: i16) -> Option<MonsterId> {
        if self.objects.get(object).location == OBJ_ONBILL {
            return self
                .monsters
                .shopkeepers(&self.level, true)
                .into_iter()
                .find(|&shopkeeper| self.monsters.bill_index(object, shopkeeper).is_some());
        }
        let mut default = None;
        for room in self
            .level
            .in_rooms(x, y, Some(crate::dungeon::level::RoomKind::Shop))
        {
            if let Some(shopkeeper) = self.shopkeeper_of(room) {
                if self.monsters.bill_index(object, shopkeeper).is_some() {
                    return Some(shopkeeper);
                }
                default = default.or(Some(shopkeeper));
            }
        }
        default
    }

    /// What is free from `head` on is so no longer, except (with a
    /// `shopkeeper`) things on the floor of another's shop.
    /// C: shk.c:clear_no_charge()
    /// C: shk.c:clear_no_charge_obj()
    pub(super) fn clear_no_charge(
        &mut self,
        shopkeeper: Option<MonsterId>,
        head: Option<ObjectId>,
    ) {
        for object in self.objects.object_chain(head) {
            let o = self.objects.get(object);
            let (contents, no_charge, location) = (o.contents, o.no_charge, o.location);
            self.clear_no_charge(shopkeeper, contents);
            if !no_charge {
                continue;
            }
            let anothers = shopkeeper.is_some()
                && matches!(location, OBJ_FLOOR | OBJ_CONTAINED | OBJ_BURIED)
                && self.contained_location(object).is_some_and(|(x, y)| {
                    let room = self.level.cell(Coord { x, y }).map_or(0, |c| c.room_no);
                    self.shop_resident(room)
                        .is_some_and(|keeper| Some(keeper) != shopkeeper)
                });
            if !anothers {
                self.objects.get_mut(object).no_charge = false;
            }
        }
    }

    /// Where `object` is, perhaps buried or in a container.
    /// C: zap.c:get_obj_location()
    pub(crate) fn contained_location(&self, object: ObjectId) -> Option<(i16, i16)> {
        let mut top = object;
        while let Some(container) = self
            .objects
            .get(top)
            .container
            .filter(|_| self.objects.get(top).location == OBJ_CONTAINED)
        {
            top = container;
        }
        let o = self.objects.get(top);
        if o.location == OBJ_BURIED {
            Some((o.position.x, o.position.y))
        } else {
            self.object_location(top)
        }
    }

    /// Everything is paid for, or written off: clears the bill.
    /// C: shk.c:setpaid()
    pub(crate) fn settle_bill(&mut self, shopkeeper: Option<MonsterId>) {
        let (floor, buried) = (self.level.floor_objects, self.level.buried_objects);
        self.objects
            .clear_unpaid(&self.monsters, shopkeeper, self.hero_extras.inventory);
        self.objects.clear_unpaid(&self.monsters, shopkeeper, floor);
        self.objects
            .clear_unpaid(&self.monsters, shopkeeper, buried);
        if let (Some(thrown), Some(shopkeeper)) =
            (self.context.loop_state.thrown_object, shopkeeper)
            && self.objects.contains(thrown)
            && self.monsters.bill_index(thrown, shopkeeper).is_some()
        {
            self.objects.get_mut(thrown).unpaid = false;
        }
        for head in [self.level.monsters, self.off_level_lists.migrating_monsters] {
            for monster in self.monsters.monster_chain(head) {
                let inventory = self.monsters.get(monster).inventory;
                self.objects
                    .clear_unpaid(&self.monsters, shopkeeper, inventory);
            }
        }
        self.clear_no_charge(shopkeeper, floor);
        self.clear_no_charge(shopkeeper, buried);
        while let Some(object) = self.off_level_lists.bill_objects {
            self.extract_object(object);
            self.free_object(object);
        }
        if let Some(shopkeeper) = shopkeeper {
            let shop = self.monsters.shop_of_mut(shopkeeper);
            shop.bill_count = 0;
            shop.credit = 0;
            shop.debit = 0;
            shop.loan = 0;
        }
    }

    /// Whether `shopkeeper`'s shop deals in things like `object`.
    /// C: shknam.c:saleable()
    pub(super) fn is_saleable(&self, shopkeeper: MonsterId, object: ObjectId) -> bool {
        const VEGETARIAN_CLASS: i32 = MAXOCLASSES as i32 + 1;
        let kind = self.monsters.shop_of(shopkeeper).shop_type
            - crate::dungeon::level::RoomKind::Shop as i32;
        let shop = &SHTYPES[kind as usize];
        if shop.symbol == RANDOM_CLASS {
            return true;
        }
        let o = self.objects.get(object);
        shop.item_probabilities
            .iter()
            .take_while(|item| item.probability != 0)
            .any(|item| {
                if item.item_type == VEGETARIAN_CLASS {
                    self.objects.is_vegetarian_goods(&self.catalog, object)
                } else if item.item_type < 0 {
                    item.item_type == -i32::from(o.kind.0)
                } else {
                    item.item_type == i32::from(o.class)
                }
            })
    }

    /// The base price of `object`, before haggling.
    /// C: shk.c:getprice()
    fn base_price(&self, object: ObjectId, buying: bool) -> i64 {
        let o = self.objects.get(object);
        let base = i64::from(self.catalog.object_types.types[o.kind.index()].cost);
        let mut price = base;
        if o.artifact != 0 {
            price = self.objects.artifact_value(&self.catalog, object);
            if buying {
                price /= 4;
            }
        }
        match o.class {
            FOOD_CLASS => {
                price += self.objects.species_price(&self.catalog, object);
                let hunger = self.hero.hunger_state as i64;
                if hunger >= HUNGRY as i64 && !buying {
                    price *= hunger;
                }
                if o.nutrition_left != 0 {
                    price = 0;
                }
            }
            WAND_CLASS if o.special == -1 => price = 0,
            POTION_CLASS if o.kind == POT_WATER && !o.blessed && !o.cursed => price = 0,
            ARMOR_CLASS | WEAPON_CLASS if o.special > 0 => price += 10 * i64::from(o.special),
            TOOL_CLASS if is_candle(o.kind) && o.age < 20 * base => price /= 2,
            _ => {}
        }
        price
    }

    /// What one of `object` costs the hero.
    /// C: shk.c:get_cost()
    pub(super) fn selling_price(&self, object: ObjectId, shopkeeper: Option<MonsterId>) -> i64 {
        let mut price = self.base_price(object, false);
        if price == 0 {
            price = 5;
        }
        let o = self.objects.get(object);
        let (mut multiplier, mut divisor) = (1, 1);
        // Shopkeeper may notice if the player isn't very knowledgeable -
        // especially when gem prices are concerned.
        let class = &self.catalog.object_types.types[o.kind.index()];
        if !o.description_known || !class.name_known {
            if o.class == GEM_CLASS && class.material == GLASS {
                // Get a value that's 'random' from game to game, but the same
                // within the same game.
                const PASSED_FOR: [[ObjectTypeId; 2]; 9] = [
                    [OPAL, DIAMOND],
                    [AQUAMARINE, SAPPHIRE],
                    [JASPER, RUBY],
                    [TOPAZ, AMBER],
                    [AGATE, JACINTH],
                    [CHRYSOBERYL, CITRINE],
                    [JET, BLACK_OPAL],
                    [JADE, EMERALD],
                    [FLUORITE, AMETHYST],
                ];
                let kind = i32::from(o.kind.0);
                let pseudorandom = (self.clock.birthday as i32 % kind) >= kind / 2;
                let real =
                    PASSED_FOR[(o.kind.0 - FIRST_GLASS_GEM.0) as usize][usize::from(pseudorandom)];
                price = i64::from(self.catalog.object_types.types[real.index()].cost);
            } else if self.catalog.object_id_price_adjustment(o, o.id) > 0 {
                // Unid'd, arbitrarily impose surcharge.
                multiplier *= 4;
                divisor *= 3;
            }
        }
        if self.hero_extras.wears_dunce_cap(&self.objects)
            || self.hero.looks_gullible(&self.hero_extras)
        {
            multiplier *= 4;
            divisor *= 3;
        }
        let (m, d) = match i32::from(self.current_attribute(A_CHA)) {
            19.. => (1, 2),
            18 => (2, 3),
            16 | 17 => (3, 4),
            11..16 => (1, 1),
            8..=10 => (4, 3),
            6 | 7 => (3, 2),
            _ => (2, 1),
        };
        price = scale_price(price, multiplier * m, divisor * d).max(1);
        if o.artifact != 0 {
            price *= 4;
        }
        // Anger surcharge should match rile_shk's, so we do it separately from
        // the multiplier/divisor calculation.
        if shopkeeper.is_some_and(|s| self.monsters.shop_of(s).surcharge) {
            price += (price + 2) / 3;
        }
        price
    }

    /// What `shopkeeper` pays for `object`, all of it.
    /// C: shk.c:set_cost()
    pub(super) fn buying_price(&self, object: ObjectId, shopkeeper: MonsterId) -> i64 {
        let mut price =
            self.objects.pricing_units(&self.catalog, object) * self.base_price(object, true);
        let (mut multiplier, mut divisor) = (1, 1);
        if self.hero_extras.wears_dunce_cap(&self.objects)
            || self.hero.looks_gullible(&self.hero_extras)
        {
            divisor *= 3;
        } else {
            divisor *= 2;
        }
        // Shopkeeper may notice if the player isn't very knowledgeable -
        // especially when gem prices are concerned.
        let o = self.objects.get(object);
        let class = &self.catalog.object_types.types[o.kind.index()];
        let id = i64::from(self.monsters.get(shopkeeper).id);
        if !o.description_known || !class.name_known {
            if o.class == GEM_CLASS {
                // Different shop keepers give different prices for an
                // unidentified gem; all offer little.
                if class.material == GEMSTONE || class.material == GLASS {
                    price = i64::from(o.kind.0 - FIRST_REAL_GEM.0) % (6 - id % 3);
                    price = (price + 3) * o.quantity;
                    divisor = 1;
                }
            } else if price > 1 && id % 4 == 0 {
                multiplier *= 3;
                divisor *= 4;
            }
        }
        if price >= 1 {
            price = scale_price(price, multiplier, divisor).max(1);
        }
        price
    }

    /// What is in `container` costs, or (with `to_sell`) is worth to
    /// `shopkeeper`.
    /// C: shk.c:contained_cost()
    pub(crate) fn contents_price(
        &self,
        container: ObjectId,
        shopkeeper: MonsterId,
        to_sell: bool,
        unpaid_only: bool,
    ) -> i64 {
        let mut top = container;
        while self.objects.get(top).location == OBJ_CONTAINED {
            top = self
                .objects
                .get(top)
                .container
                .expect("a contained object has its container");
        }
        let location = self.objects.get(top).location;
        let on_floor = location == OBJ_FLOOR || location == OBJ_FREE;
        let (x, y) = if location == OBJ_FREE {
            None
        } else {
            self.object_location(top)
        }
        .unwrap_or((self.hero.position.x, self.hero.position.y));
        let free_spot =
            on_floor && self.monsters.shop_of(shopkeeper).usual_position == Coord { x, y };
        let mut price = 0;
        for item in self
            .objects
            .object_chain(self.objects.get(container).contents)
        {
            let o = self.objects.get(item);
            if o.class == COIN_CLASS {
                continue;
            }
            if to_sell {
                let base = i64::from(self.catalog.object_types.types[o.kind.index()].cost);
                if self.is_saleable(shopkeeper, item)
                    && !o.unpaid
                    && o.class != BALL_CLASS
                    && !(o.class == FOOD_CLASS && o.nutrition_left != 0)
                    && !(is_candle(o.kind) && o.age < 20 * base)
                {
                    price += self.buying_price(item, shopkeeper);
                }
            } else if if on_floor {
                !o.no_charge && !free_spot
            } else {
                o.unpaid || !unpaid_only
            } {
                price += self.selling_price(item, Some(shopkeeper))
                    * self.objects.pricing_units(&self.catalog, item);
            }
            if o.contents.is_some() {
                price += self.contents_price(item, shopkeeper, to_sell, unpaid_only);
            }
        }
        price
    }

    /// What `object` costs, if it lies in the hero's shop or is in a container
    /// there, and whether it is free itself.
    /// C: shk.c:get_cost_of_shop_item()
    fn shop_item_price(&mut self, object: ObjectId) -> Option<(i64, bool)> {
        let o = self.objects.get(object);
        if self.hero.shops[0] == 0
            || o.class == COIN_CLASS
            || self.hero_extras.worn.ball == Some(object)
            || self.hero_extras.worn.chain == Some(object)
        {
            return None;
        }
        let mut top = object;
        while self.objects.get(top).location == OBJ_CONTAINED {
            top = self
                .objects
                .get(top)
                .container
                .expect("a contained object has its container");
        }
        let (x, y) = self.object_location(top)?;
        if self.level.shop_room_at(x, y) != self.hero.shops[0] {
            return None;
        }
        let shopkeeper = self
            .shopkeeper_of(self.level.shop_room_inside(Coord { x, y }))
            .filter(|&shopkeeper| self.in_own_shop(shopkeeper))?;
        let location = self.objects.get(top).location;
        let on_floor = location == OBJ_FLOOR;
        let free_spot =
            on_floor && self.monsters.shop_of(shopkeeper).usual_position == Coord { x, y };
        let o = self.objects.get(object);
        let no_charge = on_floor && (o.no_charge || free_spot);
        let owed = if location == OBJ_INVENT {
            o.unpaid
        } else {
            !no_charge
        };
        let mut price = 0;
        if owed {
            price = self.objects.pricing_units(&self.catalog, object)
                * self.selling_price(object, Some(shopkeeper));
        }
        if o.contents.is_some() && !free_spot {
            price += self.contents_price(object, shopkeeper, false, true);
        }
        Some((price, no_charge))
    }

    /// What the bill says about `object`: for one, all of them, or with what
    /// is in it.
    /// C: shk.c:unpaid_cost()
    pub(crate) fn unpaid_price(&mut self, object: ObjectId, price: UnpaidPrice) -> i64 {
        let mut amount = 0;
        let mut found = false;
        for room in self.hero.shop_rooms() {
            let Some(shopkeeper) = self.shopkeeper_of(room) else {
                continue;
            };
            let o = self.objects.get(object);
            let (quantity, unpaid, contents) = (o.quantity, o.unpaid, o.contents);
            let entry = self.monsters.bill_index(object, shopkeeper);
            if let Some(index) = entry {
                amount = self.monsters.shop_of(shopkeeper).bill[index].price;
                if price != UnpaidPrice::One {
                    amount *= quantity;
                }
            }
            if price == UnpaidPrice::WithContents && contents.is_some() {
                amount += self.contents_price(object, shopkeeper, false, true);
            }
            if entry.is_some() || (!unpaid && amount != 0) {
                found = true;
                break;
            }
        }
        if !found && self.objects.get(object).unpaid {
            self.impossible("unpaid_cost: object wasn't on any bill.");
        }
        amount
    }

    /// The price that the name of `object` ends with, if it is unpaid for or
    /// (`for_sale`) for sale.
    /// C: objnam.c:doname_base()
    pub(crate) fn price_suffix(&mut self, object: ObjectId, for_sale: bool) -> String {
        let quantity = self.objects.get(object).quantity;
        let kind = self.objects.get(object).kind;
        if self.objects.is_unpaid(object) {
            let price = self.unpaid_price(object, UnpaidPrice::WithContents);
            let zorkmids = self.hero.currency(&mut self.rng, price);
            let what = if self.objects.get(object).unpaid {
                "unpaid"
            } else {
                "contents"
            };
            self.catalog
                .record_price_quote(kind, price / quantity, true);
            return format!(" ({what}, {price} {zorkmids})");
        }
        if for_sale && let Some((price, no_charge)) = self.shop_item_price(object) {
            if price > 0 {
                let zorkmids = self.hero.currency(&mut self.rng, price);
                self.catalog
                    .record_price_quote(kind, price / quantity, true);
                let what = if no_charge { "contents" } else { "for sale" };
                return format!(" ({what}, {price} {zorkmids})");
            } else if no_charge {
                return " (no charge)".to_owned();
            }
        }
        String::new()
    }

    /// Prices on bills change as the hero learns gem type `kind`, or forgets
    /// any (`None`).
    /// C: shk.c:gem_learned()
    pub(crate) fn reprice_gems(&mut self, kind: Option<ObjectTypeId>) {
        for shopkeeper in self.monsters.shopkeepers(&self.level, true) {
            // Bug-compatible with C (UB-032): an object that is not found
            // makes C look at the same entry again, for each entry left.
            let count = self.monsters.shop_of(shopkeeper).bill_count;
            let mut index = 0;
            for _ in 0..count {
                let id = ObjectId(self.monsters.shop_of(shopkeeper).bill[index].object_id);
                if !self.objects.contains(id) || self.objects.get(id).location == OBJ_ONBILL {
                    continue;
                }
                let o = self.objects.get(id);
                if kind.map_or(o.class == GEM_CLASS, |kind| o.kind == kind) {
                    let price = self.selling_price(id, Some(shopkeeper));
                    self.monsters.shop_of_mut(shopkeeper).bill[index].price = price;
                }
                index += 1;
            }
        }
    }

    /// Unpaid `object` got better or is known better: its price goes up, or
    /// with `price` is that.
    /// C: shk.c:alter_cost()
    pub(crate) fn alter_price(&mut self, object: ObjectId, price: Option<i64>) {
        let mut next = self.monsters.next_shopkeeper(self.level.monsters, true);
        while let Some(shopkeeper) = next {
            let Some(index) = self.monsters.bill_index(object, shopkeeper) else {
                next = self
                    .monsters
                    .next_shopkeeper(self.monsters.get(shopkeeper).next, true);
                continue;
            };
            let new = price.unwrap_or_else(|| self.selling_price(object, Some(shopkeeper)));
            let entry = &mut self.monsters.shop_of_mut(shopkeeper).bill[index];
            if new > entry.price || price.is_some() {
                entry.price = new;
                self.update_inventory();
            }
            return;
        }
    }

    /// Whether `object` should go on the bill of `shopkeeper`, or of who keeps
    /// shop `room`, and whose that is.
    /// C: shk.c:billable()
    pub(crate) fn can_bill(
        &mut self,
        shopkeeper: Option<MonsterId>,
        object: ObjectId,
        room: u8,
        reset_no_charge: bool,
    ) -> (bool, Option<MonsterId>) {
        let shopkeeper = match shopkeeper {
            Some(shopkeeper) => shopkeeper,
            None => {
                let Some(shopkeeper) = self
                    .shopkeeper_of(room)
                    .filter(|&shopkeeper| self.in_own_shop(shopkeeper))
                else {
                    return (false, None);
                };
                shopkeeper
            }
        };
        let o = self.objects.get(object);
        // Perhaps we threw it away earlier.
        if self.monsters.bill_index(object, shopkeeper).is_some()
            || (o.class == FOOD_CLASS && o.nutrition_left != 0)
        {
            return (false, Some(shopkeeper));
        }
        // Outer container might be marked no_charge but still have contents
        // which should be charged for.
        let mut billable = true;
        if o.no_charge {
            let (contents, coins) = (o.contents, o.class == COIN_CLASS);
            if contents.is_none()
                || (self.objects.contained_gold(object, true) == 0
                    && self.contents_price(object, shopkeeper, false, !reset_no_charge) == 0)
            {
                billable = false;
            }
            if reset_no_charge && !billable && !coins {
                self.objects.get_mut(object).no_charge = false;
                if contents.is_some() {
                    self.objects.picked_container(object);
                }
            }
        }
        (billable, Some(shopkeeper))
    }

    /// Puts `object`, whose contents are dealt with apart, on `shopkeeper`'s
    /// bill; as used up, if `used_up`.
    /// C: shk.c:add_one_tobill()
    fn bill_one(&mut self, object: ObjectId, used_up: bool, shopkeeper: MonsterId) {
        if self.monsters.shop_of(shopkeeper).bill_state == BillState::None {
            self.monsters.shop_of_mut(shopkeeper).bill_state = BillState::Active;
        }
        let room = self.hero.shops[0];
        let (billable, _) = self.can_bill(Some(shopkeeper), object, room, true);
        let full = self.monsters.shop_of(shopkeeper).bill_count as usize == BILLSZ;
        if billable && full {
            self.you("got that for free!");
        }
        if !billable || full {
            // If object isn't being billed, get rid of it if it's a dummy.
            if self.objects.get(object).location == OBJ_FREE {
                self.free_object_tree(object);
            }
            return;
        }
        let quantity = self.objects.get(object).quantity;
        if used_up {
            self.add_to_used_up(object);
        }
        let mut price = self.selling_price(object, Some(shopkeeper));
        if self.objects.get(object).globby {
            price *= self.objects.pricing_units(&self.catalog, object);
            // For obfree(): the weight, in case it's used up.
            let weight = self.objects.get(object).weight;
            self.objects
                .get_mut(object)
                .extensions
                .get_or_insert_default()
                .monster_id = weight;
        }
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.bill[shop.bill_count as usize] = BillEntry {
            object_id: object.0,
            used_up,
            price,
            quantity,
        };
        shop.bill_count += 1;
        self.objects.get_mut(object).unpaid = true;
        let kind = self.objects.get(object).kind;
        self.catalog.record_price_quote(kind, price, true);
    }

    /// Free `object` is used up but still to be paid for.
    /// C: shk.c:add_to_billobjs()
    fn add_to_used_up(&mut self, object: ObjectId) {
        if self.objects.get(object).location != OBJ_FREE {
            game_panic("add_to_billobjs: obj not free");
        }
        if self.objects.get(object).timer_count != 0 {
            self.object_stop_timers(object);
        }
        let next = self.off_level_lists.bill_objects;
        let o = self.objects.get_mut(object);
        o.next = next;
        o.location = OBJ_ONBILL;
        // If hero drinks a shopkeeper's potion, POT_... may be in use.
        o.in_use = false;
        o.bypass = false;
        self.off_level_lists.bill_objects = Some(object);
        // Bill objects are never worn; catch any path which fails to clear
        // the worn mask before the object ends up here.
        let o = self.objects.get(object);
        if !o.worn_mask.is_empty() {
            let (kind, worn) = (o.kind.0, o.worn_mask.bits());
            self.impossible(&format!("add_to_billobjs: worn obj ({kind}: 0x{worn:08x})"));
            self.objects.get_mut(object).worn_mask = WornSlots::empty();
        }
    }

    /// Bills what `container` holds.
    /// C: shk.c:bill_box_content()
    fn bill_contents(&mut self, container: ObjectId, used_up: bool, shopkeeper: MonsterId) {
        // C macro: obj.h:SchroedingersBox()
        let o = self.objects.get(container);
        if o.kind == LARGE_BOX && o.special == 1 {
            return;
        }
        for item in self.objects.object_chain(o.contents) {
            let o = self.objects.get(item);
            if o.class == COIN_CLASS {
                continue;
            }
            // The "top" box is added in addtobill().
            let nested = o.contents.is_some();
            if !o.no_charge {
                self.bill_one(item, used_up, shopkeeper);
            }
            if nested {
                self.bill_contents(item, used_up, shopkeeper);
            }
        }
    }

    /// The hero takes `object` into their inventory (`in_inventory`) or uses
    /// it up: it goes on the bill, with a word about the price unless `silent`.
    /// C: shk.c:addtobill()
    pub(crate) fn add_to_bill(
        &mut self,
        object: ObjectId,
        in_inventory: bool,
        used_up: bool,
        silent: bool,
    ) {
        let room = self.hero.shops[0];
        let (billable, shopkeeper) = self.can_bill(None, object, room, true);
        let Some(shopkeeper) = shopkeeper.filter(|_| billable) else {
            return;
        };
        let o = self.objects.get(object);
        let (x, y, quantity) = (o.position.x, o.position.y, o.quantity);
        if o.class == COIN_CLASS {
            self.owe_gold(x, y, quantity, silent);
            return;
        } else if self.monsters.shop_of(shopkeeper).bill_count as usize == BILLSZ {
            if !silent {
                self.you("got that for free!");
            }
            return;
        }
        let (container, no_charge, globby) = (o.contents.is_some(), o.no_charge, o.globby);
        let mut price = 0;
        if !no_charge {
            price = self.selling_price(object, Some(shopkeeper));
            if globby {
                price *= self.objects.pricing_units(&self.catalog, object);
            }
        } else if !container {
            self.objects.get_mut(object).no_charge = false;
            return;
        }
        let mut unpaid_contents = 0;
        if container {
            let contents = self.contents_price(object, shopkeeper, false, false);
            let gold = self.objects.contained_gold(object, true);
            if price != 0 {
                self.bill_one(object, used_up, shopkeeper);
            }
            if contents != 0 {
                self.bill_contents(object, used_up, shopkeeper);
            }
            self.objects.picked_container(object); // Reset contained obj->no_charge.
            price += contents;
            if gold != 0 {
                self.owe_gold(x, y, gold, silent);
                if price == 0 {
                    return;
                }
            }
            let o = self.objects.get_mut(object);
            o.no_charge = false;
            let head = o.contents;
            unpaid_contents = self.objects.count_unpaid(head);
        } else {
            self.bill_one(object, used_up, shopkeeper);
        }
        if !silent {
            self.quote_bill(
                shopkeeper,
                object,
                price,
                in_inventory,
                unpaid_contents != 0,
            );
        }
    }

    /// C: shk.c:addtobill()
    fn quote_bill(
        &mut self,
        shopkeeper: MonsterId,
        object: ObjectId,
        price: i64,
        in_inventory: bool,
        has_unpaid_contents: bool,
    ) {
        const ITS_CONTENTS: &str = " and its contents";
        let unpaid = self.objects.get(object).unpaid;
        let quantity = self.objects.get(object).quantity;
        let with_contents = if has_unpaid_contents && unpaid {
            ITS_CONTENTS
        } else {
            ""
        };
        if self.hears_shopkeeper(shopkeeper) {
            if price == 0 {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let what = self.object_name(object);
                let what = self.catalog.the(&mut self.program, &what);
                self.print_message(&format!("{name} has no interest in {what}."));
                return;
            }
            if !in_inventory {
                let what = self.object_name(object);
                let what = self.catalog.the_upper(&mut self.program, &what);
                let zorkmids = self.hero.currency(&mut self.rng, price);
                let each = if quantity > 1 { " each" } else { "" };
                self.print_message(&format!("{what} will cost you {price} {zorkmids}{each}."));
                return;
            }
            let mut start = "\"For you,".to_owned();
            if self.monsters.is_angry(shopkeeper) {
                start.push_str(" scum;");
            } else if !self.monsters.shop_of(shopkeeper).surcharge {
                start.push_str(&format!(" {}; only", self.honorific()));
            }
            self.objects.get_mut(object).quantity = 1; // Fool xname() into giving singular.
            let zorkmids = self.hero.currency(&mut self.rng, price);
            let per = if quantity > 1 {
                "per"
            } else if has_unpaid_contents && !unpaid {
                "for the contents of this"
            } else {
                "for this"
            };
            let what = self.object_name(object);
            self.print_message(&format!(
                "{start} {price} {zorkmids} {per} {what}{with_contents}.\""
            ));
            self.objects.get_mut(object).quantity = quantity;
        } else if price != 0 {
            let contents_of = if has_unpaid_contents && !unpaid {
                "the contents of "
            } else {
                ""
            };
            let what = self.object_name(object);
            let what = self.catalog.the(&mut self.program, &what);
            let zorkmids = self.hero.currency(&mut self.rng, price);
            let each = if quantity > 1 { " each" } else { "" };
            self.print_message_the(&format!(
                "list price of {contents_of}{what}{with_contents} is {price} {zorkmids}{each}."
            ));
        } else {
            let name = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{name} does not notice."));
        }
    }

    /// How a shopkeeper addresses the hero.
    /// C: shk.c:append_honorific()
    fn honorific(&mut self) -> String {
        const HONORED: [&str; 5] = [
            "good",
            "honored",
            "most gracious",
            "esteemed",
            "most renowned and sacred",
        ];
        let fame = usize::from(self.hero.events.demigod);
        let honored = HONORED[self.rng.below(HONORED.len() as i32 - 1) as usize + fame];
        let t = self.creature_type(Creature::Hero);
        let female = self.flags.female;
        let title = if t.is_vampire() {
            if female { "dark lady" } else { "dark lord" }
        } else if self.hero_counts_as(PM_ELF, nethack_data::tables::MonsterType::is_elf) {
            if female { "hiril" } else { "hir" }
        } else if !t.is_human() {
            "creature"
        } else if female {
            "lady"
        } else {
            "sir"
        };
        format!("{honored} {title}")
    }

    /// Part `split` of unpaid stack `object` gets its own place on the bill.
    /// C: shk.c:splitbill()
    pub(crate) fn split_bill(&mut self, object: ObjectId, split: ObjectId) {
        let Some(shopkeeper) = self.attending_shopkeeper() else {
            self.impossible("splitbill: no resident shopkeeper??");
            return;
        };
        let Some(index) = self.monsters.bill_index(object, shopkeeper) else {
            self.impossible("splitbill: not on bill?");
            return;
        };
        let quantity = self.objects.get(split).quantity;
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.bill[index].quantity -= quantity;
        if shop.bill_count as usize == BILLSZ {
            self.objects.get_mut(split).unpaid = false;
            return;
        }
        shop.bill[shop.bill_count as usize] = BillEntry {
            object_id: split.0,
            used_up: false,
            price: shop.bill[index].price,
            quantity,
        };
        shop.bill_count += 1;
    }

    /// Takes `object`, but not its contents, off `shopkeeper`'s bill.
    /// C: shk.c:sub_one_frombill()
    fn take_one_off_bill(&mut self, object: ObjectId, shopkeeper: MonsterId) {
        let Some(index) = self.monsters.bill_index(object, shopkeeper) else {
            if self.objects.get(object).unpaid {
                self.impossible("sub_one_frombill: unpaid object not on bill");
                self.objects.get_mut(object).unpaid = false;
            }
            return;
        };
        self.objects.get_mut(object).unpaid = false;
        let quantity = self.objects.get(object).quantity;
        let billed = self.monsters.shop_of(shopkeeper).bill[index].quantity;
        if billed > quantity {
            // Some of it was used up: that is still to be paid for. C copies
            // the struct here, not through bill_dummy_object(): no
            // extensions, the next id as it comes, the lit flag kept.
            let mut copy = self.objects.get(object).clone();
            copy.extensions = None;
            copy.id = self.context.next_id(&mut self.rng);
            copy.location = OBJ_FREE;
            copy.worn_mask = WornSlots::empty();
            copy.quantity = billed - quantity;
            copy.weight = 0; // Superfluous.
            let used = self.objects.insert(copy);
            let entry = &mut self.monsters.shop_of_mut(shopkeeper).bill[index];
            entry.quantity = billed - quantity;
            entry.object_id = used.0;
            entry.used_up = true;
            self.add_to_used_up(used);
            return;
        }
        self.monsters.remove_bill_entry(shopkeeper, index);
    }

    /// Takes `object` and what is in it off `shopkeeper`'s bill.
    /// C: shk.c:subfrombill()
    pub(crate) fn take_off_bill(&mut self, object: ObjectId, shopkeeper: MonsterId) {
        self.take_one_off_bill(object, shopkeeper);
        for item in self.objects.object_chain(self.objects.get(object).contents) {
            if self.objects.get(item).class == COIN_CLASS {
                continue;
            }
            if self.objects.get(item).contents.is_some() {
                self.take_off_bill(item, shopkeeper);
            } else {
                self.take_one_off_bill(item, shopkeeper);
            }
        }
    }

    /// What is taken with container `container` is worth.
    /// C: shk.c:stolen_container()
    fn stolen_contents(
        &mut self,
        container: ObjectId,
        shopkeeper: MonsterId,
        in_inventory: bool,
    ) -> i64 {
        let mut price = 0;
        for item in self
            .objects
            .object_chain(self.objects.get(container).contents)
        {
            if self.objects.get(item).class == COIN_CLASS {
                continue;
            }
            let room = self.monsters.shop_of(shopkeeper).shop_room as u8;
            let mut billed = 0;
            let (billable, _) = self.can_bill(Some(shopkeeper), item, room, true);
            if !billable {
                // Billable() returns false for objects already on bill.
                let Some(index) = self.monsters.bill_index(item, shopkeeper) else {
                    continue;
                };
                // This assumes that we're being called by stolen_value()
                // (or by a recursive call to self on behalf of it) where the
                // cost of this object is about to be added to shop debt in
                // place of having it remain on the current bill.
                let entry = self.monsters.shop_of(shopkeeper).bill[index];
                billed = entry.quantity * entry.price;
                self.take_one_off_bill(item, shopkeeper);
            }
            let o = self.objects.get(item);
            let owed = if in_inventory { o.unpaid } else { !o.no_charge };
            let nested = o.contents.is_some();
            if billed != 0 {
                price += billed;
            } else if owed {
                price += self.objects.pricing_units(&self.catalog, item)
                    * self.selling_price(item, Some(shopkeeper));
            }
            if nested {
                price += self.stolen_contents(item, shopkeeper, in_inventory);
            }
        }
        price
    }

    /// The hero takes `object` from (`x`, `y`) without paying: what it adds to
    /// their debt (if `peaceful`) or is stolen.
    /// C: shk.c:stolen_value()
    pub(crate) fn steal_from_shop(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        peaceful: bool,
        silent: bool,
    ) -> i64 {
        let room = match self.owner_of(object, x, y) {
            Some(shopkeeper) => self.monsters.shop_of(shopkeeper).shop_room as u8,
            None => self.level.shop_room_at(x, y),
        };
        let o = self.objects.get(object);
        let was_unpaid = o.unpaid;
        // Gather information for message(s) prior to manipulating bill.
        let (mut all, mut unpaid) = (0, 0);
        if o.contents.is_some() {
            all = self.count_contents(object, true, false, true, false);
            unpaid = self.count_contents(object, true, false, false, false);
        }
        let mut billed = 0;
        let (billable, shopkeeper) = self.can_bill(None, object, room, true);
        if !billable {
            let entry = shopkeeper.and_then(|s| Some((s, self.monsters.bill_index(object, s)?)));
            if let Some((shopkeeper, index)) = entry {
                let entry = self.monsters.shop_of(shopkeeper).bill[index];
                billed = entry.quantity * entry.price;
                self.take_one_off_bill(object, shopkeeper);
            } else if unpaid == 0 {
                return 0;
            }
        }
        let Some(shopkeeper) = shopkeeper else {
            return 0;
        };
        let o = self.objects.get(object);
        let (coins, quantity, no_charge) = (o.class == COIN_CLASS, o.quantity, o.no_charge);
        let (has_contents, location) = (o.contents.is_some(), o.location);
        let mut value = 0;
        if coins {
            value += quantity;
        } else {
            if billed != 0 {
                value += billed;
            } else if !no_charge {
                value += self.objects.pricing_units(&self.catalog, object)
                    * self.selling_price(object, Some(shopkeeper));
            }
            if has_contents {
                let in_inventory = location == OBJ_INVENT || location == OBJ_FREE;
                value += self.stolen_contents(object, shopkeeper, in_inventory);
                if !in_inventory {
                    value += self.objects.contained_gold(object, true);
                }
            }
        }
        if value == 0 {
            return 0;
        }
        if !peaceful {
            self.monsters.shop_of_mut(shopkeeper).robbed += value;
            if !silent {
                if self.can_see_monster(shopkeeper) {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    let player = self.hero_extras.player_name.clone();
                    self.message_no_repeat(&format!(
                        "{name} booms: \"{player}, you are a thief!\""
                    ));
                } else if !self.hero.deaf() {
                    self.message_no_repeat("You hear a scream, \"Thief!\"");
                }
            }
            self.shopkeeper_pursues(shopkeeper);
            self.anger_guards(false);
            return value;
        }
        let had_credit = self.monsters.shop_of(shopkeeper).credit != 0;
        value = self.use_credit(value, shopkeeper);
        // 'peaceful' affects general treatment, but doesn't affect the fact
        // that other code expects that all charges after the shopkeeper is
        // angry are included in robbed, not debit.
        if self.monsters.is_angry(shopkeeper) {
            self.monsters.shop_of_mut(shopkeeper).robbed += value;
        } else {
            self.monsters.shop_of_mut(shopkeeper).debit += value;
        }
        if silent {
            return value;
        }
        let mut still = "";
        if had_credit {
            let credit = self.monsters.shop_of(shopkeeper).credit;
            if credit != 0 {
                let zorkmids = self.hero.currency(&mut self.rng, credit);
                self.you(&format!("have {credit} {zorkmids} credit remaining."));
                return value;
            } else if value == 0 {
                self.you("have no credit remaining.");
                return 0;
            }
            still = "still ";
        }
        let (name, zorkmids) = self.in_call_order(
            |g| g.shopkeeper_name(shopkeeper),
            |g| g.hero.currency(&mut g.rng, value),
        );
        let what = if unpaid != 0 {
            format!(
                " for {}{}its contents",
                if was_unpaid { "it and " } else { "" },
                if all > unpaid { "some of " } else { "" }
            )
        } else if !coins {
            format!(" for {}", if quantity > 1 { "them" } else { "it" })
        } else {
            String::new()
        };
        self.you(&format!("{still}owe {name} {value} {zorkmids}{what}!"));
        value
    }

    /// The hero's credit with `shopkeeper` goes towards `amount`: what is left
    /// to pay.
    /// C: shk.c:check_credit()
    pub(super) fn use_credit(&mut self, amount: i64, shopkeeper: MonsterId) -> i64 {
        let credit = self.monsters.shop_of(shopkeeper).credit;
        if credit == 0 {
            amount
        } else if credit >= amount {
            self.print_message_the("price is deducted from your credit.");
            self.monsters.shop_of_mut(shopkeeper).credit -= amount;
            0
        } else {
            self.print_message_the("price is partially covered by your credit.");
            self.monsters.shop_of_mut(shopkeeper).credit = 0;
            amount - credit
        }
    }

    /// The hero takes `amount` of the shop's gold at (`x`, `y`).
    /// C: shk.c:costly_gold()
    pub(crate) fn owe_gold(&mut self, x: i16, y: i16, amount: i64, silent: bool) {
        if !self.is_costly_spot(x, y) {
            return;
        }
        // `shkp` now guaranteed to exist by is_costly_spot().
        let Some(shopkeeper) = self.shopkeeper_of(self.level.shop_room_at(x, y)) else {
            return;
        };
        let shop = self.monsters.shop_of(shopkeeper);
        let (credit, debit) = (shop.credit, shop.debit);
        if credit >= amount {
            if !silent {
                if credit > amount {
                    let zorkmids = self.hero.currency(&mut self.rng, amount);
                    self.your(&format!("credit is reduced by {amount} {zorkmids}."));
                } else {
                    self.your("credit is erased.");
                }
            }
            self.monsters.shop_of_mut(shopkeeper).credit -= amount;
            return;
        }
        let owed = amount - credit;
        if !silent {
            if credit != 0 {
                self.your("credit is erased.");
            }
            if debit != 0 {
                let zorkmids = self.hero.currency(&mut self.rng, owed);
                self.your(&format!("debt increases by {owed} {zorkmids}."));
            } else {
                let (name, zorkmids) = self.in_call_order(
                    |g| g.shopkeeper_name(shopkeeper),
                    |g| g.hero.currency(&mut g.rng, owed),
                );
                self.you(&format!("owe {name} {owed} {zorkmids}."));
            }
        }
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.debit += owed;
        shop.loan += owed;
        shop.credit = 0;
    }

    /// `object` is now worth more: if the hero has yet to pay for it, the
    /// bill goes up.
    pub(crate) fn bill_higher_price(&mut self, object: ObjectId) {
        if self.objects.get(object).unpaid {
            self.alter_price(object, None);
        }
    }

    /// The hero spoils `object` in way `how`: if it is a shop's, they buy it.
    /// C: mkobj.c:costly_alteration()
    pub(crate) fn pay_for_alteration(&mut self, object: ObjectId, how: Alteration) {
        let o = self.objects.get(object);
        let (location, quantity, unpaid) = (o.location, o.quantity, o.unpaid);
        let mut place = (0, 0);
        let mut room = 0;
        if location == OBJ_INVENT || location == OBJ_FREE {
            if !unpaid {
                return;
            }
        } else {
            let hero = self.hero.position;
            place = self.contained_location(object).unwrap_or((hero.x, hero.y));
            if !self.is_costly_spot(place.0, place.1) {
                return;
            }
            room = self.level.shop_room_at(place.0, place.1);
            // If no shop cares about it, we're done.
            if !self.can_bill(None, object, room, false).0 {
                return;
            }
        }
        let (those, them) = if quantity == 1 {
            ("that", "it")
        } else {
            ("those", "them")
        };
        let learns = matches!(how, Alteration::Uncurse | Alteration::Unbless);
        let verb = how.verb();
        match location {
            OBJ_FREE | OBJ_INVENT => {
                if learns {
                    self.set_buc_known(object, true);
                }
                let what = self.simple_object_names(object);
                self.verbalize(&format!("You {verb} {those} {what}, you pay for {them}!"));
                self.bill_dummy_object(object);
            }
            OBJ_FLOOR => {
                if learns {
                    self.objects.get_mut(object).buc_known = true;
                }
                let hero = self.hero.position;
                if self.is_costly_spot(hero.x, hero.y) && room == self.hero.shops[0] {
                    self.verbalize(&format!("You {verb} {those}, you pay for {them}!"));
                    self.bill_dummy_object(object);
                } else {
                    self.steal_from_shop(object, place.0, place.1, false, false);
                }
            }
            _ => {}
        }
    }

    /// The hero uses up `object`, or spoils it: a copy goes on the bill, and
    /// what is left is theirs.
    /// C: mkobj.c:bill_dummy_object()
    pub(crate) fn bill_dummy_object(&mut self, object: ObjectId) {
        let mut cost = 0;
        if self.objects.get(object).unpaid {
            cost = self.unpaid_price(object, UnpaidPrice::One);
            if let Some(shopkeeper) = self.shopkeeper_of(self.hero.shops[0]) {
                self.take_off_bill(object, shopkeeper);
            }
        }
        let dummy = self.copy_object(object);
        let o = self.objects.get_mut(dummy);
        if is_candle(o.kind) {
            o.lit = false;
        }
        self.add_to_bill(dummy, false, true, true);
        if cost != 0 && self.objects.contains(dummy) {
            self.alter_price(dummy, Some(cost));
        }
        // No_charge is only valid for some locations.
        let o = self.objects.get_mut(object);
        o.no_charge = o.location == OBJ_FLOOR || o.location == OBJ_CONTAINED;
        o.unpaid = false;
    }

    /// The hero uses a charge of unpaid `object`, or (`unusual`) uses it in
    /// another way: there is a fee.
    /// C: shk.c:check_unpaid_usage()
    /// C: shk.c:check_unpaid()
    pub(crate) fn charge_for_use(&mut self, object: ObjectId, unusual: bool) {
        let o = self.objects.get(object);
        let (kind, class) = (o.kind, o.class);
        if !o.unpaid
            || self.hero.shops[0] == 0
            || (o.special <= 0 && self.catalog.object_types.types[kind.index()].charged)
        {
            return;
        }
        let Some(shopkeeper) = self.attending_shopkeeper() else {
            return;
        };
        let fee = self.usage_fee(shopkeeper, object, unusual);
        if fee == 0 {
            return;
        }
        // What is said before and after the price, whose units come later.
        let (before, after) = if class == SPBOOK_CLASS {
            let cad = self.shopkeeper_insult();
            let start = if self.rng.below(2) != 0 {
                format!("This is no free library, {cad}!  ")
            } else {
                String::new()
            };
            let more = if self.monsters.shop_of(shopkeeper).debit > 0 {
                " an additional"
            } else {
                ""
            };
            (format!("{start}You owe{more}"), "")
        } else if kind == POT_OIL {
            ("That will cost you".to_owned(), " (Yendorian Fuel Tax)")
        } else if unusual && matches!(kind, BAG_OF_TRICKS | HORN_OF_PLENTY) {
            let mut start = "";
            if self.rng.below(3) == 0 {
                start = "Whoa!  ";
            }
            if self.rng.below(3) == 0 {
                start = "Watch it!  ";
            }
            (format!("{start}Emptying that will cost you"), "")
        } else {
            let hey = if self.rng.below(3) == 0 { "Hey!  " } else { "" };
            let ahem = if self.rng.below(3) == 0 {
                "Ahem.  "
            } else {
                ""
            };
            (format!("{hey}{ahem}Usage fee,"), "")
        };
        if self.hears_shopkeeper(shopkeeper) {
            let zorkmids = self.hero.currency(&mut self.rng, fee);
            self.verbalize(&format!("{before} {fee} {zorkmids}{after}."));
            self.exercise(A_WIS, true); // You just got info.
        }
        self.monsters.shop_of_mut(shopkeeper).debit += fee;
    }

    /// What a charge of `object` costs.
    /// C: shk.c:cost_per_charge()
    fn usage_fee(&self, shopkeeper: MonsterId, object: ObjectId, unusual: bool) -> i64 {
        let mut fee = self.selling_price(object, Some(shopkeeper));
        let o = self.objects.get(object);
        match o.kind {
            // The idea is to make the exhaustive use of an unpaid item more
            // expensive than buying it outright.
            MAGIC_LAMP => {
                // Normal use (ie, as light source) of a magic lamp never
                // degrades its value, but not charging anything would make
                // identification too easy; charge an amount comparable to what
                // is charged for an ordinary lamp.
                if unusual {
                    fee += fee / 3; // Djinni is being released.
                } else {
                    fee = i64::from(self.catalog.object_types.types[OIL_LAMP.index()].cost);
                }
            }
            MAGIC_MARKER => fee /= 2,
            BAG_OF_TRICKS | HORN_OF_PLENTY => {
                // Altusage: emptying of all the contents at once.
                if !unusual {
                    fee /= 5;
                }
            }
            kind if matches!(kind, CRYSTAL_BALL | OIL_LAMP | BRASS_LANTERN)
                || (MAGIC_FLUTE..=DRUM_OF_EARTHQUAKE).contains(&kind) =>
            {
                if o.special > 1 {
                    fee /= 4;
                }
            }
            CAN_OF_GREASE | TINNING_KIT | EXPENSIVE_CAMERA => fee /= 10,
            POT_OIL => fee /= 5,
            _ if o.class == WAND_CLASS => {
                if o.special > 1 {
                    fee /= 4;
                }
            }
            _ if o.class == SPBOOK_CLASS => fee -= fee / 5,
            _ => {}
        }
        fee
    }

    /// Who has `object`, if not the hero: a shopkeeper or monster, as a
    /// possessive; with `shopkeeper_says_my`, a shopkeeper's is "my".
    /// C: shk.c:shk_owns()
    /// C: shk.c:mon_owns()
    pub(crate) fn object_owner_name(
        &mut self,
        object: ObjectId,
        shopkeeper_says_my: bool,
    ) -> Option<String> {
        let o = self.objects.get(object);
        let (unpaid, on_floor, no_charge) = (o.unpaid, o.location == OBJ_FLOOR, o.no_charge);
        let carrier = o.carrier.filter(|_| o.location == OBJ_MINVENT);
        if let Some((x, y)) = self.object_location(object)
            && (unpaid || (on_floor && !no_charge && self.is_costly_spot(x, y)))
        {
            return Some(
                match self.shopkeeper_of(self.level.shop_room_inside(Coord { x, y })) {
                    Some(_) if shopkeeper_says_my => "my".to_owned(),
                    Some(shopkeeper) => possessive(&self.shopkeeper_name(shopkeeper)),
                    None => "the".to_owned(),
                },
            );
        }
        let carrier = carrier?;
        Some(possessive(&self.monster_name_your(carrier)))
    }

    /// How a bill calls `object`.
    /// C: objnam.c:paydoname()
    pub(super) fn billed_object_name(&mut self, object: ObjectId) -> String {
        let o = self.objects.get_mut(object);
        let contents_known = o.contents_known;
        let has_contents = o.contents.is_some();
        if has_contents {
            o.contents_known = false;
        }
        // Suppress invent-style price; caller will add billing-style price.
        self.options.instance_flags.suppress_price += 1;
        let mut name = self.full_object_name(object);
        self.options.instance_flags.suppress_price -= 1;
        let o = self.objects.get_mut(object);
        if has_contents {
            // Buy_container() sets no_charge for a container that has just
            // been purchased.
            if !o.no_charge {
                let bare = name
                    .strip_prefix("a ")
                    .or_else(|| name.strip_prefix("an "))
                    .unwrap_or(&name);
                name = format!("{}{bare}", if o.unpaid { "an unpaid " } else { "your " });
            }
            if o.unpaid {
                name.push_str(" and its contents");
            } else {
                name.insert_str(0, "the contents of ");
            }
        }
        o.contents_known = contents_known;
        name
    }

    /// Tells of buying or selling `object`: `tell` gives the line for what it
    /// is called. The shopkeeper names what they deal in.
    /// C: shk.c:shk_names_obj()
    pub(super) fn shopkeeper_names_object(
        &mut self,
        shopkeeper: MonsterId,
        object: ObjectId,
        tell: impl Fn(&str) -> String,
    ) {
        let o = self.objects.get(object);
        let mut was_unknown = !o.description_known;
        let (kind, class, many) = (o.kind, o.class, o.quantity > 1);
        self.observe_object(object);
        // Use real name for ordinary weapons/armor, and spell-less scrolls/
        // books (that is, blank and mail), but only if such objects are
        // allowed to be sold by the shopkeeper.
        let t = &self.catalog.object_types.types[kind.index()];
        let (magic, known) = (t.magic, t.name_known);
        if !magic
            && self.is_saleable(shopkeeper, object)
            && (matches!(
                class,
                WEAPON_CLASS | ARMOR_CLASS | SCROLL_CLASS | SPBOOK_CLASS
            ) || kind == MIRROR)
        {
            was_unknown |= !known;
            self.make_known(kind);
        }
        let name = self.billed_object_name(object);
        if was_unknown {
            let name = crate::object::names::grammar::capitalized(name);
            let what = tell(if many { "them" } else { "it" });
            self.print_message(&format!("{name}; you {what}"));
        } else {
            self.you(&tell(&name));
        }
    }

    /// A glob for sale or the hero's absorbs another: the bill follows.
    /// C: shk.c:globby_bill_fixup()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn merge_globs_on_bill(&mut self, kept: ObjectId, absorbed: ObjectId) {
        let k = self.objects.get(kept);
        let on_floor = k.location == OBJ_FLOOR;
        let (x, y, kept_unpaid) = (k.position.x, k.position.y, k.unpaid);
        let a = self.objects.get(absorbed);
        let (absorbed_unpaid, absorbed_free) = (a.unpaid, a.location == OBJ_FREE);
        let mut shopkeeper = None;
        if kept_unpaid {
            // Look for a shopkeeper who owns the absorber.
            shopkeeper = self
                .monsters
                .shopkeepers(&self.level, true)
                .into_iter()
                .find(|&shopkeeper| self.monsters.bill_index(kept, shopkeeper).is_some());
        } else if absorbed_unpaid && absorbed_free && on_floor && self.is_costly_spot(x, y) {
            shopkeeper = self.shopkeeper_of(self.level.shop_room_at(x, y));
        }
        let Some(shopkeeper) = shopkeeper.or_else(|| self.shopkeeper_of(self.hero.shops[0])) else {
            return;
        };
        let kept_index = self.monsters.bill_index(kept, shopkeeper);
        let absorbed_index = self.monsters.bill_index(absorbed, shopkeeper);
        let unit_price = self.buying_price(absorbed, shopkeeper);
        let kept_no_charge = self.objects.get(kept).no_charge;
        // Both unpaid, or the absorber is billable: the absorbed one's price
        // moves over.
        if let Some(index) = absorbed_index {
            let room = self.monsters.shop_of(shopkeeper).shop_room as u8;
            if !kept_no_charge || self.can_bill(Some(shopkeeper), kept, room, false).0 {
                let amount = self.monsters.shop_of(shopkeeper).bill[index].price;
                self.monsters.remove_bill_entry(shopkeeper, index);
                let o = self.objects.get_mut(absorbed);
                o.unpaid = false;
                if let Some(index) = self.monsters.bill_index(kept, shopkeeper) {
                    self.monsters.shop_of_mut(shopkeeper).bill[index].price += amount;
                }
                return;
            }
        }
        if kept_index.is_none() && absorbed_index.is_none() && !kept_no_charge {
            let amount = self.objects.pricing_units(&self.catalog, absorbed) * unit_price;
            if self.is_saleable(shopkeeper, absorbed) {
                let kind = self.objects.get(absorbed).kind;
                let name = self.catalog.object_type_name(&self.hero_extras, kind);
                self.credit_donated_glob(shopkeeper, &name, amount);
            }
        } else if let Some(index) = kept_index {
            let amount = unit_price * self.objects.pricing_units(&self.catalog, absorbed);
            self.monsters.shop_of_mut(shopkeeper).bill[index].price += amount;
        } else if let Some(index) = absorbed_index
            && (kept_no_charge || (on_floor && !self.is_costly_spot(x, y)))
        {
            let amount = self.monsters.shop_of(shopkeeper).bill[index].price;
            self.bill_dummy_object(absorbed);
            let kind = self.objects.get(absorbed).kind;
            let name = self.catalog.object_type_name(&self.hero_extras, kind);
            let zorkmids = self.hero.currency(&mut self.rng, amount);
            let (how, end) = if self.monsters.is_angry(shopkeeper) {
                ("had the audacity to mix", " stinking batch!")
            } else {
                ("just mixed", "s.")
            };
            self.verbalize(&format!(
                "You owe me {amount} {zorkmids} for my {name} that you {how} with your{end}"
            ));
        }
    }

    /// C: shk.c:globby_bill_fixup()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn credit_donated_glob(&mut self, shopkeeper: MonsterId, name: &str, amount: i64) {
        let shop = self.monsters.shop_of_mut(shopkeeper);
        if shop.debit >= amount {
            shop.loan = (shop.loan - amount).max(0);
            shop.debit -= amount;
            let how = if shop.debit != 0 { "partially " } else { "" };
            self.print_message_the(&format!("donated {name} {how}pays off your debt."));
            return;
        }
        let delta = amount - shop.debit;
        shop.credit += delta;
        let (credit, had_debt) = (shop.credit, shop.debit != 0);
        if had_debt {
            shop.debit = 0;
            shop.loan = 0;
            self.your("debt is paid off.");
        }
        if credit == delta {
            let zorkmids = self.hero.currency(&mut self.rng, delta);
            self.print_message_the(&format!("{name} established {delta} {zorkmids} credit."));
        } else {
            let (zorkmids, total) = self.in_call_order(
                |g| g.hero.currency(&mut g.rng, delta),
                |g| g.hero.currency(&mut g.rng, credit),
            );
            self.print_message_the(&format!(
                "{name} added {delta} {zorkmids} to your credit; total is now {credit} {total}."
            ));
        }
    }

    /// `object`, freed while on a bill, stays to be paid for, or joins stack
    /// `merge` there.
    /// C: shk.c:obfree()
    pub(crate) fn keep_for_bill(
        &mut self,
        object: ObjectId,
        merge: Option<ObjectId>,
    ) -> BillOutcome {
        let mut shopkeeper = None;
        if self.objects.get(object).unpaid {
            // Look for a shopkeeper who owns this object.
            shopkeeper = self
                .monsters
                .shopkeepers(&self.level, true)
                .into_iter()
                .find(|&shopkeeper| self.monsters.bill_index(object, shopkeeper).is_some());
        }
        // Sanity check, in case obj is on bill but not marked 'unpaid'.
        let Some(shopkeeper) = shopkeeper.or_else(|| self.shopkeeper_of(self.hero.shops[0])) else {
            return BillOutcome::NotOnBill;
        };
        let Some(index) = self.monsters.bill_index(object, shopkeeper) else {
            return BillOutcome::NotOnBill;
        };
        let Some(merge) = merge else {
            self.monsters.shop_of_mut(shopkeeper).bill[index].used_up = true;
            let o = self.objects.get_mut(object);
            o.unpaid = false; // Only for doinvbill.
            // For used up glob, put back original weight in case it gets
            // formatted ('I x' or itemized billing) with 'wizweight' On.
            if o.globby
                && o.weight == 0
                && let Some(weight) = o.extensions.as_ref().map(|x| x.monster_id)
                && weight != 0
            {
                o.weight = weight;
            }
            self.add_to_used_up(object);
            return BillOutcome::Kept;
        };
        let Some(into) = self.monsters.bill_index(merge, shopkeeper) else {
            self.impossible("obfree: not on bill");
            return BillOutcome::NotOnBill;
        };
        // This was a merger.
        let quantity = self.monsters.shop_of(shopkeeper).bill[index].quantity;
        self.monsters.shop_of_mut(shopkeeper).bill[into].quantity += quantity;
        self.monsters.remove_bill_entry(shopkeeper, index);
        BillOutcome::Merged
    }
}

impl Hero {
    /// Whether the hero looks like someone to fleece.
    fn looks_gullible(&self, hero_extras: &HeroExtras) -> bool {
        (hero_extras.role.species == PM_TOURIST && self.experience_level < MAXULEV as i32 / 2)
            // Touristy shirt visible.
            || (hero_extras.worn.shirt.is_some()
                && hero_extras.worn.body_armor.is_none()
                && hero_extras.worn.cloak.is_none())
    }
}

impl MonsterStore {
    /// Whether unpaid `one` and `other` cost the same on the same bill.
    /// C: shk.c:same_price()
    pub(crate) fn has_same_price(&self, level: &Level, one: ObjectId, other: ObjectId) -> bool {
        // Look up the first object by finding shk whose bill it's on.
        let find = |object: ObjectId| {
            self.monster_chain(level.monsters)
                .into_iter()
                .filter(|&m| {
                    let m = self.get(m);
                    m.is_shopkeeper && !m.is_dead()
                })
                .find_map(|shopkeeper| {
                    let index = self.bill_index(object, shopkeeper)?;
                    Some((shopkeeper, self.shop_of(shopkeeper).bill[index].price))
                })
        };
        // C reports an object on no bill with impossible().
        find(one).is_some_and(|first| Some(first) == find(other))
    }
}

impl ObjectStore {
    /// What `shopkeeper` bills from `head` on is paid for.
    /// C: shk.c:clear_unpaid()
    /// C: shk.c:clear_unpaid_obj()
    fn clear_unpaid(
        &mut self,
        monsters: &MonsterStore,
        shopkeeper: Option<MonsterId>,
        head: Option<ObjectId>,
    ) {
        let Some(shopkeeper) = shopkeeper else {
            return;
        };
        for object in self.object_chain(head) {
            let contents = self.get(object).contents;
            self.clear_unpaid(monsters, Some(shopkeeper), contents);
            if monsters.bill_index(object, shopkeeper).is_some() {
                self.get_mut(object).unpaid = false;
            }
        }
    }
}

impl HeroExtras {
    fn wears_dunce_cap(&self, objects: &ObjectStore) -> bool {
        self.worn
            .helmet
            .is_some_and(|helmet| objects.get(helmet).kind == DUNCE_CAP)
    }
}

impl ObjectStore {
    /// How much more tins, eggs and corpses cost for the powers their kind may
    /// give.
    /// C: shk.c:corpsenm_price_adj()
    fn species_price(&self, catalog: &Catalog, object: ObjectId) -> i64 {
        const POWERS: [(u8, i64); 11] = [
            (FIRE_RES, 2),
            (SLEEP_RES, 3),
            (COLD_RES, 2),
            (DISINT_RES, 5),
            (SHOCK_RES, 4),
            (POISON_RES, 2),
            (ACID_RES, 1),
            (STONE_RES, 3),
            (TELEPORT, 2),
            (TELEPORT_CONTROL, 3),
            (TELEPAT, 5),
        ];
        let o = self.get(object);
        if !matches!(o.kind, TIN | EGG | CORPSE)
            || !(0..i32::from(NUMMONS)).contains(&o.corpse_species)
        {
            return 0;
        }
        let species = Species(o.corpse_species as i16);
        let t = &catalog.monster_types[species.index()];
        let mut factor = 1;
        for (power, cost) in POWERS {
            if catalog.intrinsic_possible(power, species) {
                factor += cost;
            }
        }
        // C macro: mondata.h:unique_corpstat()
        if t.generation_flags.intersects(G_UNIQ) {
            factor += 50;
        }
        let mut value = ((i64::from(t.level) - 1) * 2).max(1);
        if o.kind == CORPSE {
            value += (i64::from(t.corpse_nutrition) / 30).max(1);
        }
        value * factor
    }

    /// What `object` is worth, with more for an artifact.
    /// C: artifact.c:arti_cost()
    pub(crate) fn artifact_value(&self, catalog: &Catalog, object: ObjectId) -> i64 {
        let o = self.get(object);
        let base = i64::from(catalog.object_types.types[o.kind.index()].cost);
        if o.artifact == 0 {
            return base;
        }
        match nethack_data::tables::ARTIFACTS[o.artifact as usize].cost {
            0 => 100 * base,
            cost => cost,
        }
    }

    /// How many units of `object` to pay for: its count, or a glob's weight.
    /// C: shk.c:get_pricing_units()
    pub(super) fn pricing_units(&self, catalog: &Catalog, object: ObjectId) -> i64 {
        let o = self.get(object);
        if o.globby {
            let unit = i64::from(catalog.object_types.types[o.kind.index()].weight);
            let weight = if o.weight > 0 {
                i64::from(o.weight)
            } else {
                i64::from(self.weight(catalog, object))
            };
            if unit != 0 {
                return (weight + unit - 1) / unit;
            }
        }
        o.quantity
    }
}

impl MonsterStore {
    /// Where `object` is on `shopkeeper`'s bill.
    /// C: shk.c:onbill()
    /// C: shk.c:onshopbill()
    pub(crate) fn bill_index(&self, object: ObjectId, shopkeeper: MonsterId) -> Option<usize> {
        let shop = self.shop_of(shopkeeper);
        shop.bill[..shop.bill_count as usize]
            .iter()
            .position(|entry| entry.object_id == object.0)
    }

    /// Takes entry `index` off `shopkeeper`'s bill: the last one fills it.
    fn remove_bill_entry(&mut self, shopkeeper: MonsterId, index: usize) {
        let shop = self.shop_of_mut(shopkeeper);
        shop.bill_count -= 1;
        shop.bill[index] = shop.bill[shop.bill_count as usize];
    }

    /// What everything on `shopkeeper`'s bill costs.
    /// C: shk.c:addupbill()
    pub(super) fn bill_total(&self, shopkeeper: MonsterId) -> i64 {
        let shop = self.shop_of(shopkeeper);
        shop.bill[..shop.bill_count as usize]
            .iter()
            .map(|entry| entry.price * entry.quantity)
            .sum()
    }
}

impl ObjectStore {
    /// Whether `object` or something in it is unpaid for.
    /// C: shk.c:is_unpaid()
    pub(crate) fn is_unpaid(&self, object: ObjectId) -> bool {
        let o = self.get(object);
        o.unpaid || self.count_unpaid(o.contents) != 0
    }

    /// How many things from `head` on, and in them, are unpaid for.
    /// C: invent.c:count_unpaid()
    pub(crate) fn count_unpaid(&self, head: Option<ObjectId>) -> usize {
        self.object_chain(head)
            .into_iter()
            .map(|object| {
                let o = self.get(object);
                usize::from(o.unpaid) + self.count_unpaid(o.contents)
            })
            .sum()
    }
}

impl Catalog {
    /// Remembers the price quoted for an object of type `kind`, to buy
    /// (`to_buy`) or to sell.
    /// C: shk.c:record_price_quote()
    pub(super) fn record_price_quote(&mut self, kind: ObjectTypeId, price: i64, to_buy: bool) {
        let seen = &mut self.object_types.quoted_prices[kind.index()];
        let range = if to_buy {
            &mut seen.to_buy
        } else {
            &mut seen.to_sell
        };
        *range = Some(range.map_or((price, price), |(low, high)| {
            (low.min(price), high.max(price))
        }));
    }

    /// The prices quoted for objects of type `kind`, if any, to add to its name.
    /// C: shk.c:append_price_quote()
    pub(crate) fn price_quote(&self, kind: ObjectTypeId) -> String {
        let seen = self.object_types.quoted_prices[kind.index()];
        let quotes: Vec<String> = [("buy", seen.to_buy), ("sell", seen.to_sell)]
            .into_iter()
            .filter_map(|(what, range)| {
                let (low, high) = range?;
                Some(if low < high {
                    format!("{what} {low}-{high}")
                } else {
                    format!("{what} {low}")
                })
            })
            .collect();
        if quotes.is_empty() {
            String::new()
        } else {
            format!(" {{{}}}", quotes.join(" "))
        }
    }
}

/// What became of a freed object that might be on a shop's bill.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BillOutcome {
    NotOnBill,
    /// Its entry joined that of the stack it merged into.
    Merged,
    /// It is kept to be paid for.
    Kept,
}

/// Which price of an unpaid object is asked for.
/// C: COST_NOCONTENTS, COST_CONTENTS, COST_SINGLEOBJ
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UnpaidPrice {
    /// C: COST_NOCONTENTS
    Stack,
    /// C: COST_CONTENTS
    WithContents,
    /// C: COST_SINGLEOBJ
    One,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::{Monster, MonsterExtensions, ShopkeeperInfo};
    use crate::object::{Object, ObjectExtensions};
    use nethack_data::tables::OBJECTS;
    use nethack_data::tables::ids::ART_EXCALIBUR;

    fn put(
        objects: &mut ObjectStore,
        kind: ObjectTypeId,
        change: impl FnOnce(&mut Object),
    ) -> ObjectId {
        let mut object = Object {
            id: objects.len() as u32 + 1,
            kind,
            class: OBJECTS[kind.index()].class,
            quantity: 1,
            corpse_species: i32::from(NON_PM.0),
            ..Object::default()
        };
        change(&mut object);
        objects.insert(object)
    }

    /// A shopkeeper with `bill` as (object id, price, quantity).
    fn shopkeeper(monsters: &mut MonsterStore, bill: &[(u32, i64, i64)]) -> MonsterId {
        let mut shop = ShopkeeperInfo::default();
        for (entry, &(object_id, price, quantity)) in shop.bill.iter_mut().zip(bill) {
            *entry = BillEntry {
                object_id,
                used_up: false,
                price,
                quantity,
            };
        }
        shop.bill_count = bill.len() as i32;
        monsters.insert(Monster {
            id: 1,
            is_shopkeeper: true,
            extensions: Some(Box::new(MonsterExtensions {
                shopkeeper: Some(shop),
                ..MonsterExtensions::default()
            })),
            ..Monster::default()
        })
    }

    /// C's corpsenm_price_adj() in shk.c: a tin, egg or corpse costs more
    /// by the monster's level (and a corpse's nutrition), times one plus
    /// what the intrinsics it may give are worth, and 50 for a unique one.
    #[test]
    fn food_from_monsters_costs_more_for_their_powers() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        for (kind, monster, price) in [
            // Level 0, 20 nutrition, no powers.
            (CORPSE, PM_NEWT, 2),
            (TIN, PM_NEWT, 1),
            (EGG, PM_NEWT, 1),
            // Level 2, 10 nutrition, telepathy (5).
            (CORPSE, PM_FLOATING_EYE, 18),
            (TIN, PM_FLOATING_EYE, 12),
            // Level 6, 200 nutrition, poison (2), teleport (2) and control (3).
            (CORPSE, PM_TENGU, 128),
            // Level 5, 40 nutrition, stoning (3).
            (CORPSE, PM_LIZARD, 36),
            // Level 20, 400 nutrition, poison and stoning, unique.
            (CORPSE, PM_MEDUSA, 2856),
            // Resists much but conveys nothing; 0 nutrition counts as 1.
            (CORPSE, PM_WRAITH, 11),
            (CORPSE, NON_PM, 0),
        ] {
            let object = put(&mut objects, kind, |o| {
                o.corpse_species = i32::from(monster.0)
            });
            assert_eq!(
                objects.species_price(&catalog, object),
                price,
                "{kind:?} of {monster:?}"
            );
        }
        let sword = put(&mut objects, LONG_SWORD, |o| {
            o.corpse_species = i32::from(PM_MEDUSA.0)
        });
        assert_eq!(objects.species_price(&catalog, sword), 0);
    }

    /// C's arti_cost() in artifact.c: an ordinary object's type cost, or
    /// the artifact's own cost.
    #[test]
    fn an_artifact_costs_its_own_price() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let sword = put(&mut objects, LONG_SWORD, |_| {});
        let excalibur = put(&mut objects, LONG_SWORD, |o| {
            o.artifact = ART_EXCALIBUR.0 as i8
        });
        let dagger = put(&mut objects, DAGGER, |_| {});
        assert_eq!(objects.artifact_value(&catalog, sword), 15);
        assert_eq!(objects.artifact_value(&catalog, excalibur), 4000);
        assert_eq!(objects.artifact_value(&catalog, dagger), 4);
    }

    /// C's get_pricing_units() in shk.c: a stack is paid by count, a glob
    /// by its weight in units of its type's weight, rounded up.
    #[test]
    fn a_glob_is_priced_by_weight() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let arrows = put(&mut objects, ARROW, |o| o.quantity = 17);
        assert_eq!(objects.pricing_units(&catalog, arrows), 17);
        // A glob of gray ooze weighs 20 a unit.
        for (weight, units) in [(1, 1), (20, 1), (21, 2), (37, 2), (41, 3), (0, 0)] {
            let glob = put(&mut objects, GLOB_OF_GRAY_OOZE, |o| {
                o.globby = true;
                o.weight = weight;
                o.quantity = 5;
            });
            assert_eq!(
                objects.pricing_units(&catalog, glob),
                units,
                "weight {weight}"
            );
        }
    }

    /// C's addupbill() and onbill() in shk.c: the bill's total is price
    /// times quantity over its entries; entries past the count are not on it.
    #[test]
    fn a_bill_adds_up_its_entries() {
        let mut monsters = MonsterStore::default();
        let shopkeeper = shopkeeper(&mut monsters, &[(5, 10, 3), (9, 7, 1), (2, 0, 4)]);
        assert_eq!(monsters.bill_total(shopkeeper), 37);
        assert_eq!(monsters.bill_index(ObjectId(5), shopkeeper), Some(0));
        assert_eq!(monsters.bill_index(ObjectId(2), shopkeeper), Some(2));
        assert_eq!(monsters.bill_index(ObjectId(4), shopkeeper), None);
        monsters.shop_of_mut(shopkeeper).bill_count = 1;
        assert_eq!(monsters.bill_total(shopkeeper), 30);
        assert_eq!(monsters.bill_index(ObjectId(9), shopkeeper), None);
        monsters.shop_of_mut(shopkeeper).bill_count = 0;
        assert_eq!(monsters.bill_total(shopkeeper), 0);
    }

    /// C's count_unpaid() in invent.c and is_unpaid() in shk.c: unpaid
    /// things are counted down into containers, and a container is unpaid
    /// when it or anything in it is.
    #[test]
    fn unpaid_things_are_counted_inside_containers() {
        let mut objects = ObjectStore::default();
        let sack = put(&mut objects, SACK, |_| {});
        let box_ = put(&mut objects, LARGE_BOX, |o| o.unpaid = true);
        let gem = put(&mut objects, RUBY, |o| o.unpaid = true);
        let rock = put(&mut objects, ROCK, |_| {});
        let dagger = put(&mut objects, DAGGER, |o| o.unpaid = true);
        // sack holds the box, which holds the gem and the rock.
        objects.get_mut(sack).contents = Some(box_);
        objects.get_mut(box_).contents = Some(gem);
        objects.get_mut(gem).next = Some(rock);
        assert_eq!(objects.count_unpaid(Some(sack)), 2);
        objects.get_mut(sack).next = Some(dagger);
        assert_eq!(objects.count_unpaid(Some(sack)), 3);
        assert_eq!(objects.count_unpaid(None), 0);
        assert!(objects.is_unpaid(sack));
        assert!(objects.is_unpaid(box_));
        assert!(!objects.is_unpaid(rock));
        objects.get_mut(gem).unpaid = false;
        assert!(objects.is_unpaid(sack));
        objects.get_mut(box_).unpaid = false;
        assert!(!objects.is_unpaid(sack));
    }

    /// C's sub_one_frombill() in shk.c: when part of a billed stack was
    /// used up, the rest is billed as a struct copy of the stack, with no
    /// extensions, the next id as next_ident() gives it (not one chosen for
    /// the same price) and the stack's lit flag kept. It reads the game's
    /// id counter, random numbers, objects and shopkeepers, so it needs a
    /// whole `Game`.
    #[test]
    fn the_used_up_part_of_a_stack_is_billed_as_a_plain_copy() {
        let mut game = Game::new(1, 1);
        let stack = put(&mut game.objects, WAX_CANDLE, |o| {
            o.id = 8; // 8 % 4 == 0: the price adjustment of an unknown candle
            o.quantity = 2;
            o.unpaid = true;
            o.lit = true;
            o.location = OBJ_INVENT;
            o.extensions = Some(Box::new(ObjectExtensions {
                name: Some("Bright".to_owned()),
                ..ObjectExtensions::default()
            }));
        });
        let shopkeeper = shopkeeper(&mut game.monsters, &[(8, 20, 5)]);
        // 401 % 4 != 0, so a price-keeping id would be 404.
        game.context.action.next_id = 401;
        game.take_one_off_bill(stack, shopkeeper);
        assert!(!game.objects.get(stack).unpaid);
        let entry = &game.monsters.shop_of(shopkeeper).bill[0];
        assert_eq!(
            (entry.object_id, entry.quantity, entry.used_up),
            (401, 3, true)
        );
        assert!([402, 403].contains(&game.context.action.next_id));
        let used = game.objects.get(ObjectId(401));
        assert_eq!(game.off_level_lists.bill_objects, Some(ObjectId(401)));
        assert_eq!(
            (used.quantity, used.weight, used.location),
            (3, 0, OBJ_ONBILL)
        );
        assert!(used.lit);
        assert!(used.extensions.is_none());
    }

    /// C's record_price_quote() and append_price_quote() in shk.c: the
    /// lowest and highest prices quoted to buy and to sell, a range only
    /// when they differ, and nothing before any quote.
    #[test]
    fn quoted_prices_show_as_ranges() {
        let mut catalog = Catalog::default();
        assert_eq!(catalog.price_quote(DAGGER), "");
        catalog.record_price_quote(DAGGER, 5, false);
        assert_eq!(catalog.price_quote(DAGGER), " {sell 5}");
        catalog.record_price_quote(DAGGER, 3, false);
        catalog.record_price_quote(DAGGER, 4, false);
        assert_eq!(catalog.price_quote(DAGGER), " {sell 3-5}");
        catalog.record_price_quote(DAGGER, 6, true);
        assert_eq!(catalog.price_quote(DAGGER), " {buy 6 sell 3-5}");
        catalog.record_price_quote(DAGGER, 8, true);
        assert_eq!(catalog.price_quote(DAGGER), " {buy 6-8 sell 3-5}");
        catalog.record_price_quote(LONG_SWORD, 20, true);
        assert_eq!(catalog.price_quote(LONG_SWORD), " {buy 20}");
        assert_eq!(catalog.price_quote(ARROW), "");
    }
}

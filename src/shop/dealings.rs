// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from shk.c, invent.c and mkobj.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Dealing with a shopkeeper: paying, selling, asking for prices, chatting,
//! and what becomes of the hero's things when they die in debt.
//!
//! C: shk.c

use crate::command::CommandResult;
use crate::dungeon::level::RoomKind;
use crate::dungeon::level::Terrain;
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::Options;
use crate::game::{Context, Game, MonsterId, ObjectId};
use crate::interface::window::{TextAttribute, WindowKind};
use crate::monster::body_parts::{ARM, HEAD};
use crate::monster::names::{Article, NameSuppression};
use crate::monster::{BILLSZ, BillState, MonsterStore};
use crate::object::creation::is_candle;
use crate::object::inventory::class_heading_text;
use crate::object::names::grammar::possessive;
use crate::object::{OBJ_CONTAINED, OBJ_ONBILL, ObjectStore};
use crate::shop::goods::UnpaidPrice;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// How the hero comes to part with something in a shop.
/// C: gs.sell_how
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SellMode {
    /// By accident, or otherwise without wanting to be asked.
    /// C: SELL_NORMAL
    #[default]
    Normal,
    /// C: SELL_DELIBERATE
    Deliberate,
    /// C: SELL_DONTSELL
    DontSell,
}

/// The standing answers to a shopkeeper's offers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Selling {
    /// C: gs.sell_how
    pub(crate) mode: SellMode,
    /// The answer to every further offer, or 0.
    /// C: gs.sell_response
    pub(crate) response: u8,
    /// C: ga.auto_credit
    pub(crate) takes_credit: bool,
}

impl Default for Selling {
    /// What the hero drops without meaning to is sold without asking.
    fn default() -> Self {
        Self {
            mode: SellMode::default(),
            response: b'a',
            takes_credit: false,
        }
    }
}

/// What became of an entry of a shop's bill.
/// C: enum billitem_status
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum ItemStatus {
    FullyUsedUp,
    PartlyUsedUp,
    PartlyIntact,
    FullyIntact,
    KnownContainer,
    UndisclosedContainer,
}

/// A line of an itemized bill.
/// C: struct sortbill_item
#[derive(Clone, Copy, Debug)]
struct BillLine {
    object: ObjectId,
    /// For all of it.
    cost: i64,
    quantity: i64,
    /// Where it is on the shopkeeper's bill; `None` for the hero's own
    /// container.
    /// C: bidx
    index: Option<usize>,
    status: ItemStatus,
    /// C: queuedpay
    chosen: bool,
}

/// How buying something went.
/// C: PAY_BUY, PAY_CANT, PAY_SKIP, PAY_BROKE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Payment {
    Bought,
    TooPoor,
    Skipped,
    Broke,
}

fn plural_s(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

impl Game {
    /// The hero gives `amount` of gold to `monster`.
    /// C: shk.c:money2mon()
    pub(crate) fn pay_monster(&mut self, monster: MonsterId, amount: i64) {
        let Some(mut gold) = self
            .objects
            .gold_in(self.hero_extras.inventory)
            .filter(|&gold| self.objects.get(gold).quantity >= amount)
        else {
            self.impossible("Paying without enough gold?");
            return;
        };
        if self.objects.get(gold).quantity > amount {
            gold = self.split_object(gold, amount);
        } else if !self.objects.get(gold).worn_mask.is_empty() {
            self.remove_worn_item(gold); // Quiver.
        }
        self.remove_from_inventory(gold);
        self.add_to_monster_inventory(monster, gold);
        self.display.state.update_status = true;
    }

    /// `monster` gives the hero `amount` of gold.
    /// C: shk.c:money2u()
    pub(crate) fn paid_by_monster(&mut self, monster: MonsterId, amount: i64) {
        let head = self.monsters.get(monster).inventory;
        let Some(mut gold) = self
            .objects
            .gold_in(head)
            .filter(|&gold| self.objects.get(gold).quantity >= amount)
        else {
            self.impossible("a monster paying without enough gold?");
            return;
        };
        if self.objects.get(gold).quantity > amount {
            gold = self.split_object(gold, amount);
        }
        self.extract_object(gold);
        if self.merge_choice(gold).is_none()
            && self.hero_extras.inventory_count(&self.objects, false) >= 52
        {
            self.you("have no room for the gold!");
            self.drop_free(gold, false);
        } else {
            self.add_to_inventory(gold);
            self.display.state.update_status = true;
        }
    }

    /// The hero pays `shopkeeper` `amount`, with credit first, or is paid if it
    /// is negative.
    /// C: shk.c:pay()
    fn pay_shopkeeper(&mut self, amount: i64, shopkeeper: MonsterId) {
        let robbed = self.monsters.shop_of(shopkeeper).robbed;
        let balance = if amount <= 0 {
            amount
        } else {
            self.use_credit(amount, shopkeeper)
        };
        if balance > 0 {
            self.pay_monster(shopkeeper, balance);
        } else if balance < 0 {
            self.paid_by_monster(shopkeeper, -balance);
        }
        self.display.state.update_status = true;
        if robbed != 0 {
            self.monsters.shop_of_mut(shopkeeper).robbed = (robbed - amount).max(0);
        }
    }

    /// Says how the hero's account with `shopkeeper` changed since `before`.
    /// C: shk.c:credit_report()
    pub(crate) fn report_credit_change(&mut self, shopkeeper: MonsterId, before: [i64; 3]) {
        let now = self.monsters.credit_snapshot(shopkeeper);
        let (what, amount) = if now[0] < before[0] {
            ("credit has been reduced", before[0] - now[0])
        } else if now[1] > before[1] {
            ("debt has increased", now[1] - before[1])
        } else if now[2] > before[2] {
            ("debt has increased", now[2] - before[2])
        } else {
            return;
        };
        let zorkmids = self.hero.currency(&mut self.rng, amount);
        self.your(&format!("{what} by {amount} {zorkmids}."));
    }

    /// Says what the hero owes shopkeepers, or they owe the hero.
    /// C: shk.c:shopper_financial_report()
    /// C: shk.c:shop_debt()
    pub(crate) fn report_shop_finances(&mut self) {
        let hero = self.hero.position;
        let room = self.level.shop_room_inside(hero);
        let mut here = self.shopkeeper_of(room);
        let debt = |g: &Game, s: MonsterId| g.monsters.bill_total(s) + g.monsters.shop_of(s).debit;
        if let Some(shopkeeper) = here
            && self.monsters.shop_of(shopkeeper).credit == 0
            && debt(self, shopkeeper) == 0
        {
            self.you("have no credit or debt in here.");
            here = None; // Skip first pass.
        }
        // Pass 0: report for the shop we're currently in, if any;
        // pass 1: report for all other shops on this level.
        for pass in usize::from(here.is_none())..=1 {
            for shopkeeper in self.monsters.shopkeepers(&self.level, false) {
                let is_here = Some(shopkeeper) == here;
                if is_here != (pass == 0) {
                    continue;
                }
                let credit = self.monsters.shop_of(shopkeeper).credit;
                if credit != 0 {
                    let (zorkmids, name) = self.in_call_order(
                        |g| g.hero.currency(&mut g.rng, credit),
                        |g| g.shopkeeper_name(shopkeeper),
                    );
                    let whose = possessive(&name);
                    let kind = self.monsters.shop_kind_name(shopkeeper);
                    self.you(&format!(
                        "have {credit} {zorkmids} credit at {whose} {kind}."
                    ));
                } else if is_here {
                    self.you("have no credit in here.");
                }
                let owed = debt(self, shopkeeper);
                if owed != 0 {
                    let (name, zorkmids) = self.in_call_order(
                        |g| g.shopkeeper_name(shopkeeper),
                        |g| g.hero.currency(&mut g.rng, owed),
                    );
                    self.you(&format!("owe {name} {owed} {zorkmids}."));
                } else if is_here {
                    self.you("don't owe any gold here.");
                }
            }
        }
    }

    /// Lists what is on `shopkeeper`'s bill, to pay for: the used up things
    /// first, then by price.
    /// C: shk.c:make_itemized_bill()
    /// C: shk.c:sortbill_cmp()
    fn itemized_bill(&mut self, shopkeeper: MonsterId) -> Vec<BillLine> {
        let mut lines: Vec<BillLine> = Vec::new();
        for i in 0..self.monsters.shop_of(shopkeeper).bill_count as usize {
            let entry = self.monsters.shop_of(shopkeeper).bill[i];
            let Some(item) = self.objects.billed_object(entry.object_id) else {
                self.impossible(&format!(
                    "Can't find shop bill entry for #{}",
                    entry.object_id
                ));
                continue;
            };
            let o = self.objects.get(item);
            let (quantity, on_bill) = (o.quantity, o.location == OBJ_ONBILL);
            if quantity == 0 || on_bill {
                self.objects.get_mut(item).quantity = entry.quantity;
                self.monsters.shop_of_mut(shopkeeper).bill[i].used_up = true;
            } else if quantity < entry.quantity {
                // Partly used up; will be listed as two entries.
                let used = entry.quantity - quantity;
                lines.push(BillLine {
                    object: item,
                    cost: entry.price * used,
                    quantity: used,
                    index: Some(i),
                    status: ItemStatus::PartlyUsedUp,
                    chosen: false,
                });
            }
            let o = self.objects.get(item);
            let mut line = BillLine {
                object: item,
                cost: entry.price * entry.quantity,
                quantity: entry.quantity,
                index: Some(i),
                status: ItemStatus::FullyUsedUp,
                chosen: false,
            };
            if o.location == OBJ_ONBILL {
                // Completely used up.
            } else if o.location == OBJ_CONTAINED || o.contents.is_some() {
                // When the top container holds several unpaid things, it is
                // listed once.
                let mut top = item;
                let mut known = true;
                while self.objects.get(top).location == OBJ_CONTAINED {
                    top = self
                        .objects
                        .get(top)
                        .container
                        .expect("a contained object has its container");
                    known &= self.objects.get(top).contents_known;
                }
                let container = if known {
                    ItemStatus::KnownContainer
                } else {
                    ItemStatus::UndisclosedContainer
                };
                if let Some(listed) = lines.iter_mut().find(|l| l.object == top) {
                    if listed.status == ItemStatus::FullyIntact {
                        listed.status = container;
                    }
                    continue;
                }
                line.object = top;
                line.quantity = 1;
                line.cost = self.unpaid_price(top, UnpaidPrice::WithContents);
                if !self.objects.get(top).unpaid {
                    line.index = None;
                }
                line.status = if top == item {
                    ItemStatus::FullyIntact
                } else {
                    container
                };
            } else {
                line.quantity = o.quantity;
                line.cost = entry.price * o.quantity;
                line.status = if o.quantity < entry.quantity {
                    ItemStatus::PartlyIntact
                } else {
                    ItemStatus::FullyIntact
                };
            }
            lines.push(line);
        }
        // No two lines are equal, so the order is settled.
        lines.sort_by_key(|l| {
            (
                l.status > ItemStatus::PartlyUsedUp,
                -l.cost,
                l.index.map_or(-1, |i| i as i32),
            )
        });
        lines
    }

    /// Asks which lines of the bill to pay: whether any was chosen.
    /// C: shk.c:menu_pick_pay_items()
    fn choose_bill_lines(&mut self, lines: &mut [BillLine]) -> bool {
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(
            window,
            crate::interface::window_helpers::MENU_BEHAVE_STANDARD,
        );
        let width = lines
            .iter()
            .map(|l| l.cost)
            .max()
            .unwrap_or(0)
            .to_string()
            .len();
        let used = |l: &BillLine| l.status <= ItemStatus::PartlyUsedUp;
        let mut rows: Vec<Option<usize>> = Vec::new();
        if used(&lines[0]) {
            let s = if lines.get(1).is_some_and(used) {
                "s"
            } else {
                ""
            };
            self.add_menu_heading(window, &format!("Used up item{s}:"));
            rows.push(None);
        }
        for i in 0..lines.len() {
            if i > 0 && used(&lines[i - 1]) && !used(&lines[i]) {
                let s = if i < lines.len() - 1 { "s" } else { "" };
                self.add_menu_heading(window, &format!("Unpaid item{s}:"));
                rows.push(None);
            }
            let line = lines[i];
            // Update quantity for paydoname().
            let quantity = std::mem::replace(
                &mut self.objects.get_mut(line.object).quantity,
                line.quantity,
            );
            let name = self.billed_object_name(line.object);
            self.objects.get_mut(line.object).quantity = quantity;
            let text = format!("{:>width$} Zm, {name}", line.cost);
            let glyph = self.object_to_glyph(line.object);
            self.add_menu(
                window,
                glyph,
                0,
                0,
                TextAttribute::NONE.0,
                crate::interface::window_helpers::NO_COLOR,
                &text,
                crate::interface::window_helpers::MENU_ITEMFLAGS_NONE,
                true,
            );
            rows.push(Some(i));
        }
        self.window.end_menu(window, Some("Pay for which items?"));
        let picks = self.select_menu(window, crate::interface::window_helpers::PICK_ANY);
        self.destroy_window(window);
        let picks = picks.unwrap_or_default();
        for pick in &picks {
            if let Some(i) = rows[pick.line] {
                lines[i].chosen = true;
            }
        }
        !picks.is_empty()
    }

    /// The `p` command: the hero pays their bill.
    /// C: shk.c:dopay()
    pub(crate) fn pay_command(&mut self) -> CommandResult {
        self.context.multi_turn = 0;
        // Find how many shk's there are, how many are in sight, and are you in
        // a shop room with one.
        let mut next_to_hero: Option<MonsterId> = None;
        let mut resident = None;
        let (mut near, mut seen) = (0, 0);
        let all = self.monsters.shopkeepers(&self.level, false);
        for &shopkeeper in &all {
            if self
                .monsters
                .monster_distance_to_hero(&self.hero, shopkeeper)
                <= 2
            {
                // Next to an irate shopkeeper? Prioritize that.
                if next_to_hero.is_some_and(|s| self.monsters.is_angry(s)) {
                    continue;
                }
                near += 1;
                next_to_hero = Some(shopkeeper);
            }
            if self.can_spot_monster(shopkeeper) {
                seen += 1;
            }
            if self.in_own_shop(shopkeeper)
                && self.hero.shops[0] == self.monsters.shop_of(shopkeeper).shop_room as u8
            {
                resident = Some(shopkeeper);
            }
        }
        if near == 1
            && let Some(shopkeeper) = next_to_hero
        {
            return self.pay_to(shopkeeper, resident);
        }
        if (all.is_empty() && (!self.hero.blind() || self.hero.blind_telepathy()))
            || (!self.hero.blind() && seen == 0)
        {
            self.print_message("There appears to be no shopkeeper here to receive your payment.");
            return CommandResult::OK;
        }
        if seen == 0 {
            self.you_cant("see...");
            return CommandResult::OK;
        }
        // The usual case. Allow paying at a distance when inside a tended
        // shop. Should we change that?
        if all.len() == 1
            && let Some(shopkeeper) = resident
        {
            return self.pay_to(shopkeeper, resident);
        }
        if seen == 1 {
            let shopkeeper = all
                .into_iter()
                .find(|&s| self.can_spot_monster(s))
                .expect("seen counted one of them that the hero can spot");
            if Some(shopkeeper) != resident
                && self
                    .monsters
                    .monster_distance_to_hero(&self.hero, shopkeeper)
                    > 2
            {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!(
                    "{name} is not near enough to receive your payment."
                ));
                return CommandResult::OK;
            }
            return self.pay_to(shopkeeper, resident);
        }
        self.print_message("Pay whom?");
        let mut at = self.hero.position;
        if self.get_position(&mut at, true, Some("the creature you want to pay")) < 0 {
            return CommandResult::CANCEL; // Player pressed ESC.
        }
        if at.x < 0 {
            self.print_message("Try again...");
            return CommandResult::OK;
        }
        if self.hero.is_at(at.x, at.y) {
            self.you("are generous to yourself.");
            return CommandResult::OK;
        }
        let monster = self.level.monster_at_position(at.x, at.y);
        if !self.display.vision.can_see_location(at.x, at.y)
            && monster.is_none_or(|m| !self.can_spot_monster(m))
        {
            let sense = if self.hero.blind() { "sense" } else { "see" };
            self.you(&format!("can't {sense} anyone there."));
            return CommandResult::OK;
        }
        let Some(monster) = monster else {
            self.print_message("There is no one there to receive your payment.");
            return CommandResult::OK;
        };
        if !self.monsters.get(monster).is_shopkeeper {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} is not interested in your payment."));
            return CommandResult::OK;
        }
        if Some(monster) != resident
            && self.monsters.monster_distance_to_hero(&self.hero, monster) > 2
        {
            let name = self.shopkeeper_name_upper(monster);
            self.print_message(&format!("{name} is too far to receive your payment."));
            return CommandResult::OK;
        }
        self.pay_to(monster, resident)
    }

    /// C: shk.c:dopay()
    fn pay_to(&mut self, shopkeeper: MonsterId, resident: Option<MonsterId>) -> CommandResult {
        let shop = self.monsters.shop_of(shopkeeper);
        let (robbed, bill_count, debit) = (shop.robbed, shop.bill_count, shop.debit);
        // Wake sleeping shk when someone who owes money offers payment.
        if robbed != 0 || bill_count != 0 || debit != 0 {
            self.rouse_shopkeeper(shopkeeper, true);
        }
        if self.monsters.get(shopkeeper).is_helpless() {
            // Still asleep/paralyzed. Both arguments may draw, in the C
            // compiler's order (UB-022): bug-compatible per lane.
            let (name, naps) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                let naps = self.rng.below(2) != 0;
                (self.shopkeeper_name_upper(shopkeeper), naps)
            } else {
                let name = self.shopkeeper_name_upper(shopkeeper);
                (name, self.rng.below(2) != 0)
            };
            let how = if naps {
                "seems to be napping"
            } else {
                "doesn't respond"
            };
            self.print_message(&format!("{name} {how}."));
            return CommandResult::OK;
        }
        let stashed_gold = self.hero_extras.hidden_gold(&self.objects, true) > 0;
        if Some(shopkeeper) != resident && !self.monsters.is_angry(shopkeeper) {
            self.pay_off_robbery(shopkeeper, robbed, stashed_gold);
            return CommandResult::TIME;
        }
        // Shopkeeper is angry, or it is the resident's.
        if bill_count == 0 && debit == 0 {
            self.pay_without_bill(shopkeeper, robbed, stashed_gold);
            return CommandResult::TIME;
        }
        if Some(shopkeeper) != resident {
            self.impossible("dopay: not to shopkeeper?");
            if resident.is_some() {
                self.settle_bill(resident);
            }
            return CommandResult::OK;
        }
        // Pay debt, if any, first.
        let mut paid = false;
        if debit != 0 {
            if !self.pay_debt(shopkeeper, stashed_gold) {
                return CommandResult::TIME;
            }
            paid = true;
        }
        // Now check items on bill.
        let mut done = true;
        if self.monsters.shop_of(shopkeeper).bill_count != 0 {
            let mut lines = self.itemized_bill(shopkeeper);
            done = self.pay_billed_items(shopkeeper, &mut lines, stashed_gold, &mut paid);
        }
        if done && !self.monsters.is_angry(shopkeeper) && paid {
            let kind = self.monsters.shop_kind_name(shopkeeper);
            let surcharge = self.monsters.shop_of(shopkeeper).surcharge;
            let end = if surcharge { "." } else { "!" };
            if self.hears_shopkeeper(shopkeeper) {
                let whose = possessive(&self.shopkeeper_name(shopkeeper));
                self.verbalize(&format!("Thank you for shopping in {whose} {kind}{end}"));
            } else {
                let how = if surcharge { "" } else { " appreciatively" };
                let (name, his) = self.in_call_order(
                    |g| g.shopkeeper_name_upper(shopkeeper),
                    |g| g.shopkeeper_his(shopkeeper),
                );
                self.print_message(&format!(
                    "{name} nods{how} at you for shopping in {his} {kind}{end}"
                ));
            }
        }
        if paid {
            self.update_inventory();
        }
        self.options.instance_flags.menu_requested = false;
        if paid {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// Pays a calm shopkeeper whose shop the hero isn't in.
    /// C: shk.c:dopay()
    fn pay_off_robbery(&mut self, shopkeeper: MonsterId, robbed: i64, stashed_gold: bool) {
        let money = self.hero_extras.money_count(&self.objects);
        if robbed == 0 {
            let name = self.shopkeeper_name(shopkeeper);
            self.you(&format!("do not owe {name} anything."));
            return;
        } else if money == 0 {
            let seem = if stashed_gold { "seem to " } else { "" };
            self.you(&format!("{seem}have no gold."));
            if stashed_gold {
                self.print_message("But you have some gold stashed away.");
            }
            return;
        }
        if money > robbed {
            let s = plural_s(robbed);
            let (name, he) = self.in_call_order(
                |g| g.shopkeeper_name(shopkeeper),
                |g| g.shopkeeper_he(shopkeeper),
            );
            self.you(&format!(
                "give {name} the {robbed} gold piece{s} {he} asked for."
            ));
            self.pay_shopkeeper(robbed, shopkeeper);
        } else {
            let name = self.shopkeeper_name(shopkeeper);
            let kept = if stashed_gold { " openly kept" } else { "" };
            self.you(&format!("give {name} all your{kept} gold."));
            self.pay_shopkeeper(money, shopkeeper);
            if stashed_gold {
                self.print_message("But you have hidden gold!");
            }
        }
        if money < robbed / 2 || (money < robbed && stashed_gold) {
            let he = self.shopkeeper_he(shopkeeper);
            self.print_message(&format!("Unfortunately, {he} doesn't look satisfied."));
        } else {
            self.pacify_shopkeeper(shopkeeper, false);
        }
    }

    /// Says that the hero has too little gold to interest `shopkeeper`.
    fn report_too_little_gold(&mut self, shopkeeper: MonsterId, money: i64, stashed_gold: bool) {
        if money == 0 {
            let seem = if stashed_gold { " seem to" } else { "" };
            self.print_message(&format!("Moreover, you{seem} have no gold."));
        } else {
            let him = self.shopkeeper_him(shopkeeper);
            self.print_message(&format!(
                "Besides, you don't have enough to interest {him}."
            ));
        }
    }

    /// Pays a shopkeeper with no bill, who may be angry.
    /// C: shk.c:dopay()
    fn pay_without_bill(&mut self, shopkeeper: MonsterId, robbed: i64, stashed_gold: bool) {
        let money = self.hero_extras.money_count(&self.objects);
        if robbed == 0 && !self.monsters.is_angry(shopkeeper) {
            let name = self.shopkeeper_name(shopkeeper);
            self.you(&format!("do not owe {name} anything."));
            if money == 0 {
                self.report_too_little_gold(shopkeeper, money, stashed_gold);
            }
        } else if robbed != 0 {
            let name = self.shopkeeper_name(shopkeeper);
            self.print_message(&format!("{name} is after blood, not gold!"));
            if money < robbed / 2 || (money < robbed && stashed_gold) {
                self.report_too_little_gold(shopkeeper, money, stashed_gold);
                return;
            }
            let his = self.shopkeeper_his(shopkeeper);
            self.print_message(&format!("But since {his} shop has been robbed recently,"));
            let partially = if money < robbed { "partially " } else { "" };
            let (name, his) = self.in_call_order(
                |g| g.shopkeeper_name(shopkeeper),
                |g| g.shopkeeper_his(shopkeeper),
            );
            self.print_message(&format!(
                "you {partially}compensate {name} for {his} losses."
            ));
            self.pay_shopkeeper(money.min(robbed), shopkeeper);
            self.pacify_shopkeeper(shopkeeper, false);
        } else {
            // Shopkeeper is angry, but has not been robbed -- door broken,
            // attacked, etc.
            let name = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{name} is after your hide, not your gold!"));
            if money < 1000 {
                self.report_too_little_gold(shopkeeper, money, stashed_gold);
                return;
            }
            let (name, him) = self.in_call_order(
                |g| {
                    if g.can_spot_monster(shopkeeper) {
                        g.monster_name_with(
                            shopkeeper,
                            Article::The,
                            Some("angry"),
                            NameSuppression::empty(),
                            false,
                        )
                    } else {
                        g.shopkeeper_name(shopkeeper)
                    }
                },
                |g| g.shopkeeper_him(shopkeeper),
            );
            self.you(&format!(
                "try to appease {name} by giving {him} 1000 gold pieces."
            ));
            self.pay_shopkeeper(1000, shopkeeper);
            if self.monsters.shop_of(shopkeeper).customer != self.hero_extras.player_name
                || self.rng.below(3) != 0
            {
                self.pacify_shopkeeper(shopkeeper, false);
            } else {
                let name = self.shopkeeper_name(shopkeeper);
                self.print_message(&format!("But {name} is as angry as ever."));
            }
        }
    }

    /// Pays what the hero owes besides the bill: whether they could.
    /// C: shk.c:dopay()
    fn pay_debt(&mut self, shopkeeper: MonsterId, stashed_gold: bool) -> bool {
        let shop = self.monsters.shop_of(shopkeeper);
        let (debt, loan, credit) = (shop.debit, shop.loan, shop.credit);
        let money = self.hero_extras.money_count(&self.objects);
        let (name, zorkmids) = self.in_call_order(
            |g| g.shopkeeper_name(shopkeeper),
            |g| g.hero.currency(&mut g.rng, debt),
        );
        let what = if loan == 0 {
            "for the use of merchandise."
        } else if loan == debt {
            "you picked up in the store."
        } else {
            "for gold picked up and the use of merchandise."
        };
        self.print_message(&format!("You owe {name} {debt} {zorkmids} {what}"));
        if money + credit < debt {
            let seem = if stashed_gold { " seem to" } else { "" };
            let or = if credit != 0 { " or credit" } else { "" };
            self.print_message(&format!("But you don't{seem} have enough gold{or}."));
            return false;
        }
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.debit = 0;
        shop.loan = 0;
        if credit >= debt {
            shop.credit -= debt;
            self.your("debt is covered by your credit.");
        } else if credit == 0 {
            self.pay_monster(shopkeeper, debt);
            self.you("pay that debt.");
        } else {
            shop.credit = 0;
            self.pay_monster(shopkeeper, debt - credit);
            self.print_message("That debt is partially offset by your credit.");
            self.you("pay the remainder.");
        }
        true
    }

    /// Pays for what is on the bill: whether the shopkeeper should thank the
    /// hero, if they `paid` anything.
    /// C: shk.c:pay_billed_items()
    /// C: shk.c:cheapest_item()
    fn pay_billed_items(
        &mut self,
        shopkeeper: MonsterId,
        lines: &mut [BillLine],
        stashed_gold: bool,
        paid: &mut bool,
    ) -> bool {
        let money = self.hero_extras.money_count(&self.objects);
        let credit = self.monsters.shop_of(shopkeeper).credit;
        if money == 0 && credit == 0 {
            let seem = if stashed_gold { "seem to " } else { "" };
            let left = if *paid { " left" } else { "" };
            self.you(&format!("{seem}have no gold or credit{left}."));
            return true;
        }
        let entry = self.monsters.shop_of(shopkeeper).bill[0];
        let count = self.monsters.shop_of(shopkeeper).bill_count;
        let first = self
            .objects
            .billed_object(entry.object_id)
            .map_or(0, |o| self.objects.get(o).quantity);
        let several = count > 1
            || first < entry.quantity
            || lines[0].status == ItemStatus::UndisclosedContainer;
        let lowest_cost = lines.iter().map(|l| l.cost).min().unwrap_or(0);
        if money + credit < lowest_cost {
            let (any, s) = if several { (" any of", "s") } else { ("", "") };
            let which = if count > 1 {
                "you've picked"
            } else {
                "on your bill"
            };
            self.you(&format!(
                "don't have enough gold to buy{any} the item{s} {which}."
            ));
            if stashed_gold {
                self.print_message("Maybe you have some gold stashed away?");
            }
            return true;
        }
        // The prefix for a menu asks for the other way.
        let traditional = self.flags.menu_style == crate::flags::MENU_TRADITIONAL;
        let mut via_menu = traditional == self.options.instance_flags.menu_requested;
        let mut chosen = false;
        let mut itemize = false;
        loop {
            if via_menu {
                if !self.choose_bill_lines(lines) {
                    return true;
                }
                chosen = true;
                break;
            }
            let answer = if several {
                self.ask_yes_no("Itemized billing?", "ynq m", b'q', true)
            } else {
                b'y'
            };
            match answer {
                b'q' => return true,
                b'm' => via_menu = true,
                _ => {
                    itemize = answer == b'y';
                    break;
                }
            }
        }
        for i in 0..lines.len() {
            if chosen && !lines[i].chosen {
                continue;
            }
            let object = lines[i].object;
            let bought = if lines[i].status >= ItemStatus::KnownContainer {
                match self.buy_container(shopkeeper, i, lines) {
                    ContainerSale::Bought => Payment::Bought,
                    ContainerSale::TooPoor => Payment::TooPoor,
                    ContainerSale::Refused => {
                        let what = self.simple_object_names(object);
                        self.verbalize(&format!(
                            "You need to remove any unpaid items from that {what} and buy them separately."
                        ));
                        Payment::TooPoor
                    }
                }
            } else {
                // A bag on the bill that is not unpaid, which only a damaged
                // file holds, has no bill index; C buys it with the entry
                // before the bill (undefined behaviour). It is skipped.
                let Some(index) = lines[i].index else {
                    continue;
                };
                let used = lines[i].status <= ItemStatus::PartlyUsedUp;
                let bought = self.buy_object(shopkeeper, index, object, used, itemize, false);
                if bought == Payment::Bought {
                    self.update_bill(shopkeeper, Some(i), lines, index, object);
                }
                bought
            };
            match bought {
                Payment::TooPoor => return false,
                Payment::Broke => {
                    *paid = true;
                    return true;
                }
                Payment::Skipped => {}
                Payment::Bought => {
                    *paid = true;
                    if itemize || chosen {
                        self.update_inventory();
                        self.update_status_lines();
                    }
                }
            }
        }
        true
    }

    /// Takes what was bought off the bill; its other `lines` follow.
    /// C: shk.c:update_bill()
    fn update_bill(
        &mut self,
        shopkeeper: MonsterId,
        line: Option<usize>,
        lines: &mut [BillLine],
        index: usize,
        object: ObjectId,
    ) {
        if line.is_some_and(|i| lines[i].status == ItemStatus::PartlyUsedUp) {
            // Remaining item is now intact.
            let quantity = self.objects.get(object).quantity;
            self.monsters.shop_of_mut(shopkeeper).bill[index].quantity = quantity;
            if let Some(l) = lines
                .iter_mut()
                .find(|l| l.object == object && l.status == ItemStatus::PartlyIntact)
            {
                l.status = ItemStatus::FullyIntact;
            }
            return;
        }
        self.objects.get_mut(object).unpaid = false;
        if self.objects.get(object).location == OBJ_ONBILL {
            self.extract_object(object);
            // Not `free_object_tree()`, which would put it on the bill again.
            self.objects.remove(object);
        }
        let shop = self.monsters.shop_of_mut(shopkeeper);
        let last = shop.bill_count as usize - 1;
        shop.bill[index] = shop.bill[last];
        shop.bill_count -= 1;
        for l in lines.iter_mut().filter(|l| l.index == Some(last)) {
            l.index = Some(index);
        }
    }

    /// Buys `object`, entry `index` of the bill; the `used` part of it, or what
    /// is left. Asks first, if `itemize`.
    /// C: shk.c:dopayobj()
    fn buy_object(
        &mut self,
        shopkeeper: MonsterId,
        index: usize,
        object: ObjectId,
        used: bool,
        itemize: bool,
        unseen: bool,
    ) -> Payment {
        let entry = self.monsters.shop_of(shopkeeper).bill[index];
        let o = self.objects.get(object);
        let (unpaid, has_contents, own) = (o.unpaid, o.contents.is_some(), o.quantity);
        if !unpaid
            && !entry.used_up
            && !(has_contents && self.unpaid_price(object, UnpaidPrice::WithContents) != 0)
        {
            self.impossible("Paid object on bill??");
            return Payment::Bought;
        }
        if itemize && self.lacks_funds(shopkeeper, object, 0) {
            return Payment::Broke;
        }
        // We may need to temporarily adjust the object, if part of the
        // original quantity has been used up but part remains unpaid.
        let quantity = if !used {
            own
        } else if entry.quantity > own {
            // Either completely used up (simple), or split needed.
            entry.quantity - own
        } else {
            entry.quantity
        };
        let price = entry.price * quantity;
        self.objects.get_mut(object).quantity = quantity; // To be used by doname().
        self.options.instance_flags.suppress_price += 1; // Affects containers.
        let mut result = Payment::Bought;
        if itemize {
            let zorkmids = self.hero.currency(&mut self.rng, price);
            let end = format!(" for {price} {zorkmids}.  Pay?");
            let (name, fallback): (fn(&mut Game, ObjectId) -> String, _) = if quantity == 1 {
                (Game::full_object_name_capitalized, "that")
            } else {
                (Game::full_object_name, "those")
            };
            let name = self
                .fit_name(object, end.len(), name, Game::a_simple_object_name)
                .unwrap_or_else(|| fallback.to_owned());
            if self.ask_yes_no(&format!("{name}{end}"), "yn", b'n', true) == b'n' {
                result = Payment::Skipped; // Don't want to buy.
            }
        }
        if quantity < entry.quantity && !used {
            // Partly used goods: shk is anxious to get paid for those first.
            self.refuse_partial_purchase(shopkeeper, object, entry.quantity);
            result = Payment::Skipped;
        }
        if result == Payment::Bought && self.lacks_funds(shopkeeper, object, price) {
            result = if itemize {
                Payment::Skipped
            } else {
                Payment::TooPoor
            };
        }
        if result == Payment::Bought {
            self.pay_shopkeeper(price, shopkeeper);
            if !unseen {
                let s = plural_s(price);
                self.shopkeeper_names_object(shopkeeper, object, |what| {
                    if used {
                        format!("paid for {what} at a cost of {price} gold piece{s}.")
                    } else {
                        format!("bought {what} for {price} gold piece{s}.")
                    }
                });
            }
        }
        self.objects.get_mut(object).quantity = own; // Restore original count.
        // Quantity is set to 0 for used up objects on the bill; they're freed.
        self.options.instance_flags.suppress_price -= 1;
        result
    }

    /// Buys the container on line `line` of the bill with all in it.
    /// C: shk.c:buy_container()
    fn buy_container(
        &mut self,
        shopkeeper: MonsterId,
        line: usize,
        lines: &mut [BillLine],
    ) -> ContainerSale {
        let container = lines[line].object;
        let own_price = self.objects.get(container).unpaid;
        let total = lines[line].cost;
        if self.lacks_funds(shopkeeper, container, 0)
            || self.lacks_funds(shopkeeper, container, total)
        {
            return ContainerSale::TooPoor;
        }
        // Collect what is in it first, since the bill changes as it is paid.
        let mut items = Vec::new();
        for i in 0..self.monsters.shop_of(shopkeeper).bill_count as usize {
            let entry = self.monsters.shop_of(shopkeeper).bill[i];
            let Some(object) = self.objects.billed_object(entry.object_id) else {
                self.impossible(&format!(
                    "Can't find contained item on shop bill (#{}).",
                    entry.object_id
                ));
                return ContainerSale::Refused;
            };
            let mut top = object;
            while self.objects.get(top).location == OBJ_CONTAINED {
                top = self
                    .objects
                    .get(top)
                    .container
                    .expect("a contained object has its container");
            }
            if top != container {
                continue;
            }
            if self.objects.get(object).quantity < entry.quantity {
                self.refuse_partial_purchase(shopkeeper, object, entry.quantity);
                return ContainerSale::TooPoor;
            }
            if object != container {
                items.push(object);
            }
        }
        // The container itself comes last.
        if own_price {
            items.push(container);
        }
        let mut bought = 0;
        for object in items {
            let Some(index) = self.monsters.bill_index(object, shopkeeper) else {
                self.impossible("Buying contents: an item disappeared from bill.");
                return ContainerSale::Refused;
            };
            let entry = self.monsters.shop_of(shopkeeper).bill[index];
            if self.buy_object(shopkeeper, index, object, false, false, true) != Payment::Bought {
                self.impossible("Buying contents failed unexpectedly.");
                continue;
            }
            lines[line].cost -= entry.price * entry.quantity;
            let which = (object == container).then_some(line);
            self.update_bill(shopkeeper, which, lines, index, object);
            bought += 1;
        }
        if bought == 0 {
            return ContainerSale::Refused;
        }
        // Unpaid and no_charge together make it "a container".
        let o = self.objects.get_mut(container);
        if own_price {
            o.unpaid = true;
            o.no_charge = true;
        }
        let s = plural_s(total);
        self.shopkeeper_names_object(shopkeeper, container, |what| {
            format!("bought {what} for {total} gold piece{s}.")
        });
        let o = self.objects.get_mut(container);
        o.unpaid = false;
        o.no_charge = false;
        ContainerSale::Bought
    }

    /// The hero must first pay for what they used up of `object`, `billed` of
    /// which they took.
    /// C: shk.c:reject_purchase()
    fn refuse_partial_purchase(&mut self, shopkeeper: MonsterId, object: ObjectId, billed: i64) {
        let o = self.objects.get(object);
        let (intact, container) = (
            o.quantity,
            o.container.filter(|_| o.location == OBJ_CONTAINED),
        );
        self.objects.get_mut(object).quantity = billed - intact;
        let angry = self.monsters.is_angry(shopkeeper);
        if self.hears_shopkeeper(shopkeeper) {
            let which = if let Some(container) = container {
                let what = self.the_simple_object_name(container);
                format!("the one{} in {what}", plural_s(intact))
            } else if intact > 1 {
                "these".to_owned()
            } else {
                "this one".to_owned()
            };
            let pay = if angry { "Pay" } else { "Please pay" };
            let what = self.simple_object_names(object);
            self.verbalize(&format!(
                "{pay} for the other {what} before buying {which}."
            ));
        } else {
            let name = self.shopkeeper_name_upper(shopkeeper);
            let angrily = if angry { "angrily " } else { "" };
            let how = if self
                .monsters
                .monster_type_of(&self.catalog, shopkeeper)
                .has_no_limbs()
            {
                "motions to"
            } else {
                "points out"
            };
            let what = self.simple_object_names(object);
            self.print_message(&format!(
                "{name} {angrily}{how} your bill for the other {what} first."
            ));
        }
        self.objects.get_mut(object).quantity = intact;
    }

    /// Whether the hero has too little to pay `cost` for `item`, or (0)
    /// nothing at all; says so.
    /// C: shk.c:insufficient_funds()
    fn lacks_funds(&mut self, shopkeeper: MonsterId, item: ObjectId, cost: i64) -> bool {
        let money = self.hero_extras.money_count(&self.objects);
        let credit = self.monsters.shop_of(shopkeeper).credit;
        if cost == 0 && money + credit == 0 {
            let seem = if self.hero_extras.hidden_gold(&self.objects, true) > 0 {
                "seem to "
            } else {
                ""
            };
            self.you(&format!("{seem}have no gold or credit left."));
            return true;
        }
        if cost != 0 && money + credit < cost {
            let seem = if self.hero_extras.hidden_gold(&self.objects, true) > 0 {
                " seem to"
            } else {
                ""
            };
            let or = if credit > 0 { " or credit" } else { "" };
            let what = self.billed_object_name(item);
            self.you(&format!(
                "don't{seem} have gold{or} enough to pay for {what}."
            ));
            return true;
        }
        false
    }

    /// The dead hero's shop debts: whether a shopkeeper takes all they have.
    /// `escaped` heroes get away with it; `quit` ones are not mourned.
    /// C: shk.c:paybill()
    pub(crate) fn settle_debts_at_death(&mut self, escaped: bool, quit: bool) -> bool {
        if escaped {
            return false;
        }
        self.context.loop_state.repossessor = None;
        // First, the shopkeeper who'll get the possessions: the resident, one
        // owed money, one angry, or one of this level.
        let (mut resident, mut creditor, mut hostile, mut local) = (None, None, None, None);
        for shopkeeper in self.monsters.shopkeepers(&self.level, false) {
            let shop = self.monsters.shop_of(shopkeeper);
            let here = shop.shop_level == self.hero.level;
            let owed = shop.bill_count != 0 || shop.debit != 0 || shop.robbed != 0;
            if here && self.hero.shop_rooms().contains(&(shop.shop_room as u8)) {
                // Inside this shk's shop [there might be multiple resident
                // shks if hero is in a shared wall].
                if resident.is_none() || owed {
                    resident = Some(shopkeeper);
                }
            } else if owed {
                creditor = creditor.or(Some(shopkeeper));
            } else if shop.following || self.monsters.is_angry(shopkeeper) {
                hostile = hostile.or(Some(shopkeeper));
            } else if here {
                local = local.or(Some(shopkeeper));
            }
        }
        // Give highest priority shopkeeper first crack.
        let first = resident.or(creditor).or(hostile).or(local);
        let mut taken = false;
        let mut count = 0;
        if let Some(shopkeeper) = first {
            count = 1;
            taken = self.shopkeeper_inherits(shopkeeper, count, quit);
        }
        // Now handle the rest.
        for shopkeeper in self.monsters.shopkeepers(&self.level, false) {
            let here = self.monsters.shop_of(shopkeeper).shop_level == self.hero.level;
            if Some(shopkeeper) != first {
                count += 1;
                taken |= self.shopkeeper_inherits(shopkeeper, count, quit);
            }
            // For bones: we don't want a shopless shk around.
            if !here {
                self.remove_monster(shopkeeper);
            }
        }
        taken
    }

    /// C: shk.c:inherits()
    fn shopkeeper_inherits(&mut self, shopkeeper: MonsterId, count: usize, quit: bool) -> bool {
        let shop = self.monsters.shop_of(shopkeeper);
        let room = shop.shop_room as u8;
        let (bill_count, debit, robbed) = (shop.bill_count, shop.debit, shop.robbed);
        let in_shop = self.hero.shop_rooms().contains(&room);
        let m = self.monsters.get_mut(shopkeeper);
        m.invisible = false;
        m.permanently_invisible = false;
        let helpless = m.is_helpless();
        let (x, y) = (m.position.x, m.position.y);
        let angry = self.monsters.is_angry(shopkeeper);
        let in_his_shop = self.in_own_shop(shopkeeper);
        let mut taken = false;
        let quiet = self.program.state.output_stopped;
        'skip: {
            // The simplifying principle is that first-come already took
            // everything you had.
            if count > 1 {
                if self.display.vision.can_see_location(x, y) && !quit && !quiet {
                    let mut shakes = String::new();
                    let t = self.monsters.monster_type_of(&self.catalog, shopkeeper);
                    if t.has_head() && self.rng.below(2) == 0 {
                        let his = self.shopkeeper_his(shopkeeper);
                        let head = self
                            .monsters
                            .monster_body_part(&self.catalog, shopkeeper, HEAD);
                        shakes = format!(", shakes {his} {head},");
                    }
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    let wakes = if helpless { "wakes up, " } else { "" };
                    let how = if in_his_shop { "sighs" } else { "disappears" };
                    self.print_message(&format!(
                        "{name} {wakes}looks at your corpse{shakes} and {how}."
                    ));
                }
                taken = in_shop;
                break 'skip;
            }
            // Get one case out of the way: you die in the shop, the
            // shopkeeper is peaceful, nothing stolen, nothing owed.
            let shop = self.monsters.shop_of(shopkeeper);
            let owes = bill_count != 0 || robbed != 0 || debit != 0;
            if in_shop
                && in_his_shop
                && !owes
                && !angry
                && !shop.following
                && self.hero.rises_as < LOW_PM.0
            {
                taken = self.hero_extras.inventory.is_some();
                if taken && !quiet {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    self.print_message(&format!(
                        "{name} gratefully inherits all your possessions."
                    ));
                }
                self.settle_bill(Some(shopkeeper));
                if taken {
                    self.set_repossession_place(shopkeeper);
                }
                return taken;
            }
            let mut loss = 0;
            if owes {
                if in_shop && in_his_shop {
                    loss = self.monsters.bill_total(shopkeeper) + debit;
                }
                loss = loss.max(robbed);
            }
            if !(shop.following || angry || owes) {
                self.settle_bill(Some(shopkeeper));
                return false;
            }
            if self.hero_extras.inventory.is_none() {
                break 'skip;
            }
            let money = self.hero_extras.money_count(&self.objects);
            let mut takes = String::new();
            if helpless {
                takes.push_str("wakes up and ");
            }
            if self
                .monsters
                .monster_distance_to_hero(&self.hero, shopkeeper)
                > 2
            {
                takes.push_str("comes and ");
            }
            takes.push_str("takes");
            if loss > money || loss == 0 || in_shop {
                let shop = self.monsters.shop_of_mut(shopkeeper);
                shop.robbed = (shop.robbed - money).max(0);
                if money > 0 {
                    self.pay_monster(shopkeeper, money);
                }
                if !quiet {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    self.print_message(&format!("{name} {takes} all your possessions."));
                }
                // Where to put player's invent (after disclosure).
                taken = true;
            } else {
                self.pay_monster(shopkeeper, loss);
                if !quiet {
                    let (name, (zorkmids, him)) = self.in_call_order(
                        |g| g.shopkeeper_name_upper(shopkeeper),
                        |g| {
                            g.in_call_order(
                                |g| g.hero.currency(&mut g.rng, loss),
                                |g| g.shopkeeper_him(shopkeeper),
                            )
                        },
                    );
                    let you = if self.monsters.shop_of(shopkeeper).customer
                        == self.hero_extras.player_name
                    {
                        "you "
                    } else {
                        ""
                    };
                    self.print_message(&format!(
                        "{name} {takes} the {loss} {zorkmids} {you}owed {him}."
                    ));
                }
                // Shopkeeper has now been paid in full.
                self.monsters.calm_shopkeeper(shopkeeper, false);
                let shop = self.monsters.shop_of_mut(shopkeeper);
                shop.following = false;
                shop.robbed = 0;
            }
        }
        // In case we create bones.
        self.rouse_shopkeeper(shopkeeper, false); // Wake up.
        if !self.in_own_shop(shopkeeper) {
            self.send_shopkeeper_home(shopkeeper, false);
        }
        self.settle_bill(Some(shopkeeper));
        if taken {
            self.set_repossession_place(shopkeeper);
        }
        taken
    }

    /// Where `shopkeeper` puts what they take from the dead hero.
    /// C: shk.c:set_repo_loc()
    fn set_repossession_place(&mut self, shopkeeper: MonsterId) {
        // When multiple shopkeepers are present, we might get called more than
        // once; don't override previous setting.
        if self.context.loop_state.repossessor.is_some() {
            return;
        }
        let shop = self.monsters.shop_of(shopkeeper);
        let (post, door, room) = (shop.usual_position, shop.door, shop.shop_room as u8);
        let mut at = self.hero.position;
        // If hero is not in this shk's shop room, or is in doorway or on
        // shk's post, put it inside.
        if !self.hero.shop_rooms().contains(&room)
            || self.is_costly_adjacent(shopkeeper, at.x, at.y)
        {
            at = Coord {
                x: post.x + (post.x - door.x).signum(),
                y: post.y + (post.y - door.y).signum(),
            };
        }
        self.context.loop_state.repossessor = Some((shopkeeper, at));
    }

    /// The hero gives `amount` to `shopkeeper`, towards their debt or as
    /// credit.
    /// C: shk.c:donate_gold()
    pub(crate) fn donate_gold(&mut self, amount: i64, shopkeeper: MonsterId, selling: bool) {
        let shop = self.monsters.shop_of_mut(shopkeeper);
        if shop.debit >= amount {
            shop.loan = (shop.loan - amount).max(0);
            shop.debit -= amount;
            let how = if shop.debit != 0 { "partially " } else { "" };
            self.your(&format!("debt is {how}paid off."));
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
            let prefix_re = if selling { "" } else { "re-" };
            let zorkmids = self.hero.currency(&mut self.rng, delta);
            self.you(&format!(
                "have {prefix_re}established {delta} {zorkmids} credit."
            ));
        } else {
            let back = if selling { "" } else { " back" };
            let (zorkmids, total) = self.in_call_order(
                |g| g.hero.currency(&mut g.rng, delta),
                |g| g.hero.currency(&mut g.rng, credit),
            );
            self.print_message(&format!(
                "{delta} {zorkmids} added{back} to your credit; total is now {credit} {total}."
            ));
        }
    }

    /// Marks what `container` holds as free, but not what the shopkeeper
    /// bought in a `sale`.
    /// C: shk.c:dropped_container()
    fn mark_contents_free(&mut self, container: ObjectId, shopkeeper: MonsterId, sale: bool) {
        for item in self
            .objects
            .object_chain(self.objects.get(container).contents)
        {
            let o = self.objects.get(item);
            if o.class == COIN_CLASS {
                continue;
            }
            let nested = o.contents.is_some();
            if !o.unpaid && !(sale && self.is_saleable(shopkeeper, item)) {
                self.objects.get_mut(item).no_charge = true;
            }
            if nested {
                self.mark_contents_free(item, shopkeeper, sale);
            }
        }
    }

    /// Whether `shopkeeper` has no use for `object`, the Candelabrum.
    /// C: shk.c:special_stock()
    fn refuses_special_stock(&mut self, object: ObjectId, shopkeeper: MonsterId) -> bool {
        let o = self.objects.get(object);
        if self.monsters.shop_of(shopkeeper).shop_type != RoomKind::CandleShop as i32
            || o.kind != CANDELABRUM_OF_INVOCATION
        {
            return false;
        }
        let candles = i32::from(o.special);
        if self.is_izchak(shopkeeper, true) && !self.hero.events.invoked {
            if !self.hears_shopkeeper(shopkeeper) {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let how = if candles < 7 {
                    "horrified"
                } else {
                    "concerned"
                };
                self.print_message(&format!("{name} seems {how} that you want to sell that."));
            } else {
                self.verbalize("No thanks, I'd hang onto that if I were you.");
                if candles < 7 {
                    let need = 7 - candles;
                    let more = if candles > 0 { " more" } else { "" };
                    let s = plural_s(i64::from(need));
                    self.verbalize(&format!(
                        "You'll need {need}{more} candle{s} to go along with it."
                    ));
                }
            }
        } else if self.hears_shopkeeper(shopkeeper) {
            self.verbalize("I won't stock that.  Take it out of here!");
        } else {
            let (name, his) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| g.shopkeeper_his(shopkeeper),
            );
            let head = self
                .monsters
                .monster_body_part(&self.catalog, shopkeeper, HEAD);
            self.print_message(&format!("{name} shakes {his} {head} in refusal."));
        }
        true
    }

    /// `object` stays the hero's, in the shop, with what is in it.
    fn leave_unsold(&mut self, object: ObjectId, shopkeeper: MonsterId) {
        if self.objects.get(object).contents.is_some() {
            self.mark_contents_free(object, shopkeeper, false);
        }
        let o = self.objects.get_mut(object);
        if !o.unpaid {
            o.no_charge = true;
        }
    }

    /// The hero leaves `object` at (`x`, `y`), in a shop perhaps: the
    /// shopkeeper offers to buy it.
    /// C: shk.c:sellobj()
    pub(crate) fn sell_object(&mut self, object: ObjectId, x: i16, y: i16) {
        if self.hero.shops[0] == 0 {
            return; // Do cheapest exclusion test first.
        }
        let Some(shopkeeper) = self
            .shopkeeper_of(self.level.shop_room_at(x, y))
            .filter(|&shopkeeper| self.in_own_shop(shopkeeper))
        else {
            return;
        };
        if !self.is_costly_spot(x, y) {
            return;
        }
        let o = self.objects.get(object);
        let (kind, class, unpaid, quantity) = (o.kind, o.class, o.unpaid, o.quantity);
        let (container, age, eaten) = (o.contents.is_some(), o.age, o.nutrition_left != 0);
        let is_gold = class == COIN_CLASS;
        if unpaid && !container && !is_gold {
            self.take_off_bill(object, shopkeeper);
            return;
        }
        let (mut contents, mut gold) = (0, 0);
        if container {
            // Find the price of content before subfrombill.
            contents = self.contents_price(object, shopkeeper, true, false);
            // Find the value of contained gold.
            gold = self.objects.contained_gold(object, true);
        }
        let contains_gold = gold > 0;
        let saleable = self.is_saleable(shopkeeper, object);
        let mut price = 0;
        if !is_gold && !unpaid && saleable {
            price = self.buying_price(object, shopkeeper);
        }
        let mut offer = price + contents;
        // Get shk's attention.
        self.rouse_shopkeeper(shopkeeper, true);
        if self.monsters.is_angry(shopkeeper) {
            // They become shop-objects, no pay.
            if self.hears_shopkeeper(shopkeeper) {
                self.verbalize("Thank you, scum!");
            } else {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} smirks with satisfaction."));
            }
            self.take_off_bill(object, shopkeeper);
            return;
        }
        let dont_sell = self.context.loop_state.selling.mode == SellMode::DontSell;
        if !is_gold && !contains_gold && (offer == 0 || dont_sell) {
            let unpaid = self.objects.is_unpaid(object);
            if container {
                self.leave_unsold(object, shopkeeper);
                if unpaid {
                    self.take_off_bill(object, shopkeeper);
                }
            } else {
                self.objects.get_mut(object).no_charge = true;
            }
            if !unpaid && !dont_sell && !self.refuses_special_stock(object, shopkeeper) {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} seems uninterested."));
            }
            return;
        }
        // You dropped something of your own - probably want to sell it.
        if self.monsters.shop_of(shopkeeper).robbed != 0 {
            // Bug-compatible with C (UB-033): contained gold counts as 1, and
            // any contribution makes up for the whole robbery.
            if is_gold {
                offer = quantity;
            } else if contains_gold {
                offer += 1;
            }
            self.monsters.shop_of_mut(shopkeeper).robbed = 0;
            if offer != 0 && self.hears_shopkeeper(shopkeeper) {
                self.verbalize(
                    "Thank you for your contribution to restock this recently plundered shop.",
                );
            }
            self.take_off_bill(object, shopkeeper);
            return;
        }
        if is_gold || contains_gold {
            if !contains_gold {
                gold = quantity;
            }
            self.donate_gold(gold, shopkeeper, true);
            if offer == 0 || dont_sell {
                if !is_gold {
                    self.leave_unsold(object, shopkeeper);
                    self.take_off_bill(object, shopkeeper);
                }
                return;
            }
        }
        let base = i64::from(self.catalog.object_types.types[kind.index()].cost);
        if (!saleable && !(container && contents > 0))
            || self.monsters.shop_of(shopkeeper).bill_count as usize == BILLSZ
            || matches!(class, BALL_CLASS | CHAIN_CLASS)
            || offer == 0
            || (class == FOOD_CLASS && eaten)
            || (is_candle(kind) && age < 20 * base)
        {
            let name = self.shopkeeper_name_upper(shopkeeper);
            let rest = if contains_gold { " in the rest" } else { "" };
            self.print_message(&format!("{name} seems uninterested{rest}."));
            if container {
                self.mark_contents_free(object, shopkeeper, false);
            }
            self.objects.get_mut(object).no_charge = true;
            return;
        }
        let head = self.monsters.get(shopkeeper).inventory;
        let funds = self
            .objects
            .gold_in(head)
            .map_or(0, |gold| self.objects.get(gold).quantity);
        if funds == 0 {
            self.sell_for_credit(object, shopkeeper, offer);
        } else {
            self.sell_for_gold(
                object,
                shopkeeper,
                offer,
                funds,
                (price, contents),
                saleable,
            );
        }
    }

    /// C: shk.c:sellobj(), for a shopkeeper without money
    fn sell_for_credit(&mut self, object: ObjectId, shopkeeper: MonsterId, offer: i64) {
        let credit = offer * 9 / 10 + i64::from(offer <= 1);
        let o = self.objects.get(object);
        let (kind, quantity, container) = (o.kind, o.quantity, o.contents.is_some());
        let normal = self.context.loop_state.selling.mode == SellMode::Normal;
        let answer = if normal || self.context.loop_state.selling.takes_credit {
            self.context.loop_state.selling.response = b'y';
            b'y'
        } else if self.context.loop_state.selling.response != b'n' {
            let name = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{name} cannot pay you at present."));
            let zorkmids = self.hero.currency(&mut self.rng, credit);
            let start = format!("Will you accept {credit} {zorkmids} in credit for ");
            self.catalog
                .record_price_quote(kind, credit / quantity, false);
            let what = self
                .fit_name(
                    object,
                    start.len() + 1,
                    Game::full_object_name,
                    Game::the_simple_object_name,
                )
                .unwrap_or_else(|| if quantity == 1 { "that" } else { "those" }.to_owned());
            let answer = self.ask_yes_no(&format!("{start}{what}?"), "ynaq", b'y', true);
            if answer == b'a' {
                self.context.loop_state.selling.takes_credit = true;
                b'y'
            } else {
                answer
            }
        } else {
            b'n' // Previously specified "quit".
        };
        if answer == b'y' {
            let more = if self.monsters.shop_of(shopkeeper).credit > 0 {
                "additional "
            } else {
                ""
            };
            let s = plural_s(credit);
            self.shopkeeper_names_object(shopkeeper, object, |what| {
                if normal {
                    format!("relinquish {what} and acquire {credit} zorkmid{s} in {more}credit.")
                } else {
                    format!("traded {what} for {credit} zorkmid{s} in {more}credit.")
                }
            });
            self.monsters.shop_of_mut(shopkeeper).credit += credit;
            if container {
                self.mark_contents_free(object, shopkeeper, true);
            }
        } else {
            if answer == b'q' {
                self.context.loop_state.selling.response = b'n';
            }
            self.leave_unsold(object, shopkeeper);
        }
        self.take_off_bill(object, shopkeeper);
    }

    /// C: shk.c:sellobj(), for a shopkeeper with money
    fn sell_for_gold(
        &mut self,
        object: ObjectId,
        shopkeeper: MonsterId,
        offer: i64,
        funds: i64,
        (price, contents): (i64, i64),
        saleable: bool,
    ) {
        let short = offer > funds;
        let offer = offer.min(funds);
        let o = self.objects.get(object);
        let (kind, quantity, container) = (o.kind, o.quantity, o.contents.is_some());
        let unpaid = o.unpaid;
        let mut partly_yours = false;
        let answer = if self.context.loop_state.selling.response != 0 {
            self.context.loop_state.selling.response
        } else {
            let mut yours = 0;
            if container {
                // Number of items owned by shk, and by you.
                let shops = self.count_contents(object, true, true, false, true);
                yours = self.count_contents(object, true, true, true, true) - shops;
                partly_yours = shops != 0 && yours != 0;
            }
            let name = self.shopkeeper_name_upper(shopkeeper);
            let only = if short { " only" } else { "" };
            let s = plural_s(offer);
            let items = if contents == 0 || price != 0 {
                ""
            } else if yours == 1 {
                "your item in "
            } else {
                "your items in "
            };
            let whose = if unpaid { "the" } else { "your" };
            let start = format!("{name} offers{only} {offer} gold piece{s} for {items}{whose} ");
            let one = if price == 0 {
                yours == 1
            } else {
                quantity == 1 && contents == 0
            };
            let inside = if contents == 0 || price == 0 {
                ""
            } else if !partly_yours {
                " and its contents"
            } else if yours == 1 {
                " and item inside"
            } else {
                " and items inside"
            };
            let end = format!("{inside}.  Sell {}?", if one { "it" } else { "them" });
            self.catalog
                .record_price_quote(kind, offer / quantity, false);
            let what = self
                .fit_name(
                    object,
                    start.len() + end.len(),
                    Game::object_name,
                    Game::simple_object_names,
                )
                .unwrap_or_else(|| if one { "that" } else { "those" }.to_owned());
            self.ask_yes_no(&format!("{start}{what}{end}"), "ynaq", b'n', true)
        };
        if matches!(answer, b'q' | b'n') {
            if answer == b'q' {
                self.context.loop_state.selling.response = b'n';
            }
            self.leave_unsold(object, shopkeeper);
            self.take_off_bill(object, shopkeeper);
            return;
        }
        if answer == b'a' {
            self.context.loop_state.selling.response = b'y';
        }
        if container {
            self.mark_contents_free(object, shopkeeper, true);
        }
        if !unpaid && !saleable {
            self.objects.get_mut(object).no_charge = true;
        }
        self.take_off_bill(object, shopkeeper);
        self.pay_shopkeeper(-offer, shopkeeper);
        let s = plural_s(offer);
        let normal = self.context.loop_state.selling.mode == SellMode::Normal;
        self.shopkeeper_names_object(shopkeeper, object, |what| {
            if normal {
                format!("relinquish {what} and receive {offer} gold piece{s} in compensation.")
            } else if price == 0 && contents != 0 && partly_yours {
                format!("sold some items inside {what} for {offer} gold piece{s}.")
            } else {
                format!("sold {what} for {offer} gold piece{s}.")
            }
        });
    }

    /// Whether the hero owes for things they used up.
    /// C: shk.c:doinvbill(), mode 0
    pub(crate) fn owes_for_used_up(&mut self) -> bool {
        let Some(shopkeeper) = self.attending_shopkeeper() else {
            return false;
        };
        self.monsters.shop_of(shopkeeper).debit != 0
            || (0..self.monsters.shop_of(shopkeeper).bill_count as usize).any(|i| {
                let entry = self.monsters.shop_of(shopkeeper).bill[i];
                entry.used_up
                    || self
                        .objects
                        .billed_object(entry.object_id)
                        .is_some_and(|o| self.objects.get(o).quantity < entry.quantity)
            })
    }

    /// The `Ix` command: what the hero used up and still owes for.
    /// C: shk.c:doinvbill()
    pub(crate) fn show_used_up_bill(&mut self) {
        let Some(shopkeeper) = self.attending_shopkeeper() else {
            self.impossible("doinvbill: no shopkeeper?");
            return;
        };
        let window = self.window.create_window(WindowKind::Menu);
        let put = |g: &mut Game, line: &str| {
            g.window.put_string(window, TextAttribute::NONE, line);
        };
        put(self, "Unpaid articles already used up:");
        put(self, "");
        let mut total = 0;
        for i in 0..self.monsters.shop_of(shopkeeper).bill_count as usize {
            let entry = self.monsters.shop_of(shopkeeper).bill[i];
            let Some(object) = self.objects.billed_object(entry.object_id) else {
                self.impossible("Bad shopkeeper administration.");
                self.destroy_window(window);
                return;
            };
            let own = self.objects.get(object).quantity;
            if !entry.used_up && entry.quantity <= own {
                continue;
            }
            let used = if entry.used_up {
                entry.quantity
            } else {
                entry.quantity - own
            };
            let cost = entry.price * used;
            total += cost;
            self.options.instance_flags.suppress_price += 1;
            self.objects.get_mut(object).quantity = used;
            let name = self.full_object_name(object);
            self.objects.get_mut(object).quantity = own;
            self.options.instance_flags.suppress_price -= 1;
            let line = self
                .hero
                .bill_line(&self.options, &mut self.rng, 'x', &name, cost);
            put(self, &line);
        }
        let debit = self.monsters.shop_of(shopkeeper).debit;
        if debit != 0 {
            // Additional shop debt which has no itemization available.
            if total != 0 {
                put(self, "");
            }
            total += debit;
            let line = self.hero.bill_line(
                &self.options,
                &mut self.rng,
                '$',
                "usage charges and/or other fees",
                debit,
            );
            put(self, &line);
        }
        let line = self
            .hero
            .bill_line(&self.options, &mut self.rng, '*', "Total:", total);
        put(self, "");
        put(self, &line);
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    /// The name of `object` on a bill, and its price.
    fn unpaid_name_and_price(&mut self, object: ObjectId) -> (String, i64) {
        let price = self.unpaid_price(object, UnpaidPrice::Stack);
        self.options.instance_flags.suppress_price += 1;
        let name = self.distant_name(object, Game::full_object_name);
        self.options.instance_flags.suppress_price -= 1;
        (name, price)
    }

    /// The `Iu` command: what the hero carries and has not paid for.
    /// C: invent.c:dounpaid()
    pub(crate) fn show_unpaid(&mut self) {
        let carried = self.objects.all_unpaid(self.hero_extras.inventory);
        let on_floor = self.objects.count_unpaid(self.level.floor_objects);
        let buried = self.objects.count_unpaid(self.level.buried_objects);
        let elsewhere = on_floor + buried;
        if let [object] = carried[..]
            && elsewhere == 0
            && !self.objects.is_in_unknown_container(object)
        {
            let (name, price) = self.unpaid_name_and_price(object);
            let letter = match self.objects.get(object).inventory_letter as u8 {
                letter if self.objects.carried(object) => char::from(letter),
                _ => '>',
            };
            let line = self
                .hero
                .bill_line(&self.options, &mut self.rng, letter, &name, price);
            self.print_message(&line);
            return;
        }
        let window = self.window.create_window(WindowKind::Menu);
        let put = |g: &mut Game, line: &str| {
            g.window.put_string(window, TextAttribute::NONE, line);
        };
        if !self.flags.invlet_constant {
            self.hero_extras
                .reassign_inventory_letters(&mut self.objects);
        }
        let inventory = self.objects.object_chain(self.hero_extras.inventory);
        let mut total = 0;
        let mut listed = 0;
        for class in self.flags.class_passes(true, false).into_iter().flatten() {
            let mut heading = false;
            for &object in &inventory {
                let o = self.objects.get(object);
                if !o.unpaid || o.class != class {
                    continue;
                }
                let letter = char::from(o.inventory_letter as u8);
                if !std::mem::replace(&mut heading, true) {
                    let text = class_heading_text(class, true, false);
                    put(self, &text);
                }
                let (name, price) = self.unpaid_name_and_price(object);
                total += price;
                let line = self
                    .hero
                    .bill_line(&self.options, &mut self.rng, letter, &name, price);
                put(self, &line);
                listed += 1;
            }
        }
        if carried.len() > listed {
            put(self, "Unpaid Bagged/Boxed items");
            for &container in &inventory {
                let o = self.objects.get(container);
                let (known, contents) = (o.contents_known, o.contents);
                if contents.is_none() {
                    continue;
                }
                let mut price_inside = 0;
                for object in self.objects.all_unpaid(contents) {
                    let price = self.unpaid_price(object, UnpaidPrice::Stack);
                    total += price;
                    price_inside += price;
                    if known {
                        self.options.instance_flags.suppress_price += 1;
                        let name = self.distant_name(object, Game::full_object_name);
                        let line =
                            self.hero
                                .bill_line(&self.options, &mut self.rng, '>', &name, price);
                        put(self, &line);
                        self.options.instance_flags.suppress_price -= 1;
                    }
                }
                if !known {
                    // The shopkeeper knows what to charge for contents.
                    let whose = possessive(&self.object_name(container));
                    let text = format!("{whose} contents");
                    // C's xprname() shows no price for a cost of 0.
                    let line = if price_inside != 0 {
                        self.hero
                            .bill_line(&self.options, &mut self.rng, '>', &text, price_inside)
                    } else {
                        format!("> - {text}.")
                    };
                    put(self, &line);
                }
            }
        }
        if !carried.is_empty() {
            put(self, "");
            let line = self
                .hero
                .bill_line(&self.options, &mut self.rng, '*', "Total:", total);
            put(self, &line);
        }
        if elsewhere > 0 {
            let (are, s) = if elsewhere > 1 {
                ("are", "s")
            } else {
                ("is", "")
            };
            let place = match (on_floor, buried) {
                (_, 0) => "on the floor",
                (0, _) => "under the floor",
                _ => "on or under the floor",
            };
            if carried.is_empty() {
                self.you(&format!(
                    "aren't carrying any unpaid items but there {are} {elsewhere} {place}."
                ));
            } else {
                put(self, "");
                put(
                    self,
                    &format!("(There {are} {elsewhere} more unpaid object{s} {place}.)"),
                );
            }
        }
        if !carried.is_empty() {
            self.window.display_window(window, false);
        }
        self.destroy_window(window);
    }

    /// The first thing for sale at `at`, if the shopkeeper would tell its
    /// price.
    /// C: shk.c:shop_object()
    pub(crate) fn priced_object_at(&mut self, at: Coord) -> Option<ObjectId> {
        let Coord { x, y } = at;
        let shopkeeper = self
            .shopkeeper_of(self.level.shop_room_at(x, y))
            .filter(|&shopkeeper| self.in_own_shop(shopkeeper))?;
        let pile = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let object = self
            .objects
            .next_here_chain(pile)
            .into_iter()
            .find(|&o| self.objects.get(o).class != COIN_CLASS)?;
        (self.is_costly_spot(x, y)
            && !self.monsters.is_angry(shopkeeper)
            && !self.monsters.is_mute(&self.catalog, shopkeeper))
        .then_some(object)
    }

    /// The shopkeeper tells the prices of `first` and what lies below it.
    /// C: shk.c:price_quote()
    pub(crate) fn quote_prices(&mut self, first: ObjectId) {
        let hero = self.hero.position;
        let Some(shopkeeper) = self
            .shopkeeper_of(self.level.shop_room_inside(hero))
            .filter(|&shopkeeper| self.in_own_shop(shopkeeper))
        else {
            return;
        };
        let window = self.window.create_window(WindowKind::Menu);
        for line in ["Fine goods for sale:", ""] {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
        let mut count = 0;
        let mut last = (0, false, String::new());
        for object in self.objects.next_here_chain(Some(first)) {
            let o = self.objects.get(object);
            if o.class == COIN_CLASS {
                continue;
            }
            let (has_contents, globby, quantity) = (o.contents.is_some(), o.globby, o.quantity);
            let free = o.no_charge
                || self.hero_extras.worn.ball == Some(object)
                || self.hero_extras.worn.chain == Some(object);
            let mut cost = if free {
                0
            } else {
                self.selling_price(object, Some(shopkeeper))
            };
            let mut contents_only = cost == 0;
            if has_contents {
                cost += self.contents_price(object, shopkeeper, false, false);
            }
            if globby {
                cost *= self.objects.pricing_units(&self.catalog, object);
            }
            let price = if cost == 0 {
                contents_only = false;
                "no charge".to_owned()
            } else {
                let zorkmids = self.hero.currency(&mut self.rng, cost);
                let each = if quantity > 1 { " each" } else { "" };
                format!("{cost} {zorkmids}{each}")
            };
            let of = if contents_only {
                "the contents of "
            } else {
                ""
            };
            let name = self.full_object_name(object);
            let line = format!("{of}{name}, {price}");
            self.window.put_string(window, TextAttribute::NONE, &line);
            count += 1;
            last = (cost, contents_only, line);
        }
        if count > 1 {
            self.window.display_window(window, true);
        } else if count == 1 {
            let (cost, contents_only, line) = last;
            if cost == 0 {
                // "<doname(obj)>, no charge".
                let line = crate::object::names::grammar::capitalized(line);
                self.verbalize(&format!("{line}!"));
            } else {
                // Print cost in slightly different format, so can't reuse buf.
                let of = if contents_only {
                    "the contents of "
                } else {
                    ""
                };
                let name = self.full_object_name(first);
                let name = crate::object::names::grammar::capitalized(format!("{of}{name}"));
                let each = if self.objects.get(first).quantity > 1 {
                    " each"
                } else {
                    ""
                };
                let (zorkmids, end) = self.in_call_order(
                    |g| g.hero.currency(&mut g.rng, cost),
                    |g| {
                        if contents_only {
                            "."
                        } else {
                            g.objects.sales_talk(&g.catalog, &mut g.rng, first, cost)
                        }
                    },
                );
                self.verbalize(&format!("{name}, price {cost} {zorkmids}{each}{end}"));
            }
        }
        self.destroy_window(window);
    }

    /// The hero chats with `shopkeeper`.
    /// C: shk.c:shk_chat()
    pub(crate) fn chat_with_shopkeeper(&mut self, shopkeeper: MonsterId) {
        if !self.monsters.get(shopkeeper).is_shopkeeper {
            // The monster type is shopkeeper, but this one isn't actually a
            // shk, which could happen if someone wishes for a shopkeeper
            // statue and then animates it.
            let name = self.monster_name_upper(shopkeeper);
            self.print_message(&format!(
                "{name} asks whether you've seen any untended shops recently."
            ));
            return;
        }
        let hears = self.hears_shopkeeper(shopkeeper);
        let player = self.hero_extras.player_name.clone();
        let shop = self.monsters.shop_of(shopkeeper);
        let (robbed, following, surcharge) = (shop.robbed, shop.following, shop.surcharge);
        let (bill_count, debit, credit) = (shop.bill_count, shop.debit, shop.credit);
        let customer = shop.customer.clone();
        let says = |heard: &'static str, seen: &'static str| if hears { heard } else { seen };
        if self.monsters.is_angry(shopkeeper) {
            let (name, he) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| g.shopkeeper_he(shopkeeper),
            );
            let how = says("mentions", "indicates");
            let whom = if robbed != 0 { "non-paying" } else { "rude" };
            self.print_message(&format!(
                "{name} {how} how much {he} dislikes {whom} customers."
            ));
        } else if following {
            if customer != player {
                if hears {
                    let hello = self.hero_extras.hello(&self.monsters, Some(shopkeeper));
                    self.verbalize(&format!("{hello} {player}!  I was looking for {customer}."));
                }
                self.monsters.shop_of_mut(shopkeeper).following = false;
            } else if hears {
                let hello = self.hero_extras.hello(&self.monsters, Some(shopkeeper));
                self.verbalize(&format!("{hello} {player}!  Didn't you forget to pay?"));
            } else {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let arm = self.hero.body_part(&self.catalog, ARM);
                self.print_message(&format!("{name} taps you on the {arm}."));
            }
        } else if bill_count != 0 {
            let total = self.monsters.bill_total(shopkeeper) + debit;
            let how = says("says", "indicates");
            let (name, zorkmids) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| g.hero.currency(&mut g.rng, total),
            );
            self.print_message(&format!(
                "{name} {how} that your bill comes to {total} {zorkmids}."
            ));
        } else if debit != 0 {
            let how = says("reminds you", "indicates");
            let (name, (him, zorkmids)) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| {
                    g.in_call_order(
                        |g| g.shopkeeper_him(shopkeeper),
                        |g| g.hero.currency(&mut g.rng, debit),
                    )
                },
            );
            self.print_message(&format!(
                "{name} {how} that you owe {him} {debit} {zorkmids}."
            ));
        } else if credit != 0 {
            let (name, zorkmids) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| g.hero.currency(&mut g.rng, credit),
            );
            self.print_message(&format!(
                "{name} encourages you to use your {credit} {zorkmids} of credit."
            ));
        } else if robbed != 0 {
            let name = self.shopkeeper_name_upper(shopkeeper);
            let how = says("complains", "indicates concern");
            self.print_message(&format!("{name} {how} about a recent robbery."));
        } else if surcharge {
            let how = says("warns you", "indicates");
            let (name, he) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| g.shopkeeper_he(shopkeeper),
            );
            self.print_message(&format!(
                "{name} {how} that {he} is watching you carefully."
            ));
        } else {
            let head = self.monsters.get(shopkeeper).inventory;
            let money = self
                .objects
                .gold_in(head)
                .map_or(0, |gold| self.objects.get(gold).quantity);
            if money < 50 {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let how = says("complains", "indicates");
                self.print_message(&format!("{name} {how} that business is bad."));
            } else if money > 4000 {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let how = says("says", "indicates");
                self.print_message(&format!("{name} {how} that business is good."));
            } else if self.is_izchak(shopkeeper, false) {
                if hears {
                    let (line, name) = self.in_call_order(
                        |g| IZCHAK_SPEAKS[g.rng.below(IZCHAK_SPEAKS.len() as i32) as usize],
                        |g| g.shopkeeper_name(shopkeeper),
                    );
                    self.print_message(&format!("{name} {line}"));
                }
            } else if hears {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} talks about the problem of shoplifters."));
            }
        }
    }

    /// The shop's bill follows `shopkeeper`, who became another monster.
    /// C: shk.c:replshk()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn shopkeeper_replaced(&mut self, old: MonsterId, new: MonsterId) {
        if self.in_own_shop(old) && self.hero.shops[0] == self.monsters.shop_of(old).shop_room as u8
        {
            self.monsters.shop_of_mut(new).bill_state = BillState::Active;
        }
    }

    /// Schedules the shopkeeper's repair of (`x`, `y`), at `cost`.
    /// C: shk.c:add_damage()
    pub(crate) fn add_damage(&mut self, x: i16, y: i16, cost: i64) {
        let here = *self
            .level
            .cell(Coord { x, y })
            .expect("add_damage() is given a spot on the map");
        if here.terrain == Terrain::Door {
            // Only a real shop entrance is repaired.
            let entrance = self
                .level
                .in_rooms(x, y, Some(crate::dungeon::level::RoomKind::Shop))
                .into_iter()
                .filter_map(|room| self.shop_resident(room))
                .any(|shopkeeper| self.monsters.shop_of(shopkeeper).door == Coord { x, y });
            if !entrance {
                return;
            }
        }
        let moves = self.clock.moves;
        if let Some(d) = self
            .level
            .damage
            .iter_mut()
            .find(|d| d.place == Coord { x, y })
        {
            d.cost += cost;
            d.when = moves;
            return;
        }
        self.level.damage.insert(
            0,
            crate::dungeon::level::Damage {
                when: moves,
                cost,
                place: Coord { x, y },
                terrain: here.terrain as i8,
                flags: here.door_flags,
            },
        );
        // If player saw damage, display as a wall forever.
        if !self.level_generation.making_level && self.display.vision.can_see_location(x, y) {
            self.level
                .set_seen_angles(Coord { x, y }, crate::display::vision::SVALL);
        }
    }
}

impl Hero {
    /// A line of a bill: `letter`, `text` and what it costs.
    /// C: invent.c:xprname(), with a cost
    fn bill_line(
        &self,
        options: &Options,
        rng: &mut GameRng,
        letter: char,
        text: &str,
        cost: i64,
    ) -> String {
        let zorkmids = self.currency(rng, cost);
        if options.instance_flags.menu_tab_sep {
            format!("{letter} - {text}\t{cost:>6} {zorkmids}")
        } else {
            format!("{letter} - {text:<45} {cost:>6} {zorkmids}")
        }
    }
}

impl ObjectStore {
    /// A shopkeeper's praise for `object`.
    /// C: shk.c:shk_embellish()
    fn sales_talk(
        &self,
        catalog: &Catalog,
        rng: &mut GameRng,
        object: ObjectId,
        cost: i64,
    ) -> &'static str {
        let o = self.get(object);
        let (kind, class, artifact) = (o.kind, o.class, o.artifact != 0);
        if rng.below(3) != 0 {
            return if artifact { ", one of a kind!" } else { "." };
        }
        let mut choice = rng.below(5);
        if choice == 0 {
            choice = match cost {
                ..100 => 1,
                100..500 => 2,
                _ => 3,
            };
        }
        match choice {
            4 if cost < 10 => ".",
            4 if class == FOOD_CLASS => ", gourmets' delight!",
            4 => {
                let t = &catalog.object_types.types[kind.index()];
                let magic = if t.name_known {
                    t.magic
                } else {
                    matches!(
                        class,
                        AMULET_CLASS
                            | RING_CLASS
                            | WAND_CLASS
                            | POTION_CLASS
                            | SCROLL_CLASS
                            | SPBOOK_CLASS
                    )
                };
                if magic {
                    ", painstakingly developed!"
                } else {
                    ", superb craftsmanship!"
                }
            }
            3 => ", finest quality.",
            2 => ", an excellent choice.",
            _ => ", a real bargain.",
        }
    }
}

impl MonsterStore {
    /// The hero's credit, usage fees and debt for gold with `shopkeeper`.
    /// C: credit_snap[][]
    pub(crate) fn credit_snapshot(&self, shopkeeper: MonsterId) -> [i64; 3] {
        let shop = self.shop_of(shopkeeper);
        [shop.credit, shop.debit, shop.loan]
    }
}

impl ObjectStore {
    /// The object that `id` on a bill stands for.
    /// C: shk.c:bp_to_obj()
    /// C: shk.c:find_oid()
    /// C: invent.c:o_on()
    fn billed_object(&self, id: u32) -> Option<ObjectId> {
        let object = ObjectId(id);
        self.contains(object).then_some(object)
    }

    /// The objects from `head` on that are not paid for, and those in them.
    /// C: invent.c:find_unpaid()
    fn all_unpaid(&self, head: Option<ObjectId>) -> Vec<ObjectId> {
        let mut unpaid = Vec::new();
        for object in self.object_chain(head) {
            let o = self.get(object);
            if o.unpaid {
                unpaid.push(object);
            }
            unpaid.extend(self.all_unpaid(o.contents));
        }
        unpaid
    }

    /// Whether `object` is in something whose contents the hero does not know.
    /// C: mkobj.c:unknwn_contnr_contents()
    fn is_in_unknown_container(&self, object: ObjectId) -> bool {
        let o = self.get(object);
        let container = o.container.filter(|_| o.location == OBJ_CONTAINED);
        container.is_some_and(|c| !self.get(c).contents_known || self.is_in_unknown_container(c))
    }
}

impl Context {
    /// How the hero is asked about selling from now on.
    /// C: shk.c:sellobj_state()
    pub(crate) fn set_sell_mode(&mut self, mode: SellMode) {
        // If we're deliberately dropping something, there's no automatic
        // response to the shopkeeper's "want to sell" query; however, if we
        // accidentally drop anything, the shk will buy it/them without asking.
        self.loop_state.selling = Selling {
            mode,
            response: if mode == SellMode::Normal { b'a' } else { 0 },
            takes_credit: false,
        };
    }
}

/// How buying a container went.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ContainerSale {
    Bought,
    TooPoor,
    Refused,
}

/// What Izchak talks about.
/// C: Izchak_speaks[]
const IZCHAK_SPEAKS: [&str; 9] = [
    "says: 'These shopping malls give me a headache.'",
    "says: 'Slow down.  Think clearly.'",
    "says: 'You need to take things one at a time.'",
    "says: 'I don't like poofy coffee... give me Colombian Supremo.'",
    "says that getting the devteam's agreement on anything is difficult.",
    "says that he has noticed those who serve their deity will prosper.",
    "says: 'Don't try to steal from me - I have friends in high places!'",
    "says: 'You may well need something from this shop in the future.'",
    "comments about the Valley of the Dead as being a gateway.",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{OBJ_FLOOR, Object};

    /// C's xprname() in invent.c with a cost: the text padded to 45, the
    /// cost in six places and the currency, singular for 1; with
    /// menu_tab_sep, a tab instead and no padding.
    #[test]
    fn a_bill_line_pads_the_name_and_the_cost() {
        let hero = Hero::default();
        let mut options = Options::default();
        let mut rng = GameRng::new(1, 1);
        assert!(!options.instance_flags.menu_tab_sep);
        let mut line = |options: &Options, text: &str, cost| {
            hero.bill_line(options, &mut rng, 'a', text, cost)
        };
        // C's "%c - %-45.*s%s" with the suffix " %6ld %s".
        let padded = |text: &str, cost: &str, currency: &str| {
            format!(
                "a - {text}{} {cost} {currency}",
                " ".repeat(45 - text.len())
            )
        };
        assert_eq!(
            line(&options, "an uncursed dagger", 4),
            padded("an uncursed dagger", "     4", "zorkmids")
        );
        assert_eq!(
            line(&options, "a blessed +2 long sword", 1),
            padded("a blessed +2 long sword", "     1", "zorkmid")
        );
        assert_eq!(
            line(&options, "a rock", -5),
            padded("a rock", "    -5", "zorkmids")
        );
        let long = "a blessed rustproof +3 long sword named Excalibur";
        assert_eq!(
            line(&options, long, 1234567),
            format!("a - {long} 1234567 zorkmids")
        );
        options.instance_flags.menu_tab_sep = true;
        assert_eq!(
            line(&options, "an uncursed dagger", 40),
            "a - an uncursed dagger\t    40 zorkmids"
        );
    }

    /// C's unknwn_contnr_contents() in mkobj.c: an object is hidden when
    /// any container around it has contents the hero does not know.
    #[test]
    fn an_object_is_hidden_by_any_unknown_container_around_it() {
        let mut objects = ObjectStore::default();
        let mut put = |kind, location, container: Option<ObjectId>, contents_known| {
            objects.insert(Object {
                id: objects.len() as u32 + 1,
                kind,
                location,
                container,
                contents_known,
                quantity: 1,
                ..Object::default()
            })
        };
        let box_ = put(LARGE_BOX, OBJ_FLOOR, None, true);
        let sack = put(SACK, OBJ_CONTAINED, Some(box_), true);
        let dagger = put(DAGGER, OBJ_CONTAINED, Some(sack), false);
        let stray = put(DAGGER, OBJ_FLOOR, Some(sack), false);
        assert!(!objects.is_in_unknown_container(dagger));
        assert!(!objects.is_in_unknown_container(sack));
        assert!(!objects.is_in_unknown_container(box_));
        objects.get_mut(box_).contents_known = false;
        assert!(objects.is_in_unknown_container(dagger));
        assert!(objects.is_in_unknown_container(sack));
        assert!(!objects.is_in_unknown_container(box_));
        objects.get_mut(box_).contents_known = true;
        objects.get_mut(sack).contents_known = false;
        assert!(objects.is_in_unknown_container(dagger));
        assert!(!objects.is_in_unknown_container(sack));
        // Only an object in a container is in one.
        assert!(!objects.is_in_unknown_container(stray));
    }
}

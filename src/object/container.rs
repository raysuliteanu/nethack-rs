// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pickup.c, engrave.c, invent.c, light.c,
// objnam.c, end.c and apply.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Containers (`pickup.c`): `#loot`, `#tip`, and putting things in and
//! taking them out.
//! C: pickup.c

use crate::command::CommandResult;
use crate::dungeon::level::{Level, Terrain};
use crate::flags::{AUTOUNLOCK_APPLY_KEY, AUTOUNLOCK_FORCE, AUTOUNLOCK_UNTRAP};
use crate::flags::{MENU_FULL, MENU_PARTIAL, MENU_TRADITIONAL};
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::interface::menu_styles::{ClassAnswer, Task};
use crate::interface::message::PLNMSG_OBJNAM_ONLY;
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SELECTED, NO_COLOR, PICK_ANY,
    PICK_ONE, QBUFSZ,
};
use crate::object::ObjectStore;
use crate::object::creation::{is_candle, is_container, is_magic_bag};
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::{capitalized, verb_tense};
use crate::object::pickup::{ALL_TYPES_SELECTED, CategoryFlags, ObjectListFlags};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::LOST_DROPPED;
use nethack_data::tables::ids::*;

/// What came of checking a container before emptying it, whose other
/// failures are alike.
/// C: enum tipping_check_values
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TipCheck {
    Ok,
    No,
}

/// What looting a monster came to.
struct MonsterLoot {
    /// How long it took.
    time: i32,
    /// Whether the hero was asked about its saddle.
    asked: bool,
    /// Whether the hero got something.
    looted: bool,
}

/// Whether `object` can be stashed into the current container.
/// C: pickup.c:stash_ok()
/// C: pickup.c:ck_bag()
fn stash_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None => ObjectSuitability::Exclude,
        Some(_)
            if game.context.loop_state.current_container.is_none()
                || object == game.context.loop_state.current_container =>
        {
            ObjectSuitability::ExcludeSelectable
        }
        Some(_) => ObjectSuitability::Suggest,
    }
}

/// Whether `object` can be tipped.
/// C: pickup.c:tip_ok()
fn tip_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    if o.class == COIN_CLASS {
        ObjectSuitability::Exclude
    } else if is_container(o.kind)
        || (o.kind == HORN_OF_PLENTY
            && o.description_known
            && game.catalog.object_types.types[o.kind.index()].name_known)
    {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Downplay
    }
}

impl Game {
    /// "the" and the name of `object`.
    pub(crate) fn the_object_name(&mut self, object: ObjectId) -> String {
        let name = self.object_name(object);
        self.catalog.the(&mut self.program, &name)
    }

    /// A menu's plain selectable line.
    pub(crate) fn add_choice(&mut self, win: WindowId, ch: u8, text: &str, item_flags: u32) {
        self.add_menu(
            win,
            crate::display::NO_GLYPH,
            ch,
            0,
            TextAttribute::NONE.0,
            NO_COLOR,
            text,
            item_flags,
            true,
        );
    }

    /// Adds a menu line to pick `object`, shown by its glyph; `ch` 0 is no
    /// key of its own.
    fn add_object_choice(&mut self, win: WindowId, object: ObjectId, ch: u8, text: &str) {
        let glyph = self.object_to_glyph(object);
        self.add_menu(
            win,
            glyph,
            ch,
            0,
            TextAttribute::NONE.0,
            NO_COLOR,
            text,
            MENU_ITEMFLAGS_NONE,
            true,
        );
    }

    /// Whether a hand is free to use.
    /// C: engrave.c:freehand()
    pub(crate) fn freehand(&mut self) -> bool {
        match self.hero_extras.worn.weapon {
            None => true,
            Some(weapon) => {
                !self.welded(weapon)
                    || (!self.objects.bimanual(&self.catalog, weapon)
                        && self
                            .hero_extras
                            .worn
                            .shield
                            .is_none_or(|s| !self.objects.get(s).cursed))
            }
        }
    }

    /// Whether the hero has hands to open things with, saying why not.
    /// C: pickup.c:u_handsy()
    pub(crate) fn hero_has_hands(&mut self) -> bool {
        if self.catalog.monster_types[self.hero.current_species.index()].has_no_hands() {
            self.you("have no hands!");
            false
        } else if !self.freehand() {
            let hand = self.hero.hands(&self.catalog, false);
            self.you(&format!("have no free {hand}."));
            false
        } else {
            true
        }
    }

    /// Whether the hero can get at containers on the floor here.
    /// C: pickup.c:able_to_loot()
    fn able_to_loot(&mut self, looting: bool) -> bool {
        let verb = if looting { "loot" } else { "tip" };
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let pit = self
            .level
            .trap_at(self.hero.position)
            .is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
        if !self.can_reach_floor(pit) {
            if self.hero.rides_unskilled() {
                self.rider_cant_reach(); // Not skilled enough to reach.
            } else {
                self.cant_reach_floor(x, y, true, false);
            }
            return false;
        }
        let lava = self.level.is_lava(x, y);
        if (self.is_pool(x, y) && (looting || !self.underwater())) || lava {
            // At present, can't loot in water even when Underwater; can tip
            // underwater, but not when over--or stuck in--lava.
            let liquid = self.hero.hallucination_liquid(
                &self.program,
                &mut self.rng,
                if lava { "lava" } else { "water" },
            );
            self.you(&format!(
                "cannot {verb} things that are deep in the {liquid}."
            ));
            return false;
        }
        if self.catalog.monster_types[self.hero.current_species.index()].has_no_limbs() {
            self.print_message(&format!("Without limbs, you cannot {verb} anything."));
            return false;
        }
        if looting && !self.freehand() {
            let hand = self.hero.hands(&self.catalog, false);
            self.print_message(&format!("Without a free {hand}, you cannot loot anything."));
            return false;
        }
        true
    }

    /// The `#loot` command.
    /// C: pickup.c:doloot()
    pub(crate) fn loot_command(&mut self) -> CommandResult {
        self.context.loot_reset_just_picked = true;
        let result = self.loot_core();
        self.context.loot_reset_just_picked = false;
        result
    }

    /// A confused hero loots backwards.
    /// C: pickup.c:reverse_loot()
    /// C: invent.c:g_at()
    fn reverse_loot(&mut self) -> bool {
        if self.rng.below(3) == 0 {
            let mut n = self.hero_extras.inventory_count(&self.objects, true) as i32;
            for object in self.objects.object_chain(self.hero_extras.inventory) {
                if self.rng.below(n + 1) == 0 {
                    self.print_inventory_item("You find old loot:", object, 0);
                    return true;
                }
                n -= 1;
            }
            return false;
        }
        let gold = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| self.objects.get(o).class == COIN_CLASS);
        let Some(mut gold) = gold else { return false };
        let quantity = self.objects.get(gold).quantity;
        let contribution = (i64::from(self.rng.roll(5)) * quantity + 4) / 5;
        if contribution < quantity {
            gold = self.split_object(gold, contribution);
        }
        self.remove_worn_item(gold);
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if self.level.terrain_at(x, y) == Terrain::Throne {
            self.hero_pays_taxes(gold);
            return true;
        }
        self.drop_carried(gold);
        let head = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let here = self.objects.next_here_chain(head);
        if here
            .iter()
            .any(|&o| self.objects.get(o).class == COIN_CLASS)
        {
            self.print_message("Ok, now there is loot here.");
        }
        true
    }

    /// The hero, on a throne, gives `gold` to the court.
    /// C: pickup.c:reverse_loot()
    fn hero_pays_taxes(&mut self, gold: ObjectId) {
        /// C: T_LOOTED
        const THRONE_LOOTED: u8 = 1;
        // Find original coffers chest if present, otherwise use nearest.
        let chests: Vec<ObjectId> = self
            .objects
            .object_chain(self.level.floor_objects)
            .into_iter()
            .filter(|&o| self.objects.get(o).kind == CHEST)
            .collect();
        let coffers = chests
            .iter()
            .copied()
            .find(|&o| self.objects.get(o).special == 2)
            .or_else(|| {
                chests.iter().copied().min_by_key(|&o| {
                    let o = self.objects.get(o);
                    self.hero.distance_to(o.position.x, o.position.y)
                })
            });
        if let Some(coffers) = coffers {
            self.verbalize("Thank you for your contribution to reduce the debt.");
            self.remove_from_inventory(gold);
            self.add_to_container(coffers, gold);
            let weight = self.objects.weight(&self.catalog, coffers) as u32;
            let o = self.objects.get_mut(coffers);
            o.weight = weight;
            o.contents_known = false;
            if !o.locked {
                self.locks_box(coffers, true);
            }
            return;
        }
        let at = self.hero.position;
        let looted = |g: &Self| {
            g.level.cell(at).expect("the hero is on the map").door_flags == THRONE_LOOTED
        };
        if !looted(self) {
            let species = self.court_monster();
            if let Some(monster) = self.make_monster(species, at, NO_MM_FLAGS) {
                self.remove_from_inventory(gold);
                self.add_to_monster_inventory(monster, gold);
                self.print_message("The exchequer accepts your contribution.");
                if self.rng.below(10) == 0 {
                    self.level
                        .cell_mut(at)
                        .expect("the hero is on the map")
                        .door_flags = THRONE_LOOTED;
                }
                return;
            }
        }
        let name = self.full_object_name(gold);
        self.you(&format!("drop {name}."));
        self.drop_carried(gold);
    }

    /// The hero loots a monster, or a place next to them.
    /// C: pickup.c:doloot_core()
    fn loot_in_direction(&mut self) -> CommandResult {
        let Some(at) = self.ask_adjacent_location(
            Some("Loot in what direction?"),
            Some("Invalid loot location"),
        ) else {
            return CommandResult::OK;
        };
        let underfoot = self.hero.is_at(at.x, at.y);
        let has_container = !self
            .level
            .containers_at(&self.objects, at.x, at.y)
            .is_empty();
        if underfoot && has_container {
            return self.loot_containers_here();
        }
        if self.hero.dz < 0 {
            let ceiling = self.ceiling(at);
            self.you(&format!("don't find anything to loot on the {ceiling}."));
            return CommandResult::TIME;
        }
        let monster = self.level.monster_at_position(at.x, at.y);
        let (mut time, mut asked, mut looted) = (0, false, false);
        if let Some(monster) = monster {
            MonsterLoot {
                time,
                asked,
                looted,
            } = self.loot_monster(monster);
        }
        let looted_monster = time != 0;
        // Always use a turn when choosing a direction is impaired, even if
        // you've successfully targeted a saddled creature and then answered
        // "no" to the "remove its saddle?" prompt.
        if self.hero.confusion() || self.hero.stunned() {
            time = 1;
        }
        if !looted_monster {
            if !underfoot && has_container {
                if let Some(monster) = monster {
                    let other = if asked { "else " } else { "" };
                    let name = self.monster_name(monster);
                    self.you_cant(&format!(
                        "loot anything {other}there with {name} in the way."
                    ));
                } else {
                    self.you("have to be at a container to loot it.");
                }
            } else {
                let other = if asked || looted { "else " } else { "" };
                let there = if underfoot { "here" } else { "there" };
                self.you(&format!("don't find anything {other}{there} to loot."));
            }
        }
        if time != 0 {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// The hero takes the saddle off `monster`, or picks things up inside it.
    /// C: pickup.c:loot_mon()
    fn loot_monster(&mut self, monster: crate::game::MonsterId) -> MonsterLoot {
        let (mut asked, mut looted) = (false, false);
        let mut time = 0;
        let saddle = self
            .monsters
            .which_armor(&self.objects, monster, W_SADDLE)
            .filter(|_| self.hero.steed != Some(monster));
        if let Some(saddle) = saddle {
            asked = true;
            let name = |g: &mut Self| {
                g.monster_name_with(
                    monster,
                    crate::monster::names::Article::The,
                    None,
                    crate::monster::names::SUPPRESS_SADDLE,
                    false,
                )
            };
            let whom = name(self);
            let question = format!("Do you want to remove the saddle from {whom}?");
            match self.ask_yes_no(&question, "ynq", b'n', true) {
                b'y' => {
                    if self.catalog.monster_types[self.hero.current_species.index()].has_no_limbs()
                    {
                        self.you_cant("do that without limbs.");
                        return MonsterLoot {
                            time: 0,
                            asked,
                            looted,
                        };
                    }
                    if self.objects.get(saddle).cursed {
                        let whom = name(self);
                        self.you(&format!("can't.  The saddle seems to be stuck to {whom}."));
                        // The attempt costs you time.
                        return MonsterLoot {
                            time: 1,
                            asked,
                            looted,
                        };
                    }
                    self.extract_from_monster_inventory(monster, saddle, true);
                    if self.flags.verbose {
                        let what = self.the_simple_object_name(saddle);
                        let whom = self.monster_name(monster);
                        self.you(&format!("take {what} off of {whom}."));
                    }
                    let what = self.full_object_name(saddle);
                    self.hold_another_object(saddle, Some(&format!("You drop {what}!")), None);
                    time = self.rng.roll(3);
                    looted = true;
                }
                b'q' => {
                    return MonsterLoot {
                        time: 0,
                        asked,
                        looted,
                    };
                }
                _ => {}
            }
        }
        // Pick things up from engulfer's stomach.
        if self.hero.swallowed {
            time = self.pickup(i32::from(asked));
        }
        MonsterLoot {
            time,
            asked,
            looted,
        }
    }

    /// C: pickup.c:doloot_core()
    fn loot_core(&mut self) -> CommandResult {
        self.context.loop_state.abort_looting = false;
        if self.check_capacity(None) {
            return CommandResult::OK;
        }
        if self.catalog.monster_types[self.hero.current_species.index()].has_no_hands() {
            self.you("have no hands!");
            return CommandResult::OK;
        }
        if self.hero.confusion() {
            if self.rng.below(6) != 0 && self.reverse_loot() {
                return CommandResult::TIME;
            }
            if self.rng.below(2) != 0 {
                self.print_message("Being confused, you find nothing to loot.");
                return CommandResult::TIME;
            }
        }
        if self.options.instance_flags.menu_requested {
            return self.loot_in_direction();
        }
        self.loot_containers_here()
    }

    /// The hero loots containers on the floor, or says that there are none.
    /// C: pickup.c:doloot_core()
    fn loot_containers_here(&mut self) -> CommandResult {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let conts = self.level.containers_at(&self.objects, x, y);
        let mut time_passed = CommandResult::OK;
        if conts.is_empty() {
            let cell = self
                .level
                .cell(self.hero.position)
                .expect("the hero is on the map");
            if cell.terrain == Terrain::Grave {
                self.you("need to dig up the grave to effectively loot it...");
            }
            if self.level.is_monster_beside(x, y) {
                return self.loot_in_direction();
            }
            self.you("don't find anything here to loot.");
            return CommandResult::OK;
        }
        if !self.able_to_loot(true) {
            return CommandResult::OK;
        }
        self.feel_for_cockatrice(x, y);
        let chosen = if conts.len() > 1 {
            let win = self.window.create_window(WindowKind::Menu);
            self.window.start_menu(win, MENU_BEHAVE_STANDARD);
            for &contained in &conts {
                let name = self.full_object_name(contained);
                self.add_object_choice(win, contained, 0, &name);
            }
            self.window.end_menu(win, Some("Loot which containers?"));
            let picks = self.select_menu(win, PICK_ANY);
            self.destroy_window(win);
            match picks {
                // C says so only when nothing was picked, not cancelled.
                Some(p) if p.is_empty() => {
                    if self.level.is_monster_beside(x, y) {
                        return self.loot_in_direction();
                    }
                    self.you("don't find anything here to loot.");
                    return CommandResult::OK;
                }
                p => p
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| conts[p.line])
                    .collect(),
            }
        } else {
            conts
        };
        let n = chosen.len();
        for (i, contained) in chosen.into_iter().enumerate() {
            time_passed |= self.loot_container(contained, i + 1 < n, n == 1);
            if self.context.loop_state.abort_looting {
                break;
            }
        }
        if time_passed != CommandResult::OK {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// Opens floor container `contents` to loot it.
    /// C: pickup.c:do_loot_cont()
    fn loot_container(
        &mut self,
        contained: ObjectId,
        more_containers: bool,
        is_only_one: bool,
    ) -> CommandResult {
        let o = self.objects.get(contained);
        if o.locked {
            let lock_known = o.lock_known;
            let name = self.the_object_name(contained);
            if lock_known {
                self.print_message(&format!("{} is locked.", capitalized(name)));
            } else {
                self.print_message(&format!("Hmmm, {name} turns out to be locked."));
            }
            self.objects.get_mut(contained).lock_known = true;
            if self.flags.autounlock != 0 {
                // Might be non-zero from previous command since #loot isn't a
                // move command; pick_lock() cares.
                self.hero.dz = 0;
                let unlocks = |how| self.flags.autounlock & how != 0;
                let tool = unlocks(AUTOUNLOCK_APPLY_KEY)
                    .then(|| self.hero_extras.lock_tool(&self.objects, true))
                    .flatten();
                if tool.is_some() || unlocks(AUTOUNLOCK_UNTRAP) {
                    let hero = self.hero.position;
                    // Attempting to unlock might trigger a trap which destroys
                    // the container.
                    return if self.pick_lock(tool, Some(hero), Some(contained)) {
                        CommandResult::TIME
                    } else {
                        CommandResult::OK
                    };
                }
                // A single container might be forced open; that asks.
                if unlocks(AUTOUNLOCK_FORCE) && is_only_one && self.has_forcing_weapon() {
                    self.context.queue_extended_command("force");
                    self.context.loop_state.abort_looting = true;
                }
            }
            return CommandResult::OK;
        }
        self.objects.get_mut(contained).lock_known = true;
        if self.objects.get(contained).kind == BAG_OF_TRICKS {
            let name = self.the_object_name(contained);
            self.you(&format!("carefully open {name}..."));
            self.print_message("It develops a huge set of teeth and bites you!");
            let damage = self.rng.roll(10);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, "carnivorous bag");
            self.make_known(BAG_OF_TRICKS);
            self.context.loop_state.abort_looting = true;
            return CommandResult::TIME;
        }
        self.use_container(contained, false, more_containers)
    }

    /// Loses some of what cursed magic bag `container` holds.
    /// C: pickup.c:boh_loss()
    fn bag_of_holding_loss(&mut self, container: ObjectId, held: bool) -> i64 {
        let mut loss = 0;
        for object in self
            .objects
            .object_chain(self.objects.get(container).contents)
        {
            if is_bag_of_holding_item_gone(&mut self.rng) {
                self.extract_object(object);
                loss += self.magic_bag_item_gone(held, object, false);
            }
        }
        loss
    }

    /// Destroys `item`, from inside a cursed magic bag `held` by the hero; what
    /// they owe a shop for it.
    /// C: pickup.c:mbag_item_gone()
    fn magic_bag_item_gone(&mut self, held: bool, item: ObjectId, silent: bool) -> i64 {
        if silent {
            // No message.
        } else if self.objects.get(item).description_known {
            let name = self.full_object_name_capitalized(item);
            let have = self.objects.object_tense(&self.catalog, item, "have");
            self.print_message(&format!("{name} {have} vanished!"));
        } else {
            let name = self.full_object_name(item);
            let see = if self.hero.blind() { "notice" } else { "see" };
            self.you(&format!("{see} {name} disappear!"));
        }
        let hero = self.hero.position;
        let mut loss = 0;
        if let Some(shopkeeper) = self.shopkeeper_of(self.hero.shops[0])
            && if held {
                self.objects.get(item).unpaid
            } else {
                self.is_costly_spot(hero.x, hero.y)
            }
        {
            let peaceful = !self.monsters.is_angry(shopkeeper);
            loss = self.steal_from_shop(item, hero.x, hero.y, peaceful, true);
        }
        self.delete_object(item, None);
        loss
    }

    /// Scatters most of what exploding bag `bag` holds; some items vanish with
    /// the same chance as when looting a cursed bag.
    /// C: pickup.c:do_boh_explosion()
    fn bag_of_holding_explodes(&mut self, bag: ObjectId, on_floor: bool) {
        self.objects.get_mut(bag).in_use = true;
        let hero = self.hero.position;
        for object in self.objects.object_chain(self.objects.get(bag).contents) {
            if is_bag_of_holding_item_gone(&mut self.rng) {
                self.extract_object(object);
                self.magic_bag_item_gone(!on_floor, object, true);
            } else {
                let o = self.objects.get_mut(object);
                o.position.x = hero.x;
                o.position.y = hero.y;
                self.scatter(hero.x, hero.y, 4, Some(object), true);
            }
        }
    }

    /// Free `object`, put into the current container, makes it explode.
    /// C: pickup.c:in_container()
    fn object_blows_up_container(
        &mut self,
        object: ObjectId,
        container: ObjectId,
        on_floor: bool,
        was_unpaid: bool,
    ) {
        let text = format!("just blew up {} bag of holding", self.flags.hero_his());
        self.live_log(crate::command::chronicle::LOG_ACHIEVEMENT, &text);
        // Explicitly mention what item is triggering the explosion.
        let name = self.full_object_name(object);
        self.urgent_message(&format!(
            "As you put {name} inside, you are blasted by a magical explosion!"
        ));
        // Did not actually insert it yet.
        if was_unpaid {
            self.add_to_bill(object, false, false, true);
        }
        // Keep the bag where it is until it's used up below; things landing
        // at the hero's feet can knock it down a hole, and a change of form
        // can drop it if it's wielded.
        self.objects.get_mut(container).in_use = true;
        // One bag of holding into another.
        if self.objects.get(object).kind == BAG_OF_HOLDING {
            let lies = self.objects.get(object).location == crate::object::OBJ_FLOOR;
            self.bag_of_holding_explodes(object, lies);
        }
        self.free_object_tree(object);
        let c = self.objects.get(container);
        let (x, y, no_charge, quantity) = (c.position.x, c.position.y, c.no_charge, c.quantity);
        if on_floor && self.is_costly_spot(x, y) {
            self.add_to_bill(container, false, false, false);
            // That clears no charge; set it back so that using it up doesn't
            // double bill.
            self.objects.get_mut(container).no_charge = no_charge;
        }
        self.bag_of_holding_explodes(container, on_floor);
        if on_floor {
            self.use_up_count(container, quantity);
        } else {
            self.use_up(container);
        }
        let damage = self.rng.dice(6, 6);
        self.lose_hit_points(damage, "magical explosion");
        self.context.loop_state.current_container = None;
    }

    /// Tells what the hero owes for `loss` of a shop's goods that vanished.
    /// C: pickup.c:use_container()
    fn report_lost_goods(&mut self, loss: i64) {
        if loss != 0 {
            let zorkmids = self.hero.currency(&mut self.rng, loss);
            self.you(&format!("owe {loss} {zorkmids} for lost merchandise."));
        }
    }

    /// Puts carried `object` into the current container: 1 if it went in, 0
    /// if not, -1 to stop.
    /// C: pickup.c:in_container()
    /// C: light.c:obj_is_burning()
    pub(crate) fn in_container(&mut self, object: ObjectId) -> i32 {
        let container = self
            .context
            .loop_state
            .current_container
            .expect("use_container() sets the current container for its menus");
        let o = self.objects.get(object);
        let (object_type, worn, cursed, quantity) = (o.kind, o.worn_mask, o.cursed, o.quantity);
        let icebox = self.objects.get(container).kind == ICE_BOX;
        if Some(object) == self.hero_extras.worn.ball || Some(object) == self.hero_extras.worn.chain
        {
            self.you("must be kidding.");
            return 0;
        } else if object == container {
            self.print_message("That would be an interesting topological exercise.");
            return 0;
        } else if worn.intersects(W_ARMOR | W_ACCESSORY) {
            let verb = if icebox { "refrigerate" } else { "stash" };
            self.message_no_repeat(&format!("You cannot {verb} something you are wearing."));
            return 0;
        } else if object_type == LOADSTONE && cursed {
            self.set_buc_known(object, true);
            let s = if quantity == 1 { "" } else { "s" };
            self.print_message_the(&format!("stone{s} won't leave your person."));
            return 0;
        } else if matches!(
            object_type,
            AMULET_OF_YENDOR | CANDELABRUM_OF_INVOCATION | BELL_OF_OPENING | SPE_BOOK_OF_THE_DEAD
        ) {
            let name = capitalized(self.the_object_name(object));
            self.print_message(&format!("{name} cannot be confined in such trappings."));
            return 0;
        } else if object_type == LEASH && self.objects.get(object).corpse_species > 0 {
            let name = self.the_object_with_verb(object, Some("are"));
            self.print_message(&format!("{name} attached to your pet."));
            return 0;
        } else if Some(object) == self.hero_extras.worn.weapon {
            if self.welded(object) {
                self.weld_message(object);
                return 0;
            }
            self.set_weapon(None);
        } else if Some(object) == self.hero_extras.worn.swap_weapon {
            self.set_swap_weapon(None);
        } else if Some(object) == self.hero_extras.worn.quiver {
            self.set_quiver(None);
        }
        if self.fatal_corpse_mistake(object) {
            return -1;
        }
        // Boxes, boulders and big statues fit in nothing.
        let o = self.objects.get(object);
        if matches!(object_type, ICE_BOX | LARGE_BOX | CHEST | BOULDER)
            || (object_type == STATUE
                && self.catalog.monster_types[o.corpse_species as usize].is_big())
        {
            let name = self.the_object_name(object);
            let into = self.the_object_name(container);
            self.you(&format!("cannot fit {name} into {into}."));
            return 0;
        }
        self.remove_from_inventory(object);
        // As C's `obj_is_burning()`; a lit magic or artifact light is not.
        let o = self.objects.get(object);
        if o.lit && o.kind != MAGIC_LAMP {
            self.snuff_lit(object);
        }
        let hero = self.hero.position;
        let on_floor = !self.objects.carried(container);
        let is_gold = self.objects.get(object).class == COIN_CLASS;
        let mut was_unpaid = false;
        if on_floor && !is_gold && self.is_costly_spot(hero.x, hero.y) {
            // Selling will take an unpaid item off the shop bill.
            was_unpaid = self.objects.get(object).unpaid;
            // Defer gold until after put-in message.
            if self.context.loop_state.first_sale {
                // Don't sell when putting the item into your own container,
                // but handle billing correctly.
                self.context
                    .set_sell_mode(if self.objects.get(container).no_charge {
                        crate::shop::dealings::SellMode::DontSell
                    } else {
                        crate::shop::dealings::SellMode::Deliberate
                    });
                self.context.loop_state.first_sale = false;
            }
            self.sell_object(object, hero.x, hero.y);
        }
        if icebox && !age_is_relative(object_type) {
            let moves = self.clock.moves;
            let o = self.objects.get_mut(object);
            o.age = moves - o.age;
            let (timed, globby) = (o.timer_count != 0, o.globby);
            let arg = crate::timer::TimerArg::Object(object);
            if object_type == CORPSE && timed {
                // Corpses do not rot in the cold.
                self.stop_timer(crate::timer::ROT_CORPSE, arg);
                self.stop_timer(crate::timer::REVIVE_MON, arg);
            } else if globby && timed {
                self.stop_timer(crate::timer::SHRINK_GLOB, arg);
            }
        } else if is_magic_bag(self.objects.get(container).kind)
            && self.objects.magic_bag_explodes(&mut self.rng, object, 0)
        {
            self.object_blows_up_container(object, container, on_floor, was_unpaid);
            self.update_status_lines();
            return -1;
        }
        let into = self.the_object_name(container);
        let name = self.full_object_name(object);
        self.you(&format!("put {name} into {into}."));
        self.add_to_container(container, object);
        self.objects.get_mut(container).weight =
            self.objects.weight(&self.catalog, container) as u32;
        self.update_status_lines();
        1
    }

    /// Takes `object` out of the current container: 1 if it came out, 0 if
    /// not, -1 to stop.
    /// C: pickup.c:out_container()
    pub(crate) fn out_container(&mut self, item: ObjectId) -> i32 {
        let container = self
            .context
            .loop_state
            .current_container
            .expect("use_container() sets the current container for its menus");
        let is_gold = self.objects.get(item).class == COIN_CLASS;
        if is_gold {
            self.objects.get_mut(item).weight = self.objects.weight(&self.catalog, item) as u32;
        }
        if self.hero_touches_artifact(item) == crate::object::artifact::ArtifactTouch::Evaded {
            return 0;
        }
        if self.fatal_corpse_mistake(item) {
            return -1;
        }
        let mut count = self.objects.get(item).quantity;
        let result = self.lift_object(item, Some(container), &mut count, false);
        if result <= 0 {
            return result;
        }
        let mut item = item;
        let o = self.objects.get(item);
        if o.quantity != count && o.kind != LOADSTONE {
            item = self.split_object(item, count);
        }
        self.extract_object(item);
        self.objects.get_mut(container).weight =
            self.objects.weight(&self.catalog, container) as u32;
        if self.objects.get(container).kind == ICE_BOX {
            self.removed_from_icebox(item);
        }
        let c = self.objects.get(container);
        let (container_x, container_y) = (c.position.x, c.position.y);
        if !self.objects.get(item).unpaid
            && !self.objects.carried(container)
            && self.is_costly_spot(container_x, container_y)
        {
            let o = self.objects.get_mut(item);
            o.position = Coord {
                x: container_x,
                y: container_y,
            };
            self.add_to_bill(item, false, false, false);
        }
        if self.objects.is_pick(&self.catalog, item) {
            self.shopkeeper_sees_pick(item);
        }
        let object = self.add_to_inventory(item);
        self.pickup_print_inventory(object, count, "removing");
        if is_gold {
            self.update_status_lines();
        }
        1
    }

    /// Lets `object`, out of an ice box, age again.
    /// C: pickup.c:removed_from_icebox()
    pub(crate) fn removed_from_icebox(&mut self, object: ObjectId) {
        let moves = self.clock.moves;
        let o = self.objects.get_mut(object);
        if age_is_relative(o.kind) {
            return;
        }
        o.age = moves - o.age;
        if o.kind == CORPSE {
            // A corpse that remembers its monster isn't cancelled by the cold.
            if let Some(m) = o.extensions.as_mut().and_then(|x| x.monster.as_mut()) {
                m.cancelled = false;
            }
            // Only an ice troll's revives.
            // C `norevive`.
            o.corrosion = u8::from(o.corpse_species != i32::from(PM_ICE_TROLL.0));
            self.start_corpse_timeout(object);
        } else if o.globby {
            self.start_glob_timeout(object, 0);
        }
    }

    /// Finds out whether the cat in `box_` is alive. Unless it `acts`, nothing
    /// is said and a living cat stays in the box.
    /// C: pickup.c:observe_quantum_cat()
    pub(crate) fn observe_quantum_cat(&mut self, box_: ObjectId, acts: bool) {
        let is_alive = self.rng.below(2) == 0;
        if let Some((x, y)) = self.object_location(box_) {
            let o = self.objects.get_mut(box_);
            o.position.x = x;
            o.position.y = y;
        }
        if is_alive && !acts {
            return;
        }
        if is_alive {
            let o = self.objects.get(box_);
            let (x, y, dead) = (o.position.x, o.position.y, o.contents);
            let flags = NO_MINVENT | MM_ADJACENTOK | MM_NOMSG;
            // Otherwise the cat stays undecided.
            if let Some(cat) = self.make_monster(Some(PM_HOUSECAT), Coord { x, y }, flags) {
                self.monsters.get_mut(cat).peaceful = true;
                self.set_malign(cat);
                if self.can_spot_monster(cat) {
                    let name = self.monster_name_upper(cat);
                    self.print_message(&format!("{name} inside the box is still alive!"));
                } else {
                    let foot = self
                        .hero
                        .body_part(&self.catalog, crate::monster::body_parts::FOOT);
                    self.you(&format!("think something brushed your {foot}."));
                }
                self.monsters.name_monster(cat, "Schroedinger's Cat");
                if let Some(dead) = dead {
                    self.extract_object(dead);
                    self.free_object_tree(dead);
                }
                let weight = self.objects.weight(&self.catalog, box_) as u32;
                let o = self.objects.get_mut(box_);
                o.weight = weight;
                o.special = 0;
                // Give experience points for releasing live cat.
                if !self.context.action.monster_moving {
                    self.more_experienced(10, 20);
                    self.check_new_experience_level();
                }
            }
            return;
        }
        self.objects.get_mut(box_).special = 0;
        if acts {
            let cat = if self.hero.hallucination() {
                self.program
                    .random_monster_name(&self.catalog, &mut self.rng)
            } else {
                "housecat".to_owned()
            };
            self.print_message_the(&format!("{cat} inside the box is dead!"));
        }
        if let Some(cat) = self.objects.get(box_).contents {
            self.objects.get_mut(cat).age = self.clock.moves;
            self.set_corpse_species(cat, i32::from(PM_HOUSECAT.0));
            self.name_object(cat, "Schroedinger's Cat", 0);
            if !self.context.action.monster_moving {
                self.more_experienced(20, 10);
                self.check_new_experience_level();
            }
        }
    }

    /// Uses container `object`, `held` or on the floor.
    /// C: pickup.c:use_container()
    pub(crate) fn use_container(
        &mut self,
        item: ObjectId,
        held: bool,
        more_containers: bool,
    ) -> CommandResult {
        let mut used = CommandResult::OK;
        self.context.loop_state.abort_looting = false;
        self.context.loop_state.first_sale = true;
        if !self.hero_has_hands() {
            return CommandResult::OK;
        }
        if !self.objects.get(item).lock_known {
            self.objects.get_mut(item).lock_known = true;
            if held {
                self.update_inventory();
            }
        }
        let o = self.objects.get(item);
        if o.locked {
            let name = self.the_object_with_verb(item, Some("are"));
            self.print_message(&format!("{name} locked."));
            if held {
                self.you("must put it down to unlock.");
            }
            return CommandResult::OK;
        }
        if o.trapped {
            if held {
                let name = self.the_object_name(item);
                self.you(&format!("open {name}..."));
            }
            self.opening_springs_trap(item, "opening a container");
            self.context.loop_state.abort_looting = true;
            return CommandResult::TIME;
        }
        self.context.loop_state.current_container = Some(item);
        let quantum_cat = self.objects.is_schroedingers_box(item);
        if quantum_cat {
            self.observe_quantum_cat(item, true);
            used = CommandResult::TIME;
        }
        let o = self.objects.get(item);
        let cursed_magic_bag = is_magic_bag(o.kind) && o.cursed && o.contents.is_some();
        if cursed_magic_bag {
            // C works out the weight again only if it lost shop goods.
            let loss = self.bag_of_holding_loss(item, held);
            if loss != 0 {
                used = CommandResult::TIME;
                self.report_lost_goods(loss);
                self.objects.get_mut(item).weight = self.objects.weight(&self.catalog, item) as u32;
            }
        }
        let mut may_put_in = self.hero_extras.carries_besides(&self.objects, item);
        let can_take_out = self.objects.get(item).contents.is_some();
        let mut empty_message = String::new();
        if !can_take_out {
            let now = if quantum_cat || cursed_magic_bag {
                "now "
            } else {
                ""
            };
            empty_message = format!("{} is {now}empty.", self.your_simple_name_capitalized(item));
        }
        let has_menus = matches!(self.flags.menu_style, MENU_PARTIAL | MENU_FULL);
        let c = loop {
            let may_take_out = can_take_out || !self.objects.get(item).contents_known;
            let question = if may_take_out {
                let name = self.fit_name(
                    item,
                    "Do what with ?".len(),
                    |g, o| g.your_object_name(o),
                    |g, o| g.your_simple_name(o),
                );
                format!("Do what with {}?", name.as_deref().unwrap_or("it"))
            } else {
                let tail = " is empty.  Do what with it?";
                let name = self.fit_name(
                    item,
                    tail.len(),
                    |g, o| g.your_object_name_capitalized(o),
                    |g, o| g.your_simple_name_capitalized(o),
                );
                format!("{}{tail}", name.as_deref().unwrap_or("This"))
            };
            let c = if !has_menus {
                self.ask_container_action(&question, may_take_out, may_put_in, more_containers)
            } else if !may_put_in && !may_take_out {
                // Trying both tells why neither can be done.
                b'b'
            } else {
                self.in_or_out_menu(
                    &question,
                    item,
                    may_take_out,
                    may_put_in,
                    used != CommandResult::OK,
                    more_containers,
                )
            };
            if c == b'?' {
                self.explain_container_prompt(more_containers);
                continue;
            }
            if c != b':' {
                break c;
            }
            if !self.objects.get(item).contents_known {
                used = CommandResult::TIME;
            }
            self.container_contents(item);
        };
        if c == b'q' {
            self.context.loop_state.abort_looting = true;
        }
        if c != b'n' && c != b'q' {
            let loot_out = matches!(c, b'o' | b'b' | b'r');
            let mut loot_in = matches!(c, b'i' | b'b' | b'r');
            let mut stash_one = c == b's';
            if loot_out && c != b'r' {
                used |= self.loot_out(item, &empty_message);
                may_put_in = self.hero_extras.carries_besides(&self.objects, item);
            }
            if (loot_in || stash_one) && !may_put_in {
                let else_ = if self.hero_extras.inventory.is_some() {
                    " else"
                } else {
                    ""
                };
                let verb = if stash_one { "stash" } else { "put in" };
                self.you(&format!("don't have anything{else_} to {verb}."));
                loot_in = false;
                stash_one = false;
            }
            if loot_in {
                self.context.loop_state.menu_classes.add(0);
                used |= self.loot(true);
                self.context.loop_state.menu_classes.add(0);
            } else if stash_one
                && let Some(Chosen::Object(object)) = self.get_object("stash", stash_ok, true, true)
            {
                if self.in_container(object) != 0 {
                    used = CommandResult::TIME;
                } else {
                    self.unsplit_object(object);
                }
            }
            // Putting something in might have triggered magic bag explosion.
            if loot_out && c == b'r' && self.context.loop_state.current_container.is_some() {
                used |= self.loot_out(item, &empty_message);
            }
        }
        if used != CommandResult::OK {
            if let Some(container) = self.context.loop_state.current_container {
                self.objects.get_mut(container).contents_known = true;
            }
            self.update_inventory();
        }
        // In case in_container() set it.
        self.context
            .set_sell_mode(crate::shop::dealings::SellMode::Normal);
        if self.context.loop_state.current_container.take().is_none() {
            self.context.loop_state.abort_looting = true;
        }
        used
    }

    /// Takes things out of container `object`, or says it is empty.
    fn loot_out(&mut self, object: ObjectId, empty_message: &str) -> CommandResult {
        if self.objects.get(object).contents.is_none() {
            self.print_message(empty_message);
            let o = self.objects.get_mut(object);
            let learned = !o.contents_known;
            o.contents_known = true;
            return if learned {
                CommandResult::TIME
            } else {
                CommandResult::OK
            };
        }
        self.context.loop_state.menu_classes.add(0);
        let used = self.loot(false);
        self.context.loop_state.menu_classes.add(0);
        used
    }

    /// The name of `object` from `function`, or else `alternative_name`, that fits in a
    /// prompt with `rest` other characters.
    /// C: objnam.c:safe_qbuf()
    pub(crate) fn fit_name(
        &mut self,
        object: ObjectId,
        rest: usize,
        function: fn(&mut Game, ObjectId) -> String,
        alternative_name: fn(&mut Game, ObjectId) -> String,
    ) -> Option<String> {
        let limit = (QBUFSZ - 1).saturating_sub(rest);
        let name = self.short_object_name(object, function, Some(alternative_name), limit);
        (name.len() <= limit).then_some(name)
    }

    /// The name of `object` from `function`, shortened if it is over `limit`
    /// long, in the last resort to the name from `alternative_name`.
    /// C: objnam.c:short_oname()
    pub(crate) fn short_object_name(
        &mut self,
        object: ObjectId,
        function: fn(&mut Game, ObjectId) -> String,
        alternative_name: Option<fn(&mut Game, ObjectId) -> String>,
        limit: usize,
    ) -> String {
        let name = function(self, object);
        if name.len() <= limit {
            return name;
        }
        // Shortens a name the player gave.
        let short = |name: &Option<String>| {
            let s = name.as_deref().filter(|s| s.len() >= 12)?;
            let mut b = s.as_bytes()[..8].to_vec();
            b.extend_from_slice(b"...");
            Some(String::from_utf8_lossy(&b).into_owned())
        };
        let object_type = self.objects.get(object).kind.index();
        let called_name = self.catalog.object_types.called_names[object_type].clone();
        let given_name = self.objects.get(object).given_name().map(str::to_owned);
        let (short_u, short_o) = (short(&called_name), short(&given_name));
        let set_given_name = |g: &mut Game, name: &Option<String>| {
            if let Some(extra) = &mut g.objects.get_mut(object).extensions {
                extra.name.clone_from(name);
            }
        };
        let mut tries = Vec::new();
        if short_u.is_some() {
            tries.push((&short_u, &given_name));
        }
        if short_o.is_some() {
            tries.push((&called_name, &short_o));
        }
        if short_u.is_some() && short_o.is_some() {
            tries.push((&short_u, &short_o));
        }
        let mut found = None;
        for (u, o) in tries {
            self.catalog.object_types.called_names[object_type].clone_from(u);
            set_given_name(self, o);
            let name = function(self, object);
            if name.len() <= limit {
                found = Some(name);
                break;
            }
        }
        // C's last tries restore the names first unless it shortened both.
        if found.is_none() && !(short_u.is_some() && short_o.is_some()) {
            self.catalog.object_types.called_names[object_type].clone_from(&called_name);
            set_given_name(self, &given_name);
        }
        let name = found.unwrap_or_else(|| {
            let o = self.objects.get_mut(object);
            let save = (
                o.buc_known,
                o.erosion_proof_known,
                o.greased,
                o.erosion,
                o.corrosion,
            );
            (
                o.buc_known,
                o.erosion_proof_known,
                o.greased,
                o.erosion,
                o.corrosion,
            ) = (false, false, false, 0, 0);
            let mut name = function(self, object);
            if name.len() > limit
                && let Some(alternative_name) = alternative_name
            {
                name = alternative_name(self, object);
            }
            let o = self.objects.get_mut(object);
            (
                o.buc_known,
                o.erosion_proof_known,
                o.greased,
                o.erosion,
                o.corrosion,
            ) = save;
            name
        });
        self.catalog.object_types.called_names[object_type] = called_name;
        set_given_name(self, &given_name);
        name
    }

    /// Asks what to do with a container, as a key in C's ":oibrsnq?".
    /// C: pickup.c:use_container()
    fn ask_container_action(
        &mut self,
        question: &str,
        may_take_out: bool,
        may_put_in: bool,
        more_containers: bool,
    ) -> u8 {
        let has_help = self.options.instance_flags.cmdassist;
        let choices = [
            (true, ":"),
            (may_take_out, "o"),
            (may_put_in, "i"),
            (may_take_out, "b"),
            (may_put_in, "rs"),
            (true, " "),
            (more_containers, "n"),
            (true, "q"),
            // This lets the player answer 'o' or 'r' too, which are allowed
            // anyway.
            (has_help, " or ?"),
        ];
        let (mut shown, mut hidden) = (String::new(), String::new());
        for (is_shown, keys) in choices {
            if is_shown {
                shown.push_str(keys);
            } else if keys.ends_with('?') {
                hidden.push('?');
            } else {
                hidden.push_str(keys);
            }
        }
        if !hidden.is_empty() {
            shown.push('\x1b');
            shown.push_str(&hidden);
        }
        let default = if more_containers { b'n' } else { b'q' };
        self.ask_yes_no(question, &shown, default, true)
    }

    /// C: pickup.c:explain_container_prompt()
    fn explain_container_prompt(&mut self, more_containers: bool) {
        const TEXT: [&str; 12] = [
            "Container actions:",
            "",
            " : -- Look: examine contents",
            " o -- Out: take things out",
            " i -- In: put things in",
            " b -- Both: first take things out, then put things in",
            " r -- Reversed: put things in, then take things out",
            " s -- Stash: put one item in",
            "",
            " n -- Next: loot next selected container",
            " q -- Quit: finished",
            " ? -- Help: display this text.",
        ];
        let window = self.window.create_window(WindowKind::Text);
        for line in TEXT.into_iter().chain([""]) {
            if more_containers || !line.starts_with(" n ") {
                self.window.put_string(window, TextAttribute::NONE, line);
            }
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    /// Takes things out of the current container, or with `put_in` puts
    /// things in, asking in the way the `menustyle` option says.
    /// C: pickup.c:traditional_loot()
    fn loot(&mut self, put_in: bool) -> CommandResult {
        let earlier = if self.flags.menu_style == MENU_TRADITIONAL {
            let container = self
                .context
                .loop_state
                .current_container
                .expect("use_container() sets the current container for its menus");
            let (task, head) = if put_in {
                (Task::PutIn, self.hero_extras.inventory)
            } else {
                self.context.loop_state.pickup_encumbrance = 0;
                (Task::TakeOut, self.objects.get(container).contents)
            };
            let objects = self.objects.object_chain(head);
            // The prompt names the container; the messages about each item
            // keep the short verb.
            let prefix = if put_in { "put into " } else { "take out of " };
            let action = self.query_about(container, prefix, "", "it");
            match self.ask_for_classes(&action, &objects) {
                ClassAnswer::Cancelled => return CommandResult::OK,
                ClassAnswer::Menu { everything } => Some(everything),
                ClassAnswer::Classes(chosen) => {
                    let classes = if chosen.one_at_a_time {
                        &[]
                    } else {
                        &chosen.classes[..]
                    };
                    let count = self.act_on_each(task, classes, chosen.everything, 0, None);
                    return if count != 0 {
                        CommandResult::TIME
                    } else {
                        CommandResult::OK
                    };
                }
            }
        } else {
            None
        };
        // C turns menu_loot()'s result into a boolean, 1 or 0.
        CommandResult::from_bits_retain(i32::from(self.menu_loot(put_in, earlier).bits() > 0))
    }

    /// Takes things out of the current container, or with `put_in` puts
    /// things in, as picked from menus: for an `earlier` choice of everything
    /// or of classes, or else one asked for here.
    /// C: pickup.c:menu_loot()
    fn menu_loot(&mut self, put_in: bool, earlier: Option<bool>) -> CommandResult {
        let container = self
            .context
            .loop_state
            .current_container
            .expect("use_container() sets the current container for its menus");
        self.context.loop_state.pickup_encumbrance = 0;
        let head = |g: &Game| {
            if put_in {
                g.hero_extras.inventory
            } else {
                g.objects.get(container).contents
            }
        };
        let flags = CategoryFlags {
            all_types: true,
            choose_all: true,
            buc_types: true,
            just_picked: true,
            ..CategoryFlags::default()
        };
        // Name the container so it's clear what is being loaded or unloaded.
        let prompt = if put_in {
            "Put what type of objects into "
        } else {
            "Take what type of objects out of "
        };
        let style = self.flags.menu_style;
        let mut all = earlier.unwrap_or(style != MENU_FULL);
        let mut picks = Vec::new();
        if earlier.is_none() && style == MENU_FULL {
            let prompt = self.query_about(container, prompt, "?", "it");
            picks = self.query_category(&prompt, head(self), flags, PICK_ANY);
            if picks.is_empty() {
                return CommandResult::OK;
            }
        }
        let (mut everything, mut auto_pick) = (false, false);
        let mut picked_before = None;
        for (id, count) in picks {
            if id == i32::from(b'A') {
                everything = true;
                auto_pick = true;
            } else if id == ALL_TYPES_SELECTED {
                all = true;
            } else {
                if put_in && id == i32::from(b'P') {
                    picked_before = Some(count.max(0));
                }
                self.context.loop_state.menu_classes.add(id);
                everything = false;
            }
        }
        let list = self.objects.object_chain(head(self));
        let just: Vec<ObjectId> = list
            .iter()
            .copied()
            .filter(|&o| self.objects.get(o).previously_picked_up)
            .collect();
        let mut n_looted = 0;
        if auto_pick {
            if !put_in {
                self.objects.get_mut(container).contents_known = true;
            }
            for object in list {
                if everything || all || self.allow_category(object) {
                    let result = self.move_item(object, put_in);
                    if result < 0 {
                        break;
                    }
                    n_looted += result;
                }
            }
        } else if let (Some(count), [only]) = (picked_before, &just[..]) {
            n_looted = 1;
            let mut object = *only;
            if count > 0 && count < self.objects.get(object).quantity {
                object = self.split_object(object, count);
            }
            self.in_container(object);
        } else {
            if !put_in {
                self.objects.get_mut(container).contents_known = true;
            }
            let mut allowed = Vec::new();
            for object in list {
                if all || self.allow_category(object) {
                    allowed.push(object);
                }
            }
            let flags = ObjectListFlags {
                use_inventory_letters: put_in && self.flags.invlet_constant,
                in_inventory_order: true,
                include_venom: true,
                ..ObjectListFlags::default()
            };
            let prompt = if put_in {
                "Put what into "
            } else {
                "Take what out of "
            };
            let prompt = self.query_about(container, prompt, "?", "it");
            let picks = self
                .query_object_list(&prompt, &allowed, flags, PICK_ANY)
                .unwrap_or_default();
            n_looted = picks.len() as i32;
            for (picked, count) in picks {
                let mut object = picked;
                if count > 0 && count < self.objects.get(object).quantity {
                    object = self.split_object(object, count);
                }
                let result = self.move_item(object, put_in);
                if result <= 0 && object != picked {
                    self.unsplit_object(object);
                }
                if result < 0 {
                    break;
                }
            }
        }
        if n_looted != 0 {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// Puts `object` into the current container or takes it out.
    fn move_item(&mut self, object: ObjectId, put_in: bool) -> i32 {
        if put_in {
            self.in_container(object)
        } else {
            self.out_container(object)
        }
    }

    /// Asks what to do with container `object`, as a key in C's
    /// ":oibrsnq".
    /// C: pickup.c:in_or_out_menu()
    fn in_or_out_menu(
        &mut self,
        prompt: &str,
        object: ObjectId,
        can_take_out: bool,
        may_put_in: bool,
        already_used: bool,
        more_containers: bool,
    ) -> u8 {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let name = self.the_simple_object_name(object);
        let both = |ok: bool, s: &'static str| if ok { s } else { "" };
        let mut items = vec![(b':', format!("Look inside {name}"))];
        if can_take_out {
            items.push((b'o', "take something out".to_owned()));
        }
        if may_put_in {
            items.push((b'i', "put something in".to_owned()));
        }
        if can_take_out {
            let both = both(may_put_in, "both; ");
            items.push((b'b', format!("{both}take out, then put in")));
        }
        if may_put_in {
            let both = both(can_take_out, "both reversed; ");
            items.push((b'r', format!("{both}put in, then take out")));
        }
        let lootabc = self.flags.lootabc;
        let key = |key: u8| match key {
            _ if !lootabc => key,
            b'o' => b'a',
            b'i' => b'b',
            b'b' => b'c',
            b'r' => b'd',
            b's' => b'e',
            _ => key,
        };
        let mut lines: Vec<u8> = Vec::new();
        for (ch, text) in items {
            self.add_choice(win, key(ch), &text, MENU_ITEMFLAGS_NONE);
            lines.push(ch);
        }
        if may_put_in {
            let name = self.the_simple_object_name(object);
            let text = format!("stash one item into {name}");
            self.add_choice(win, key(b's'), &text, MENU_ITEMFLAGS_NONE);
            lines.push(b's');
        }
        self.add_menu_text(win, "");
        lines.push(0);
        if more_containers {
            self.add_choice(
                win,
                key(b'n'),
                "loot next container",
                MENU_ITEMFLAGS_SELECTED,
            );
            lines.push(b'n');
        }
        let quit_flags = if more_containers {
            MENU_ITEMFLAGS_NONE
        } else {
            MENU_ITEMFLAGS_SELECTED
        };
        let quit = if already_used { "done" } else { "do nothing" };
        self.add_choice(win, key(b'q'), quit, quit_flags);
        lines.push(b'q');
        self.window.end_menu(win, Some(prompt));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        let default = if more_containers { b'n' } else { b'q' };
        match picks {
            None => b'q',
            // A port can give the preselected choice as well as another.
            Some(picks) => picks
                .iter()
                .map(|p| lines[p.line])
                .find(|&k| picks.len() == 1 || k != default)
                .unwrap_or(default),
        }
    }

    /// Lists what container `box_` holds.
    fn container_contents(&mut self, box_: ObjectId) {
        if !is_container(self.objects.get(box_).kind) {
            return;
        }
        if !self.show_contents(&[box_], false) && self.objects.get(box_).kind != BAG_OF_TRICKS {
            let name = capitalized(self.the_simple_object_name(box_));
            self.print_message(&format!("{name} is empty."));
            let win = self.interface.windows.message;
            self.window.display_window(win, false);
        }
    }

    /// Lists what each container in `boxes` holds, and identifies it all and
    /// goes on with the containers inside if `identified`, as at the end of the
    /// game: true if there was anything.
    /// C: end.c:container_contents()
    pub(crate) fn show_contents(&mut self, boxes: &[ObjectId], identified: bool) -> bool {
        let mut any = false;
        for &box_ in boxes {
            let o = self.objects.get(box_);
            if !is_container(o.kind) && o.kind != STATUE {
                continue;
            }
            if !o.contents_known || (identified && !o.lock_known) {
                let o = self.objects.get_mut(box_);
                o.contents_known = true; // We're looking at the contents now.
                o.lock_known |= identified;
                self.update_inventory();
            }
            let o = self.objects.get(box_);
            let contents = self.objects.object_chain(o.contents);
            if o.kind == BAG_OF_TRICKS || contents.is_empty() {
                continue;
            }
            any = true;
            let win = self.window.create_window(WindowKind::Menu);
            let cat = self.objects.is_schroedingers_box(box_);
            let name = self.the_object_name(box_);
            let title = format!("Contents of {name}:");
            self.window.put_string(win, TextAttribute::NONE, &title);
            let dumping = self.options.instance_flags.in_dumplog;
            if !dumping {
                self.window.put_string(win, TextAttribute::NONE, "");
            }
            if cat {
                self.window
                    .put_string(win, TextAttribute::NONE, "  Schroedinger's cat!");
            } else {
                for object in self.sort_loot_for_menu(&contents, false) {
                    if identified {
                        let kind = self.objects.get(object).kind;
                        self.discover_object(kind, true, true, false);
                        let tin = kind == TIN;
                        let known = self.objects.get(object).contents_known;
                        self.objects.mark_as_identified(object);
                        if tin {
                            // C does not count a tin as a container here.
                            self.objects.get_mut(object).contents_known = known;
                        }
                    }
                    let line = format!("  {}", self.full_object_name_with_price(object));
                    self.window.put_string(win, TextAttribute::NONE, &line);
                }
            }
            if dumping {
                self.dump_line("");
            }
            self.window.display_window(win, true);
            self.destroy_window(win);
            if identified {
                let inside = self.objects.object_chain(self.objects.get(box_).contents);
                self.show_contents(&inside, true);
            }
        }
        any
    }

    /// The `#tip` command.
    /// C: pickup.c:dotip()
    pub(crate) fn tip_command(&mut self) -> CommandResult {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let boxes = self.level.containers_at(&self.objects, x, y);
        let one_by_one = self.flags.menu_style == MENU_TRADITIONAL;
        if !boxes.is_empty()
            && (!self.options.instance_flags.menu_requested || (one_by_one && boxes.len() > 1))
        {
            let what = if !self.flags.verbose {
                "a container"
            } else if boxes.len() > 1 {
                "one"
            } else {
                "it"
            };
            let msg = format!("You can't tip {what} while carrying so much.");
            if !self.check_capacity(Some(&msg)) && self.able_to_loot(false) {
                if boxes.len() == 1 || self.options.instance_flags.menu_requested {
                    for &contained in &boxes {
                        // Only counts where it could be tipped; no menu.
                        let suffix = if self.count_tip_targets(contained) == 0 {
                            let at = self.objects.get(contained).position;
                            let surface = self.surface(at.x, at.y);
                            format!(" here, tip it onto the {surface}?")
                        } else {
                            " here, tip it?".to_owned()
                        };
                        let query = self.query_about(contained, "There is ", &suffix, "container");
                        match self.ask_yes_no(&query, "ynq", b'q', true) {
                            b'q' => return CommandResult::OK,
                            b'n' => {}
                            _ => {
                                self.tip_container(contained);
                                return CommandResult::TIME;
                            }
                        }
                    }
                } else {
                    let result = self.choose_tip_container_menu(&boxes);
                    if result != CommandResult::OK {
                        return result;
                    }
                }
            }
        }
        let contained = match self.get_object("tip", tip_ok, false, true) {
            Some(Chosen::Object(contained)) => contained,
            _ => return CommandResult::CANCEL,
        };
        let o = self.objects.get(contained);
        let object_type = o.kind;
        if is_container(object_type) || object_type == HORN_OF_PLENTY {
            self.tip_container(contained);
            return CommandResult::TIME;
        }
        let spillage = if is_candle(object_type) && o.lit {
            Some("wax")
        } else if (object_type == POT_OIL && o.lit)
            || (object_type == OIL_LAMP && o.age != 0)
            || (object_type == MAGIC_LAMP && o.special != 0)
        {
            Some("oil")
        } else if object_type == CAN_OF_GREASE && o.special > 0 {
            Some("grease")
        } else if matches!(object_type, FOOD_RATION | CRAM_RATION | LEMBAS_WAFER) {
            Some("crumbs")
        } else if o.class == VENOM_CLASS {
            Some("venom")
        } else {
            None
        };
        if let Some(spillage) = spillage {
            let tense = |verb| verb_tense(Some(spillage), verb);
            let more = if self.is_pool(x, y) {
                format!(" and gradually {}", tense("dissipate"))
            } else if self.level.is_lava(x, y) {
                format!(" and immediately {} away", tense("burn"))
            } else {
                String::new()
            };
            let spill = tense("spill");
            let floor = self.surface(x, y);
            self.print_message(&format!("Some {spillage} {spill} onto the {floor}{more}."));
            if object_type == CAN_OF_GREASE {
                self.consume_object_charge(contained);
            }
            return CommandResult::TIME;
        }
        if self.objects.get(contained).class == POTION_CLASS {
            let name = self.object_name(contained);
            let are = self.objects.object_tense(&self.catalog, contained, "are");
            self.print_message_the(&format!("{name} {are} securely sealed."));
        } else if Some(contained) == self.hero_extras.worn.helmet {
            return if self.hero_tips_hat() {
                CommandResult::TIME
            } else {
                CommandResult::OK
            };
        } else if object_type == STATUE {
            self.print_message("Nothing interesting happens.");
        } else {
            self.print_message("Nothing happens.");
        }
        CommandResult::OK
    }

    /// Asks which of floor containers `boxes` to tip, or something
    /// carried (`ECMD_OK`).
    /// C: pickup.c:choose_tip_container_menu()
    fn choose_tip_container_menu(&mut self, boxes: &[ObjectId]) -> CommandResult {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        for &b in boxes {
            let name = self.full_object_name(b);
            self.add_object_choice(win, b, 0, &name);
        }
        if self.hero_extras.inventory.is_some() {
            self.add_menu_text(win, "");
            let ch = if boxes.len() <= usize::from(b'i' - b'a') && !self.flags.lootabc {
                b'i'
            } else {
                0
            };
            self.add_choice(
                win,
                ch,
                "tip something being carried",
                MENU_ITEMFLAGS_SELECTED,
            );
        }
        self.window.end_menu(win, Some("Tip which container?"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        let Some(picks) = picks else {
            return CommandResult::CANCEL;
        };
        match picks.iter().find_map(|p| boxes.get(p.line).copied()) {
            Some(b) => {
                self.tip_container(b);
                CommandResult::TIME
            }
            None => CommandResult::OK,
        }
    }

    /// Empties container `box_` onto the floor or into another.
    /// C: pickup.c:tipcontainer()
    fn tip_container(&mut self, box_: ObjectId) {
        if let Some((x, y)) = self.object_location(box_) {
            let o = self.objects.get_mut(box_);
            o.position.x = x;
            o.position.y = y;
        }
        let Some(mut target) = self.tip_container_target(box_) else {
            return;
        };
        let b = self.objects.get(box_);
        let (box_x, box_y) = (b.position.x, b.position.y);
        let in_shop = self.is_costly_spot(box_x, box_y);
        let maybe_shop_goods = !self.objects.carried(box_) && in_shop;
        if self.tip_container_checks(box_, target, false) != TipCheck::Ok {
            return;
        }
        if let Some(t) = target
            && self.tip_container_checks(t, None, true) != TipCheck::Ok
        {
            return;
        }
        let o = self.objects.get(box_);
        let (object_x, object_y) = (o.position.x, o.position.y);
        let source_held = o.location == crate::object::OBJ_INVENT;
        let icebox = o.kind == ICE_BOX;
        let cursed_magic_bag = is_magic_bag(o.kind) && o.cursed;
        let contents = self.objects.object_chain(o.contents);
        // Only a carried container can be the target.
        let destination_held = target.is_some();
        let swallowed = self.hero.swallowed;
        let high_drop = !swallowed && !self.can_reach_floor(true);
        let altarizing = !swallowed
            && self
                .level
                .cell(self.hero.position)
                .expect("the hero is on the map")
                .terrain
                == Terrain::Altar;
        let mut terse = !(high_drop || altarizing || in_shop);
        let mut loss = 0;
        self.objects.get_mut(box_).contents_known = true;
        let many = contents.len() > 1;
        if let Some(t) = target {
            let into = self.the_object_name(t);
            let what = if many {
                "Objects tumble"
            } else {
                "An object tumbles"
            };
            self.print_message(&format!("{what} into {into}."));
        } else {
            let what = if many {
                "Objects spill"
            } else {
                "An object spills"
            };
            self.print_message(&format!("{what} out{}", if terse { ':' } else { '.' }));
        }
        for (i, &object) in contents.iter().enumerate() {
            let last = i + 1 == contents.len();
            self.extract_object(object);
            let o = self.objects.get_mut(object);
            o.position.x = object_x;
            o.position.y = object_y;
            if icebox {
                self.removed_from_icebox(object);
            } else if cursed_magic_bag && is_bag_of_holding_item_gone(&mut self.rng) {
                loss += self.magic_bag_item_gone(source_held, object, false);
                terse = false;
                continue;
            }
            if maybe_shop_goods {
                self.add_to_bill(object, false, false, true);
            }
            // Prices are left out of what follows.
            let unpriced = i32::from(maybe_shop_goods);
            self.options.instance_flags.suppress_price += unpriced;
            if let Some(t) = target {
                if is_magic_bag(self.objects.get(t).kind)
                    && self.objects.magic_bag_explodes(&mut self.rng, object, 0)
                {
                    let his = self.flags.hero_his();
                    let text = format!("just blew up {his} bag of holding via tipping");
                    self.live_log(crate::command::chronicle::LOG_ACHIEVEMENT, &text);
                    // Explicitly mention what item is triggering explosion.
                    let name = self.full_object_name(object);
                    let tumble = self.objects.object_tense(&self.catalog, object, "tumble");
                    self.urgent_message(&format!(
                        "As {name} {tumble} inside, you are blasted by a magical explosion!"
                    ));
                    // Keep the bag until it's used up below.
                    self.objects.get_mut(t).in_use = true;
                    // If putting one bag of holding into another, first blow
                    // up the one going in, then the one it's going into.
                    if self.objects.get(object).kind == BAG_OF_HOLDING {
                        self.bag_of_holding_explodes(object, !source_held);
                    }
                    self.free_object_tree(object);
                    self.bag_of_holding_explodes(t, !destination_held);
                    self.use_up(t);
                    target = None; // It's gone; stop tipping.
                    let damage = self.rng.dice(6, 6);
                    self.lose_hit_points(damage, "magical explosion");
                    self.options.instance_flags.suppress_price -= unpriced;
                    break;
                }
                self.add_to_container(t, object);
                self.options.instance_flags.suppress_price -= unpriced;
                continue;
            }
            if high_drop {
                self.objects.get_mut(object).how_lost = LOST_DROPPED;
                self.hit_floor(object, true);
                self.options.instance_flags.suppress_price -= unpriced;
                continue;
            }
            if altarizing {
                self.altar_object(object);
            } else if !terse {
                let name = self.full_object_name_capitalized(object);
                let drop = self.objects.object_tense(&self.catalog, object, "drop");
                let floor = self.surface(object_x, object_y);
                self.print_message(&format!("{name} {drop} to the {floor}."));
            } else {
                let name = self.full_object_name(object);
                self.print_message(&format!("{name}{}", if last { '.' } else { ',' }));
                self.options.instance_flags.last_msg = PLNMSG_OBJNAM_ONLY;
            }
            self.objects.get_mut(object).how_lost = LOST_DROPPED;
            self.drop_free(object, false);
            if self.options.instance_flags.last_msg != PLNMSG_OBJNAM_ONLY {
                terse = false;
            }
            self.options.instance_flags.suppress_price -= unpriced;
        }
        self.report_lost_goods(loss);
        self.objects.get_mut(box_).weight = self.objects.weight(&self.catalog, box_) as u32;
        if let Some(t) = target {
            self.objects.get_mut(t).weight = self.objects.weight(&self.catalog, t) as u32;
        }
        if source_held || destination_held {
            self.encumbrance_message();
            self.update_inventory();
        }
    }

    /// Asks where to tip `box_`: a carried container, or `Some(None)`
    /// for the floor, without asking when there is nothing but the floor;
    /// `None` if cancelled.
    /// C: pickup.c:tipcontainer_gettarget()
    fn tip_container_target(&mut self, box_: ObjectId) -> Option<Option<ObjectId>> {
        if self.count_tip_targets(box_) == 0 {
            return Some(None); // Nothing but the floor.
        }
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        // Tipping onto the floor does not need free hands.
        let hero = self.hero.position;
        let surface = self.surface(hero.x, hero.y);
        self.add_choice(
            win,
            b'-',
            &format!("on the {surface}"),
            MENU_ITEMFLAGS_SELECTED,
        );
        self.add_menu_text(win, "");
        // The container each menu line picks.
        let mut lines: Vec<Option<ObjectId>> = vec![None, None];
        let mut hands = None;
        for object in self.tip_target_candidates(box_) {
            let hands_available = match hands {
                Some(h) => h,
                None => *hands.insert(self.hero_has_hands()),
            };
            let o = self.objects.get(object);
            let excluded = !hands_available || (o.locked && o.lock_known);
            let letter = o.inventory_letter as u8;
            let name = self.full_object_name(object);
            let glyph = self.object_to_glyph(object);
            let (letter, text) = if excluded {
                (0, format!("    {name}"))
            } else {
                (letter, name)
            };
            self.add_menu(
                win,
                glyph,
                letter,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                &text,
                MENU_ITEMFLAGS_NONE,
                !excluded,
            );
            lines.push(Some(object));
        }
        let name = self.full_object_name(box_);
        self.window
            .end_menu(win, Some(&format!("Where to tip the contents of {name}")));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        picks.map(|picks| picks.iter().find_map(|p| lines[p.line]))
    }

    /// How many carried containers `box_` could be tipped into; asks, as
    /// the menu will again, whether the hero has hands for it.
    /// C: pickup.c:tipcontainer_gettarget()
    fn count_tip_targets(&mut self, box_: ObjectId) -> usize {
        let mut count = 0;
        let mut hands = None;
        for object in self.tip_target_candidates(box_) {
            let hands_available = match hands {
                Some(h) => h,
                None => *hands.insert(self.hero_has_hands()),
            };
            let o = self.objects.get(object);
            if hands_available && !(o.locked && o.lock_known) {
                count += 1;
            }
        }
        count
    }

    /// The carried containers other than `box_` that tipping it offers,
    /// leaving out a known bag of tricks.
    /// C: pickup.c:tipcontainer_gettarget()
    fn tip_target_candidates(&self, box_: ObjectId) -> Vec<ObjectId> {
        let mut candidates = self.objects.object_chain(self.hero_extras.inventory);
        candidates.retain(|&object| {
            let o = self.objects.get(object);
            let object_type = o.kind;
            object != box_
                && is_container(object_type)
                && !(object_type == BAG_OF_TRICKS
                    && o.description_known
                    && self.catalog.object_types.types[object_type.index()].name_known)
        });
        candidates
    }

    /// Whether container `box_` can be tipped, into `target` if given;
    /// an empty one only if `allow_empty`.
    /// C: pickup.c:tipcontainer_checks()
    fn tip_container_checks(
        &mut self,
        box_: ObjectId,
        target: Option<ObjectId>,
        allow_empty: bool,
    ) -> TipCheck {
        if let Some(t) = target
            && self.objects.get(t).kind == BAG_OF_TRICKS
        {
            self.use_bag_of_tricks(t, false);
            return TipCheck::No;
        }
        let o = self.objects.get(box_);
        let carried = o.location == crate::object::OBJ_INVENT;
        if !o.lock_known {
            self.objects.get_mut(box_).lock_known = true;
            if carried {
                self.update_inventory();
            }
        }
        let o = self.objects.get(box_);
        let (object_type, trapped) = (o.kind, o.trapped);
        if o.locked {
            let name = capitalized(self.the_simple_object_name(box_));
            self.print_message(&format!("{name} is locked."));
            TipCheck::No
        } else if trapped {
            // We're not reaching inside but we're still handling it...
            self.opening_springs_trap(box_, "tipping a container");
            TipCheck::No
        } else if matches!(object_type, BAG_OF_TRICKS | HORN_OF_PLENTY) {
            if let Some(t) = target
                && self.tip_container_checks(t, None, true) != TipCheck::Ok
            {
                return TipCheck::No;
            }
            let bag = object_type == BAG_OF_TRICKS;
            let o = self.objects.get(box_);
            let (old_special, x, y) = (o.special, o.position.x, o.position.y);
            let on_bill = !carried && !o.no_charge && self.is_costly_spot(x, y);
            if on_bill {
                self.add_to_bill(box_, false, false, true);
            }
            let mut total_seen = 0;
            loop {
                let made = if bag {
                    let (made, seen) = self.use_bag_of_tricks(box_, true);
                    total_seen += seen;
                    made
                } else {
                    self.use_horn_of_plenty(box_, true, target)
                };
                if made == 0 || self.objects.get(box_).special <= 0 {
                    break;
                }
            }
            if self.objects.get(box_).special < old_special {
                if bag && total_seen == 0 {
                    self.print_message("Nothing seems to happen.");
                }
                // The fee wants to see a non-zero charge count.
                self.objects.get_mut(box_).special = old_special;
                self.charge_for_use(box_, true);
                let o = self.objects.get_mut(box_);
                o.special = 0;
                o.contents_known = true;
            }
            if on_bill && let Some(shopkeeper) = self.shopkeeper_of(self.level.shop_room_at(x, y)) {
                self.take_off_bill(box_, shopkeeper);
            }
            TipCheck::No
        } else if self.objects.is_schroedingers_box(box_) {
            self.observe_quantum_cat(box_, true);
            let has_corpse = self.objects.get(box_).contents.is_some();
            if !has_corpse {
                // Evidently a live cat came out.
                let your = capitalized(self.shopkeeper_your(box_));
                self.print_message(&format!("{your}box is now empty."));
            }
            self.objects.get_mut(box_).contents_known = true;
            if has_corpse || allow_empty {
                TipCheck::Ok
            } else {
                TipCheck::No
            }
        } else if !allow_empty && o.contents.is_none() {
            self.objects.get_mut(box_).contents_known = true;
            let name = capitalized(self.the_simple_object_name(box_));
            self.print_message(&format!("{name} is empty."));
            TipCheck::No
        } else {
            TipCheck::Ok
        }
    }

    /// Whether lit `object` is seen to go out.
    pub(crate) fn sees_light_go_out(&self, object: ObjectId) -> bool {
        if self.objects.get(object).location == crate::object::OBJ_MINVENT {
            self.object_location(object)
                .is_some_and(|(x, y)| self.display.vision.can_see_location(x, y))
        } else {
            !self.hero.blind()
        }
    }

    /// Puts out `object` if it is a lit candle or candelabrum.
    /// C: apply.c:snuff_candle()
    pub(crate) fn snuff_candle(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let candle = is_candle(o.kind);
        if !o.lit || (!candle && o.kind != CANDELABRUM_OF_INVOCATION) {
            return false;
        }
        if self.sees_light_go_out(object) {
            let o = self.objects.get(object);
            let many = if candle {
                o.quantity > 1
            } else {
                o.special > 1
            };
            let your = capitalized(self.shopkeeper_your(object));
            let holder = if candle { "" } else { "candelabrum's " };
            let (s, are) = if many { ("s'", "s are") } else { ("'s", " is") };
            self.print_message(&format!("{your}{holder}candle{s} flame{are} extinguished."));
        }
        self.end_burn(object, true);
        true
    }
}

/// C macro: obj.h:age_is_relative()
pub(crate) fn age_is_relative(object_type: ObjectTypeId) -> bool {
    matches!(
        object_type,
        BRASS_LANTERN | OIL_LAMP | CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE | POT_OIL
    )
}

impl Level {
    /// The containers at (`x`, `y`), top first.
    /// C: pickup.c:container_at()
    pub(crate) fn containers_at(&self, objects: &ObjectStore, x: i16, y: i16) -> Vec<ObjectId> {
        objects
            .next_here_chain(self.objects_at[crate::dungeon::level::cell_index(x, y)])
            .into_iter()
            .filter(|&o| is_container(objects.get(o).kind))
            .collect()
    }
}

impl HeroExtras {
    /// Whether the hero carries something besides `container`.
    fn carries_besides(&self, objects: &ObjectStore, container: ObjectId) -> bool {
        self.inventory
            .is_some_and(|o| o != container || objects.get(o).next.is_some())
    }
}

/// C: pickup.c:is_boh_item_gone()
fn is_bag_of_holding_item_gone(rng: &mut GameRng) -> bool {
    rng.below(13) == 0
}

impl ObjectStore {
    /// C macro: obj.h:SchroedingersBox()
    pub(crate) fn is_schroedingers_box(&self, object: ObjectId) -> bool {
        let o = self.get(object);
        o.kind == LARGE_BOX && o.special == 1
    }

    /// Whether putting `object` into a magic bag makes it explode.
    /// C: pickup.c:mbag_explodes()
    fn magic_bag_explodes(&self, rng: &mut GameRng, object: ObjectId, depth_in: i32) -> bool {
        let o = self.get(object);
        let (object_type, special, contained) = (o.kind, o.special, o.contents);
        if (object_type == WAN_CANCELLATION || object_type == BAG_OF_TRICKS) && special <= 0 {
            return false;
        }
        if (is_magic_bag(object_type) || object_type == WAN_CANCELLATION)
            && rng.below(1 << depth_in.min(7)) <= depth_in
        {
            return true;
        }
        self.object_chain(contained)
            .into_iter()
            .any(|o| self.magic_bag_explodes(rng, o, depth_in + 1))
    }
}

impl Level {
    /// C: pickup.c:mon_beside()
    fn is_monster_beside(&self, x: i16, y: i16) -> bool {
        (x - 1..=x + 1).any(|x| {
            (y - 1..=y + 1).any(|y| {
                crate::dungeon::level::is_on_map(x, y) && self.monster_at_position(x, y).is_some()
            })
        })
    }
}

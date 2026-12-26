// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from shk.c, shknam.c, wizard.c, stairs.c,
// dig.c and apply.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) Michael Allison, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Shopkeepers: who minds which shop, their names and tempers, how they move,
//! and how they repair their shops.
//!
//! C: shk.c
//! C: shknam.c

use crate::dungeon::level::{D_BROKEN, D_CLOSED, Level};
use crate::dungeon::level::{Damage, ROOM_OFFSET, RoomKind, Terrain};
use crate::dungeon::teleport::{RLOC_MSG, RLOC_NOMSG};
use crate::dungeon::trap::HOLD_PIT;
use crate::game::Catalog;
use crate::game::Context;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::monster::Monster;
use crate::monster::body_parts::{EYE, HAND};
use crate::monster::priest::SpecialMove;
use crate::monster::traits::Creature;
use crate::monster::{BillState, MonsterStore, ShopkeeperInfo};
use crate::object::names::grammar::possessive;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SHTYPES;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// C: angrytexts[]
const ANGRY_TEXTS: [&str; 3] = ["quite upset", "ticked off", "furious"];

/// How long a shopkeeper waits before repairing damage.
/// C: REPAIR_DELAY
const REPAIR_DELAY: i64 = 5;

/// The letters of a C room string.
fn room_letters(rooms: &[u8]) -> Vec<u8> {
    rooms.iter().copied().take_while(|&c| c != 0).collect()
}

impl Game {
    /// Who keeps the shop in room `room`, wherever they are on the level. C
    /// keeps a pointer to them in the room.
    /// C: shk.c:set_residency()
    pub(crate) fn shop_resident(&self, room: u8) -> Option<MonsterId> {
        if room < ROOM_OFFSET {
            return None;
        }
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&id| {
                let m = self.monsters.get(id);
                m.is_shopkeeper && !m.is_dead() && {
                    let shop = self.monsters.shop_of(id);
                    shop.shop_room as u8 == room && shop.shop_level == self.hero.level
                }
            })
    }

    /// Like [`Game::shop_resident`], for dealing with them: if they are angry,
    /// prices go up now.
    /// C: shk.c:shop_keeper()
    pub(crate) fn shopkeeper_of(&mut self, room: u8) -> Option<MonsterId> {
        // C 5.0.1 warns of a missing shopkeeper while `shkready` is unset
        // only in development builds; a released game does nothing.
        let shopkeeper = self.shop_resident(room)?;
        if self.monsters.is_angry(shopkeeper) && !self.monsters.shop_of(shopkeeper).surcharge {
            self.monsters.rile_shopkeeper(shopkeeper);
        }
        Some(shopkeeper)
    }

    /// The shopkeeper of the shop the hero is in, if they are in it too.
    pub(super) fn attending_shopkeeper(&mut self) -> Option<MonsterId> {
        self.shopkeeper_of(self.hero.shops[0])
            .filter(|&shopkeeper| self.in_own_shop(shopkeeper))
    }

    /// Whether the hero hears `shopkeeper` speak.
    /// C macro: shk.c:muteshk()
    pub(crate) fn hears_shopkeeper(&self, shopkeeper: MonsterId) -> bool {
        !self.hero.deaf() && !self.monsters.is_mute(&self.catalog, shopkeeper)
    }

    /// What shopkeeper `shopkeeper` is called.
    /// C: shknam.c:shkname()
    pub(crate) fn shopkeeper_name(&mut self, shopkeeper: MonsterId) -> String {
        let mut name = self.monsters.shop_of(shopkeeper).name.clone();
        if self.hero.hallucination() && !self.program.state.game_over {
            // C first asks for the monster's name, which is random.
            self.program
                .random_monster_name(&self.catalog, &mut self.rng);
            let kinds = SHTYPES.iter().filter(|s| s.probability != 0).count() as i32;
            let names = SHTYPES[self.rng.below(kinds) as usize].shopkeeper_names;
            name = names[self.rng.below(names.len() as i32) as usize].to_owned();
        }
        // A first character that is no letter marks their gender and more.
        if name.starts_with(|c: char| !c.is_ascii_alphabetic() && c != '@') {
            name.remove(0);
        }
        name
    }

    /// C: shknam.c:Shknam()
    pub(crate) fn shopkeeper_name_upper(&mut self, shopkeeper: MonsterId) -> String {
        crate::object::names::grammar::capitalized(self.shopkeeper_name(shopkeeper))
    }

    /// Whether `shopkeeper` is Izchak, of the Minetown lighting store.
    /// C: shknam.c:is_izchak()
    pub(super) fn is_izchak(&self, shopkeeper: MonsterId, override_hallucination: bool) -> bool {
        if self.hero.hallucination() && !override_hallucination {
            return false;
        }
        let m = self.monsters.get(shopkeeper);
        m.is_shopkeeper
            && self.level.in_town(m.position)
            && self
                .monsters
                .shop_of(shopkeeper)
                .name
                .trim_start_matches(|c: char| !c.is_ascii_alphabetic())
                == "Izchak"
    }

    /// `monster`'s pronouns ("he", "his", "him"), which hallucination makes up.
    /// C macro: you.h:noit_mhe()
    /// C macro: you.h:noit_mhis()
    /// C macro: you.h:noit_mhim()
    fn pronouns_of(&mut self, monster: MonsterId) -> [&'static str; 3] {
        const GENDERS: [[&str; 3]; 4] = [
            ["he", "his", "him"],
            ["she", "her", "her"],
            ["it", "its", "it"],
            ["they", "their", "them"],
        ];
        if self.hero.hallucination() {
            return GENDERS[self.rng.below(4) as usize];
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let gendered =
            t.humanoid() || t.generation_flags.intersects(G_UNIQ) || t.type_is_proper_name();
        GENDERS[if t.is_neuter() || !gendered {
            2
        } else {
            usize::from(self.monsters.get(monster).female)
        }]
    }

    /// C macro: you.h:noit_mhe()
    pub(super) fn shopkeeper_he(&mut self, shopkeeper: MonsterId) -> &'static str {
        self.pronouns_of(shopkeeper)[0]
    }

    /// C macro: you.h:noit_mhis()
    pub(super) fn shopkeeper_his(&mut self, shopkeeper: MonsterId) -> &'static str {
        self.pronouns_of(shopkeeper)[1]
    }

    /// C macro: you.h:noit_mhim()
    pub(super) fn shopkeeper_him(&mut self, shopkeeper: MonsterId) -> &'static str {
        self.pronouns_of(shopkeeper)[2]
    }

    /// Shopkeeper `shopkeeper` leaves this life: their shop closes.
    /// C: shk.c:shkgone()
    pub(crate) fn shopkeeper_gone(&mut self, shopkeeper: MonsterId) {
        let shop = self.monsters.shop_of(shopkeeper);
        if shop.shop_level != self.hero.level {
            return;
        }
        let room = shop.shop_room as u8;
        self.level.discard_damage_of(room);
        if self.level.search_special(None).is_none() {
            self.level.has_shop = false;
        }
        // C indexes its rooms with the shop; from a damaged file it may be
        // no room of the level, and then no objects are in it.
        let bounds = usize::from(room)
            .checked_sub(usize::from(ROOM_OFFSET))
            .and_then(|index| self.level.room_by_c_index(index))
            .map_or((0, 0, -1, -1), |r| (r.low_x, r.low_y, r.high_x, r.high_y));
        for x in bounds.0..=bounds.2 {
            for y in bounds.1..=bounds.3 {
                let pile = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
                for object in self.objects.next_here_chain(pile) {
                    self.objects.get_mut(object).no_charge = false;
                }
            }
        }
        if self.hero.shop_rooms().contains(&room) {
            self.settle_bill(Some(shopkeeper));
            self.monsters.shop_of_mut(shopkeeper).bill_state = BillState::None;
            self.hero.remove_shop(room);
        }
    }

    /// Wakes `shopkeeper` or lets them move again.
    /// C: shk.c:rouse_shk()
    pub(super) fn rouse_shopkeeper(&mut self, shopkeeper: MonsterId, tell: bool) {
        let m = self.monsters.get(shopkeeper);
        if !m.is_helpless() {
            return;
        }
        // Greed induced recovery...
        let how = if m.sleeping {
            "wakes up"
        } else {
            "can move again"
        };
        if tell && self.can_spot_monster(shopkeeper) {
            let name = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{name} {how}."));
        }
        let m = self.monsters.get_mut(shopkeeper);
        m.sleeping = false;
        m.frozen_timeout = 0;
        m.can_move = true;
    }

    /// Takes `shopkeeper` back to their post, with any Kops gone if
    /// `dismiss_kops`.
    /// C: shk.c:home_shk()
    pub(super) fn send_shopkeeper_home(&mut self, shopkeeper: MonsterId, dismiss_kops: bool) {
        let at = self.monsters.shop_of(shopkeeper).usual_position;
        self.move_monster_to(shopkeeper, at, RLOC_NOMSG);
        self.level.has_shop = true;
        if dismiss_kops {
            self.dismiss_kops(true);
            self.pacify_guards();
        }
        self.after_shopkeeper_move(shopkeeper);
    }

    /// `shopkeeper` is satisfied: calm again and back in their shop.
    /// C: shk.c:make_happy_shk()
    /// C: shk.c:make_happy_shoppers()
    pub(crate) fn pacify_shopkeeper(&mut self, shopkeeper: MonsterId, silent_kops: bool) {
        let was_mad = self.monsters.is_angry(shopkeeper);
        self.monsters.calm_shopkeeper(shopkeeper, false);
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.following = false;
        shop.robbed = 0;
        let (home, door) = (shop.shop_level, shop.door);
        if self.hero_extras.role.species != PM_ROGUE {
            let kind = i32::from(self.hero.alignment.kind);
            self.adjust_alignment(kind.signum());
        }
        if !self.in_own_shop(shopkeeper) {
            let mut vanished = self.can_see_monster(shopkeeper);
            let name = self.shopkeeper_name(shopkeeper);
            if home == self.hero.level {
                self.send_shopkeeper_home(shopkeeper, false);
                // Didn't disappear if shopkeeper can still be seen.
                if self.can_spot_monster(shopkeeper) {
                    let (who, his) = self.in_call_order(
                        |g| g.shopkeeper_name_upper(shopkeeper),
                        |g| g.shopkeeper_his(shopkeeper),
                    );
                    self.print_message(&format!("{who} returns to {his} shop."));
                    vanished = false;
                }
            } else {
                if self.senses_monster(shopkeeper) {
                    vanished = true;
                }
                // Arrive near shop's door; dismiss kops when that level is
                // revisited.
                self.monsters.shop_of_mut(shopkeeper).dismiss_kops = true;
                self.monster_drop_special_objects(shopkeeper);
                self.migrate_to_level_near(shopkeeper, home, door);
            }
            if vanished {
                self.print_message(&format!("Satisfied, {name} suddenly disappears!"));
            }
        } else if was_mad {
            let who = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{who} calms down."));
        }
        if !self.monsters.angry_shopkeeper_exists(&self.level) {
            self.dismiss_kops(silent_kops);
            self.pacify_guards();
        }
    }

    /// The shopkeeper at `at` catches the hero's pick-axe `object` as it
    /// flies by, if they are near enough.
    /// C: shk.c:shkcatch()
    pub(crate) fn shopkeeper_catches(&mut self, object: ObjectId, at: Coord) -> Option<MonsterId> {
        let Coord { x, y } = at;
        let room = self.level.shop_room_inside(Coord { x, y });
        let shopkeeper = self
            .shopkeeper_of(room)
            .filter(|&shopkeeper| self.in_own_shop(shopkeeper))?;
        let m = self.monsters.get(shopkeeper);
        let hero = self.hero.position;
        if m.is_helpless()
            || (self.hero.shops[0] == self.monsters.shop_of(shopkeeper).shop_room as u8
                && self.level.inside_shop(hero))
            || nethack_data::support::util::distance_squared(m.position, Coord { x, y }) >= 3
            // If it is the shopkeeper's position, you hit and anger them.
            || m.position == (Coord { x, y })
        {
            return None;
        }
        let in_the_way = self.level.monster_at_position(x, y).is_some();
        if self.move_monster_to(
            shopkeeper,
            Coord { x, y },
            crate::dungeon::teleport::RLOC_NOMSG,
        ) && in_the_way
            && !self.hero.deaf()
            && !self.monsters.is_mute(&self.catalog, shopkeeper)
        {
            self.verbalize("Out of my way, scum!");
        }
        if self.display.vision.can_see_location(x, y) {
            let name = self.shopkeeper_name_upper(shopkeeper);
            let m = self.monsters.get(shopkeeper);
            let reaches = if m.position == (Coord { x, y }) {
                ""
            } else {
                " reaches over and"
            };
            let what = self.the_object_name(object);
            self.print_message(&format!("{name} nimbly{reaches} catches {what}."));
            if !self.can_spot_monster(shopkeeper) {
                self.map_invisible(x, y);
            }
            self.window.delay_output();
            self.window.mark_synch();
        }
        self.take_off_bill(object, shopkeeper);
        self.monster_pick_up(shopkeeper, object);
        Some(shopkeeper)
    }

    /// `shopkeeper` comes after the hero.
    /// C: shk.c:hot_pursuit()
    /// C: shk.c:clear_no_charge_pets()
    pub(crate) fn shopkeeper_pursues(&mut self, shopkeeper: MonsterId) {
        if !self.monsters.get(shopkeeper).is_shopkeeper {
            return;
        }
        self.monsters.rile_shopkeeper(shopkeeper);
        let player = self.hero_extras.player_name.clone();
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.customer = player;
        shop.following = true;
        // Shopkeeper networking: what is free stops being so.
        let floor = self.level.floor_objects;
        self.clear_no_charge(None, floor);
        for pet in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(pet);
            if m.tameness != 0 && m.inventory.is_some() {
                let head = m.inventory;
                self.clear_no_charge(Some(shopkeeper), head);
            }
        }
    }

    /// `shopkeeper` is robbed of what the hero owes, and pursues them.
    /// C: shk.c:make_angry_shk()
    pub(crate) fn anger_shopkeeper(&mut self, shopkeeper: MonsterId) {
        let shop = self.monsters.shop_of(shopkeeper);
        if shop.bill_count != 0 || shop.debit != 0 || shop.loan != 0 || shop.credit != 0 {
            let owed = self.monsters.bill_total(shopkeeper) + shop.debit + shop.loan - shop.credit;
            let shop = self.monsters.shop_of_mut(shopkeeper);
            shop.robbed = (shop.robbed + owed).max(0);
            self.settle_bill(Some(shopkeeper));
        }
        let name = self.shopkeeper_name_upper(shopkeeper);
        let how = if self.monsters.is_angry(shopkeeper) {
            "is furious"
        } else {
            "gets angry"
        };
        self.print_message(&format!("{name} {how}!"));
        self.shopkeeper_pursues(shopkeeper);
    }

    /// The Keystone Kops leave.
    /// C: shk.c:kops_gone()
    fn dismiss_kops(&mut self, silent: bool) {
        let mut seen = 0;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if self.monsters.get(monster).is_dead()
                || self.monsters.monster_type_of(&self.catalog, monster).symbol != S_KOP
            {
                continue;
            }
            if self.can_spot_monster(monster) {
                seen += 1;
            }
            self.remove_monster(monster);
        }
        if seen != 0 && !silent {
            let (s, plural_es) = if seen == 1 { ("", "es") } else { ("s", "") };
            self.print_message_the(&format!(
                "Kop{s} (disappointed) vanish{plural_es} into thin air."
            ));
        }
    }

    /// The Keystone Kops come for the hero, who robbed `shopkeeper`.
    /// C: shk.c:call_kops()
    fn call_kops(&mut self, shopkeeper: MonsterId, near_shop: bool) {
        if !self.hero.deaf() {
            self.print_message("An alarm sounds!");
        }
        let no_kops = [
            PM_KEYSTONE_KOP,
            PM_KOP_SERGEANT,
            PM_KOP_LIEUTENANT,
            PM_KOP_KAPTAIN,
        ]
        .iter()
        .all(|&kop| {
            self.catalog.monster_vitals[kop.index()]
                .flags
                .intersects(G_GONE)
        });
        let deaf = self.hero.deaf();
        if !self.anger_guards(deaf) && no_kops {
            if self.flags.verbose && !deaf {
                self.print_message("But no one seems to respond to it.");
            }
            return;
        }
        if no_kops {
            return;
        }
        let hero = self.hero.position;
        if near_shop {
            // Create swarm around you, if you merely "stepped out".
            if self.flags.verbose {
                self.print_message_the("Keystone Kops appear!");
            }
            self.make_kops(hero);
            return;
        }
        if self.flags.verbose {
            self.print_message_the("Keystone Kops are after you!");
        }
        // Create swarm near down staircase (hinders return to level).
        if let Some(stairs) = self.choose_stairs(true) {
            self.make_kops(stairs);
        }
        // Create swarm near shopkeeper (hinders return to shop).
        let m = self.monsters.get(shopkeeper);
        self.make_kops(m.position);
    }

    /// The place of the stairs or ladder forward, or with `!forward` back, or
    /// else of any way off the level.
    /// C: wizard.c:choose_stairs()
    /// C: stairs.c:stairway_find_type_dir()
    pub(crate) fn choose_stairs(&self, forward: bool) -> Option<Coord> {
        let here = self.hero.level;
        let up = if self.topology.builds_up(here) {
            forward
        } else {
            !forward
        };
        let stairs = &self.level.stairs;
        let find = |is_ladder: bool, up: bool| {
            stairs
                .iter()
                .find(|s| s.is_ladder == is_ladder && s.up == up)
        };
        find(false, up)
            .or_else(|| find(true, up))
            // A branch staircase or ladder in any direction.
            .or_else(|| {
                stairs
                    .iter()
                    .find(|s| s.destination.dungeon != here.dungeon)
            })
            .or_else(|| find(false, !up))
            .or_else(|| find(true, !up))
            .map(|s| s.position)
    }

    /// C: shk.c:makekops()
    fn make_kops(&mut self, near: Coord) {
        const KOPS: [Species; 4] = [
            PM_KEYSTONE_KOP,
            PM_KOP_SERGEANT,
            PM_KOP_LIEUTENANT,
            PM_KOP_KAPTAIN,
        ];
        let base = self.topology.depth(self.hero.level).abs() + self.rng.roll(5);
        let counts = [base, base / 3 + 1, base / 6, base / 9];
        // C moves the place from Kop to Kop.
        let mut at = near;
        for (kop, count) in KOPS.into_iter().zip(counts) {
            if count == 0 {
                break;
            }
            if self.catalog.monster_vitals[kop.index()]
                .flags
                .intersects(G_GONE)
            {
                continue;
            }
            for _ in 0..count {
                if let Some(place) = self.nearby_position(at, kop) {
                    at = place;
                    self.make_monster(Some(kop), at, MM_NOMSG);
                }
            }
        }
    }

    /// Shopkeeper `shopkeeper` moves.
    /// C: shk.c:shk_move()
    pub(crate) fn move_shopkeeper(&mut self, shopkeeper: MonsterId) -> SpecialMove {
        let m = self.monsters.get(shopkeeper);
        let (x, y) = (m.position.x, m.position.y);
        if self.in_own_shop(shopkeeper) {
            self.repair_shop(shopkeeper);
        }
        let hero = self.hero.position;
        let hero_distance = self.hero.distance_to(x, y);
        let in_reach =
            self.monsters.get(shopkeeper).species != PM_GRID_BUG || x == hero.x || y == hero.y;
        if hero_distance < 3 && in_reach {
            if self.monsters.is_angry(shopkeeper)
                || (self.hero.conflict() && !self.resists_conflict(shopkeeper))
            {
                if self.hero.displaced() {
                    let name = self.shopkeeper_name(shopkeeper);
                    self.your(&format!("displaced image doesn't fool {name}!"));
                }
                self.monster_attacks_hero(shopkeeper);
                return SpecialMove::Stayed;
            }
            if self.monsters.shop_of(shopkeeper).following
                && let Some(result) = self.shopkeeper_dunning(shopkeeper, hero_distance)
            {
                return result;
            }
        }
        let shop = self.monsters.shop_of(shopkeeper);
        let (following, door, robbed) = (shop.following, shop.door, shop.robbed);
        let (bill_count, debit) = (shop.bill_count, shop.debit);
        let mut goal = shop.usual_position;
        let at_post = goal == Coord { x, y };
        let mut approach = true;
        let mut hero_on_door = false;
        let mut avoid = false;
        let hole_time = self.hero.time_to_dig_hole(&self.context);
        if following || hole_time.is_some_and(|z| z >= 0 && z * z <= hero_distance) {
            if hero_distance > 4 && following && bill_count == 0 {
                return SpecialMove::Ordinary; // Leave it to m_move().
            }
            goal = hero;
        } else if self.monsters.is_angry(shopkeeper) {
            // Move towards the hero if they can be seen.
            if self.monsters.get(shopkeeper).can_see && self.monster_can_see_hero(shopkeeper) {
                goal = hero;
            }
        } else if !self.hero.invisible() && self.hero.steed.is_none() {
            hero_on_door = hero == door;
            let bad_goods = hero_on_door && self.brings_digging_tool();
            if hero_on_door {
                if at_post && bad_goods {
                    return SpecialMove::Stayed;
                }
                avoid = !bad_goods;
            } else {
                avoid = self.hero.shops[0] != 0 && self.hero.distance_to(goal.x, goal.y) > 8;
            }
            let near_post = nethack_data::support::util::distance_squared(Coord { x, y }, goal) < 3;
            if ((robbed == 0 && bill_count == 0 && debit == 0) || avoid) && near_post {
                if !bad_goods && !nethack_data::support::util::shares_line(x, y, hero.x, hero.y) {
                    return SpecialMove::Stayed;
                }
                if at_post {
                    approach = false;
                    goal = Coord { x: 0, y: 0 };
                }
            }
        }
        let in_shop = self.in_own_shop(shopkeeper);
        let result =
            self.move_special_monster(shopkeeper, in_shop, approach, hero_on_door, avoid, goal);
        if result == SpecialMove::Moved {
            self.after_shopkeeper_move(shopkeeper);
        }
        result
    }

    /// Whether the hero carries a digging tool, or could grab one fast.
    /// C: shk.c:shk_move()
    fn brings_digging_tool(&self) -> bool {
        let hero = self.hero.position;
        [PICK_AXE, DWARVISH_MATTOCK].into_iter().any(|tool| {
            self.hero_extras.carrying(&self.objects, tool).is_some()
                || (self.hero.fast()
                    && self
                        .level
                        .object_kind_at(&self.objects, tool, hero.x, hero.y))
        })
    }

    /// `shopkeeper`, next to the hero they follow, reminds them to pay.
    /// C: shk.c:shk_move()
    fn shopkeeper_dunning(&mut self, shopkeeper: MonsterId, distance: i32) -> Option<SpecialMove> {
        let player = self.hero_extras.player_name.clone();
        let customer = self.monsters.shop_of(shopkeeper).customer.clone();
        if customer != player {
            if self.hears_shopkeeper(shopkeeper) {
                let hello = self.hero_extras.hello(&self.monsters, Some(shopkeeper));
                self.verbalize(&format!(
                    "{hello}, {player}!  I was looking for {customer}."
                ));
            }
            self.monsters.shop_of_mut(shopkeeper).following = false;
            return Some(SpecialMove::Stayed);
        }
        if self.clock.moves > self.context.loop_state.dunning_time + 4 {
            if self.hears_shopkeeper(shopkeeper) {
                let hello = self.hero_extras.hello(&self.monsters, Some(shopkeeper));
                self.verbalize(&format!("{hello}, {player}!  Didn't you forget to pay?"));
            } else {
                let (name, his) = self.in_call_order(
                    |g| g.shopkeeper_name_upper(shopkeeper),
                    |g| g.shopkeeper_his(shopkeeper),
                );
                let hand = self
                    .monsters
                    .monster_body_part(&self.catalog, shopkeeper, HAND);
                self.print_message(&format!("{name} holds out {his} upturned {hand}."));
            }
            self.context.loop_state.dunning_time = self.clock.moves;
            if self.rng.below(9) == 0 {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} doesn't like customers who don't pay."));
                self.monsters.rile_shopkeeper(shopkeeper);
            }
        }
        (distance < 2).then_some(SpecialMove::Stayed)
    }

    /// For shopkeeper `shopkeeper` who was away as the hero came in: they are
    /// back now.
    /// C: shk.c:after_shk_move()
    pub(crate) fn after_shopkeeper_move(&mut self, shopkeeper: MonsterId) {
        if self.monsters.shop_of(shopkeeper).bill_state == BillState::Away
            && self.in_own_shop(shopkeeper)
        {
            // Reset bill_p, need to re-calc player's occupancy too.
            self.monsters.shop_of_mut(shopkeeper).bill_state = BillState::Active;
            // Only do so if game is still ongoing.
            if !self.program.state.game_over {
                self.check_special_room(false);
            }
        }
    }

    /// The shopkeeper notices that the hero digs in their floor, or falls
    /// through it (`falls`).
    /// C: shk.c:shopdig()
    pub(crate) fn shopkeeper_sees_digging(&mut self, falls: bool) {
        let Some(shopkeeper) = self.shopkeeper_of(self.hero.shops[0]) else {
            return;
        };
        let like_thief = |g: &mut Game| {
            if g.hero_extras.role.species == PM_KNIGHT {
                g.you_feel("like a common thief.");
                let kind = i32::from(g.hero.alignment.kind);
                g.adjust_alignment(-kind.signum());
            }
        };
        if !self.in_own_shop(shopkeeper) {
            like_thief(self);
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, shopkeeper);
        let helpless = self.monsters.get(shopkeeper).is_helpless();
        // 0: none, 1: animal, 2: speaks.
        let language = if helpless || t.is_silent() {
            0
        } else if t.sound <= MS_ANIMAL {
            1
        } else if t.sound >= MS_HUMANOID {
            2
        } else {
            0
        };
        if !falls {
            if language == 2 && self.hears_shopkeeper(shopkeeper) {
                let female = self.flags.female;
                let line = if self.hero.trap_type == HOLD_PIT {
                    let sir = if female { "madam" } else { "sir" };
                    format!("Be careful, {sir}, or you might fall through the floor.")
                } else {
                    let sir = if female { "Madam" } else { "Sir" };
                    format!("{sir}, do not damage the floor here!")
                };
                self.verbalize(&line);
            }
            like_thief(self);
            return;
        }
        let m = self.monsters.get(shopkeeper);
        let far = !self.hero.is_within_distance(m.position, 5);
        let shop = self.monsters.shop_of(shopkeeper);
        if far || helpless || (shop.bill_count == 0 && shop.debit == 0) {
            return;
        }
        let grabs = if t.has_no_limbs() {
            "knocks off"
        } else {
            "grabs"
        };
        if self
            .monsters
            .monster_distance_to_hero(&self.hero, shopkeeper)
            > 2
        {
            self.move_monster_next_to_with(shopkeeper, RLOC_MSG);
            // For some reason the shopkeeper can't come next to you.
            if self
                .monsters
                .monster_distance_to_hero(&self.hero, shopkeeper)
                > 2
            {
                if language == 2 {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    self.print_message(&format!("{name} curses you in anger and frustration!"));
                } else if language == 1 {
                    self.monster_growls(shopkeeper);
                }
                self.monsters.rile_shopkeeper(shopkeeper);
                return;
            }
            let name = self.shopkeeper_name_upper(shopkeeper);
            let leaps = crate::object::names::grammar::make_plural(t.locomotion("leap").as_bytes());
            let leaps = String::from_utf8_lossy(&leaps).into_owned();
            self.print_message(&format!("{name} {leaps}, and {grabs} your backpack!"));
        } else {
            let name = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{name} {grabs} your backpack!"));
        }
        self.shopkeeper_takes_pack(shopkeeper);
    }

    /// C: shk.c:shopdig()
    fn shopkeeper_takes_pack(&mut self, shopkeeper: MonsterId) {
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get(object);
            let spare = W_SWAPWEP | W_QUIVER;
            if o.worn_mask.intersects(!spare)
                || (self.hero_extras.worn.swap_weapon == Some(object) && self.hero.two_weapon)
                || (o.kind == LEASH && o.corpse_species != 0)
                || self.context.loop_state.current_wand == Some(object)
            {
                continue;
            }
            self.set_not_worn(Some(object));
            self.remove_from_inventory(object);
            self.take_off_bill(object, shopkeeper);
            self.add_to_monster_inventory(shopkeeper, object);
        }
    }

    /// The hero leaves the shops `left`, or (empty) stands in the doorway.
    /// C: shk.c:u_left_shop()
    pub(crate) fn hero_left_shop(&mut self, left: &[u8], new_level: bool) {
        let hero = self.hero.position;
        let edge = |g: &Game, x: i16, y: i16| g.level.cell(Coord { x, y }).is_ok_and(|c| c.edge);
        let (old_x, old_y) = (self.hero.previous_position.x, self.hero.previous_position.y);
        let was_on_edge = edge(self, old_x, old_y);
        if left.is_empty() && (!edge(self, hero.x, hero.y) || was_on_edge) {
            return;
        }
        let room = left.first().copied().unwrap_or(self.hero.previous_shops[0]);
        let Some(shopkeeper) = self.shopkeeper_of(room) else {
            return;
        };
        if !self.in_own_shop(shopkeeper) {
            return; // Shopkeeper has moved to another room.
        }
        let shop = self.monsters.shop_of(shopkeeper);
        if shop.bill_count == 0 && shop.debit == 0 {
            return; // The hero has paid.
        }
        let not_upset = !shop.surcharge;
        if left.is_empty() && !self.monsters.is_mute(&self.catalog, shopkeeper) {
            // Player just stepped onto shop-boundary (known from above logic).
            // Try to intimidate them into paying their bill.
            let player = self.hero_extras.player_name.clone();
            if self.hears_shopkeeper(shopkeeper) {
                self.verbalize(&if not_upset {
                    format!("{player}!  Please pay before leaving.")
                } else {
                    format!("{player}!  Don't you leave without paying!")
                });
            } else {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let (how, end) = if not_upset {
                    ("points out", ".")
                } else {
                    ("makes it clear", "!")
                };
                self.print_message(&format!(
                    "{name} {how} that you need to pay before leaving{end}"
                ));
            }
            return;
        }
        if self.rob_shop(shopkeeper) {
            self.call_kops(shopkeeper, !new_level && was_on_edge);
        }
    }

    /// The hero takes things at (`x`, `y`) from afar.
    /// C: shk.c:remote_burglary()
    pub(crate) fn remote_burglary(&mut self, x: i16, y: i16) {
        let Some(shopkeeper) = self.shopkeeper_of(self.level.shop_room_at(x, y)) else {
            return;
        };
        if !self.in_own_shop(shopkeeper) {
            return;
        }
        let shop = self.monsters.shop_of(shopkeeper);
        if shop.bill_count == 0 && shop.debit == 0 {
            return;
        }
        if self.rob_shop(shopkeeper) {
            self.call_kops(shopkeeper, false);
        }
    }

    /// The hero gets away with what they owe `shopkeeper`, unless their credit
    /// covers it: whether it was theft.
    /// C: shk.c:rob_shop()
    fn rob_shop(&mut self, shopkeeper: MonsterId) -> bool {
        self.rouse_shopkeeper(shopkeeper, true);
        let mut total =
            self.monsters.bill_total(shopkeeper) + self.monsters.shop_of(shopkeeper).debit;
        let credit = self.monsters.shop_of(shopkeeper).credit;
        if credit >= total {
            let zorkmids = self.hero.currency(&mut self.rng, credit);
            self.your(&format!(
                "credit of {credit} {zorkmids} is used to cover your shopping bill."
            ));
            total = 0;
        } else {
            self.you("escaped the shop without paying!");
            total -= credit;
        }
        self.settle_bill(Some(shopkeeper));
        if total == 0 {
            return false;
        }
        self.monsters.shop_of_mut(shopkeeper).robbed += total;
        let zorkmids = self.hero.currency(&mut self.rng, total);
        self.you(&format!("stole {total} {zorkmids} worth of merchandise."));
        let (zorkmids, name) = self.in_call_order(
            |g| g.hero.currency(&mut g.rng, total),
            |g| g.shopkeeper_name(shopkeeper),
        );
        let whose = crate::object::names::grammar::possessive(&name);
        let shop = self.monsters.shop_kind_name(shopkeeper);
        let text = format!("stole {total} {zorkmids} worth of merchandise from {whose} {shop}");
        self.live_log(crate::command::chronicle::LOG_ACHIEVEMENT, &text);
        if self.hero_extras.role.species != PM_ROGUE {
            // Stealing is in character for Rogue.
            let kind = i32::from(self.hero.alignment.kind);
            self.adjust_alignment(-kind.signum());
        }
        self.shopkeeper_pursues(shopkeeper);
        true
    }

    /// Says that shop `room` is empty.
    /// C: shk.c:deserted_shop()
    fn report_deserted_shop(&mut self, room: u8) {
        let bounds = self
            .level
            .room_by_c_index(usize::from(room - ROOM_OFFSET))
            .map(|r| (r.low_x, r.low_y, r.high_x, r.high_y))
            .expect("in_rooms() found the shop room the hero entered");
        let (mut seen, mut present) = (0, 0);
        for x in bounds.0..=bounds.2 {
            for y in bounds.1..=bounds.3 {
                if self.hero.is_at(x, y) {
                    continue;
                }
                let Some(monster) = self.level.monster_at_position(x, y) else {
                    continue;
                };
                present += 1;
                let kind = self.monsters.get(monster).appearance_kind();
                let plain = matches!(
                    kind,
                    crate::monster::creation::APPEARANCE_NOTHING
                        | crate::monster::creation::APPEARANCE_MONSTER
                );
                if self.senses_monster(monster) || (plain && self.can_see_monster(monster)) {
                    seen += 1;
                }
            }
        }
        if self.hero.blind()
            && !(self.hero.blind_telepathy() || self.hero.has_property(DETECT_MONSTERS))
        {
            present += 1; // Force feedback to be less specific.
        }
        let seems = if seen < present { "seems to be" } else { "is" };
        let how = if present == 0 { "deserted" } else { "untended" };
        self.print_message(&format!("This shop {seems} {how}."));
    }

    /// The hero enters a shop.
    /// C: shk.c:u_entered_shop()
    pub(crate) fn hero_entered_shop(&mut self) {
        let room = self.hero.entered_shops[0];
        if room == 0 {
            return;
        }
        let known_empty = room_letters(&self.context.loop_state.empty_shops).contains(&room);
        let nobody = |g: &mut Game| {
            g.context.loop_state.empty_shops = g.hero.shops;
            g.hero.remove_shop(room);
        };
        let Some(shopkeeper) = self.shopkeeper_of(room) else {
            // Upstream bug UB-024 (docs/upstream-bugs.md): bug-compatible
            // with C, which compares the pointers in_rooms() returns into
            // its static buffer, so only the number of shops counts.
            let shops = |g: &Game, x, y| g.level.in_rooms(x, y, Some(RoomKind::Shop)).len();
            let hero = self.hero.position;
            if !known_empty
                && shops(self, hero.x, hero.y)
                    != shops(
                        self,
                        self.hero.previous_position.x,
                        self.hero.previous_position.y,
                    )
            {
                self.report_deserted_shop(room);
            }
            return nobody(self);
        };
        if !self.in_own_shop(shopkeeper) {
            // Dismiss the shopkeeper's bill.
            self.monsters.shop_of_mut(shopkeeper).bill_state = BillState::Away;
            if !known_empty {
                self.report_deserted_shop(room);
            }
            return nobody(self);
        }
        /// C: ACH_SHOP
        const ACHIEVEMENT_SHOP: i8 = 17;
        self.record_achievement(ACHIEVEMENT_SHOP);
        let player = self.hero_extras.player_name.clone();
        let shop = self.monsters.shop_of_mut(shopkeeper);
        shop.bill_state = BillState::Active;
        if (shop.visit_count == 0 || !shop.customer.is_empty())
            && !shop.customer.eq_ignore_ascii_case(&player)
        {
            // You seem to be new here.
            shop.visit_count = 0;
            shop.following = false;
            shop.customer = player;
            self.monsters.calm_shopkeeper(shopkeeper, true);
        }
        if self.monsters.is_mute(&self.catalog, shopkeeper)
            || self.monsters.shop_of(shopkeeper).following
        {
            return; // No dialog.
        }
        if self.hero.invisible() {
            let name = self.shopkeeper_name_upper(shopkeeper);
            self.print_message(&format!("{name} senses your presence."));
            if self.hears_shopkeeper(shopkeeper) {
                self.verbalize("Invisible customers are not welcome!");
            } else {
                let (name, he) = self.in_call_order(
                    |g| g.shopkeeper_name_upper(shopkeeper),
                    |g| g.shopkeeper_he(shopkeeper),
                );
                self.print_message(&format!(
                    "{name} stands firm as if {he} knows you are there."
                ));
            }
            return;
        }
        self.shopkeeper_greets(shopkeeper, room);
        // Can't do anything about blocking if teleported in.
        let hero = self.hero.position;
        if self.level.inside_shop(hero) {
            return;
        }
        if self.shopkeeper_objects_to_tools(shopkeeper) {
            self.monster_acts(shopkeeper);
        }
    }

    /// C: shk.c:u_entered_shop()
    fn shopkeeper_greets(&mut self, shopkeeper: MonsterId, room: u8) {
        let kind = self
            .level
            .room_by_c_index(usize::from(room - ROOM_OFFSET))
            .expect("in_rooms() found the shop room the hero entered")
            .kind;
        let kind = SHTYPES[kind as usize - RoomKind::Shop as usize].name;
        let player = self.hero_extras.player_name.clone();
        let hears = self.hears_shopkeeper(shopkeeper);
        let shop = self.monsters.shop_of(shopkeeper);
        let (surcharge, robbed) = (shop.surcharge, shop.robbed);
        if self.monsters.is_angry(shopkeeper) {
            if hears {
                let whose = possessive(&self.shopkeeper_name(shopkeeper));
                self.verbalize(&format!(
                    "So, {player}, you dare return to {whose} {kind}?!"
                ));
            } else {
                // The arguments draw in an order that is the C compiler's
                // (UB-022): bug-compatible per lane.
                let (name, mood, his) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    let his = self.shopkeeper_his(shopkeeper);
                    let mood = self.rng.below(3);
                    (self.shopkeeper_name_upper(shopkeeper), mood, his)
                } else {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    let mood = self.rng.below(3);
                    (name, mood, self.shopkeeper_his(shopkeeper))
                };
                let mood = ANGRY_TEXTS[mood as usize];
                self.print_message(&format!(
                    "{name} seems {mood} over your return to {his} {kind}!"
                ));
            }
        } else if surcharge {
            if hears {
                let eye = self
                    .monsters
                    .monster_body_part(&self.catalog, shopkeeper, EYE);
                self.verbalize(&format!("Back again, {player}?  I've got my {eye} on you."));
            } else {
                let whose = possessive(&self.shopkeeper_name(shopkeeper));
                self.print_message_the(&format!("atmosphere at {whose} {kind} seems unwelcoming."));
            }
        } else if robbed != 0 {
            if !self.hero.deaf() {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} mutters imprecations against shoplifters."));
            } else {
                let (name, his) = self.in_call_order(
                    |g| g.shopkeeper_name_upper(shopkeeper),
                    |g| g.shopkeeper_his(shopkeeper),
                );
                self.print_message(&format!("{name} is combing through {his} inventory list."));
            }
        } else {
            let shop = self.monsters.shop_of_mut(shopkeeper);
            let again = if shop.visit_count != 0 { " again" } else { "" };
            shop.visit_count += 1;
            let whose = possessive(&self.shopkeeper_name(shopkeeper));
            if hears {
                let hello = self.hero_extras.hello(&self.monsters, Some(shopkeeper));
                self.verbalize(&format!(
                    "{hello}, {player}!  Welcome{again} to {whose} {kind}!"
                ));
            } else {
                self.you(&format!("enter {whose} {kind}{again}!"));
            }
        }
    }

    /// `shopkeeper` does not want the hero in their shop with a digging tool
    /// or a steed: whether they should block the way.
    /// C: shk.c:u_entered_shop()
    fn shopkeeper_objects_to_tools(&mut self, shopkeeper: MonsterId) -> bool {
        let count = |g: &Game, kind: ObjectTypeId| {
            g.objects
                .object_chain(g.hero_extras.inventory)
                .into_iter()
                .filter(|&o| g.objects.get(o).kind == kind)
                .count()
        };
        let (picks, mattocks) = (count(self, PICK_AXE), count(self, DWARVISH_MATTOCK));
        if picks == 0 && mattocks == 0 {
            if let Some(steed) = self.hero.steed {
                let upset = self.monsters.shop_of(shopkeeper).surcharge;
                if self.hears_shopkeeper(shopkeeper) {
                    let name = self.monster_name_your(steed);
                    self.verbalize(&if upset {
                        format!("Leave {name} outside.")
                    } else {
                        format!("Will you please leave {name} outside?")
                    });
                } else {
                    let (shopkeeper, name) = self.in_call_order(
                        |g| g.shopkeeper_name_upper(shopkeeper),
                        |g| g.monster_name_your(steed),
                    );
                    let how = if upset { "refuses" } else { "doesn't want" };
                    self.print_message(&format!(
                        "{shopkeeper} {how} to let you in while you're riding {name}."
                    ));
                }
                return true;
            }
            let hero = self.hero.position;
            return self.hero.fast()
                && (self
                    .level
                    .object_kind_at(&self.objects, PICK_AXE, hero.x, hero.y)
                    || self
                        .level
                        .object_kind_at(&self.objects, DWARVISH_MATTOCK, hero.x, hero.y));
        }
        let (tool, count) = if picks != 0 && mattocks != 0 {
            ("digging tool", 2)
        } else if picks != 0 {
            ("pick-axe", picks)
        } else {
            // The shopkeeper calls it by its right name.
            if !self.hero.blind() {
                self.make_known(DWARVISH_MATTOCK);
            }
            ("mattock", mattocks)
        };
        let s = if count == 1 { "" } else { "s" };
        let not_upset = !self.monsters.shop_of(shopkeeper).surcharge;
        if self.hears_shopkeeper(shopkeeper) {
            self.verbalize(&if not_upset {
                format!("Will you please leave your {tool}{s} outside?")
            } else {
                format!("Leave the {tool}{s} outside.")
            });
        } else {
            let name = self.shopkeeper_name_upper(shopkeeper);
            let how = if not_upset { "is hesitant" } else { "refuses" };
            self.print_message(&format!("{name} {how} to let you in with your {tool}{s}."));
        }
        true
    }

    /// The shopkeeper notices that the hero has picked up digging tool
    /// `object`.
    /// C: shk.c:pick_pick()
    pub(crate) fn shopkeeper_sees_pick(&mut self, object: ObjectId) {
        if self.objects.get(object).unpaid || !self.objects.is_pick(&self.catalog, object) {
            return;
        }
        let Some(shopkeeper) = self.attending_shopkeeper() else {
            return;
        };
        // If you bring a sack of N picks into a shop to sell, don't repeat
        // this N times when they're taken out.
        if self.clock.moves != self.context.loop_state.pick_notice_time {
            if self.hears_shopkeeper(shopkeeper) {
                let cad = self.shopkeeper_insult();
                self.verbalize(&format!(
                    "You sneaky {cad}!  Get out of here with that pick!"
                ));
            } else {
                let name = self.shopkeeper_name_upper(shopkeeper);
                let how = if self
                    .monsters
                    .monster_type_of(&self.catalog, shopkeeper)
                    .has_eyes()
                {
                    "glares at"
                } else {
                    "is dismayed because of"
                };
                self.print_message(&format!("{name} {how} your pick!"));
            }
        }
        self.context.loop_state.pick_notice_time = self.clock.moves;
    }

    /// What a shopkeeper calls a misbehaving hero.
    /// C: shk.c:cad()
    pub(super) fn shopkeeper_insult(&self) -> &'static str {
        if self.creature_type(Creature::Hero).is_demon() {
            return "fiend";
        }
        match self.hero_form_gender() {
            0 => "cad",
            1 => "minx",
            _ => "beast",
        }
    }

    /// Whether the shopkeeper blocks the way out of the shop through the door
    /// at (`x`, `y`).
    /// C: shk.c:block_door()
    pub(crate) fn shopkeeper_blocks_door(&mut self, x: i16, y: i16) -> bool {
        let room = self.level.shop_room_at(x, y);
        if room == 0
            || !self.level.blocked_door_room_is_shop(room)
            || self.level.terrain_at(x, y) != Terrain::Door
            || room != self.hero.shops[0]
        {
            return false;
        }
        let Some(shopkeeper) = self.shopkeeper_of(room) else {
            return false;
        };
        let m = self.monsters.get(shopkeeper);
        let shop = self.monsters.shop_of(shopkeeper);
        if !self.in_own_shop(shopkeeper)
            || (m.position) != shop.usual_position
            // Actually, the shopkeeper should be made to block _any_ door,
            // including a door the player digs, if they're within a 'jumping'
            // distance.
            || shop.door != (Coord { x, y })
            || m.is_helpless()
            || (shop.debit == 0 && shop.bill_count == 0 && shop.robbed == 0)
        {
            return false;
        }
        self.report_shopkeeper_blocks(shopkeeper);
        true
    }

    /// Whether the shopkeeper blocks the way into the shop, to (`x`, `y`), of
    /// a hero in its broken door.
    /// C: shk.c:block_entry()
    pub(crate) fn shopkeeper_blocks_entry(&mut self, x: i16, y: i16) -> bool {
        let hero = self.hero.position;
        let room = self.level.shop_room_at(x, y);
        if room == 0 || !self.level.blocked_door_room_is_shop(room) {
            return false;
        }
        let Some(shopkeeper) = self.shopkeeper_of(room) else {
            return false;
        };
        let shop = self.monsters.shop_of(shopkeeper);
        let post = shop.usual_position;
        if !self.in_own_shop(shopkeeper) || shop.door != hero {
            return false;
        }
        let m = self.monsters.get(shopkeeper);
        if (m.position) != post
            || m.is_helpless()
            || !(x == post.x - 1 || x == post.x + 1 || y == post.y - 1 || y == post.y + 1)
            || !(self.hero.invisible()
                || self.hero_extras.carrying(&self.objects, PICK_AXE).is_some()
                || self
                    .hero_extras
                    .carrying(&self.objects, DWARVISH_MATTOCK)
                    .is_some()
                || self.hero.steed.is_some())
        {
            return false;
        }
        self.report_shopkeeper_blocks(shopkeeper);
        true
    }

    fn report_shopkeeper_blocks(&mut self, shopkeeper: MonsterId) {
        let name = self.shopkeeper_name_upper(shopkeeper);
        let senses = if self.hero.invisible() {
            " senses your motion and"
        } else {
            ""
        };
        self.print_message(&format!("{name}{senses} blocks your way!"));
    }

    /// Whether `shopkeeper` is in no state to repair their shop.
    /// C: shk.c:shk_impaired()
    fn shopkeeper_is_impaired(&self, shopkeeper: MonsterId) -> bool {
        !self.in_own_shop(shopkeeper)
            || self.monsters.get(shopkeeper).is_helpless()
            || self.monsters.shop_of(shopkeeper).following
    }

    /// Whether `shopkeeper` can repair `damage` now.
    /// C: shk.c:repairable_damage()
    fn can_repair(&self, damage: &Damage, shopkeeper: MonsterId) -> bool {
        let Coord { x, y } = damage.place;
        if self.shopkeeper_is_impaired(shopkeeper)
            || self.clock.moves.wrapping_sub(damage.when) < REPAIR_DELAY
        {
            return false;
        }
        let monster = self.level.monster_at_position(x, y);
        let here = self.hero.is_at(x, y);
        if damage.terrain < Terrain::Room as i8 {
            // The spot mustn't be occupied.
            let m = self.monsters.get(shopkeeper);
            if (here && !self.hero.has_property(PASSES_WALLS))
                || m.position == (Coord { x, y })
                || monster.is_some_and(|m| {
                    !self
                        .monsters
                        .monster_type_of(&self.catalog, m)
                        .passes_walls()
                })
            {
                return false;
            }
        }
        if self.level.trap_at(damage.place).is_some()
            && (here || monster.is_some_and(|m| self.monsters.get(m).trapped))
        {
            return false;
        }
        let room = self.monsters.shop_of(shopkeeper).shop_room as u8;
        self.level
            .in_rooms(x, y, Some(RoomKind::Shop))
            .contains(&room)
    }

    /// Shopkeeper `shopkeeper` repairs some damage to their shop.
    /// C: shk.c:shk_fixes_damage()
    /// C: shk.c:find_damage()
    fn repair_shop(&mut self, shopkeeper: MonsterId) {
        const BOLT_LIMIT: i32 = 8;
        let Some(index) = self
            .level
            .damage
            .iter()
            .position(|d| self.can_repair(d, shopkeeper))
        else {
            return;
        };
        let near = self
            .monsters
            .monster_distance_to_hero(&self.hero, shopkeeper)
            <= (BOLT_LIMIT / 2).pow(2);
        if self.can_see_monster(shopkeeper) {
            let name = self.shopkeeper_name_upper(shopkeeper);
            let what = if near { "an incantation" } else { "something" };
            self.print_message(&format!("{name} whispers {what}."));
        } else if !self.hero.deaf() && near {
            self.you_hear("someone muttering an incantation.");
        }
        let damage = self.level.damage[index];
        self.repair_damage(shopkeeper, &damage, false);
        self.level.damage.retain(|d| d.place != damage.place);
    }

    /// What the shops on a level the hero returns to have repaired meanwhile.
    /// C: shk.c:fix_shop_damage()
    pub(crate) fn catch_up_shop_repairs(&mut self) {
        if self.level.damage.is_empty() {
            return;
        }
        for shopkeeper in self.monsters.shopkeepers(&self.level, false) {
            if self.shopkeeper_is_impaired(shopkeeper) {
                continue;
            }
            for damage in self.level.damage.clone() {
                if self.repair_damage(shopkeeper, &damage, true) {
                    self.level.damage.retain(|d| d.place != damage.place);
                }
            }
        }
    }

    /// `shopkeeper` repairs `damage`, while the hero was away if `catch_up`:
    /// whether they did.
    /// C: shk.c:repair_damage()
    fn repair_damage(&mut self, shopkeeper: MonsterId, damage: &Damage, catch_up: bool) -> bool {
        if !self.can_repair(damage, shopkeeper) {
            return false;
        }
        let Coord { x, y } = damage.place;
        let sees = self.display.vision.can_see_location(x, y);
        if let Some(trap) = self.level.trap_at(damage.place) {
            self.shopkeeper_removes_trap(shopkeeper, trap, catch_up);
            if sees {
                self.update_location(x, y);
            }
        }
        let cell = *self
            .level
            .cell(damage.place)
            .expect("a shop's damage lies on the map");
        let was_door = damage.terrain == Terrain::Door as i8;
        let is_wall = (Terrain::Stone as i8 + 1..=Terrain::DrawbridgeWall as i8)
            .contains(&damage.terrain)
            && damage.terrain != Terrain::Tree as i8;
        if damage.terrain >= Terrain::Room as i8
            || (damage.terrain == cell.terrain as i8 && (!was_door || cell.door_flags > D_BROKEN))
        {
            // No terrain fix necessary (trap removal or manually repaired).
            return true;
        }
        let picked =
            self.level.closed_door(x, y) && self.context.is_picking_lock_at(Coord { x, y });
        // Door or wall repair; trap, if any, is now gone; restore original
        // terrain type and move any items away.
        let cell = self
            .level
            .cell_mut(damage.place)
            .expect("a shop's damage lies on the map");
        cell.terrain = Terrain::from_c(damage.terrain as u8)
            .expect("a shop's damage records a kind of terrain");
        cell.door_flags = if was_door { D_CLOSED } else { damage.flags };
        let updated = self.clear_litter(shopkeeper, x, y);
        self.level.delete_engraving_at(x, y); // In case trap wasn't present.
        if sees {
            self.update_location(x, y);
        }
        self.display.block_point(x, y);
        if catch_up {
            return true; // Repair occurred while off level so no messages.
        }
        if sees {
            if is_wall {
                // Player sees actual repair process, so KNOWS it's a wall.
                self.level
                    .set_seen_angles(damage.place, crate::display::vision::SVALL);
                self.print_message("Suddenly, a section of the wall closes up!");
            } else if was_door {
                self.print_message("Suddenly, the shop door reappears!");
            }
            self.update_location(x, y);
        } else if is_wall {
            let hero = self.hero.position;
            if self.level.shop_room_inside(hero)
                == self.monsters.shop_of(shopkeeper).shop_room as u8
            {
                self.you_feel("more claustrophobic than before.");
            } else if !self.hero.deaf() && self.rng.below(10) == 0 {
                self.message_no_repeat("The dungeon acoustics noticeably change.");
            }
        }
        if picked {
            self.stop_occupation();
        }
        for (x, y) in updated {
            self.update_location(x, y);
        }
        true
    }

    /// C: shk.c:repair_damage()
    fn shopkeeper_removes_trap(&mut self, shopkeeper: MonsterId, trap: usize, catch_up: bool) {
        let t = &self.level.traps[trap];
        let (kind, at, seen) = (i32::from(t.kind), t.position, t.seen);
        let sees = !catch_up && seen && self.display.vision.can_see_location(at.x, at.y);
        let vanishes = |g: &mut Game, how: &str| {
            let name = g.trap_name(kind as u8, true);
            g.print_message(&format!("The {name} {how}."));
        };
        match kind {
            LANDMINE | BEAR_TRAP => {
                let item = if kind == LANDMINE {
                    LAND_MINE
                } else {
                    BEARTRAP
                };
                let item = self.make_object(item, true, false);
                self.objects.get_mut(item).quantity = 1;
                let weight = self.objects.weight(&self.catalog, item) as u32;
                self.objects.get_mut(item).weight = weight;
                if !catch_up {
                    let m = self.monsters.get(shopkeeper);
                    let near = nethack_data::support::util::distance_squared(at, m.position) <= 2;
                    if self.can_see_monster(shopkeeper) && near {
                        let name = self.shopkeeper_name_upper(shopkeeper);
                        let what = self.a_simple_object_name(item);
                        self.print_message(&format!("{name} untraps {what}."));
                    } else if sees {
                        vanishes(self, "vanishes");
                    }
                }
                self.monster_pick_up(shopkeeper, item);
            }
            HOLE | PIT | SPIKED_PIT if sees => vanishes(self, "is filled in"),
            _ if sees => vanishes(self, "vanishes"),
            _ => {}
        }
        self.delete_trap(trap);
        self.level.delete_engraving_at(at.x, at.y);
    }

    /// Moves what lies at (`x`, `y`), where a wall or door is put back, into
    /// `shopkeeper`'s shop; the places to redraw.
    /// C: shk.c:litter_getpos()
    /// C: shk.c:litter_scatter()
    /// C: shk.c:litter_newsyms()
    fn clear_litter(&mut self, shopkeeper: MonsterId, x: i16, y: i16) -> Vec<(i16, i16)> {
        let room = self.monsters.shop_of(shopkeeper).shop_room as u8;
        let pile = |g: &Game| g.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        if pile(self).is_none() || self.level.terrain_at(x, y).is_room() {
            return Vec::new();
        }
        // Places around, whether they are open, and in the shop.
        let spots: Vec<(i16, i16, bool, bool)> = (0..9)
            .map(|i| {
                let (near_x, near_y) = (x + i % 3 - 1, y + i / 3 - 1);
                let open = i != 4
                    && crate::dungeon::level::is_on_map(near_x, near_y)
                    && self.level.terrain_at(near_x, near_y) >= Terrain::Pool;
                let inside = open
                    && self.level.shop_room_inside(Coord {
                        x: near_x,
                        y: near_y,
                    }) == room;
                (near_x, near_y, open, inside)
            })
            .collect();
        if !spots.iter().any(|s| s.3) {
            return Vec::new();
        }
        let lies_here = |o: ObjectId| {
            let o = self.objects.get(o);
            o.position == (Coord { x, y })
        };
        if !self.hero.swallowed
            && (self.hero_extras.worn.chain.is_some_and(lies_here)
                || (self.hero_extras.ball_is_on_floor(&self.objects)
                    && self.hero_extras.worn.ball.is_some_and(lies_here)))
        {
            // Either the ball or chain is in the repair location. Take the
            // easy way out and put ball&chain under hero.
            if self.hears_shopkeeper(shopkeeper) {
                self.verbalize("Get your junk out of my wall!");
            }
            self.lift_ball_and_chain(); // Pick 'em up.
            self.place_ball_and_chain(); // Put 'em down.
        }
        let mut updated = Vec::new();
        while let Some(object) = pile(self) {
            let kind = self.objects.get(object).kind;
            if kind == BOULDER || kind == ROCK {
                self.extract_object(object);
                self.delete_object(object, None);
                continue;
            }
            let mut tries = 10;
            let mut i = self.rng.below(9) as usize;
            loop {
                i = (i + 1) % 9;
                tries -= 1;
                if tries == 0 || spots[i].3 {
                    break;
                }
            }
            let (to_x, to_y) = if spots[i].2 {
                (spots[i].0, spots[i].1)
            } else {
                // We know shopkeeper's position is accessible.
                let m = self.monsters.get(shopkeeper);
                (m.position.x, m.position.y)
            };
            if self.objects.get(object).unpaid && self.is_costly_spot(to_x, to_y) {
                let owner = if self.monsters.bill_index(object, shopkeeper).is_some() {
                    Some(shopkeeper)
                } else {
                    self.owner_of(object, to_x, to_y)
                        .filter(|&owner| self.monsters.bill_index(object, owner).is_some())
                };
                if let Some(owner) = owner {
                    self.take_off_bill(object, owner);
                }
            }
            if self.objects.get(object).no_charge
                && !self.is_costly_spot(to_x, to_y)
                && !self.is_costly_adjacent(shopkeeper, to_x, to_y)
            {
                self.objects.get_mut(object).no_charge = false;
            }
            self.remove_object(object);
            self.place_object(object, to_x, to_y);
            if !updated.contains(&(spots[i].0, spots[i].1)) {
                updated.push((spots[i].0, spots[i].1));
            }
        }
        updated.sort_by_key(|&(place_x, place_y)| (place_y - y, place_x - x));
        updated
    }

    /// `shopkeeper` is angry about damage ("break", ...) at (`x`, `y`).
    /// C: shk.c:getcad()
    fn shopkeeper_scolds(
        &mut self,
        shopkeeper: MonsterId,
        damage: &str,
        at: Coord,
        in_shop: bool,
        pursues: bool,
    ) {
        let what = if matches!(damage, "dig into" | "damage") {
            "shop"
        } else {
            "door"
        };
        if self.monsters.is_mute(&self.catalog, shopkeeper) {
            if self
                .monsters
                .monster_type_of(&self.catalog, shopkeeper)
                .sound
                <= MS_ANIMAL
                && !self.monsters.get(shopkeeper).is_helpless()
            {
                self.pet_yelps(shopkeeper);
            }
        } else {
            let known = pursues || in_shop || self.hero.is_within_distance(at, 1);
            if self.hero.deaf() {
                // See UB-022 for the order of the draws.
                let (name, mood, his) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    let his = self.shopkeeper_his(shopkeeper);
                    let mood = self.rng.below(3);
                    (self.shopkeeper_name_upper(shopkeeper), mood, his)
                } else {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    let mood = self.rng.below(3);
                    (name, mood, self.shopkeeper_his(shopkeeper))
                };
                let mood = ANGRY_TEXTS[mood as usize];
                let who = if known { "you" } else { "someone" };
                self.print_message(&format!(
                    "{name} is {mood} that {who} decided to {damage} {his} {what}!"
                ));
            } else if known {
                self.verbalize(&format!("How dare you {damage} my {what}?"));
            } else {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} shouts:"));
                self.verbalize(&format!("Who dared {damage} my {what}?"));
            }
        }
        self.shopkeeper_pursues(shopkeeper);
    }

    /// A shopkeeper wants to be paid for what the hero did to their shop this
    /// turn, told by `how` ("break", "dig into"...).
    /// C: shk.c:pay_for_damage()
    pub(crate) fn pay_for_damage(&mut self, how: &str, cannot_mollify: bool) {
        let in_shop = self.hero.shops[0] != 0;
        let mut found: Option<(MonsterId, Coord)> = None;
        let mut cost = 0;
        let mut nearest_keeper =
            (crate::dungeon::level::ROWNO.pow(2) + crate::dungeon::level::COLNO.pow(2)) as i32;
        let mut nearest_damage = nearest_keeper;
        let mut picks = 0;
        for damage in self.level.damage.clone() {
            if damage.when != self.clock.moves || damage.cost == 0 {
                continue;
            }
            // C's long sum, which damaged costs from a file can carry past
            // its limit.
            cost = i64::wrapping_add(cost, damage.cost);
            let Coord { x, y } = damage.place;
            for room in self.level.in_rooms(x, y, Some(RoomKind::Shop)) {
                let Some(shopkeeper) = self.shopkeeper_of(room) else {
                    continue;
                };
                if let Some((chosen, place)) = &mut found
                    && *chosen == shopkeeper
                {
                    let distance = self.hero.distance_to(x, y);
                    if distance < nearest_damage {
                        nearest_damage = distance;
                        *place = damage.place;
                    }
                    continue;
                }
                if !self.in_own_shop(shopkeeper) {
                    continue;
                }
                let distance = self
                    .monsters
                    .monster_distance_to_hero(&self.hero, shopkeeper);
                if distance > nearest_keeper {
                    continue;
                }
                if distance == nearest_keeper && picks != 0 {
                    picks += 1;
                    if self.rng.below(picks) != 0 {
                        continue;
                    }
                } else {
                    picks = 1;
                }
                found = Some((shopkeeper, damage.place));
                nearest_keeper = distance;
                nearest_damage = self.hero.distance_to(x, y);
            }
        }
        let Some((shopkeeper, at)) = found.filter(|_| cost != 0) else {
            return;
        };
        let animal = self
            .monsters
            .monster_type_of(&self.catalog, shopkeeper)
            .sound
            <= MS_ANIMAL;
        self.monsters.shop_of_mut(shopkeeper).customer = self.hero_extras.player_name.clone();
        // If the shopkeeper is already on the war path, be sure it's all out.
        if self.monsters.is_angry(shopkeeper) || self.monsters.shop_of(shopkeeper).following {
            self.shopkeeper_pursues(shopkeeper);
            return;
        }
        let m = self.monsters.get(shopkeeper);
        let (keeper_x, keeper_y) = (m.position.x, m.position.y);
        if self.level.shop_room_at(keeper_x, keeper_y) == 0 {
            // The shopkeeper is not in a shop: they chase if in sight.
            if self.display.vision.can_see_location(keeper_x, keeper_y) {
                self.shopkeeper_scolds(shopkeeper, how, at, in_shop, true);
            }
            return;
        }
        if in_shop {
            if !self.hero.is_within_distance(
                Coord {
                    x: keeper_x,
                    y: keeper_y,
                },
                1,
            ) && self.hero.is_within_distance(
                Coord {
                    x: keeper_x,
                    y: keeper_y,
                },
                3,
            ) {
                let name = self.shopkeeper_name_upper(shopkeeper);
                self.print_message(&format!("{name} leaps towards you!"));
                self.move_monster_next_to_with(shopkeeper, RLOC_NOMSG);
            }
            let m = self.monsters.get(shopkeeper);
            if !self.hero.is_within_distance(m.position, 1) {
                self.shopkeeper_scolds(shopkeeper, how, at, in_shop, true);
                return;
            }
        } else {
            // Make shopkeeper show up at the door.
            if self.level.monster_at_position(at.x, at.y).is_some() {
                if animal {
                    self.monster_growls(shopkeeper);
                } else {
                    if self.hears_shopkeeper(shopkeeper) {
                        self.you_hear("an angry voice:");
                        self.verbalize("Out of my way, scum!");
                    }
                    self.window.wait_synch();
                    // C also sleeps for a second.
                }
            }
            self.move_monster_to(shopkeeper, at, RLOC_MSG);
        }
        let funds =
            self.hero_extras.money_count(&self.objects) + self.monsters.shop_of(shopkeeper).credit;
        if (!self.hero.is_within_distance(at, 1) && !in_shop)
            || cannot_mollify
            || funds < cost
            || self.rng.below(50) == 0
        {
            self.shopkeeper_scolds(shopkeeper, how, at, in_shop, false);
            return;
        }
        self.offer_restitution(shopkeeper, cost, animal);
    }

    /// C: shk.c:pay_for_damage()
    fn offer_restitution(&mut self, shopkeeper: MonsterId, cost: i64, animal: bool) {
        if self.hero.invisible() {
            let name = self.shopkeeper_name(shopkeeper);
            self.your(&format!("invisibility does not fool {name}!"));
        }
        let (cad, quote) = if animal {
            (String::new(), "")
        } else {
            let cad =
                crate::object::names::grammar::capitalized(self.shopkeeper_insult().to_owned());
            (format!("\"{cad}!  "), "\"")
        };
        let zorkmids = self.hero.currency(&mut self.rng, cost);
        let query = format!("{cad}You did {cost} {zorkmids} worth of damage!{quote}  Pay?");
        if self.ask_yes_no(&query, "yn", b'n', true) != b'n' {
            let was_seen = self.can_see_monster(shopkeeper);
            let was_outside = !self.in_own_shop(shopkeeper);
            let m = self.monsters.get(shopkeeper);
            let before = (m.position.x, m.position.y);
            let due = self.use_credit(cost, shopkeeper);
            if due > 0 {
                self.pay_monster(shopkeeper, due);
            }
            let name = self.shopkeeper_name(shopkeeper);
            self.print_message(&format!("Mollified, {name} accepts your restitution."));
            // Move shk back to their home loc.
            self.send_shopkeeper_home(shopkeeper, false);
            self.monsters.calm_shopkeeper(shopkeeper, false);
            let m = self.monsters.get(shopkeeper);
            if (m.position.x, m.position.y) != before {
                if was_outside && self.can_spot_monster(shopkeeper) {
                    let (name, his) = self.in_call_order(
                        |g| g.shopkeeper_name_upper(shopkeeper),
                        |g| g.shopkeeper_his(shopkeeper),
                    );
                    self.print_message(&format!("{name} returns to {his} shop."));
                } else {
                    let is_seen = self.can_see_monster(shopkeeper);
                    if is_seen || was_seen {
                        let name = self.shopkeeper_name_upper(shopkeeper);
                        let how = match (was_seen, is_seen) {
                            (false, _) => "appears",
                            (true, true) => "shifts location",
                            (true, false) => "disappears",
                        };
                        self.print_message(&format!("{name} {how}."));
                    }
                }
            }
            return;
        }
        if animal {
            self.monster_growls(shopkeeper);
        } else if self.hears_shopkeeper(shopkeeper) {
            self.verbalize("Oh, yes!  You'll pay!");
        } else {
            let (name, his) = self.in_call_order(
                |g| g.shopkeeper_name_upper(shopkeeper),
                |g| g.shopkeeper_his(shopkeeper),
            );
            let hand = self
                .monsters
                .monster_body_part(&self.catalog, shopkeeper, HAND);
            let neck = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::NECK);
            self.print_message(&format!("{name} lunges {his} {hand} toward your {neck}!"));
        }
        self.shopkeeper_pursues(shopkeeper);
        let kind = i32::from(self.hero.alignment.kind);
        self.adjust_alignment(-kind.signum());
    }

    /// Whether things at (`x`, `y`) belong to a shop whose keeper is in.
    /// C: shk.c:costly_spot()
    pub(crate) fn is_costly_spot(&self, x: i16, y: i16) -> bool {
        // C also makes an angry shopkeeper raise prices here; they do that
        // before any price is asked for anyway.
        self.level.has_shop
            && self
                .shop_resident(self.level.shop_room_at(x, y))
                .is_some_and(|shopkeeper| {
                    self.in_own_shop(shopkeeper)
                        && self.level.inside_shop(Coord { x, y })
                        && self.monsters.shop_of(shopkeeper).usual_position != Coord { x, y }
                })
    }

    /// Whether (`x`, `y`) is a place in `shopkeeper`'s shop where things are
    /// not for sale: its boundary or the spot where they stand.
    /// C: shk.c:costly_adjacent()
    pub(crate) fn is_costly_adjacent(&self, shopkeeper: MonsterId, x: i16, y: i16) -> bool {
        self.in_own_shop(shopkeeper)
            && crate::dungeon::level::is_on_map(x, y)
            && (self.level.cell(Coord { x, y }).is_ok_and(|c| c.edge)
                || self.monsters.shop_of(shopkeeper).usual_position == Coord { x, y })
    }

    /// C: shk.c:inhishop()
    pub(crate) fn in_own_shop(&self, shopkeeper: MonsterId) -> bool {
        self.level
            .monster_in_own_shop(&self.hero, self.monsters.get(shopkeeper))
    }
}

impl Hero {
    /// How long until the hero has dug a hole in a shop's floor, if they are
    /// doing so.
    /// C: dig.c:holetime()
    fn time_to_dig_hole(&self, context: &Context) -> Option<i32> {
        (context.is_digging() && self.shops[0] != 0)
            .then(|| (250 - context.action.digging.effort) / 20)
    }
}

impl MonsterStore {
    /// C macro: shk.c:muteshk()
    pub(super) fn is_mute(&self, catalog: &Catalog, shopkeeper: MonsterId) -> bool {
        self.get(shopkeeper).is_helpless()
            || self.monster_type_of(catalog, shopkeeper).sound <= MS_ANIMAL
    }

    /// The level's shopkeepers, or those with a bill.
    /// C: shk.c:next_shkp()
    pub(super) fn shopkeepers(&mut self, level: &Level, with_bill: bool) -> Vec<MonsterId> {
        let found: Vec<MonsterId> = self
            .monster_chain(level.monsters)
            .into_iter()
            .filter(|&id| {
                let m = self.get(id);
                !m.is_dead() && m.is_shopkeeper && (!with_bill || self.shop_of(id).bill_count != 0)
            })
            .collect();
        for &shopkeeper in &found {
            if self.is_angry(shopkeeper) && !self.shop_of(shopkeeper).surcharge {
                self.rile_shopkeeper(shopkeeper);
            }
        }
        found
    }

    /// C: shk.c:angry_shk_exists()
    fn angry_shopkeeper_exists(&mut self, level: &Level) -> bool {
        self.shopkeepers(level, false)
            .into_iter()
            .any(|shopkeeper| self.is_angry(shopkeeper))
    }
}

impl Level {
    /// C: shk.c:inhishop(), for a monster by value.
    pub(crate) fn monster_in_own_shop(&self, hero: &Hero, m: &Monster) -> bool {
        let Some(shopkeeper_info) = m.extensions.as_ref().and_then(|x| x.shopkeeper.as_ref())
        else {
            return false;
        };
        shopkeeper_info.shop_level == hero.level
            && self
                .in_rooms(
                    m.position.x,
                    m.position.y,
                    Some(crate::dungeon::level::RoomKind::Shop),
                )
                .contains(&(shopkeeper_info.shop_room as u8))
    }
}

impl Hero {
    /// How someone talks to the hero, who reads their signs when deaf.
    /// C: shk.c:says()
    pub(crate) fn speaking_verb(&self) -> &'static str {
        if self.deaf() { "signs" } else { "says" }
    }
}

impl MonsterStore {
    /// What shopkeeper `shopkeeper` keeps track of.
    /// C macro: mextra.h:ESHK()
    pub(crate) fn shop_of(&self, shopkeeper: MonsterId) -> &ShopkeeperInfo {
        self.get(shopkeeper)
            .extensions
            .as_ref()
            .and_then(|x| x.shopkeeper.as_ref())
            .expect("the save codec refuses a shopkeeper without its extension")
    }

    /// See [`MonsterStore::shop_of`].
    pub(crate) fn shop_of_mut(&mut self, shopkeeper: MonsterId) -> &mut ShopkeeperInfo {
        self.get_mut(shopkeeper)
            .extensions
            .as_mut()
            .and_then(|x| x.shopkeeper.as_mut())
            .expect("the save codec refuses a shopkeeper without its extension")
    }

    /// What kind of shop `shopkeeper` keeps, in words.
    pub(crate) fn shop_kind_name(&self, shopkeeper: MonsterId) -> &'static str {
        let kind = self.shop_of(shopkeeper).shop_type - RoomKind::Shop as i32;
        SHTYPES[kind as usize].name
    }

    /// The first shopkeeper (with a bill) on the level's monster list from
    /// `from` on; if they are angry, prices go up now.
    /// C: shk.c:next_shkp()
    pub(super) fn next_shopkeeper(
        &mut self,
        from: Option<MonsterId>,
        with_bill: bool,
    ) -> Option<MonsterId> {
        let found = self.monster_chain(from).into_iter().find(|&id| {
            let m = self.get(id);
            !m.is_dead() && m.is_shopkeeper && (!with_bill || self.shop_of(id).bill_count != 0)
        });
        if let Some(shopkeeper) = found
            && self.is_angry(shopkeeper)
            && !self.shop_of(shopkeeper).surcharge
        {
            self.rile_shopkeeper(shopkeeper);
        }
        found
    }

    /// C macro: shk.c:ANGRY()
    pub(crate) fn is_angry(&self, shopkeeper: MonsterId) -> bool {
        !self.get(shopkeeper).peaceful
    }

    /// `shopkeeper` is no longer angry. With `clear_surcharge`, prices go down
    /// again.
    /// C: shk.c:pacify_shk()
    pub(crate) fn calm_shopkeeper(&mut self, shopkeeper: MonsterId, clear_surcharge: bool) {
        self.get_mut(shopkeeper).peaceful = true;
        let shop = self.shop_of_mut(shopkeeper);
        if clear_surcharge && shop.surcharge {
            shop.surcharge = false;
            let count = shop.bill_count as usize;
            for entry in &mut shop.bill[..count] {
                // Undo a 33% increase.
                entry.price -= (entry.price + 3) / 4;
            }
        }
    }

    /// `shopkeeper` is angry, and prices go up.
    /// C: shk.c:rile_shk()
    fn rile_shopkeeper(&mut self, shopkeeper: MonsterId) {
        self.get_mut(shopkeeper).peaceful = false;
        let shop = self.shop_of_mut(shopkeeper);
        if !shop.surcharge {
            shop.surcharge = true;
            let count = shop.bill_count as usize;
            for entry in &mut shop.bill[..count] {
                entry.price += (entry.price + 2) / 3;
            }
        }
    }
}

impl Level {
    /// The room of the first shop at (`x`, `y`), its walls and door included,
    /// or 0.
    /// C: *in_rooms(x, y, SHOPBASE)
    pub fn shop_room_at(&self, x: i16, y: i16) -> u8 {
        self.in_rooms(x, y, Some(RoomKind::Shop))
            .first()
            .copied()
            .unwrap_or(0)
    }

    /// The room of the shop that `at` is inside of, or 0.
    /// C: shk.c:inside_shop()
    pub(crate) fn shop_room_inside(&self, at: Coord) -> u8 {
        if self.inside_shop(at) {
            self.cell(at).map_or(0, |c| c.room_no)
        } else {
            0
        }
    }

    /// Whether the room that C's checks for a blocked door take for the shop
    /// `room` is one: seldom, as it is another room.
    fn blocked_door_room_is_shop(&self, room: u8) -> bool {
        // Upstream bug UB-105 (docs/upstream-bugs.md): bug-compatible with C,
        // which does not subtract `ROOM_OFFSET` here, so it looks at the room
        // three further on, and shopkeepers rarely block a broken door.
        self.room_by_c_index(usize::from(room))
            .is_some_and(|other| other.kind >= RoomKind::Shop)
    }

    /// Damage in shop `room` won't be repaired.
    /// C: shk.c:discard_damage_owned_by()
    fn discard_damage_of(&mut self, room: u8) {
        let mut damage = std::mem::take(&mut self.damage);
        damage.retain(|d| {
            !self
                .in_rooms(d.place.x, d.place.y, Some(RoomKind::Shop))
                .contains(&room)
        });
        self.damage = damage;
    }

    /// Whether `at` is in a shop, not on its wall.
    /// C: shk.c:inside_shop()
    pub(crate) fn inside_shop(&self, at: Coord) -> bool {
        let cell = self
            .cell(at)
            .expect("inside_shop() is given a spot on the map");
        cell.room_no >= ROOM_OFFSET
            && !cell.edge
            && self
                .room_by_c_index(usize::from(cell.room_no - ROOM_OFFSET))
                .is_some_and(|room| room.kind >= RoomKind::Shop)
    }
}

impl Hero {
    /// The rooms of the shops the hero is in.
    pub(crate) fn shop_rooms(&self) -> Vec<u8> {
        room_letters(&self.shops)
    }

    /// Whether `at` is at most `n` steps from the hero.
    /// C: apply.c:um_dist(), negated
    fn is_within_distance(&self, at: Coord, n: i16) -> bool {
        let Coord { x, y } = at;
        let hero = self.position;
        (hero.x - x).abs() <= n && (hero.y - y).abs() <= n
    }

    /// Takes shop room `room` off the shops the hero is in.
    /// C: shk.c:remove_ushop()
    fn remove_shop(&mut self, room: u8) {
        let shops = &mut self.shops;
        let length = room_letters(shops).len();
        if let Some(at) = shops[..length].iter().position(|&c| c == room) {
            // Shift what follows, up to the terminator, down over it.
            shops.copy_within(at + 1..length, at);
            shops[length - 1] = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;
    use crate::monster::{BillEntry, MonsterExtensions};

    /// A peaceful shopkeeper with `id`, `prices` on the bill (one each), and
    /// `next` after them on the monster list.
    fn shopkeeper(
        monsters: &mut MonsterStore,
        id: u32,
        prices: &[i64],
        next: Option<MonsterId>,
    ) -> MonsterId {
        let mut shop = ShopkeeperInfo::default();
        for (entry, &price) in shop.bill.iter_mut().zip(prices) {
            *entry = BillEntry {
                object_id: 100,
                used_up: false,
                price,
                quantity: 1,
            };
        }
        shop.bill_count = prices.len() as i32;
        monsters.insert(Monster {
            id,
            hit_points: 10,
            peaceful: true,
            is_shopkeeper: true,
            next,
            extensions: Some(Box::new(MonsterExtensions {
                shopkeeper: Some(shop),
                ..MonsterExtensions::default()
            })),
            ..Monster::default()
        })
    }

    fn prices(monsters: &MonsterStore, shopkeeper: MonsterId) -> Vec<i64> {
        let shop = monsters.shop_of(shopkeeper);
        shop.bill[..shop.bill_count as usize]
            .iter()
            .map(|entry| entry.price)
            .collect()
    }

    /// C's rile_shk() and pacify_shk() in shk.c: an angry shopkeeper adds a
    /// third (rounded up) to each price once, and calming them with the
    /// surcharge cleared takes a quarter (rounded up) off again.
    #[test]
    fn an_angry_shopkeeper_adds_a_third_to_the_bill_once() {
        let mut monsters = MonsterStore::default();
        let original = [0, 1, 2, 3, 4, 7, 100];
        let keeper = shopkeeper(&mut monsters, 1, &original, None);
        // Past the bill's count: never changed.
        monsters.shop_of_mut(keeper).bill[7].price = 50;
        monsters.rile_shopkeeper(keeper);
        assert!(!monsters.get(keeper).peaceful);
        assert!(monsters.shop_of(keeper).surcharge);
        assert_eq!(prices(&monsters, keeper), [0, 2, 3, 4, 6, 10, 134]);
        monsters.rile_shopkeeper(keeper);
        assert_eq!(prices(&monsters, keeper), [0, 2, 3, 4, 6, 10, 134]);
        monsters.calm_shopkeeper(keeper, false);
        assert!(monsters.get(keeper).peaceful);
        assert!(monsters.shop_of(keeper).surcharge);
        assert_eq!(prices(&monsters, keeper), [0, 2, 3, 4, 6, 10, 134]);
        monsters.calm_shopkeeper(keeper, true);
        assert!(!monsters.shop_of(keeper).surcharge);
        assert_eq!(prices(&monsters, keeper), original);
        monsters.calm_shopkeeper(keeper, true);
        assert_eq!(prices(&monsters, keeper), original);
        assert_eq!(monsters.shop_of(keeper).bill[7].price, 50);
        // A price that was not raised loses a quarter all the same.
        monsters.shop_of_mut(keeper).surcharge = true;
        monsters.calm_shopkeeper(keeper, true);
        assert_eq!(prices(&monsters, keeper), [0, 0, 1, 2, 3, 5, 75]);
    }

    /// C's next_shkp() in shk.c: the first living shopkeeper from a monster
    /// on, with a bill if asked; an angry one found without a surcharge
    /// gets one.
    #[test]
    fn the_next_shopkeeper_skips_the_dead_and_the_billless() {
        let mut monsters = MonsterStore::default();
        let with_bill = shopkeeper(&mut monsters, 4, &[30], None);
        let without_bill = shopkeeper(&mut monsters, 3, &[], Some(with_bill));
        let other = monsters.insert(Monster {
            id: 2,
            hit_points: 5,
            next: Some(without_bill),
            ..Monster::default()
        });
        let dead = shopkeeper(&mut monsters, 1, &[9], Some(other));
        monsters.get_mut(dead).hit_points = 0;
        assert_eq!(
            monsters.next_shopkeeper(Some(dead), false),
            Some(without_bill)
        );
        assert_eq!(monsters.next_shopkeeper(Some(dead), true), Some(with_bill));
        assert_eq!(monsters.next_shopkeeper(Some(other), true), Some(with_bill));
        assert_eq!(monsters.next_shopkeeper(None, false), None);
        monsters.get_mut(without_bill).hit_points = 0;
        assert_eq!(monsters.next_shopkeeper(Some(dead), false), Some(with_bill));
        assert_eq!(prices(&monsters, with_bill), [30]);

        monsters.get_mut(with_bill).peaceful = false;
        assert_eq!(monsters.next_shopkeeper(Some(dead), true), Some(with_bill));
        assert!(monsters.shop_of(with_bill).surcharge);
        assert_eq!(prices(&monsters, with_bill), [40]);
        assert_eq!(monsters.next_shopkeeper(Some(dead), true), Some(with_bill));
        assert_eq!(prices(&monsters, with_bill), [40]);
    }

    #[test]
    fn removing_a_shop_shifts_the_rest_down_to_the_terminator() {
        let mut game = Game::new(1, 1);
        game.hero.shops = [3, 5, 4, 0, 9];
        game.hero.remove_shop(5);
        // As C's string shift: the byte after the terminator stays.
        assert_eq!(game.hero.shops, [3, 4, 0, 0, 9]);
        game.hero.remove_shop(7);
        assert_eq!(game.hero.shops, [3, 4, 0, 0, 9]);
    }
}

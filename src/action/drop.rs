// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do.c, invent.c, dothrow.c, dokick.c,
// mon.c, mkobj.c, hack.c and pickup.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Izchak Miller, Mike Stephenson, Steve Linhart, 1989.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Dropping objects, and what happens to objects that reach the floor or
//! fall through it to other levels (`do.c`, `dokick.c`).
//!
//! C: do.c

use crate::command::CommandResult;
use crate::dungeon::LevelAddress;
use crate::dungeon::level::Terrain;
use crate::flags::{MENU_COMBINATION, MENU_FULL, MENU_PARTIAL, MENU_TRADITIONAL};
use crate::game::Context;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::interface::menu_styles::{ClassChoice, Task};
use crate::interface::window_helpers::PICK_ANY;
use crate::object::creation::{is_container, is_magic_bag};
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::pickup::{ALL_TYPES_SELECTED, CategoryFlags, ObjectListFlags};
use crate::shop::dealings::SellMode;
use crate::timer::{TIMER_OBJECT, TimerArg, ZOMBIFY_MON};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// Whose fault it is that something breaks.
/// C: BRK_BY_HERO, BRK_FROM_INV
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Breaker {
    Other,
    Hero,
    /// The hero, whose it was: they held or threw it.
    HeroHolding,
}

/// Heavier things make a splash in water.
/// C: WT_SPLASH_THRESHOLD
pub(crate) const SPLASH_WEIGHT: i32 = 9;

/// How something arrives on another level, and flags OR'd onto it, as an
/// object's `worn_mask` and a monster's `migration_flags` hold them: `i64`,
/// the width of those fields. Monsters' arrivals are `i16`, in
/// `monster::items`. They stay integers because they live inside fields of
/// other families (worn mask, coordinates).
/// C: MIGR_*
const MIGR_RANDOM: i64 = 0;
const MIGR_STAIRS_UP: i64 = 3;
const MIGR_LADDER_UP: i64 = 5;
const MIGR_SSTAIRS: i64 = 7;
pub(crate) const MIGR_WITH_HERO: i64 = 9;
pub(crate) const MIGR_NOBREAK: i64 = 1024;
pub(crate) const MIGR_NOSCATTER: i64 = 2048;
pub(crate) const MIGR_TO_SPECIES: i64 = 4096;
/// C: MIGR_LEFTOVERS
pub(crate) const MIGR_LEFTOVERS: i64 = 8192;

/// Where a thing dropped on a spot falls to; C's `down_gate()` and
/// `drop_to()` results.
pub(crate) struct Fall {
    /// C: MIGR_*
    how: i64,
    to: LevelAddress,
    /// C: gg.gate_str
    gate: &'static str,
}

/// C: invent.c:any_obj_ok()
pub(super) fn any_object_ok(_: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(_) => ObjectSuitability::Suggest,
        None => ObjectSuitability::Exclude,
    }
}

// Dropping things.
impl Game {
    /// The `d` command.
    /// C: do.c:dodrop()
    pub(crate) fn drop_command(&mut self) -> CommandResult {
        if self.hero.shops[0] != 0 {
            self.context.set_sell_mode(SellMode::Deliberate);
        }
        let result = match self.get_object("drop", any_object_ok, true, true) {
            Some(Chosen::Object(object)) => self.drop_object(object),
            _ => CommandResult::FAIL,
        };
        if self.hero.shops[0] != 0 {
            self.context.set_sell_mode(SellMode::Normal);
        }
        if result != CommandResult::OK {
            self.context.reset_occupations();
        }
        result
    }

    /// Whether the hero can let go of `object`, saying why not if `word`
    /// says what for.
    /// C: do.c:canletgo()
    pub(crate) fn can_let_go(&mut self, object: ObjectId, word: &str) -> bool {
        let o = self.objects.get(object);
        let (worn, object_type, cursed, quantity, mut some) = (
            o.worn_mask,
            o.kind,
            o.cursed,
            o.quantity,
            o.corpse_species != 0,
        );
        if word == "throw" && object_type == LOADSTONE && cursed && quantity > 1 {
            some = true;
        }
        if worn.intersects(W_ARMOR | W_ACCESSORY) {
            if !word.is_empty() {
                self.message_no_repeat(&format!("You cannot {word} something you are wearing."));
            }
            return false;
        }
        if self.welded(object) {
            if !word.is_empty() {
                let mut hand = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::HAND)
                    .to_owned();
                if self.objects.bimanual(&self.catalog, object) {
                    hand = crate::object::names::grammar::plural(&hand);
                }
                self.message_no_repeat(&format!(
                    "You cannot {word} something welded to your {hand}."
                ));
            }
            return false;
        }
        if object_type == LOADSTONE && cursed {
            if !word.is_empty() {
                // getobj() leaves the count asked for in corpsenm.
                let any = if some { " any of" } else { "" };
                let s = if quantity == 1 { "" } else { "s" };
                self.print_message(&format!(
                    "For some reason, you cannot {word}{any} the stone{s}!"
                ));
            }
            self.objects.get_mut(object).corpse_species = 0;
            self.set_buc_known(object, true);
            return false;
        }
        if object_type == LEASH && self.objects.get(object).corpse_species > 0 {
            if !word.is_empty() {
                let hand = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::HAND);
                self.print_message_the(&format!("leash is tied around your {hand}."));
            }
            return false;
        }
        if worn.contains(W_SADDLE) {
            if !word.is_empty() {
                self.you(&format!("cannot {word} something you are sitting on."));
            }
            return false;
        }
        true
    }

    /// Drops `object`.
    /// C: do.c:drop()
    /// C: do.c:better_not_try_to_drop_that()
    pub(crate) fn drop_object(&mut self, object: ObjectId) -> CommandResult {
        if !self.can_let_go(object, "drop") {
            return CommandResult::FAIL;
        }
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        if object_type == CORPSE && self.hand_is_petrified_by(object) {
            let name = self.objects.object_monster_name(&self.catalog, object);
            let hand = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::HAND);
            let query = format!("Drop the {name} corpse without {hand} protection on?");
            if !self.ask_carefully(true, &query) {
                return CommandResult::FAIL;
            }
        }
        // C checks for a welded weapon again, which canletgo() refused.
        self.unwield_dropped(object);
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            // Barrier between you and the floor.
            if self.flags.verbose {
                let mut whom = self.monster_name(engulfer);
                if self
                    .monsters
                    .monster_type_of(&self.catalog, engulfer)
                    .digests()
                {
                    let stomach = self.monsters.monster_body_part(
                        &self.catalog,
                        engulfer,
                        crate::monster::body_parts::STOMACH,
                    );
                    whom = format!(
                        "{} {stomach}",
                        crate::object::names::grammar::possessive(&whom)
                    );
                }
                let what = if self.objects.is_unpaid(object) {
                    self.your_object_name(object)
                } else {
                    self.full_object_name(object)
                };
                self.you(&format!("drop {what} into {whom}."));
            }
            self.objects.get_mut(object).how_lost = nethack_data::tables::ids::LOST_DROPPED;
            self.drop_carried(object);
            return CommandResult::TIME;
        }
        let terrain = self
            .level
            .cell(self.hero.position)
            .expect("the hero's place is on the map")
            .terrain;
        if (class == RING_CLASS || object_type == MEAT_RING) && terrain == Terrain::Sink {
            self.drop_ring_down_sink(object);
            return CommandResult::TIME;
        }
        if !self.can_reach_floor(true) {
            // The hero might be levitating due to #invoke Heart of Ahriman; if
            // so, that would end as it leaves the inventory, and the object
            // should hit the floor before the hero comes down.
            let keeps_afloat = self.object_keeps_hero_afloat(object);
            if keeps_afloat {
                // Other than W_ARTI.
                self.hero.properties[LEVITATION].extrinsic = W_ART;
            }
            if self.flags.verbose {
                let name = self.full_object_name(object);
                self.you(&format!("drop {name}."));
            }
            self.remove_from_inventory(object);
            self.hit_floor(object, true);
            if keeps_afloat {
                self.float_down(I_SPECIAL | crate::hero::attributes::TIMEOUT, W_ARTI | W_ART);
            }
            return CommandResult::TIME;
        }
        if terrain != Terrain::Altar && self.flags.verbose {
            let name = self.full_object_name(object);
            self.you(&format!("drop {name}."));
        }
        self.objects.get_mut(object).how_lost = nethack_data::tables::ids::LOST_DROPPED;
        self.drop_carried(object);
        CommandResult::TIME
    }

    /// Takes `object` out of the hero's hands and quiver.
    fn unwield_dropped(&mut self, object: ObjectId) {
        if Some(object) == self.hero_extras.worn.weapon {
            self.set_weapon(None);
        }
        if Some(object) == self.hero_extras.worn.quiver {
            self.set_quiver(None);
        }
        if Some(object) == self.hero_extras.worn.swap_weapon {
            self.set_swap_weapon(None);
        }
    }

    /// Drops carried `object` silently.
    /// C: do.c:dropx()
    pub(crate) fn drop_carried(&mut self, object: ObjectId) {
        self.remove_from_inventory(object);
        if self.hero.swallowed {
            return self.drop_free(object, false);
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if self.ship_object(object, x, y, false) {
            return;
        }
        if self
            .level
            .cell(self.hero.position)
            .expect("the hero's place is on the map")
            .terrain
            == Terrain::Altar
        {
            self.altar_object(object);
        }
        self.drop_free(object, false);
    }

    /// Puts free `object` on the floor under the hero, hard if
    /// `with_impact`.
    /// C: do.c:dropz()
    /// C: do.c:dropy()
    pub(crate) fn drop_free(&mut self, object: ObjectId, with_impact: bool) {
        self.unwield_dropped(object);
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            // It doesn't pick up the ball.
            if Some(object) != self.hero_extras.worn.ball {
                // Moving shop item into engulfer's inventory treated as theft.
                if self.objects.is_unpaid(object) {
                    self.steal_from_shop(object, x, y, true, false);
                }
                // Add to engulfer's inventory if not immediately eaten.
                if !self.engulfer_digests_food(engulfer, object) {
                    self.monster_pick_up(engulfer, object);
                }
            }
            self.encumbrance_message();
            return;
        }
        if self.floor_effects_with(object, x, y, "drop") {
            return;
        }
        self.place_object(object, x, y);
        if with_impact {
            self.container_impact_damage(object, x, y, false);
        }
        self.impact_disturbs_zombies(object, with_impact);
        if Some(object) == self.hero_extras.worn.ball {
            self.drop_ball(x, y);
        } else if self.level.has_shop {
            self.sell_object(object, x, y);
        }
        let object = self.stack_object(object);
        if self.hero.blind() && self.hero.levitation() {
            self.map_object(object, false);
        }
        self.update_location(x, y);
        self.encumbrance_message();
    }

    /// Free `object` falls to the floor under a hero who cannot reach it.
    /// C: dothrow.c:hitfloor()
    /// C: dothrow.c:hero_breaks()
    pub(crate) fn hit_floor(&mut self, object: ObjectId, verbosely: bool) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.level.terrain_at(x, y);
        if matches!(terrain, Terrain::Air | Terrain::Cloud)
            || self.is_pool(x, y)
            || self.hero.underwater
            || self.hero.swallowed
        {
            self.drop_free(object, false);
            return;
        }
        if terrain == Terrain::Altar {
            self.altar_object(object);
        } else if verbosely {
            let verb = if self.objects.get(object).kind == WAN_STRIKING {
                "strike"
            } else {
                "hit"
            };
            let mut surface_name = self.surface(x, y);
            if let Some(t) = self
                .level
                .trap_at(Coord { x, y })
                .filter(|&t| self.level.traps[t].seen)
            {
                match i32::from(self.level.traps[t].kind) {
                    TRAPDOOR => surface_name = "trap door",
                    HOLE => surface_name = "edge of the hole",
                    PIT | SPIKED_PIT => surface_name = "edge of the pit",
                    _ => {}
                }
            }
            let name = self.full_object_name_capitalized(object);
            let verb = self.objects.object_tense(&self.catalog, object, verb);
            self.print_message(&format!("{name} {verb} the {surface_name}."));
        }
        if self.hero_breaks(object, x, y, true) || self.ship_object(object, x, y, false) {
            return;
        }
        self.drop_free(object, true);
    }

    /// Says that `object` breaks.
    /// C: dothrow.c:breakmsg()
    pub(crate) fn break_message(&mut self, object: ObjectId, in_view: bool) {
        // Which erode_obj() will say.
        if self.objects.is_crackable(&self.catalog, object) {
            return;
        }
        let o = self.objects.get(object);
        match o.kind {
            EGG | MELON => self.print_message("Splat!"),
            CREAM_PIE => {
                if in_view {
                    self.print_message("What a mess!");
                }
            }
            ACID_VENOM | BLINDING_VENOM => self.print_message("Splash!"),
            _ if !in_view => self.you_hear("something shatter!"),
            _ => {
                let s = if o.quantity == 1 { "s" } else { "" };
                let pieces = if o.class == POTION_CLASS {
                    ""
                } else {
                    " into a thousand pieces"
                };
                let name = self.full_object_name_capitalized(object);
                self.print_message(&format!("{name} shatter{s}{pieces}!"));
            }
        }
    }

    /// The demon in a broken camera may come out at `at`, angry if it was
    /// `cursed`.
    /// C: dothrow.c:release_camera_demon()
    pub(crate) fn release_camera_demon(&mut self, cursed: bool, at: Coord) {
        let Coord { x, y } = at;
        if self.rng.below(3) != 0 {
            return;
        }
        let species = if self.rng.below(3) != 0 {
            PM_HOMUNCULUS
        } else {
            PM_IMP
        };
        let Some(demon) = self.make_monster(Some(species), Coord { x, y }, MM_NOMSG) else {
            return;
        };
        if self.can_spot_monster(demon) {
            let who = if self.hero.hallucination() {
                let name = crate::object::names::grammar::an(
                    &self
                        .program
                        .random_monster_name(&self.catalog, &mut self.rng),
                );
                crate::object::names::grammar::capitalized(name)
            } else {
                "The picture-painting demon".to_owned()
            };
            self.print_message(&format!("{who} is released!"));
        }
        self.monsters.get_mut(demon).peaceful = !cursed;
        self.set_malign(demon);
    }

    /// The hero pays for `object`, broken at (`x`, `y`), if it was their fault.
    /// C: dothrow.c:breakobj()
    pub(super) fn charge_for_broken_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        breaker: Breaker,
    ) {
        let unpaid = self.objects.get(object).unpaid;
        match breaker {
            Breaker::Other => {}
            Breaker::Hero if !unpaid => self.pay_for_breakage(object, x, y),
            _ => {
                if self.hero.shops[0] != 0 || unpaid {
                    self.check_shop_object(object, x, y, true);
                }
            }
        }
    }

    /// `object` breaks at (`x`, `y`): false if it does not after all.
    /// C: dothrow.c:breakobj()
    pub(crate) fn break_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        breaker: Breaker,
    ) -> bool {
        let hero_caused = breaker != Breaker::Other;
        use crate::object::erosion::{EF_DESTROY, EF_VERBOSE, ErosionOutcome, ErosionType};
        if self.objects.is_crackable(&self.catalog, object) {
            let name = self.armor_simple_name(object);
            return self.erode_object(
                object,
                Some(&name),
                ErosionType::Crack,
                EF_DESTROY | EF_VERBOSE,
            ) == ErosionOutcome::Destroyed;
        }
        let mut explodes = false;
        let o = self.objects.get(object);
        match o.kind {
            MIRROR if hero_caused => self.hero.change_luck(-2),
            EXPENSIVE_CAMERA => {
                let cursed = o.cursed;
                self.release_camera_demon(cursed, Coord { x, y });
            }
            EGG => {
                explodes = o.corpse_species == i32::from(PM_PYROLISK.0);
                if hero_caused && o.special != 0 && o.corpse_species >= 0 {
                    let n = o.quantity.min(5) as i8;
                    self.hero.change_luck(-n);
                }
            }
            object_type if o.class == POTION_CLASS => {
                self.objects.get_mut(object).in_use = true;
                let near =
                    (x - self.hero.position.x).abs() <= 1 && (y - self.hero.position.y).abs() <= 1;
                if object_type == POT_OIL && self.objects.get(object).lit {
                    self.explode_oil(object, x, y);
                } else if near
                    && (!self.hero_form_breathless()
                        || self
                            .creature_type(crate::monster::traits::Creature::Hero)
                            .has_eyes())
                {
                    let towel = self.hero_extras.worn.blindfold.is_some_and(|b| {
                        let b = self.objects.get(b);
                        b.kind == TOWEL && b.special > 0
                    });
                    if object_type != POT_WATER && !towel {
                        if self.hero_form_breathless() {
                            let (eyes, water) = self.eyes_that("water");
                            self.your(&format!("{eyes} {water}."));
                        } else {
                            self.you("smell a peculiar odor...");
                        }
                    }
                    self.potion_vapors(object);
                }
            }
            _ => {}
        }
        self.charge_for_broken_object(object, x, y, breaker);
        self.destroy_object(object);
        if explodes {
            let damage = self.rng.dice(3, 6);
            self.explode(
                x,
                y,
                crate::combat::explosions::MONSTER_FIREBALL,
                damage,
                crate::combat::explosions::BlastSource::Magic,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
        }
        true
    }

    /// Breaks what is fragile in container `object`, which was at (`x`, `y`)
    /// before it landed hard. If it was dropped or thrown rather than `kicked`,
    /// what is not unpaid is the hero's.
    /// C: dokick.c:container_impact_dmg()
    pub(crate) fn container_impact_damage(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        kicked: bool,
    ) {
        let o = self.objects.get(object);
        if !is_container(o.kind) || is_magic_bag(o.kind) {
            return;
        }
        let contents = self.objects.object_chain(o.contents);
        let room = self.level.shop_room_at(x, y);
        let shopkeeper = self
            .shopkeeper_of(room)
            .filter(|_| self.is_costly_spot(x, y));
        let hero = self.hero.position;
        let insider = self.hero.shops[0] != 0
            && self.level.shop_room_inside(hero) != 0
            && room == self.hero.shops[0];
        let mut loss = 0;
        let mut changed = false;
        for content in contents {
            let c = self.objects.get(content);
            let (object_type, class) = (c.kind, c.class);
            let (special, corpse_species, quantity) = (c.special, c.corpse_species, c.quantity);
            let glass = self.catalog.object_types.types[object_type.index()].material == GLASS;
            let result = if glass
                && class != GEM_CLASS
                && !self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, content, 33, 100)
            {
                "shatter"
            } else if object_type == EGG && self.rng.below(3) == 0 {
                "cracking"
            } else {
                continue;
            };
            if object_type == MIRROR {
                self.hero.change_luck(-2);
            }
            if object_type == EGG && special != 0 && corpse_species >= 0 {
                self.hero.change_luck(-1);
            }
            self.you_hear(&format!("a muffled {result}."));
            if let Some(shopkeeper) = shopkeeper {
                let c = self.objects.get_mut(content);
                if !kicked && !c.unpaid {
                    c.no_charge = true;
                }
                let peaceful = self.monsters.get(shopkeeper).peaceful;
                loss += self.steal_from_shop(content, x, y, peaceful, true);
            }
            if quantity > 1 {
                self.use_up(content);
            } else {
                self.extract_object(content);
                self.delete_object(content, None);
            }
            self.objects.get_mut(object).contents_known = false;
            changed = true;
        }
        if changed {
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
        }
        if let Some(shopkeeper) = shopkeeper.filter(|_| loss != 0) {
            if insider {
                let (name, zorkmids) = self.in_call_order(
                    |g| g.shopkeeper_name(shopkeeper),
                    |g| g.hero.currency(&mut g.rng, loss),
                );
                self.you(&format!(
                    "owe {name} {loss} {zorkmids} for objects destroyed."
                ));
            } else {
                let zorkmids = self.hero.currency(&mut self.rng, loss);
                self.you(&format!("caused {loss} {zorkmids} worth of damage!"));
                self.anger_shopkeeper(shopkeeper);
            }
        }
    }

    /// What happens to free `object` as it lands at (`x`, `y`): whether it
    /// is gone.
    pub(super) fn floor_effects(&mut self, object: ObjectId, x: i16, y: i16) -> bool {
        self.floor_effects_with(object, x, y, "fall")
    }

    /// What happens to free `object` as it lands at (`x`, `y`), which messages
    /// call `verb`: whether it is gone. Without a verb, a boulder says nothing.
    /// C: do.c:flooreffects()
    pub(crate) fn floor_effects_with(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        verb: &str,
    ) -> bool {
        // Erosion needs the spot; restored before returning.
        let saved = self.context.projectile_position;
        self.context.projectile_position = Coord { x, y };
        let gone = self.lands_on_floor(object, x, y, verb);
        self.context.projectile_position = saved;
        gone
    }

    /// C: do.c:flooreffects()
    fn lands_on_floor(&mut self, object: ObjectId, x: i16, y: i16, verb: &str) -> bool {
        let trap = self
            .level
            .trap_at(Coord { x, y })
            .map(|t| i32::from(self.level.traps[t].kind));
        let pit_or_hole = trap
            .is_some_and(|t| crate::dungeon::trap::is_pit(t) || crate::dungeon::trap::is_hole(t));
        let here = self.hero.is_at(x, y);
        let o = self.objects.get(object);
        let (kind, class, globby, blessed) = (o.kind, o.class, o.globby, o.blessed);
        let was_hero_s = o.inventory_letter != 0;
        if kind == BOULDER {
            if self.boulder_hits_pool(object, x, y, false) {
                return true;
            }
            if pit_or_hole {
                self.boulder_fills_trap(object, x, y, verb);
                return true;
            }
        }
        if self.level.is_lava(x, y) {
            return self.lava_damage(object, x, y);
        } else if self.is_pool(x, y) {
            let in_air = self.hero.levitation() || self.flying();
            if (self.hero.blind() || in_air) && !self.hero.deaf() && here {
                if !self.underwater() {
                    if self.objects.weight(&self.catalog, object) > SPLASH_WEIGHT {
                        self.print_message("Splash!");
                    } else if in_air {
                        self.print_message("Plop!");
                    }
                }
                self.map_background(x, y, false);
                self.update_location(x, y);
            }
            return self.water_damage(object, false)
                == crate::object::erosion::ErosionOutcome::Destroyed;
        } else if here
            && let Some(trap) = self.level.trap_at(Coord { x, y }).filter(|&t| {
                self.hero.teeters_at_pit(&self.level, t) || self.hero.escaped_shaft(&self.level, t)
            })
        {
            let t = &self.level.traps[trap];
            if !crate::dungeon::trap::is_pit(i32::from(t.kind)) {
                return self.ship_object(object, x, y, false);
            }
            let whose = if t.made_by_hero { "your" } else { "the" };
            if self.hero.blind() && !self.hero.deaf() {
                let what = self.object_name(object);
                let what = self.catalog.the(&mut self.program, &what);
                self.you_hear(&format!("{what} tumble downwards."));
            } else {
                let tumbles = self.the_object_with_verb(object, Some("tumble"));
                self.print_message(&format!("{tumbles} into {whose} pit."));
            }
        } else if globby {
            // Globby things like puddings might stick together.
            let mut glob = object;
            while let Some(other) = self.mergeable_object_near(glob, x, y, true) {
                self.report_globs_merging(glob, other);
                let merged = self.meld_globs(glob, other);
                if merged != glob {
                    return true;
                }
                glob = merged;
            }
        } else if self.context.action.monster_moving
            && self.level.terrain_at(x, y) == crate::dungeon::level::Terrain::Altar
            && self.display.vision.can_see_location(x, y)
        {
            self.altar_object(object);
        } else if class == POTION_CLASS
            && self.level.temperature > 0
            && matches!(
                self.level.terrain_at(x, y),
                crate::dungeon::level::Terrain::Room | crate::dungeon::level::Terrain::Corridor
            )
        {
            return self.potion_lands_on_hot_ground(object, x, y, kind, blessed, was_hero_s);
        }
        false
    }

    /// Boulder `boulder` fills the pit or hole at (`x`, `y`).
    /// C: do.c:flooreffects()
    fn boulder_fills_trap(&mut self, boulder: ObjectId, x: i16, y: i16, verb: &str) {
        let trap = self
            .level
            .trap_at(Coord { x, y })
            .expect("lands_on_floor() found a pit or hole there");
        let t = &self.level.traps[trap];
        let (kind, seen) = (i32::from(t.kind), t.seen);
        let here = self.hero.is_at(x, y);
        let monster = self.level.monster_at_position(x, y);
        let trapped = monster.filter(|&m| self.monsters.get(m).trapped);
        let hero_trapped = self.hero.trap_turns != 0 && here;
        let mut squished = false;
        if trapped.is_some() || hero_trapped {
            if !verb.is_empty() && (self.display.vision.can_see_location(x, y) || here) {
                let which = if self.hero.blind() { "A" } else { "The" };
                let falls = crate::object::names::grammar::verb_tense(None, verb);
                let with = if monster.is_some() { "" } else { " with you" };
                self.print_message(&format!("{which} boulder {falls} into the pit{with}."));
            }
            if let Some(monster) = trapped {
                self.boulder_falls_on_monster(boulder, monster);
                if self.monsters.contains(monster) {
                    self.monsters.get_mut(monster).trapped = false;
                }
            } else if !self.hero.has_property(PASSES_WALLS)
                && !self
                    .creature_type(crate::monster::traits::Creature::Hero)
                    .throws_rocks()
            {
                let damage = self.rng.roll(15);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    crate::end_of_game::Killer::Plain("squished under a boulder"),
                );
                squished = true;
            } else {
                self.free_hero_from_trap(true);
            }
        }
        if !squished && !verb.is_empty() {
            if self.hero.blind() && here {
                self.you_hear("a CRASH! beneath you.");
            } else if !self.hero.blind() && self.display.vision.can_see_location(x, y) {
                self.print_message_the(match kind {
                    TRAPDOOR if !seen => "boulder triggers and plugs a trap door.",
                    TRAPDOOR => "boulder plugs a trap door.",
                    HOLE => "boulder plugs a hole.",
                    _ => "boulder fills a pit.",
                });
            } else {
                self.you_hear(&format!("a boulder {verb}."));
            }
        }
        // The trap might have gone away with a monster's death.
        if let Some(trap) = self.level.trap_at(Coord { x, y }) {
            self.remove_floor_trap(trap);
            if self.hero.trap_turns != 0 && here {
                self.free_hero_from_trap(false);
            }
        }
        self.use_up_count(boulder, 1);
        self.bury_objects(x, y);
        self.update_location(x, y);
    }

    /// C: do.c:flooreffects(), for a monster trapped under boulder `boulder`
    fn boulder_falls_on_monster(&mut self, boulder: ObjectId, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.passes_walls() || t.throws_rocks() {
            return;
        }
        if !self.context.action.monster_moving {
            // The trapped target is a sitting duck.
            self.hero_hits_monster(
                monster,
                Some(boulder),
                crate::combat::hero_attack::BlowKind::Thrown,
                1,
            );
            return;
        }
        let damage =
            self.weapon_damage(boulder, crate::monster::traits::Creature::Monster(monster));
        let m = self.monsters.get_mut(monster);
        m.hit_points -= damage;
        if m.hit_points <= 0 {
            if self.can_spot_monster(monster) {
                let who = self.monster_name_upper(monster);
                let how = if t.nonliving() || self.monsters.get(monster).is_vampire_shapeshifter() {
                    "destroyed"
                } else {
                    "killed"
                };
                self.print_message(&format!("{who} is {how}!"));
            }
            self.monster_dies(monster);
        }
    }

    /// Boulder `boulder` goes into the water or lava at (`x`, `y`), if any,
    /// `pushed` by the hero or not: whether it did, and is gone.
    /// C: do.c:boulder_hits_pool()
    pub(crate) fn boulder_hits_pool(
        &mut self,
        boulder: ObjectId,
        x: i16,
        y: i16,
        pushed: bool,
    ) -> bool {
        let lava = self.level.is_lava(x, y);
        if !lava && !self.is_pool(x, y) {
            return false;
        }
        let place = self.water_body_name(x, y);
        let terrain = self.level.terrain_at(x, y);
        let chance = self.rng.below(10);
        let fills = if self.topology.is_named(self.hero.level, "water") {
            false
        } else if self.level.is_water_wall(x, y) {
            chance < 5
        } else if lava {
            chance == 0
        } else {
            chance != 0
        };
        if fills {
            let cell = self
                .level
                .cell_mut(Coord { x, y })
                .expect("a boulder lands on a spot on the map");
            if terrain == Terrain::DrawbridgeUp {
                use crate::dungeon::drawbridge::{DB_FLOOR, DB_UNDER};
                cell.door_flags &= !DB_UNDER; // Clear lava.
                cell.door_flags |= DB_FLOOR;
            } else {
                cell.terrain = Terrain::Room;
                cell.door_flags = 0;
                self.recalculate_block_point(x, y);
            }
            if let Some(monster) = self.level.monster_at_position(x, y)
                && self.monsters.get(monster).hit_points > 0
                && !self.monster_in_air(self.monsters.get(monster))
            {
                self.monster_dies(monster);
            }
            if let Some(trap) = self.level.trap_at(Coord { x, y }) {
                self.remove_floor_trap(trap);
            }
            self.bury_objects(x, y);
            self.update_location(x, y);
            if pushed {
                let what = self.object_name(boulder);
                let what = self.catalog.the(&mut self.program, &what);
                if let Some(steed) = self.hero.steed {
                    let name = self.monster_name_your_upper(steed);
                    self.print_message(&format!("{name} pushes {what} into the {place}."));
                } else {
                    self.you(&format!("push {what} into the {place}."));
                }
                if self.flags.verbose && !self.hero.blind() {
                    self.print_message("Now you can cross it!");
                }
            }
        }
        if !fills || !pushed {
            let seen = if pushed {
                !self.hero.blind()
            } else {
                self.display.vision.can_see_location(x, y)
            };
            if !self.hero.underwater {
                if seen {
                    // Only now, as naming the boulder is to have seen it.
                    let what = self.object_name(boulder);
                    let what = self.catalog.the(&mut self.program, &what);
                    let how = if fills { "fills" } else { "falls into" };
                    self.print_message(&format!(
                        "There is a large splash as {what} {how} the {place}."
                    ));
                } else if !self.hero.deaf() {
                    let how = if lava { " sizzling" } else { "" };
                    self.you_hear(&format!("a{how} splash."));
                }
                self.wake_monsters_near(x, y, 40);
            }
            let hero = self.hero.position;
            if fills && self.hero.underwater && hero == (Coord { x, y }) {
                self.hero.underwater = false;
                self.redraw_screen();
                self.display.vision.full_recalc = true;
                self.you("find yourself on dry land again!");
            } else if lava && (x - hero.x).abs() <= 1 && (y - hero.y).abs() <= 1 {
                let resists = self.resists_fire(crate::monster::traits::Creature::Hero);
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                let end = if resists { '.' } else { '!' };
                self.you(&format!("are hit by molten {lava}{end}"));
                self.burn_away_slime();
                let damage = self.rng.dice(if resists { 1 } else { 3 }, 6);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By("molten lava"));
            } else if !fills
                && self.flags.verbose
                && if pushed {
                    !self.hero.blind()
                } else {
                    self.display.vision.can_see_location(x, y) // The splash may change that.
                }
            {
                self.print_message("It sinks without a trace!");
            }
        }
        // The boulder is now gone.
        if pushed {
            let quantity = self.objects.get(boulder).quantity;
            self.use_up_count(boulder, quantity);
        } else {
            self.delete_object(boulder, None);
        }
        true
    }

    /// Potions are sometimes destroyed when landing on very hot ground.
    /// C: do.c:flooreffects()
    fn potion_lands_on_hot_ground(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        kind: ObjectTypeId,
        blessed: bool,
        was_hero_s: bool,
    ) -> bool {
        let seen = self.display.vision.can_see_location(x, y);
        let plural = self.objects.is_plural(&self.catalog, object);
        if seen {
            let heats = self.the_object_with_verb(object, Some("heat"));
            let hits = if plural { "they hit" } else { "it hits" };
            self.print_message(&format!("{heats} up as {hits} the hot ground."));
        }
        // The odds are adjusted by Luck if the hero has handled it.
        let mut survival = if blessed { 70 } else { 50 };
        if was_hero_s {
            survival += self.luck() * 2;
        }
        if kind == POT_OIL {
            survival = 100; // Its boiling point is higher than that of water.
        }
        if self
            .objects
            .object_resists(&self.catalog, &mut self.rng, object, survival, 100)
        {
            return false;
        }
        if seen {
            self.print_message(if plural {
                "They shatter from the heat!"
            } else {
                "It shatters from the heat!"
            });
        } else {
            self.you_hear("a shattering noise.");
        }
        self.break_object(object, x, y, Breaker::Other);
        true
    }

    /// Merges `glob` with those like it next to it; what it became.
    /// C: mon.c:make_corpse()
    /// C: mkobj.c:obj_nexto()
    pub(crate) fn merge_globs_nearby(&mut self, glob: ObjectId) -> ObjectId {
        let mut glob = glob;
        loop {
            let o = self.objects.get(glob);
            let (x, y) = (o.position.x, o.position.y);
            let Some(other) = self.mergeable_object_near(glob, x, y, true) else {
                return glob;
            };
            self.report_globs_merging(glob, other);
            glob = self.meld_globs(glob, other);
        }
    }

    /// Something on the floor at (`x`, `y`), or around it if `around`, that
    /// `object` can merge with.
    /// C: mkobj.c:obj_nexto_xy()
    fn mergeable_object_near(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        around: bool,
    ) -> Option<ObjectId> {
        // Check under our "feet" first.
        let kind = self.objects.get(object).kind;
        let here = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let found = self.objects.next_here_chain(here).into_iter().find(|&o| {
            o != object && self.objects.get(o).kind == kind && self.mergeable(o, object)
        });
        if found.is_some() || !around {
            return found;
        }
        // Search in a random order.
        let dx: i16 = if self.rng.below(2) != 0 { -1 } else { 1 };
        let dy: i16 = if self.rng.below(2) != 0 { -1 } else { 1 };
        for i in 0..3 {
            for j in 0..3 {
                let (from_x, from_y) = (x - dx + i * dx, y - dy + j * dy);
                if crate::dungeon::level::is_on_map(from_x, from_y)
                    && (from_x, from_y) != (x, y)
                    && let Some(found) = self.mergeable_object_near(object, from_x, from_y, false)
                {
                    return Some(found);
                }
            }
        }
        None
    }

    /// Globs `one` and `other` are about to merge.
    /// C: mkobj.c:pudding_merge_message()
    pub(crate) fn report_globs_merging(&mut self, one: ObjectId, other: ObjectId) {
        let hero = self.hero.position;
        let (a, b) = (self.objects.get(one), self.objects.get(other));
        let kind = a.kind;
        let visible = self
            .display
            .vision
            .can_see_location(a.position.x, a.position.y)
            || self
                .display
                .vision
                .can_see_location(b.position.x, b.position.y);
        let on_floor =
            a.location == crate::object::OBJ_FLOOR || b.location == crate::object::OBJ_FLOOR;
        let in_pack =
            a.location == crate::object::OBJ_INVENT || b.location == crate::object::OBJ_INVENT;
        let adjacent = a.position
            != (Coord {
                x: hero.x,
                y: hero.y,
            })
            && b.position
                != (Coord {
                    x: hero.x,
                    y: hero.y,
                });
        // The player will know something happened inside his own inventory.
        if !((!self.hero.blind() && visible) || in_pack) {
            self.you_hear("a faint sloshing sound.");
        } else if self.hero.hallucination() {
            if on_floor {
                self.you_see("parts of the floor melting!");
            } else if in_pack {
                self.your("pack reaches out and grabs something!");
            }
        } else if on_floor || in_pack {
            let near = if on_floor && adjacent {
                "adjacent "
            } else {
                ""
            };
            let what = self.catalog.object_type_name(&self.hero_extras, kind);
            let what = crate::object::names::grammar::make_plural(what.as_bytes());
            let what = String::from_utf8_lossy(&what).into_owned();
            let place = if in_pack { " inside your pack" } else { "" };
            self.print_message(&format!("The {near}{what} coalesce{place}."));
        }
    }

    /// The lighter of globs `one` and `other` melds into the heavier; which
    /// that is.
    /// C: mkobj.c:obj_meld()
    fn meld_globs(&mut self, one: ObjectId, other: ObjectId) -> ObjectId {
        let (a, b) = (self.objects.get(one), self.objects.get(other));
        let dropped =
            b.location == crate::object::OBJ_FLOOR && a.location == crate::object::OBJ_FREE;
        let (a_weight, b_weight) = (a.weight, b.weight);
        let first_stays =
            !dropped && (a_weight > b_weight || (a_weight == b_weight && self.rng.below(2) != 0));
        let (stays, goes) = if first_stays {
            (one, other)
        } else {
            (other, one)
        };
        let g = self.objects.get(goes);
        let place = (g.location == crate::object::OBJ_FLOOR && g.position.x != 0)
            .then_some((g.position.x, g.position.y));
        self.absorb_glob(stays, goes);
        if let Some((x, y)) = place {
            if self.display.vision.can_see_location(x, y) {
                self.update_location(x, y);
            }
            // A monster might be hiding under the glob that went away.
            self.maybe_unhide_at(x, y);
        }
        stays
    }

    /// `stays` absorbs `goes`, which is gone.
    /// C: mkobj.c:obj_absorb()
    pub(crate) fn absorb_glob(&mut self, stays: ObjectId, goes: ObjectId) {
        let moves = self.clock.moves;
        let g = self.objects.get(goes).clone();
        let s = self.objects.get_mut(stays);
        if s.buc_known != g.buc_known {
            s.buc_known = false;
        }
        if s.erosion_proof_known != g.erosion_proof_known {
            s.erosion_proof_known = false;
        }
        if s.greased != g.greased {
            s.greased = false;
        }
        if s.erosion != 0 || g.erosion != 0 {
            s.erosion = 1; // Rotten.
        }
        let eaten_or = |eaten: u32, weight: u32| i64::from(if eaten != 0 { eaten } else { weight });
        let one = eaten_or(s.nutrition_left, s.weight);
        let two = eaten_or(g.nutrition_left, g.weight);
        // Averaging the relative ages is less likely to overflow.
        let age = ((moves - s.age) * one + (moves - g.age) * two) / (one + two);
        s.age = moves - age;
        s.weight += two as u32;
        if s.nutrition_left != 0 || g.nutrition_left != 0 {
            s.nutrition_left = (one + two) as _;
        }
        s.quantity = 1;
        if s.globby && g.globby {
            // Average the two globs' shrink timers.
            let mut left = |object| match self
                .stop_timer(crate::timer::SHRINK_GLOB, TimerArg::Object(object))
            {
                0 => 25,
                turns => turns,
            };
            let turns = (left(stays) + left(goes) + 1) / 2;
            self.start_glob_timeout(stays, turns);
        }
        self.extract_object(goes);
        self.free_object(goes);
    }

    /// Disturbs the zombies buried near where heavy `object` landed.
    /// C: hack.c:impact_disturbs_zombies()
    /// C: hack.c:disturb_buried_zombies()
    pub(crate) fn impact_disturbs_zombies(&mut self, object: ObjectId, violent: bool) {
        let o = self.objects.get(object);
        let class = &self.catalog.object_types.types[o.kind.index()];
        // C is_flimsy()
        let flimsy = class.material <= LEATHER || o.kind == RUBBER_HOSE;
        if o.weight < if violent { 10 } else { 100 } || flimsy {
            return;
        }
        let (x, y) = (o.position.x, o.position.y);
        for z in self.objects.object_chain(self.level.buried_objects) {
            let b = self.objects.get(z);
            let near = (b.position.x - x).abs() <= 1 && (b.position.y - y).abs() <= 1;
            if !(b.kind == CORPSE && b.timer_count != 0 && near) {
                continue;
            }
            let arg = TimerArg::Object(z);
            if self.level_extras.peek_timer(ZOMBIFY_MON, arg) > 0 {
                let t = self.stop_timer(ZOMBIFY_MON, arg);
                self.start_timer((t * 2 / 3).max(1), TIMER_OBJECT, ZOMBIFY_MON, arg);
            }
        }
    }

    /// Shows the hero the curse state of `object`, dropped on an altar.
    /// C: do.c:doaltarobj()
    pub(crate) fn altar_object(&mut self, object: ObjectId) {
        if self.hero.blind() {
            return;
        }
        if self.objects.get(object).class != COIN_CLASS {
            if !self.context.action.monster_moving && self.hero.first_breach(|c| &mut c.gnostic) {
                let what = self.full_object_name(object);
                let text = format!("eschewed atheism, by dropping {what} on an altar");
                self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
            }
        } else {
            let o = self.objects.get_mut(object);
            o.blessed = false;
            o.cursed = false;
        }
        let o = self.objects.get(object);
        let (blessed, cursed, coins) = (o.blessed, o.cursed, o.class == COIN_CLASS);
        if blessed || cursed {
            let color = self
                .hero
                .hallucination_color(&mut self.rng, Some(if blessed { "amber" } else { "black" }));
            let color = crate::object::names::grammar::an(color);
            let name = self.full_object_name(object);
            let hit = self.objects.object_tense(&self.catalog, object, "hit");
            self.there(&format!("is {color} flash as {name} {hit} the altar."));
            if !self.hero.hallucination() {
                self.objects.get_mut(object).buc_known = true;
            }
        } else {
            let name = self.full_object_name_capitalized(object);
            let land = self.objects.object_tense(&self.catalog, object, "land");
            self.print_message(&format!("{name} {land} on the altar."));
            if !coins {
                self.objects.get_mut(object).buc_known = true;
            }
        }
    }

    /// The `D` command.
    /// C: do.c:doddrop()
    pub(crate) fn multi_drop_command(&mut self) -> CommandResult {
        if self.hero_extras.inventory.is_none() {
            self.you("have nothing to drop.");
            return CommandResult::OK;
        }
        self.context.loop_state.menu_classes.add(0);
        if self.hero.shops[0] != 0 {
            self.context.set_sell_mode(SellMode::Deliberate);
        }
        let choice = if self.flags.menu_style == MENU_TRADITIONAL {
            match self.act_on_classes(Task::Drop, 0, false) {
                ClassChoice::Menu { everything } => Some(everything),
                // Upstream bug UB-097 (docs/upstream-bugs.md): bug-compatible
                // with C, which takes the number of objects for flags, so that
                // dropping an even number takes no time.
                ClassChoice::Done(count) | ClassChoice::Finished(count) => {
                    return self
                        .context
                        .finish_multi_drop(&self.hero, CommandResult::from_bits_retain(count));
                }
            }
        } else {
            None
        };
        let result = self.menu_drop(choice);
        self.context.finish_multi_drop(&self.hero, result)
    }

    /// Drops `count` (all if 0) of `object`.
    /// C: do.c:menudrop_split()
    fn menu_drop_split(&mut self, object: ObjectId, count: i64) -> CommandResult {
        let mut object = object;
        if count != 0 && count < self.objects.get(object).quantity && !self.welded(object) {
            let o = self.objects.get_mut(object);
            if o.kind == LOADSTONE && o.cursed {
                // For canletgo()'s message.
                o.corpse_species = count as i32;
            } else {
                object = self.split_object(object, count);
            }
        }
        self.drop_object(object)
    }

    /// Drops things chosen with menus: for an `earlier` choice of everything or
    /// of classes, or else one asked for here.
    /// C: do.c:menu_drop()
    /// C: pickup.c:allow_all()
    /// C: pickup.c:count_justpicked()
    /// C: pickup.c:find_justpicked()
    fn menu_drop(&mut self, earlier: Option<bool>) -> CommandResult {
        let mut all_categories = earlier.unwrap_or(self.flags.menu_style == MENU_PARTIAL);
        let mut picks = Vec::new();
        if earlier.is_none() && self.flags.menu_style == MENU_COMBINATION {
            match self.act_on_classes(Task::Drop, 0, true) {
                ClassChoice::Menu { everything } => all_categories = everything,
                ClassChoice::Finished(count) => {
                    return if count != 0 {
                        CommandResult::TIME
                    } else {
                        CommandResult::OK
                    };
                }
                ClassChoice::Done(_) => {}
            }
        }
        let asks_for_classes = earlier.is_none() && self.flags.menu_style == MENU_FULL;
        let flags = CategoryFlags {
            all_types: true,
            choose_all: true,
            buc_types: true,
            just_picked: true,
            include_venom: true,
            ..CategoryFlags::default()
        };
        if asks_for_classes {
            picks = self.query_category(
                "Drop what type of items?",
                self.hero_extras.inventory,
                flags,
                PICK_ANY,
            );
            if picks.is_empty() {
                return CommandResult::OK;
            }
        }
        let mut drop_everything = false;
        let mut auto_pick = false;
        let mut picked_before = None;
        for (id, count) in picks {
            if id == ALL_TYPES_SELECTED {
                all_categories = true;
            } else if id == i32::from(b'A') {
                drop_everything = true;
                auto_pick = true;
            } else {
                if id == i32::from(b'P') {
                    picked_before = Some(count.max(0));
                }
                self.context.loop_state.menu_classes.add(id);
                drop_everything = false;
            }
        }
        let invent = self.objects.object_chain(self.hero_extras.inventory);
        let just: Vec<ObjectId> = invent
            .iter()
            .copied()
            .filter(|&o| self.objects.get(o).previously_picked_up)
            .collect();
        let mut n_dropped = 0;
        if auto_pick {
            self.objects
                .bypass_object_list(&mut self.context, self.hero_extras.inventory, false);
            while let Some(object) = self
                .objects
                .next_unbypassed_object(&mut self.context, self.hero_extras.inventory)
            {
                if drop_everything || all_categories || self.allow_category(object) {
                    n_dropped += i32::from(self.drop_object(object).contains(CommandResult::TIME));
                }
            }
            self.objects
                .bypass_object_list(&mut self.context, self.hero_extras.inventory, false);
        } else if let (Some(quantity), [only]) = (picked_before, &just[..]) {
            n_dropped += i32::from(
                self.menu_drop_split(*only, quantity)
                    .contains(CommandResult::TIME),
            );
        } else {
            let mut allowed = Vec::new();
            for object in invent {
                if all_categories || self.allow_category(object) {
                    allowed.push(object);
                }
            }
            let flags = ObjectListFlags {
                use_inventory_letters: true,
                in_inventory_order: true,
                include_venom: true,
                ..ObjectListFlags::default()
            };
            let picks = self
                .query_object_list("What would you like to drop?", &allowed, flags, PICK_ANY)
                .unwrap_or_default();
            if !picks.is_empty() {
                // What is still in the inventory, and was there before.
                self.objects.bypass_object_list(
                    &mut self.context,
                    self.hero_extras.inventory,
                    true,
                );
                for (object, count) in picks {
                    let still = self
                        .objects
                        .object_chain(self.hero_extras.inventory)
                        .contains(&object)
                        && self.objects.get(object).bypass;
                    if still {
                        n_dropped += i32::from(
                            self.menu_drop_split(object, count)
                                .contains(CommandResult::TIME),
                        );
                    }
                }
                self.objects.bypass_object_list(
                    &mut self.context,
                    self.hero_extras.inventory,
                    false,
                );
            }
        }
        if n_dropped != 0 {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    // dokick.c: things falling to another level.

    /// Where what is dropped at `at` falls to.
    /// C: dokick.c:down_gate()
    /// C: dokick.c:drop_to()
    pub(crate) fn down_gate(&self, at: Coord) -> Option<Fall> {
        let Coord { x, y } = at;
        let hero_level = self.hero.level;
        // This matches the player restriction in go_to_level().
        if self.topology.is_named(hero_level, "x-strt")
            && !self.hero.may_go_on_quest(&self.hero_extras)
        {
            return None;
        }
        if let Some(i) = self.level.stairway_at(x, y) {
            let stairway = &self.level.stairs[i];
            if stairway.up {
                return None;
            }
            let to = stairway.destination;
            // C has no destination on level 0 of a dungeon.
            if to.level == 0 {
                return None;
            }
            return Some(if stairway.is_ladder {
                Fall {
                    how: MIGR_LADDER_UP,
                    to,
                    gate: "down the ladder",
                }
            } else {
                Fall {
                    how: if to.dungeon == hero_level.dungeon {
                        MIGR_STAIRS_UP
                    } else {
                        MIGR_SSTAIRS
                    },
                    to,
                    gate: "down the stairs",
                }
            });
        }
        // A hole will always be flagged as seen; a trap door might or might not.
        let trap = &self.level.traps[self.level.trap_at(Coord { x, y })?];
        if trap.seen && crate::dungeon::trap::is_hole(i32::from(trap.kind)) {
            // Things fall one level, however deep the shaft is for the hero.
            let topology = &self.topology;
            let to = if topology.is_named(hero_level, "castle") {
                topology.named_level("valley")?
            } else if topology.in_endgame(hero_level) || topology.is_bottom_level(hero_level) {
                return None;
            } else {
                LevelAddress {
                    level: hero_level.level + 1,
                    ..hero_level
                }
            };
            return Some(Fall {
                how: MIGR_RANDOM,
                to,
                gate: if i32::from(trap.kind) == TRAPDOOR {
                    "through the trap door"
                } else {
                    "through the hole"
                },
            });
        }
        None
    }

    /// Lets free `object` fall down the stairs at (`x`, `y`), from a shop's
    /// floor if `from_shop_floor`: whether it went.
    /// C: dokick.c:ship_object()
    pub(crate) fn ship_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        from_shop_floor: bool,
    ) -> bool {
        let Some(fall) = self.down_gate(Coord { x, y }) else {
            return false;
        };
        let ball_or_chain = Some(object) == self.hero_extras.worn.ball
            || Some(object) == self.hero_extras.worn.chain;
        let no_drop = ball_or_chain || (fall.how != MIGR_LADDER_UP && self.rng.below(3) != 0);
        let mut chain_there = false;
        let mut n = 0;
        let here = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        for o in self.objects.next_here_chain(here) {
            if Some(o) == self.hero_extras.worn.chain {
                chain_there = true;
            } else if o != object {
                n += self.objects.get(o).quantity;
            }
        }
        let impact = n != 0;
        // Boulders never fall through trap doors, but they might knock other
        // things down before plugging the hole.
        if self.objects.get(object).kind == BOULDER
            && self
                .level
                .trap_at(Coord { x, y })
                .is_some_and(|t| crate::dungeon::trap::is_hole(i32::from(self.level.traps[t].kind)))
        {
            if impact {
                self.impact_drop(Some(object), x, y, None);
            }
            return false; // The caller finishes the drop.
        }
        if self.display.vision.can_see_location(x, y) {
            self.object_transit_message(object, no_drop, chain_there, n, fall.gate);
        }
        if no_drop {
            if impact {
                self.impact_drop(Some(object), x, y, None);
                self.maybe_unhide_at(x, y);
            }
            return false;
        }
        let unpaid = self.objects.is_unpaid(object);
        if unpaid || from_shop_floor {
            let hero = self.hero.position;
            if unpaid {
                self.steal_from_shop(object, hero.x, hero.y, true, false);
            } else {
                let o = self.objects.get(object);
                let (from_x, from_y) = (o.position.x, o.position.y);
                let room = self.level.shop_room_at(from_x, from_y);
                let peaceful =
                    self.is_costly_spot(hero.x, hero.y) && self.hero.rooms.contains(&room);
                self.steal_from_shop(object, from_x, from_y, peaceful, false);
            }
            if self.objects.get(object).contents.is_some() {
                self.objects.picked_container(object);
            }
            let o = self.objects.get_mut(object);
            if o.class != COIN_CLASS {
                o.no_charge = false;
            }
        }
        let o = self.objects.get(object);
        let (object_type, worn) = (o.kind, o.worn_mask);
        assert!(worn.is_empty(), "things are taken off before they fall");
        if self
            .objects
            .break_test(&self.catalog, &mut self.rng, object)
        {
            let o = self.objects.get(object);
            let glass = self.catalog.object_types.types[object_type.index()].material == GLASS;
            let result = if glass || object_type == EXPENSIVE_CAMERA {
                if object_type == MIRROR {
                    self.hero.change_luck(-2);
                }
                "crash"
            } else {
                // Eggs the hero laid.
                if object_type == EGG && o.special != 0 && o.corpse_species >= 0 {
                    let n = o.quantity.min(5) as i8;
                    self.hero.change_luck(-n);
                }
                "splat"
            };
            self.you_hear(&format!("a muffled {result}."));
            self.delete_object(object, None);
            return true;
        }
        self.migrate_object(object, &fall);
        if impact {
            self.impact_drop(Some(object), x, y, None);
            self.update_location(x, y);
        }
        true
    }

    /// Sends free `object` on its way to another level.
    fn migrate_object(&mut self, object: ObjectId, fall: &Fall) {
        self.add_to_migration(object);
        let o = self.objects.get_mut(object);
        o.position.x = fall.to.dungeon;
        o.position.y = fall.to.level;
        // C keeps a migrating object's destination in its worn mask.
        o.worn_mask = WornSlots::from_bits_retain(fall.how);
        if o.kind == BOULDER {
            o.trapped = false;
        }
    }

    /// Tells of `object` going down through `gate`, or not (`no_drop`),
    /// hitting `count` things.
    /// C: dokick.c:otransit_msg()
    fn object_transit_message(
        &mut self,
        object: ObjectId,
        no_drop: bool,
        chain_there: bool,
        count: i64,
        gate: &str,
    ) {
        let name = if self.objects.get(object).kind == CORPSE {
            let mut name = self
                .objects
                .corpse_name(
                    &self.catalog,
                    object,
                    None,
                    crate::object::names::formatting::CXN_PFX_THE,
                )
                .into_bytes();
            nethack_data::support::util::capitalize_first(&mut name);
            String::from_utf8_lossy(&name).into_owned()
        } else {
            self.the_object_with_verb(object, None)
        };
        let fall = self.objects.object_tense(&self.catalog, object, "fall");
        if count != 0 || chain_there {
            let what = if count != 0 {
                let hit = self.objects.object_tense(&self.catalog, object, "hit");
                let objects = if count == 1 {
                    "another object"
                } else {
                    "other objects"
                };
                format!("{hit} {objects}")
            } else {
                format!(
                    "{} your chain",
                    self.objects.object_tense(&self.catalog, object, "rattle")
                )
            };
            let end = if no_drop {
                ".".to_owned()
            } else {
                format!(" and {fall} {gate}.")
            };
            self.print_message(&format!("{name} {what}{end}"));
        } else if !no_drop {
            self.print_message(&format!("{name} {fall} {gate}."));
        }
    }

    /// Knocks some of the objects at (`x`, `y`) down the stairs there,
    /// as `missile` hits them, or through the hole there. They land next to
    /// the hero, on level `with_hero_to` of the dungeon, if that is given.
    /// C: dokick.c:impact_drop()
    pub(crate) fn impact_drop(
        &mut self,
        missile: Option<ObjectId>,
        x: i16,
        y: i16,
        with_hero_to: Option<i16>,
    ) {
        let head = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let Some(mut fall) = head.and_then(|_| self.down_gate(Coord { x, y })) else {
            return;
        };
        if let Some(level) = with_hero_to {
            fall.how = MIGR_WITH_HERO;
            fall.to.level = level;
        }
        // What the shopkeeper is owed before the goods are taken.
        let costly = self.is_costly_spot(x, y);
        let shopkeeper = self
            .shopkeeper_of(self.level.shop_room_at(x, y))
            .filter(|_| costly);
        let before = shopkeeper.map(|s| {
            let shop = self.monsters.shop_of(s);
            (shop.debit, shop.robbed, !self.monsters.get(s).peaceful)
        });
        let mut price = 0;
        let is_rock = missile.is_some_and(|m| self.objects.get(m).kind == ROCK);
        let (mut object_count, mut dropped_count) = (0, 0);
        for object in self.objects.next_here_chain(head) {
            if Some(object) == missile {
                continue;
            }
            let o = self.objects.get(object);
            let (quantity, boulder, in_use) = (o.quantity, o.kind == BOULDER, o.in_use);
            object_count += quantity;
            if Some(object) == self.hero_extras.worn.ball
                || Some(object) == self.hero_extras.worn.chain
            {
                continue;
            }
            // An object in use, such as a bag of holding blowing up, stays.
            if in_use {
                continue;
            }
            if (is_rock && boulder) || self.rng.below(if boulder { 30 } else { 3 }) != 0 {
                continue;
            }
            self.extract_object(object);
            if costly {
                let hero = self.hero.position;
                let in_shop = self.is_costly_spot(hero.x, hero.y)
                    && self.hero.rooms.contains(&self.level.shop_room_at(x, y));
                price += self.steal_from_shop(object, x, y, in_shop, true);
                if self.objects.get(object).contents.is_some() {
                    self.objects.picked_container(object);
                }
                let o = self.objects.get_mut(object);
                if o.class != COIN_CLASS {
                    o.no_charge = false;
                }
            }
            self.migrate_object(object, &fall);
            dropped_count += quantity;
        }
        if dropped_count != 0 && self.display.vision.can_see_location(x, y) {
            let gate = fall.gate;
            let what = if dropped_count == 1 {
                "object falls"
            } else {
                "objects fall"
            };
            let all = object_count == dropped_count;
            let line = match (missile, dropped_count) {
                (Some(_), _) => {
                    let other = match (all, dropped_count) {
                        (true, _) => "the ",
                        (_, 1) => "an",
                        _ => "",
                    };
                    format!("From the impact, {other}other {what}.")
                }
                (None, 1) if all => format!("The adjacent {what} {gate}."),
                (None, _) if all => format!("All the adjacent {what} {gate}."),
                (None, 1) => format!("One of the adjacent objects falls {gate}."),
                (None, _) => format!("Some of the adjacent {what} {gate}."),
            };
            self.print_message(&line);
        }
        if let (Some(shopkeeper), Some(before)) = (shopkeeper, before)
            && price != 0
        {
            self.charge_for_fallen_goods(shopkeeper, price, before);
        }
    }

    /// Goods worth `price` have fallen out of the shop of `shopkeeper`, whose
    /// debit, robbery and anger were `before`.
    /// C: dokick.c:impact_drop()
    fn charge_for_fallen_goods(
        &mut self,
        shopkeeper: MonsterId,
        price: i64,
        before: (i64, i64, bool),
    ) {
        let (debit, robbed, angry) = before;
        if self.monsters.shop_of(shopkeeper).robbed > robbed {
            let zorkmids = self.hero.currency(&mut self.rng, price);
            self.you(&format!("removed {price} {zorkmids} worth of goods!"));
            let m = self.monsters.get(shopkeeper);
            if self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
            {
                let player = self.hero_extras.player_name.clone();
                if self.monsters.shop_of(shopkeeper).customer.is_empty() {
                    self.monsters
                        .shop_of_mut(shopkeeper)
                        .customer
                        .clone_from(&player);
                }
                if angry {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    self.print_message(&format!("{name} is infuriated!"));
                } else {
                    self.print_message(&format!("\"{player}, you are a thief!\""));
                }
            } else {
                self.you_hear("a scream, \"Thief!\"");
            }
            self.shopkeeper_pursues(shopkeeper);
            self.anger_guards(false);
            return;
        }
        let owed = self.monsters.shop_of(shopkeeper).debit - debit;
        if owed > 0 {
            let (name, zorkmids) = self.in_call_order(
                |g| g.shopkeeper_name(shopkeeper),
                |g| g.hero.currency(&mut g.rng, owed),
            );
            self.you(&format!("owe {name} {owed} {zorkmids} for goods lost."));
        }
    }

    /// Delivers the objects migrating to this level, or with `near_hero`
    /// those that fell with the hero.
    /// C: dokick.c:obj_delivery()
    /// C: dothrow.c:breaks()
    pub(crate) fn deliver_objects(&mut self, near_hero: bool) {
        let hero_level = self.hero.level;
        for object in self
            .objects
            .object_chain(self.off_level_lists.migrating_objects)
        {
            let o = self.objects.get(object);
            if o.position.x != hero_level.dungeon || o.position.y != hero_level.level {
                continue;
            }
            let destination = o.worn_mask.bits() & 0x7fff;
            if destination & MIGR_TO_SPECIES != 0 {
                continue;
            }
            let no_breaking = destination & MIGR_NOBREAK != 0;
            let how = destination & !(MIGR_NOBREAK | MIGR_NOSCATTER);
            // Bug-compatible with C (UB-025): the two calls have each
            // other's objects.
            if near_hero == (how == MIGR_WITH_HERO) {
                continue;
            }
            let from = LevelAddress {
                dungeon: o.migrating_from_dungeon,
                level: o.migrating_from_level,
            };
            self.extract_object(object);
            let o = self.objects.get_mut(object);
            o.worn_mask = WornSlots::empty();
            o.migrating_from_dungeon = 0;
            o.migrating_from_level = 0;
            let spot = match how {
                MIGR_LADDER_UP | MIGR_STAIRS_UP | MIGR_SSTAIRS => self
                    .level
                    .stairway_find_from(from, how == MIGR_LADDER_UP)
                    .map(|i| self.level.stairs[i].position),
                MIGR_WITH_HERO => Some(self.hero.position),
                _ => None,
            };
            let Some(Coord { x, y }) = spot else {
                // A random place; there is no current one to update.
                let o = self.objects.get_mut(object);
                o.position = Coord { x: 0, y: 0 };
                if self.relocate_object(object)
                    && !no_breaking
                    && self
                        .objects
                        .break_test(&self.catalog, &mut self.rng, object)
                {
                    self.destroy_object(object); // It broke before the hero came.
                }
                continue;
            };
            self.place_object(object, x, y);
            let terrain = self
                .level
                .cell(Coord { x, y })
                .expect("a stairway, like the hero, is on the map")
                .terrain;
            let soft = matches!(terrain, Terrain::Air | Terrain::Cloud)
                || (Terrain::Pool..=Terrain::Water).contains(&terrain);
            if !no_breaking && !soft {
                if how == MIGR_WITH_HERO {
                    if self
                        .objects
                        .break_test(&self.catalog, &mut self.rng, object)
                    {
                        let seen = !self.hero.blind() && self.display.vision.can_see_location(x, y);
                        self.break_message(object, seen);
                        if self.break_object(object, x, y, Breaker::Other) {
                            continue;
                        }
                    }
                } else if self
                    .objects
                    .break_test(&self.catalog, &mut self.rng, object)
                {
                    // It broke before the hero came.
                    self.destroy_object(object);
                    continue;
                }
            }
            self.stack_object(object);
            // Bug-compatible with C (UB-026): nothing scatters, since
            // every `how` with a spot shares a bit with MIGR_WITH_HERO,
            // which C tests instead of MIGR_NOSCATTER.
            assert!(
                how & MIGR_WITH_HERO != 0,
                "every way of arriving at a spot shares a bit with MIGR_WITH_HERO"
            );
            self.update_location(x, y);
        }
    }

    /// The hero in a shop has thrown `object` to (`x`, `y`), or it has `broken`
    /// there: they may have to pay, or can sell it.
    /// C: dothrow.c:check_shop_obj()
    pub(crate) fn check_shop_object(&mut self, object: ObjectId, x: i16, y: i16, broken: bool) {
        let shop = self.hero.shops[0];
        let Some(shopkeeper) = self.shopkeeper_of(shop) else {
            return;
        };
        let costly = self.is_costly_spot(x, y);
        let room = self.level.shop_room_at(x, y);
        if broken || !costly || room != shop {
            // Thrown out of a shop or into a different shop.
            if self.objects.is_unpaid(object) {
                let hero = self.hero.position;
                let peaceful = self.monsters.get(shopkeeper).peaceful;
                self.steal_from_shop(object, hero.x, hero.y, peaceful, false);
            }
            if broken {
                self.objects.get_mut(object).no_charge = true;
            }
        } else if self.objects.is_unpaid(object) {
            let gold = if self.objects.get(object).contents.is_some() {
                self.objects.contained_gold(object, true)
            } else {
                0
            };
            self.take_off_bill(object, shopkeeper);
            if gold > 0 {
                self.donate_gold(gold, shopkeeper, true);
            }
        } else {
            let m = self.monsters.get(shopkeeper);
            if m.position != (Coord { x, y }) {
                self.sell_object(object, x, y);
            }
        }
    }

    /// The hero broke `object` at (`x`, `y`), perhaps a shop's.
    /// C: dothrow.c:breakobj()
    fn pay_for_breakage(&mut self, object: ObjectId, x: i16, y: i16) {
        let o = self.objects.get(object);
        if o.no_charge || !self.is_costly_spot(x, y) {
            return;
        }
        // It is assumed that the obj is a floor-object.
        let room = self.level.shop_room_at(x, y);
        let Some(shopkeeper) = self.shopkeeper_of(room) else {
            return;
        };
        // Base shk actions on her peacefulness at start of this turn, so that
        // "simultaneous" multiple breakage isn't drastically worse than single
        // breakage.
        let now = self.context.loop_state.hero_sequence;
        let peaceful = !self.monsters.is_angry(shopkeeper);
        let shop = self.monsters.shop_of_mut(shopkeeper);
        let first = shop.break_turn != now;
        if first {
            shop.peaceful_at_break = peaceful;
        }
        let peaceful = shop.peaceful_at_break;
        let loss = self.steal_from_shop(object, x, y, peaceful, false);
        let hero = self.hero.position;
        if loss > 0 && first && (room != self.hero.shops[0] || !self.level.inside_shop(hero)) {
            self.anger_shopkeeper(shopkeeper);
        }
        self.monsters.shop_of_mut(shopkeeper).break_turn = now;
    }
}

impl Context {
    /// C: do.c:doddrop()
    fn finish_multi_drop(&mut self, hero: &Hero, result: CommandResult) -> CommandResult {
        if hero.shops[0] != 0 {
            self.set_sell_mode(SellMode::Normal);
        }
        if result != CommandResult::OK {
            self.reset_occupations();
        }
        result
    }
}

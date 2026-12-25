// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c, hack.c and hacklib.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! The hero in water and lava: entering and leaving them, drowning, and
//! burning up or sinking.
//!
//! C: trap.c
//! C: hack.c

use crate::command::{XDIR, YDIR};
use crate::dungeon::level::Terrain;
use crate::dungeon::trap::TT_LAVA;
use crate::dungeon::{DungeonTopology, LevelAddress};
use crate::end_of_game::{Death, Killer};
use crate::game::{Game, Hero, ObjectId};
use crate::hero::movement::{SLT_ENCUMBER, UNENCUMBERED};
use crate::hero::teleport::{MOVE_ALLOW_DRAG, MOVE_TELEPORT};
use crate::interface::message::PLNMSG_BACK_ON_GROUND;
use crate::monster::death::DismountReason;
use crate::monster::traits::Creature;
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// C: lava_killer[]
const LAVA_KILLER: Killer = Killer::By("molten lava");

impl Game {
    /// The hero need not breathe, or swims.
    fn survives_in_water(&self) -> bool {
        self.hero.hero_amphibious(&self.catalog)
            || self.hero.hero_breathless(&self.catalog)
            || self.swimming()
    }

    /// Leaving or entering water or lava where the hero stands; `new_spot`
    /// is true from `spot_effects()`. True if the hero ended up elsewhere.
    /// C: hack.c:pooleffects()
    pub(crate) fn pool_effects(&mut self, new_spot: bool) -> bool {
        if self.hero.underwater {
            self.hero_may_leave_water();
        }
        let hero = self.hero.position;
        if self.hero.stuck_to.is_some()
            || self.hero.levitation()
            || self.flying()
            || !self.is_pool_or_lava(hero.x, hero.y)
        {
            return false;
        }
        if let Some(steed) = self.hero.steed {
            let grounded = self
                .monsters
                .monster_type_of(&self.catalog, steed)
                .grounded(self.topology.has_ceiling(self.hero.level));
            if !grounded {
                // Floating or clinging steed keeps hero safe.
                return false;
            }
            // Steed enters pool.
            self.dismount(if self.underwater() {
                DismountReason::Fell
            } else {
                DismountReason::Generic
            });
            // Getting off ends in float_down(), then pickup(), but not on Air
            // or Water.
            let level = self.hero.level;
            if self.topology.is_air_plane(level) || self.topology.is_water_plane(level) {
                return false;
            }
            // Even if we actually end up at same location, float_down() has
            // already done trap and pickup actions of spoteffects().
            if new_spot {
                self.check_special_room(false);
            }
            return true;
        }
        // If hiding on ceiling then don't automatically enter pool.
        let you = self.catalog.monster_types[self.hero.current_species.index()];
        if self.hero.hero_polymorphed() && you.ceiling_hider() && self.hero.undetected {
            return false;
        }
        // Drown or burn? The hero might be a swimmer.
        if self.level.is_lava(hero.x, hero.y) {
            self.lava_burns_hero()
        } else {
            (!self.hero.water_walking(&self.topology) || self.level.is_water_wall(hero.x, hero.y))
                && (new_spot || !self.hero.underwater || !self.survives_in_water())
                && self.hero_enters_water()
        }
    }

    /// C: hack.c:pooleffects(), for leaving water
    fn hero_may_leave_water(&mut self) {
        let hero = self.hero.position;
        let water_plane = self.topology.is_water_plane(self.hero.level);
        if !self.is_pool(hero.x, hero.y) {
            if water_plane {
                self.you("pop into an air bubble.");
                self.options.instance_flags.last_msg = PLNMSG_BACK_ON_GROUND;
            } else if self.level.is_lava(hero.x, hero.y) {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.you(&format!("leave the {water}...")); // Oops!
            } else {
                self.back_on_ground(false);
            }
        } else if water_plane {
            return;
        } else if self.hero.levitation() {
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.you(&format!("pop out of the {water} like a cork!"));
        } else if self.flying() {
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.you(&format!("fly out of the {water}."));
        } else if self.hero.water_walking(&self.topology) {
            self.you("slowly rise above the surface.");
        } else {
            return;
        }
        self.hero.underwater = false; // Leave the water.
        if !water_plane {
            // Restore vision.
            self.redraw_screen();
            self.display.vision.full_recalc = true;
        }
    }

    /// Tells where the hero is after leaving water or lava, or being
    /// `rescued` from it.
    /// C: trap.c:back_on_ground()
    pub(crate) fn back_on_ground(&mut self, rescued: bool) {
        let hero = self.hero.position;
        let mut preposition = if self.hero.levitation() || self.flying() {
            "over"
        } else {
            "on"
        };
        let surface = self.surface(hero.x, hero.y);
        let on_ice = self.level.is_ice(hero.x, hero.y);
        let what = match surface {
            _ if on_ice => self.ice_description(hero),
            "floor" | "ground" => "solid ground".to_owned(),
            "bridge" | "altar" | "headstone" => an(surface),
            "stairs" | "lava" | "bottom" => self.catalog.the(&mut self.program, surface),
            _ => {
                preposition = "in";
                if surface == "air" {
                    self.catalog.the(&mut self.program, surface)
                } else {
                    an(surface)
                }
            }
        };
        let back = if rescued {
            "You find yourself"
        } else if self.flags.verbose {
            "You are back"
        } else {
            "Back"
        };
        self.print_message(&format!("{back} {preposition} {what}."));
        self.options.instance_flags.last_msg = PLNMSG_BACK_ON_GROUND;
    }

    /// Life-saving has taken the hero from where they died of `how`.
    /// C: trap.c:rescued_from_terrain()
    pub(super) fn rescued_from_terrain(&mut self, how: Death) {
        let hero = self.hero.position;
        let terrain = self.level.terrain_at(hero.x, hero.y);
        let water_plane = self.topology.is_water_plane(self.hero.level);
        let told = match how {
            Death::Drowned if self.is_pool(hero.x, hero.y) => {
                let place = if water_plane || terrain == Terrain::Water {
                    "in the midst"
                } else {
                    "on top"
                };
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.you(&format!("find yourself {place} of {water}."));
                true
            }
            Death::Drowned if matches!(terrain, Terrain::Air | Terrain::Cloud) => {
                let place = if water_plane {
                    "an air bubble"
                } else {
                    "mid air"
                };
                self.you(&format!("find yourself in {place}."));
                true
            }
            // Moved onto lava without fire resistance, or sunk into lava
            // while fire resistant.
            Death::Burned | Death::Dissolved if self.is_pool(hero.x, hero.y) => {
                let place = if self.hero.underwater { "in" } else { "on" };
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.you(&format!("find yourself {place} {water}."));
                true
            }
            Death::Burned | Death::Dissolved if self.level.is_lava(hero.x, hero.y) => {
                let lava =
                    self.hero
                        .hallucination_liquid(&self.program, &mut self.rng, "molten lava");
                self.you(&format!("find yourself on top of {lava}."));
                true
            }
            _ => false,
        };
        if !told {
            self.back_on_ground(true);
        }
        self.options.instance_flags.last_msg = PLNMSG_BACK_ON_GROUND; // For describe_decor().
        // Feedback just disclosed this.
        self.update_last_seen_terrain(hero);
        let seen =
            self.level.memory[crate::dungeon::level::cell_index(hero.x, hero.y)].last_seen_terrain;
        self.options.instance_flags.previous_decor = seen as i8;
    }

    /// A random good position next to the hero, for them.
    /// C: trap.c:rnd_nextto_goodpos(), for the hero
    fn random_good_position_next_to_hero(&mut self) -> Option<Coord> {
        let hero = self.hero.position;
        let mut directions: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
        for i in (1..=8).rev() {
            let j = self.rng.below(i as i32) as usize;
            directions.swap(j, i - 1);
        }
        directions
            .map(|d| Coord {
                x: hero.x + i16::from(XDIR[d]),
                y: hero.y + i16::from(YDIR[d]),
            })
            .into_iter()
            .find(|at| self.crawl_destination(*at))
    }

    /// The hero falls into water or goes on being in it, which may drown
    /// them; true if they end up elsewhere, on land.
    /// C: trap.c:drown()
    pub(crate) fn hero_enters_water(&mut self) -> bool {
        let hero = self.hero.position;
        let solid = self.level.is_water_wall(hero.x, hero.y);
        let mut wading = false;
        self.feel_or_update_location(hero.x, hero.y); // In case Blind, map the water here.
        // Happily wading in the same contiguous pool.
        let (from_x, from_y) = (hero.x - self.hero.dx as i16, hero.y - self.hero.dy as i16);
        if self.hero.underwater && self.is_pool(from_x, from_y) && self.survives_in_water() {
            // Water effects on objects every now and then.
            if self.rng.below(5) != 0 {
                return false;
            }
            wading = true;
        }
        if !self.hero.underwater {
            let how = if solid { "plunge" } else { "fall" };
            let water = self.water_body_name(hero.x, hero.y);
            let mark = if self.survives_in_water() { '.' } else { '!' };
            self.you(&format!("{how} into the {water}{mark}"));
            if !self.swimming() && !solid {
                self.you(if self.hero.hallucination() {
                    "sink like the Titanic."
                } else {
                    "sink like a rock."
                });
            }
        }
        self.water_damage_chain(self.hero_extras.inventory, false);
        if self.hero.current_species == PM_GREMLIN && self.rng.below(3) != 0 {
            self.split_monster(Creature::Hero, None);
        } else if self.hero.current_species == PM_IRON_GOLEM {
            self.you("rust!");
            let damage = self.rng.dice(2, 6);
            let damage = self.hero.maybe_half_physical_damage(damage);
            if self.hero.polymorph_max_hit_points > damage {
                self.hero.polymorph_max_hit_points -= damage;
            }
            self.lose_hit_points(damage, Killer::By("rusting away"));
        }
        if wading {
            return false;
        }
        match self.hero_extras.leashes_in_use(&self.objects).len() {
            0 => {}
            count => {
                self.print_message_the(if count > 1 {
                    "leashes slip loose."
                } else {
                    "leash slips loose."
                });
                self.unleash_all();
            }
        }
        if self.survives_in_water() {
            self.hero_sinks_safely();
            return false;
        }
        if let Some(escaped) = self.hero_teleports_out_of_water() {
            return escaped;
        }
        if self.hero.fell_asleep_at != 0 {
            self.end_multi_turn(Some("Suddenly you wake up!"));
        }
        // Being doused will revive from fainting.
        self.revive_if_fainted();
        if self.hero_crawls_out_of_water() {
            return true;
        }
        self.hero.underwater = true;
        self.urgent_message("You drown.");
        for _ in 0..2 {
            let hero = self.hero.position;
            let water = self.water_body_name(hero.x, hero.y);
            // Avoid "drowned in [a] water" and "drowned in _a_ limitless
            // water" on Plane of Water.
            self.hero_dies(
                Death::Drowned,
                match water.as_str() {
                    "water" => Killer::By("deep water"),
                    "limitless water" => Killer::By("limitless water"),
                    water => Killer::An(water),
                },
            );
            // Oops, we're still alive. Better get out of the water.
            if self.teleport_hero_safely(MOVE_ALLOW_DRAG | MOVE_TELEPORT) {
                break; // Successful life-save.
            }
            // Nowhere safe to land; repeat drowning loop...
            self.print_message("You're still drowning.");
        }
        self.hero.underwater = false;
        self.rescued_from_terrain(Death::Drowned);
        true
    }

    /// The hero, who breathes water or swims, goes under.
    /// C: trap.c:drown()
    fn hero_sinks_safely(&mut self) {
        if self.hero.hero_amphibious(&self.catalog) || self.hero.hero_breathless(&self.catalog) {
            if self.flags.verbose {
                self.print_message("But you aren't drowning.");
            }
            if !self.topology.is_water_plane(self.hero.level) {
                if self.hero.hallucination() {
                    self.your("keel hits the bottom.");
                } else {
                    self.you("touch bottom.");
                }
            }
        }
        if self.hero_extras.worn.ball.is_some() {
            self.lift_ball_and_chain();
            self.place_ball_and_chain();
        }
        self.recalculate_vision(2); // Unsee old position.
        self.hero.underwater = true;
        self.under_water(1);
        self.display.vision.full_recalc = true;
    }

    /// The hero may teleport, or fall off a steed, out of water; `None` if
    /// they are still in it.
    /// C: trap.c:drown()
    fn hero_teleports_out_of_water(&mut self) -> Option<bool> {
        let t = self.creature_type(Creature::Hero);
        if (self.hero.teleportation() || t.can_teleport())
            && !self.hero.unaware(&self.context)
            && (self.hero.has_property(TELEPORT_CONTROL) || self.rng.below(3) < self.luck() + 2)
        {
            self.you("attempt a teleport spell."); // utcsri!carroll
            if self.no_teleport_level_for_hero() {
                self.print_message_the("attempted teleport spell fails.");
            } else {
                self.teleport_at_will(false);
                let hero = self.hero.position;
                if !self.is_pool(hero.x, hero.y) {
                    return Some(true);
                }
            }
        }
        if self.hero.steed.is_some() {
            self.dismount(DismountReason::Generic);
            let hero = self.hero.position;
            if !self.is_pool(hero.x, hero.y) {
                return Some(true);
            }
        }
        None
    }

    /// The hero tries to crawl onto land.
    /// C: trap.c:drown()
    fn hero_crawls_out_of_water(&mut self) -> bool {
        // Have to be able to move in order to crawl.
        if self.context.multi_turn < 0 || self.creature_type(Creature::Hero).speed == 0 {
            return false;
        }
        let Some(to) = self.random_good_position_next_to_hero() else {
            return false;
        };
        // Time to do some strip-tease...
        let (light_enough, lost) = if self.topology.is_water_plane(self.hero.level) {
            (true, false)
        } else {
            self.emergency_disrobe()
        };
        let water = self
            .hero
            .hallucination_liquid(&self.program, &mut self.rng, "water");
        self.you(&format!("try to crawl out of the {water}."));
        if lost {
            self.you("dump some of your gear to lose weight...");
        }
        if light_enough {
            self.print_message("Pheew!  That was close.");
            self.teleport_hero_to(to, MOVE_ALLOW_DRAG);
            return true;
        }
        // Still too much weight.
        self.print_message("But in vain.");
        false
    }

    /// The hero drops things until they are light enough to crawl: whether
    /// they are, and whether they dropped anything.
    /// C: trap.c:emergency_disrobe()
    fn emergency_disrobe(&mut self) -> (bool, bool) {
        let mut count = self.hero_extras.inventory_count(&self.objects, true) as i32;
        let mut lost = false;
        loop {
            let most = if self.hero_extras.worn.ball.is_some() {
                UNENCUMBERED
            } else {
                SLT_ENCUMBER
            };
            if self.near_capacity() <= most {
                return (true, lost);
            }
            // Pick a random object.
            let mut chosen = None;
            if count > 0 {
                let mut i = self.rng.below(count);
                for object in self.objects.object_chain(self.hero_extras.inventory) {
                    if self.can_shed(object) {
                        chosen = Some(object);
                    }
                    // Reached the mark and found some stuff to drop?
                    i -= 1;
                    if i < 0 && chosen.is_some() {
                        break;
                    }
                }
            }
            let Some(object) = chosen else {
                return (false, lost); // Nothing to drop!
            };
            if !self.objects.get(object).worn_mask.is_empty() {
                self.remove_worn_item(object);
            }
            lost = true;
            self.drop_carried(object);
            count -= 1;
        }
    }

    /// Whether a drowning hero can get rid of `object` quickly.
    /// C: trap.c:emergency_disrobe()
    fn can_shed(&mut self, object: ObjectId) -> bool {
        // Undroppable things: amulets, rings and eyewear take too long, as do
        // body armor, cloaks, gloves, boots and shirts.
        let w = self.hero_extras.worn;
        let slow = [
            w.amulet,
            w.left_ring,
            w.right_ring,
            w.blindfold,
            w.body_armor,
            w.cloak,
            w.gloves,
            w.boots,
            w.shirt,
        ];
        let o = self.objects.get(object);
        !((o.kind == LOADSTONE && o.cursed)
            || slow.contains(&Some(object))
            || (o.cursed && [w.helmet, w.shield].contains(&Some(object)))
            || self.welded(object)
            || self.objects.get(object).id == self.context.loop_state.stolen_object_id
            || self.objects.get(object).in_use)
    }

    /// Lava burns the hero, who has just come onto it; true if they end up
    /// elsewhere, alive.
    /// C: trap.c:lava_effects()
    /// C: hacklib.c:is_in_usignarr()
    pub(crate) fn lava_burns_hero(&mut self) -> bool {
        let damage = self.rng.dice(6, 6); // Only applicable for water walking.
        if self.options.instance_flags.in_lava_effects != 0 {
            return false;
        }
        let hero = self.hero.position;
        self.feel_or_update_location(hero.x, hero.y); // In case Blind, map the lava here.
        self.burn_away_slime();
        if self.creature_type(Creature::Hero).likes_lava() {
            return false;
        }
        let resists = |g: &Self| g.hero.has_property(FIRE_RES);
        let survives = resists(self)
            || (self.hero.water_walking(&self.topology) && damage < self.hero.hit_points);
        // A check for items which will be destroyed, set before taking any
        // off: that may drop the hero into lava again.
        let protected = if survives {
            Vec::new()
        } else {
            self.mark_things_lava_burns()
        };
        let (mut burnt, mut told) = (0, 0);
        if let Some(boots) = self.hero_extras.worn.boots.filter(|&b| {
            let o = self.objects.get(b);
            o.in_use || (self.objects.is_organic(&self.catalog, b) && !o.erosion_proof)
        }) {
            let what = self.your_object_with_verb_capitalized(boots, Some("burst"));
            self.print_message(&format!("{what} into flame!"));
            told += 1;
            self.options.instance_flags.in_lava_effects += 1; // (See above.)
            self.armor_off(crate::action::wear::ArmorSlot::Boots);
            if !protected.contains(&self.objects.get(boots).id) {
                self.use_up(boots);
            }
            self.options.instance_flags.in_lava_effects -= 1;
            burnt += 1;
        }
        if !resists(self) {
            if self.hero.water_walking(&self.topology) {
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                self.print_message_the(&format!("{lava} here burns you!"));
                if survives {
                    self.lose_hit_points(damage, LAVA_KILLER);
                    self.lava_burns_things(damage);
                    return false;
                }
            } else {
                let lava = self.water_body_name(hero.x, hero.y);
                self.you(&format!("fall into the {lava}!"));
            }
            return self.hero_burns_up(damage, &protected, burnt, told);
        }
        if !self.hero.water_walking(&self.topology)
            && (self.hero.trap_turns == 0 || self.hero.trap_type != TT_LAVA)
        {
            // The hero is fire resistant here, unless taking off the boots
            // changed that, so C's other message is never seen.
            let turns = self.rng.range(4, 4);
            let turns = turns + (self.rng.range(4, 12) << 8);
            self.set_hero_trapped(turns as u32, TT_LAVA);
            let lava = self.water_body_name(hero.x, hero.y);
            self.you(&format!(
                "sink into the {lava}, but it only burns slightly!"
            ));
            self.monsters_notice_resistance(M_SEEN_FIRE);
            if self.hero.hit_points > 1 {
                self.lose_hit_points(1, LAVA_KILLER);
            }
        }
        self.lava_burns_things(damage);
        false
    }

    /// C: trap.c:lava_effects(), from `burn_stuff`
    fn lava_burns_things(&mut self, damage: i32) {
        self.destroy_carried_items(Creature::Hero, AD_FIRE, damage);
        self.ignite_items(self.hero_extras.inventory);
    }

    /// Marks what the hero carries that lava destroys with `in_use`; gives the
    /// ids of the things that were marked before, which are to be kept: a
    /// caller still expects to hold each (the scroll being read and the boots
    /// it destroys, say).
    /// C: trap.c:lava_effects()
    fn mark_things_lava_burns(&mut self) -> Vec<u32> {
        /// C: SIZE(protect_oid)
        const MOST_PROTECTED: usize = 4;
        let mut protected = Vec::new();
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get(object);
            let id = o.id;
            if o.in_use {
                // Taking something off sets it.
                if protected.len() < MOST_PROTECTED {
                    protected.push(id);
                    self.objects.get_mut(object).in_use = false;
                } else {
                    let name = self.simple_object_names(object);
                    let others = protected.len();
                    self.impossible(&format!(
                        "lava_effects: '{name}' (#{id}) is in use; so are {others} others."
                    ));
                }
                continue;
            }
            let (kind, class, proof) = (o.kind, o.class, o.erosion_proof);
            // For invocation items.
            if (self.objects.is_organic(&self.catalog, object) || class == POTION_CLASS)
                && !proof
                && self.catalog.object_types.types[kind.index()].property != FIRE_RES
                && kind != SCR_FIRE
                && kind != SPE_FIREBALL
                && !self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
            {
                self.objects.get_mut(object).in_use = true;
            }
        }
        protected
    }

    /// The hero dies in lava, and gets out of it if their life is saved.
    /// C: trap.c:lava_effects()
    fn hero_burns_up(&mut self, damage: i32, protected: &[u32], burnt: i32, told: i32) -> bool {
        let survives =
            self.hero.has_property(LIFESAVED) || self.flags.explore || self.options.wizard_mode;
        let (mut burnt, mut told) = (burnt, told);
        self.options.instance_flags.in_lava_effects += 1; // (See above.)
        let mut next = self.hero_extras.inventory;
        while let Some(object) = next {
            let o = self.objects.get(object);
            next = o.next;
            if protected.contains(&o.id) {
                // Skip protected item; caller expects to retain access.
                self.objects.get_mut(object).in_use = true;
            } else if o.kind == SPE_BOOK_OF_THE_DEAD {
                if survives && !self.hero.blind() {
                    let what = self.object_name(object);
                    let what = self.catalog.the_upper(&mut self.program, &what);
                    let color = self
                        .hero
                        .hallucination_color(&mut self.rng, Some("dark red"));
                    self.print_message(&format!(
                        "{what} glows a strange {color}, but remains intact."
                    ));
                }
            } else if o.in_use {
                if !o.worn_mask.is_empty() {
                    if survives {
                        let what = self.your_object_with_verb_capitalized(object, Some("burst"));
                        self.print_message(&format!("{what} into flame!"));
                        told += 1;
                    }
                    self.remove_worn_item_or_chain(object, true);
                }
                self.use_up_all(object);
                burnt += 1;
                // Taking off burning gloves while wielding a cockatrice corpse
                // turns the hero to stone, and life-saving then uses up the
                // amulet, which might be the next item: if so, start over;
                // whatever was already burned is gone.
                if next.is_some_and(|next| {
                    !self
                        .objects
                        .object_chain(self.hero_extras.inventory)
                        .contains(&next)
                }) {
                    next = self.hero_extras.inventory;
                }
            }
        }
        let untold = burnt - told;
        if survives && untold > 0 {
            let which = match (told > 0, untold == 1) {
                (true, true) => "Another",
                (true, false) => "Other",
                (false, _) if burnt == 1 => "An",
                _ => "Some",
            };
            let (s, have) = if untold == 1 {
                ("", "has")
            } else {
                ("s", "have")
            };
            self.print_message(&format!(
                "{which} item{s} in your inventory {have} been destroyed."
            ));
        }
        // They died...
        let boils = matches!(
            self.hero.current_species,
            PM_WATER_ELEMENTAL | PM_STEAM_VORTEX | PM_FOG_CLOUD
        );
        let mut lands = false;
        for _ in 0..2 {
            self.hero.hit_points = -1;
            self.urgent_message(if boils {
                "You boil away..."
            } else {
                "You burn to a crisp..."
            });
            self.hero_dies(Death::Burned, LAVA_KILLER);
            if self.teleport_hero_safely(MOVE_ALLOW_DRAG | MOVE_TELEPORT) {
                lands = true;
                break; // Successful life-save.
            }
            // Nowhere safe to land; repeat burning loop.
            self.print_message("You're still burning.");
        }
        self.options.instance_flags.in_lava_effects -= 1;
        if !lands {
            // Nowhere safe to go.
            if !self.hero.has_property(FIRE_RES) {
                self.hero.set_intrinsic_timeout(FIRE_RES, 5);
            }
            if !self.hero.water_walking(&self.topology) {
                self.hero.set_intrinsic_timeout(WWALKING, 5);
            }
            self.lava_burns_things(damage);
            return false;
        }
        self.rescued_from_terrain(Death::Burned);
        // Normally done via teleds() -> spoteffects() but spoteffects() was
        // no-op when called with nonzero in_lava_effects.
        self.spot_effects(false); // Suppress auto-pickup for this landing...
        true
    }

    /// The hero, stuck in lava, sinks for a turn.
    /// C: trap.c:sink_into_lava()
    pub(crate) fn sink_into_lava(&mut self) {
        const SINK_DEEPER: &str = "You sink deeper into the lava.";
        if self.hero.trap_turns == 0 || self.hero.trap_type != TT_LAVA {
            return; // This shouldn't happen.
        }
        let hero = self.hero.position;
        if !self.level.is_lava(hero.x, hero.y) {
            self.free_hero_from_trap(false); // This shouldn't happen either.
            return;
        }
        if self.hero.invulnerable {
            return;
        }
        // Ordinarily we'd have to be fire resistant to survive long enough to
        // become stuck in lava, but it can happen without it if the hero is in
        // wizard mode or lost the resistance.
        if !self.hero.has_property(FIRE_RES) {
            self.hero.hit_points = (self.hero.hit_points + 2) / 3;
        }
        self.hero.trap_turns = self.hero.trap_turns.wrapping_sub(1 << 8);
        if self.hero.trap_turns < (1 << 8) {
            self.urgent_message("You sink below the surface and die.");
            self.burn_away_slime(); // Add insult to injury?
            self.hero_dies(Death::Dissolved, LAVA_KILLER);
            // Can only get here via life-saving; try to get away from lava.
            self.free_hero_from_trap(true);
            // Levitation or flight have become unblocked, otherwise Tport.
            if !self.hero.levitation() && !self.flying() {
                self.teleport_hero_safely(MOVE_ALLOW_DRAG | MOVE_TELEPORT);
            }
        } else if !self.hero.moved {
            // Can't fully turn into slime while in lava, but might not have it
            // be burned away until you've come awfully close.
            if self.hero.properties[SLIMED].intrinsic != 0
                && i64::from(self.rng.roll(10 - 1)) >= self.hero.intrinsic_timeout_of(SLIMED)
            {
                self.print_message(SINK_DEEPER);
                self.burn_away_slime();
            } else {
                self.message_no_repeat(SINK_DEEPER);
            }
            self.hero.trap_turns += self.rng.roll(4) as u32;
        }
    }
}

impl DungeonTopology {
    /// Whether `level` is the Plane of Air.
    /// C macro: dungeon.h:Is_airlevel()
    pub(crate) fn is_air_plane(&self, level: LevelAddress) -> bool {
        self.is_named(level, "air")
    }

    /// Whether `level` is the Plane of Water.
    /// C macro: dungeon.h:Is_waterlevel()
    pub(crate) fn is_water_plane(&self, level: LevelAddress) -> bool {
        self.is_named(level, "water")
    }
}

impl Hero {
    /// Whether the hero can stop levitating at will.
    /// C macro: youprop.h:Lev_at_will
    pub(crate) fn levitates_at_will(&self) -> bool {
        let p = self.properties[LEVITATION];
        (p.intrinsic & I_SPECIAL != 0 || p.extrinsic.contains(W_ARTI))
            && p.intrinsic & !(I_SPECIAL | crate::hero::attributes::TIMEOUT) == 0
            && (p.extrinsic & !W_ARTI).is_empty()
    }
}

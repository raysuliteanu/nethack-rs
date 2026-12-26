// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c, dungeon.c and hack.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Traps going off under the hero, and getting out of them.
//!
//! C: trap.c

use crate::combat::monster_attacks_hero::{LEFT_SIDE, RIGHT_SIDE};
use crate::dungeon::level::Level;
use crate::dungeon::trap::Launch;
use crate::dungeon::trap::TOWER_OF_FLAME;
use crate::dungeon::trap::{
    HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_NONE, HOLD_PIT, HOLD_WEB,
    HeroHold, is_floor_triggered, is_hole, is_pit,
};
use crate::end_of_game::Killer;
use crate::game::{Game, ObjectId};
use crate::monster::body_parts::{ARM, FOOT, HEAD, LEG, SPINE};
use crate::monster::traits::Creature;
use crate::monster::trap_effects::{
    FAILEDUNTRAP, FORCEBUNGLE, FORCETRAP, HURTLING, NOWEBMSG, TOOKPLUNGE, VIASITTING,
};
use crate::monster::trap_effects::{GUSH_OF_WATER, squeak};
use crate::object::names::grammar::an;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// Whether one steps into a trap of `kind`, not onto it.
/// C: trap.c:into_vs_onto()
pub(crate) fn enters_into(kind: i32) -> bool {
    matches!(
        kind,
        BEAR_TRAP | PIT | SPIKED_PIT | HOLE | TELEP_TRAP | LEVEL_TELEP | MAGIC_PORTAL | WEB
    )
}

impl Game {
    /// The hero is held for `turns` by `kind` (`TT_*`), or free if 0.
    /// C: trap.c:set_utrap()
    pub(crate) fn set_hero_trapped(&mut self, turns: u32, kind: HeroHold) {
        if (self.hero.trap_turns == 0) != (turns == 0) {
            self.display.state.update_status = true;
        }
        self.hero.trap_turns = turns;
        self.hero.trap_type = if turns != 0 { kind } else { HOLD_NONE };
        self.float_vs_flight(); // Maybe block Lev and/or Fly.
    }

    /// The hero is out of a trap, and may float or fly again, which `message`
    /// tells.
    /// C: trap.c:reset_utrap()
    pub(crate) fn free_hero_from_trap(&mut self, message: bool) {
        let (levitated, flew) = (self.hero.levitation(), self.flying());
        self.set_hero_trapped(0, HOLD_NONE);
        if message {
            if !levitated && self.hero.levitation() {
                self.float_up();
            }
            if !flew && self.flying() {
                self.you("can fly.");
            }
        }
    }

    /// Trap `trap` goes off under the hero, unless they avoid it.
    /// C: trap.c:dotrap()
    pub(crate) fn trigger_trap(&mut self, trap: usize, flags: u32) {
        let t = &self.level.traps[trap];
        let (kind, seen, own) = (i32::from(t.kind), t.seen, t.made_by_hero);
        let mut flags = flags;
        self.set_multi_turn(0);
        if self.level.is_fixed_teleport_trap(trap) {
            flags |= FORCETRAP;
        }
        let forced = flags & (FORCETRAP | FAILEDUNTRAP) != 0;
        let article = if own {
            "your"
        } else if kind == ARROW_TRAP {
            "an"
        } else {
            "a"
        };
        let from = self.level.trap_at(self.hero.previous_position);
        let joined_pit = self.hero.enters_joined_pit(&self.level, trap, from);
        let adjacent_pit = self.hero.enters_adjacent_pit(&self.level, trap, from);
        if self.sokoban_rules() && (is_pit(kind) || is_hole(kind)) {
            // KMH -- You can't escape the Sokoban level traps.
            let whose = if own { "your" } else { "a" };
            let what = self.trap_name(kind as u8, true);
            self.print_message(&format!("Air currents pull you down into {whose} {what}!"));
        } else if !forced {
            let plunged = flags & (TOOKPLUNGE | VIASITTING) != 0;
            let in_air =
                flags & HURTLING != 0 || self.hero.levitation() || (self.flying() && !plunged);
            if is_floor_triggered(kind) && in_air {
                if seen {
                    let step = self.hero_locomotion("step");
                    let what = self.trap_name(kind as u8, false);
                    self.you(&format!("{step} over {article} {what}."));
                }
                return;
            }
            let clings = self.creature_type(Creature::Hero).is_clinger();
            if seen
                && !self.hero.has_property(FUMBLING)
                && !matches!(kind, MAGIC_PORTAL | VIBRATING_SQUARE | ANTI_MAGIC)
                && flags & (FORCEBUNGLE | TOOKPLUNGE) == 0
                && !joined_pit
                && !adjacent_pit
                && (self.rng.below(5) == 0 || (is_pit(kind) && clings))
            {
                let what = self.trap_name(kind as u8, false);
                self.you(&format!("escape {article} {what}."));
                return;
            }
        }
        if let Some(steed) = self.hero.steed {
            self.monsters.get_mut(steed).monster_learns_traps(kind);
        }
        self.monsters_see_trap(trap);
        self.trap_affects_hero(trap, flags);
    }

    /// C: trap.c:trapeffect_selector()
    /// C: trap.c:trapeffect_level_telep()
    /// C: trap.c:trapeffect_magic_portal()
    /// C: trap.c:trapeffect_telep_trap()
    fn trap_affects_hero(&mut self, trap: usize, flags: u32) {
        let kind = i32::from(self.level.traps[trap].kind);
        match kind {
            ARROW_TRAP | DART_TRAP => self.missile_trap_hits_hero(trap, kind),
            ROCKTRAP => self.rock_falls_on_hero(trap),
            SQKY_BOARD => self.board_squeaks_under_hero(trap, flags),
            BEAR_TRAP => self.bear_trap_catches_hero(trap, flags),
            SLP_GAS_TRAP => {
                self.see_trap(trap);
                if self.resists_sleep(Creature::Hero)
                    || self.creature_type(Creature::Hero).breathless()
                {
                    self.you("are enveloped in a cloud of gas!");
                    self.monsters_notice_resistance(M_SEEN_SLEEP);
                } else {
                    self.print_message("A cloud of gas puts you to sleep!");
                    let turns = self.rng.roll(25);
                    self.fall_asleep(-turns, true);
                    self.monsters_forget_resistance(M_SEEN_SLEEP);
                }
                self.trap_affects_steed(trap, None);
            }
            RUST_TRAP => self.rust_trap_hits_hero(trap),
            PIT | SPIKED_PIT => self.hero_falls_into_pit(trap, flags),
            HOLE | TRAPDOOR => self.hero_falls_through(trap, flags),
            WEB => self.web_catches_hero(trap, flags),
            MAGIC_TRAP => self.magic_trap_affects_hero(trap),
            ANTI_MAGIC => self.anti_magic_field_affects_hero(trap),
            VIBRATING_SQUARE => self.feel_trap(trap),
            LANDMINE => self.mine_explodes_under_hero(trap, flags),
            ROLLING_BOULDER_TRAP => self.boulder_rolls_at_hero(trap),
            FIRE_TRAP => {
                self.see_trap(trap);
                self.fire_trap_burns_hero(None);
            }
            TELEP_TRAP => {
                self.see_trap(trap);
                self.teleport_trap_moves_hero(trap);
            }
            LEVEL_TELEP => {
                self.see_trap(trap);
                self.level_teleporter_moves_hero(trap, flags);
            }
            MAGIC_PORTAL => {
                self.feel_trap(trap);
                self.portal_moves_hero(trap);
            }
            STATUE_TRAP => {
                let at = self.level.traps[trap].position;
                self.statue_trap_goes_off(trap, at, false);
            }
            POLY_TRAP => self.polymorph_trap_affects_hero(trap, flags),
            _ => self.impossible(&format!("You encountered a strange trap of type {kind}.")),
        }
    }

    fn remove_trap_under_hero(&mut self, trap: usize) {
        self.delete_trap(trap);
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
    }

    /// Missile `object` lies at the hero's feet.
    fn missile_lands_at_hero(&mut self, object: ObjectId) {
        let hero = self.hero.position;
        self.place_object(object, hero.x, hero.y);
        if !self.hero.blind() {
            self.observe_object(object);
        }
        self.stack_object(object);
        self.update_location(hero.x, hero.y);
    }

    /// C: trap.c:trapeffect_arrow_trap()
    /// C: trap.c:trapeffect_dart_trap()
    fn missile_trap_hits_hero(&mut self, trap: usize, kind: i32) {
        let dart = kind == DART_TRAP;
        if self.level.trap_is_empty(&mut self.rng, trap) {
            self.you_hear(if dart {
                "a soft click."
            } else {
                "a loud click!"
            });
            self.remove_trap_under_hero(trap);
            return;
        }
        self.level.traps[trap].once = true;
        self.see_trap(trap);
        self.print_message(if dart {
            "A little dart shoots out at you!"
        } else {
            "An arrow shoots out at you!"
        });
        let missile = self.trap_missile(if dart { DART } else { ARROW }, trap);
        if dart && self.rng.below(6) == 0 {
            self.objects.get_mut(missile).set_poisoned(true);
        }
        let damage = self.weapon_damage(missile, Creature::Hero);
        if self.hero.steed.is_some()
            && self.rng.below(2) == 0
            && self.trap_affects_steed(trap, Some(missile))
        {
            return;
        }
        let damage = self.hero.maybe_half_physical_damage(damage);
        let (level, name) = if dart {
            (7, "little dart")
        } else {
            (8, "arrow")
        };
        let deaths = self.hero.deaths;
        if !self.missile_hits_hero(level, damage, Some(missile), Some(name)) {
            self.missile_lands_at_hero(missile);
            return;
        }
        if dart && self.objects.get(missile).poisoned() {
            // If damage triggered life-saving, poison is limited to attrib loss.
            let fatal = if self.hero.deaths > deaths { 0 } else { 10 };
            self.hero_is_poisoned("dart", A_CON, Killer::An("little dart"), fatal, true);
        }
        self.free_object(missile);
    }

    /// C: trap.c:trapeffect_rocktrap()
    fn rock_falls_on_hero(&mut self, trap: usize) {
        let hero = self.hero.position;
        let ceiling = self.ceiling(hero);
        let ceiling = self.catalog.the(&mut self.program, ceiling);
        if self.level.trap_is_empty(&mut self.rng, trap) {
            self.print_message(&format!(
                "A trap door in {ceiling} opens, but nothing falls out!"
            ));
            self.remove_trap_under_hero(trap);
            return;
        }
        let mut damage = self.rng.dice(2, 6); // Should be std ROCK dmg?
        self.level.traps[trap].once = true;
        self.feel_trap(trap);
        let rock = self.trap_missile(ROCK, trap);
        self.place_object(rock, hero.x, hero.y);
        let what = an(&self.object_name(rock));
        let head = self.hero.body_part(&self.catalog, HEAD);
        self.print_message(&format!(
            "A trap door in {ceiling} opens and {what} falls on your {head}!"
        ));
        let mut harmless = false;
        let passes = self.creature_type(Creature::Hero).passes_rocks();
        if let Some(helmet) = self.hero_extras.worn.helmet {
            if passes {
                let what = an(&self.armor_simple_name(helmet));
                self.print_message(&format!("Unfortunately, you are wearing {what}."));
                damage = 2;
            } else if self.objects.hard_helmet(&self.catalog, Some(helmet)) {
                self.print_message("Fortunately, you are wearing a hard helmet.");
                damage = 2;
            } else if self.flags.verbose {
                let what = self.your_object_name_capitalized(helmet);
                self.print_message(&format!("{what} does not protect you."));
            }
        } else if passes {
            self.print_message("It passes harmlessly through you.");
            harmless = true;
        }
        if !self.hero.blind() {
            self.observe_object(rock);
        }
        self.stack_object(rock);
        self.update_location(hero.x, hero.y); // Map the rock.
        if !harmless {
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, "falling rock");
            self.exercise(A_STR, false);
        }
    }

    /// C: trap.c:trapeffect_sqky_board()
    fn board_squeaks_under_hero(&mut self, trap: usize, flags: u32) {
        let forced =
            flags & (FORCETRAP | FAILEDUNTRAP) != 0 || (self.flying() && flags & VIASITTING != 0);
        if (self.hero.levitation() || self.flying()) && !forced {
            if !self.hero.blind() {
                self.see_trap(trap);
                self.you(if self.hero.hallucination() {
                    "notice a crease in the linoleum."
                } else {
                    "notice a loose board below you."
                });
            }
            return;
        }
        self.see_trap(trap);
        if self.hero.deaf() {
            self.print_message("A board beneath you vibrates.");
        } else {
            let note = squeak(&self.level.traps[trap]);
            self.print_message(&format!("A board beneath you squeaks {note} loudly."));
        }
        self.wake_nearby_monsters(false);
    }

    /// C: trap.c:trapeffect_bear_trap()
    fn bear_trap_catches_hero(&mut self, trap: usize, flags: u32) {
        let damage = self.rng.dice(2, 4);
        let forced = flags & (FORCETRAP | FAILEDUNTRAP | VIASITTING) != 0;
        if (self.hero.levitation() || self.flying()) && !forced {
            return;
        }
        self.feel_trap(trap);
        let whose = if self.level.traps[trap].made_by_hero {
            "Your"
        } else {
            "A"
        };
        let t = self.creature_type(Creature::Hero);
        if t.amorphous() || t.is_whirly() || t.unsolid() {
            self.print_message(&format!("{whose} bear trap closes harmlessly through you."));
            return;
        }
        if self.hero.steed.is_none() && t.size <= MZ_SMALL {
            self.print_message(&format!("{whose} bear trap closes harmlessly over you."));
            return;
        }
        let turns = self.rng.range(4, 4) as u32;
        self.set_hero_trapped(turns, HOLD_BEAR_TRAP);
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name(steed);
            let name = crate::object::names::grammar::possessive(&name);
            let foot = self.monsters.monster_body_part(&self.catalog, steed, FOOT);
            self.print_message(&format!("{whose} bear trap closes on {name} {foot}!"));
            if self.missile_hits_monster(0, steed, None, damage, false) {
                self.free_hero_from_trap(true); // Steed died, hero not trapped.
            }
            self.exercise(A_DEX, false);
            return;
        }
        let foot = self.hero.body_part(&self.catalog, FOOT);
        self.print_message(&format!("{whose} bear trap closes on your {foot}!"));
        if matches!(self.hero.current_species, PM_OWLBEAR | PM_BUGBEAR) {
            self.you("howl in anger!");
        }
        if let Some(boots) = self
            .hero_extras
            .worn
            .boots
            .filter(|&boots| self.objects.material(&self.catalog, boots) == IRON)
        {
            let what = self.your_object_name_capitalized(boots);
            self.print_message(&format!("{what} protects your leg."));
        } else {
            // Both the side and the time draw in one call's arguments, so the
            // order is the C compiler's (UB-022): bug-compatible per lane.
            let (right, turns) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                let turns = self.rng.range(10, 10);
                (self.rng.below(2) != 0, turns)
            } else {
                let right = self.rng.below(2) != 0;
                (right, self.rng.range(10, 10))
            };
            self.set_wounded_legs(if right { RIGHT_SIDE } else { LEFT_SIDE }, turns);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, "bear trap");
        }
        self.exercise(A_DEX, false);
    }

    /// C: trap.c:trapeffect_rust_trap()
    fn rust_trap_hits_hero(&mut self, trap: usize) {
        self.see_trap(trap);
        // Unlike monsters, traps cannot aim their rust attacks at you, so
        // instead of looping through and taking either the first rustable one
        // or the body, we take whatever we get, even if it is not rustable.
        let place = self.rng.below(5);
        match place {
            0 => {
                let head = self.hero.body_part(&self.catalog, HEAD);
                self.print_message(&format!("{GUSH_OF_WATER} you on the {head}!"));
                self.water_hits(self.hero_extras.worn.helmet);
            }
            1 | 2 => {
                let side = if place == 1 { "left" } else { "right" };
                let arm = self.hero.body_part(&self.catalog, ARM);
                self.print_message(&format!("{GUSH_OF_WATER} your {side} {arm}!"));
                if place == 1 {
                    if self.water_hits(self.hero_extras.worn.shield) {
                        self.update_inventory();
                        return self.hero_may_rust_away();
                    }
                    let weapon = self.hero_extras.worn.weapon;
                    if self.hero.two_weapon {
                        self.water_hits_weapon(self.hero_extras.worn.swap_weapon);
                    } else if weapon.is_some_and(|w| self.objects.bimanual(&self.catalog, w)) {
                        self.water_hits_weapon(weapon);
                    }
                } else {
                    self.water_hits_weapon(self.hero_extras.worn.weapon);
                }
                self.water_hits(self.hero_extras.worn.gloves);
            }
            _ => {
                self.print_message(&format!("{GUSH_OF_WATER} you!"));
                // Note: exclude primary and secondary weapons from splashing
                // because cases 1 and 2 target them.
                for object in self.objects.object_chain(self.hero_extras.inventory) {
                    let held = self.hero_extras.worn.weapon == Some(object)
                        || (self.hero.two_weapon
                            && self.hero_extras.worn.swap_weapon == Some(object));
                    if self.objects.get(object).lit && !held {
                        self.splash_lit(object);
                    }
                }
                let w = &self.hero_extras.worn;
                let outer = w.cloak.or(w.body_armor).or(w.shirt);
                self.water_hits(outer);
            }
        }
        self.update_inventory();
        self.hero_may_rust_away();
    }

    fn hero_may_rust_away(&mut self) {
        if self.hero.current_species == PM_IRON_GOLEM {
            self.you("are covered with rust!");
            let damage = self
                .hero
                .maybe_half_physical_damage(self.hero.polymorph_max_hit_points);
            self.lose_hit_points(damage, Killer::By("rusting away"));
        } else if self.hero.current_species == PM_GREMLIN && self.rng.below(3) != 0 {
            self.split_monster(Creature::Hero, None);
        }
    }

    /// C: trap.c:trapeffect_poly_trap()
    fn polymorph_trap_affects_hero(&mut self, trap: usize, flags: u32) {
        self.see_trap(trap);
        let verb = if flags & VIASITTING != 0 {
            "trigger".to_owned() // Follows "You sit down."
        } else if let Some(steed) = self.hero.steed {
            format!("lead {} onto", self.steed_name(steed, None))
        } else {
            format!("{} onto", self.hero_locomotion("step"))
        };
        self.you(&format!("{verb} a polymorph trap!"));
        let iron_shoes = self
            .hero_extras
            .worn
            .boots
            .filter(|&b| self.objects.material(&self.catalog, b) == IRON);
        if let Some(boots) = iron_shoes {
            self.delete_trap(trap);
            let name = self.your_object_name_capitalized(boots);
            self.print_message(&format!("{name} warps strangely."));
            let kind = if self.objects.get(boots).kind == IRON_SHOES {
                KICKING_BOOTS
            } else {
                IRON_SHOES
            };
            self.polymorph_object(boots, kind);
            self.update_inventory();
            if let Some(boots) = self.hero_extras.worn.boots {
                self.print_inventory_item("", boots, 0);
            }
        } else if self.hero.has_property(ANTIMAGIC) || self.hero.unchanging() {
            let hero = self.hero.position;
            self.shield_effect(hero.x, hero.y);
            self.you_feel("momentarily different.");
            // Trap did nothing; don't remove it.
        } else {
            self.trap_affects_steed(trap, None);
            // Delete trap before polymorph, and get rid of trap symbol.
            self.remove_trap_under_hero(trap);
            self.you_feel("a change coming over you.");
            self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
        }
    }

    /// Water hits `armor`, if any; true if that had an effect.
    fn water_hits(&mut self, armor: Option<ObjectId>) -> bool {
        armor.is_some_and(|armor| {
            let name = self.armor_simple_name(armor);
            self.water_damage_called(armor, Some(&name), true)
                != crate::object::erosion::ErosionOutcome::Nothing
        })
    }

    fn water_hits_weapon(&mut self, weapon: Option<ObjectId>) {
        if let Some(weapon) = weapon {
            self.water_damage(weapon, true);
        }
    }

    /// C: trap.c:trapeffect_pit()
    fn hero_falls_into_pit(&mut self, trap: usize, flags: u32) {
        let t = &self.level.traps[trap];
        let (spiked, own) = (i32::from(t.kind) == SPIKED_PIT, t.made_by_hero);
        let known = t.seen;
        let plunged = flags & TOOKPLUNGE != 0;
        let sitting = flags & VIASITTING != 0;
        let sokoban = self.sokoban_rules();
        // KMH -- You can't escape the Sokoban level traps.
        if !sokoban && (self.hero.levitation() || (self.flying() && !plunged && !sitting)) {
            return;
        }
        self.feel_trap(trap);
        let whose = if own { "your" } else { "a" };
        let clings = self.creature_type(Creature::Hero).is_clinger();
        if !sokoban && clings && !plunged {
            if known {
                let spikes = if spiked { "spiked " } else { "" };
                self.you_see(&format!("{whose} {spikes}pit below you."));
            } else {
                let whose = if own { "Your" } else { "A" };
                let spikes = if spiked { "full of spikes " } else { "" };
                self.print_message(&format!("{whose} pit {spikes}opens up under you!"));
                self.you("don't fall in!");
            }
            return;
        }
        let from = self.level.trap_at(self.hero.previous_position);
        let joined = self.hero.enters_joined_pit(&self.level, trap, from);
        let adjacent = self.hero.enters_adjacent_pit(&self.level, trap, from);
        let mut deliberate = false;
        if !sokoban {
            if let Some(steed) = self.hero.steed {
                let how = if flags & crate::monster::trap_effects::RECURSIVETRAP != 0 {
                    format!("and {} fall", self.steed_name(steed, None))
                } else {
                    format!("lead {}", self.poor_steed_name(steed))
                };
                self.you(&format!("{how} into {whose} pit!"));
            } else if self.options.instance_flags.menu_requested && known {
                let how = self.hero_locomotion("lower yourself");
                self.you(&format!("carefully {how} into the pit."));
                deliberate = true;
            } else if joined {
                self.you("move into an adjacent pit.");
            } else if adjacent {
                let between = if self.rng.below(5) == 0 {
                    " between the pits"
                } else {
                    ""
                };
                self.you(&format!("stumble over debris{between}."));
            } else {
                let how = if !plunged {
                    "fall"
                } else if self.flying() {
                    "dive"
                } else {
                    "plunge"
                };
                self.you(&format!("{how} into {whose} pit!"));
            }
        }
        // Wumpus reference.
        let t = &self.level.traps[trap];
        if self.hero_extras.role.species == PM_RANGER
            && !own
            && !t.once
            && self.topology.in_quest(self.hero.level)
            && self.topology.is_named(self.hero.level, "qlocate")
        {
            self.print_message("Fortunately it has a bottom after all...");
            self.level.traps[trap].once = true;
        } else if matches!(self.hero.current_species, PM_PIT_VIPER | PM_PIT_FIEND) {
            self.print_message("How pitiful.  Isn't that the pits?");
        }
        let mut spikes = spiked;
        if spiked {
            // A ridden steed lands on the spikes whatever the hero wears.
            if let Some(boots) = self.hero_extras.worn.boots.filter(|&boots| {
                self.hero.steed.is_none() && self.objects.material(&self.catalog, boots) == IRON
            }) {
                let what = self.your_object_name_capitalized(boots);
                self.print_message(&format!("{what} protects you from the sharp iron spikes."));
                spikes = false;
            } else {
                let predicament = "on a set of sharp iron spikes";
                if let Some(steed) = self.hero.steed {
                    let name =
                        crate::object::names::grammar::capitalized(self.poor_steed_name(steed));
                    let how = if joined { "steps" } else { "lands" };
                    self.print_message(&format!("{name} {how} {predicament}!"));
                } else {
                    let how = if joined { "step" } else { "land" };
                    self.you(&format!("{how} {predicament}!"));
                }
            }
        }
        // Wumpus-hole time spent doesn't depend on the way in.
        let turns = self.rng.range(6, 2) as u32;
        self.set_hero_trapped(turns, HOLD_PIT);
        if self.trap_affects_steed(trap, None) {
            return;
        }
        if spikes {
            let damage = self.rng.roll(if joined {
                4
            } else if adjacent {
                6
            } else {
                10
            });
            let damage = self.hero.maybe_half_physical_damage(damage);
            let deaths = self.hero.deaths;
            self.lose_hit_points(
                damage,
                Killer::Plain(if plunged {
                    "deliberately plunged into a pit of iron spikes"
                } else if joined || deliberate {
                    "stepped into a pit of iron spikes"
                } else if adjacent {
                    "stumbled into a pit of iron spikes"
                } else {
                    "fell into a pit of iron spikes"
                }),
            );
            if self.rng.below(6) == 0 {
                let killer = if joined || adjacent || deliberate {
                    "stepping on poison spikes"
                } else {
                    "fall onto poison spikes"
                };
                // If damage triggered life-saving, poison is limited to
                // attrib loss.
                let fatal = if self.hero.deaths > deaths { 0 } else { 8 };
                self.hero_is_poisoned("spikes", A_STR, Killer::An(killer), fatal, false);
            }
        } else if !joined && !deliberate && !(plunged && (self.flying() || clings)) {
            // Plunging flyers take spike damage but not pit damage.
            let damage = self.rng.roll(if adjacent { 3 } else { 6 });
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(
                damage,
                Killer::Plain(if plunged {
                    "deliberately plunged into a pit"
                } else {
                    "fell into a pit"
                }),
            );
        }
        if self
            .hero_extras
            .worn
            .ball
            .is_some_and(|ball| !self.objects.carried(ball))
        {
            self.lift_ball_and_chain();
            self.ball_falls();
            self.place_ball_and_chain();
        }
        if !joined {
            self.self_touch(); // "Falling, you"
        }
        self.display.vision.full_recalc = true; // Vision limits change.
        self.exercise(A_STR, false);
        self.exercise(A_DEX, false);
    }

    /// C: trap.c:trapeffect_hole()
    /// C: trap.c:fall_through(), for a trap
    fn hero_falls_through(&mut self, trap: usize, flags: u32) {
        let here = self.hero.level;
        if !self.level.can_fall_through(&self.topology, here) {
            self.see_trap(trap); // Normally done in fall_through().
            let what = self.trap_name(self.level.traps[trap].kind, true);
            self.impossible(&format!("dotrap: {what}s cannot exist on this level."));
            return; // Don't activate it after all.
        }
        let sokoban = self.sokoban_rules();
        // We'll fall even while levitating in Sokoban; otherwise, if we won't
        // fall and won't be told that we aren't falling, give up now.
        if self.hero.blind() && self.hero.levitation() && !sokoban {
            return;
        }
        let plunged = flags & TOOKPLUNGE != 0;
        let trapdoor = i32::from(self.level.traps[trap].kind) == TRAPDOOR;
        self.feel_trap(trap);
        if !sokoban && !plunged {
            self.print_message(if trapdoor {
                "A trap door opens up under you!"
            } else {
                "There's a gaping hole under you!"
            });
        }
        if self.hero_stays_above_hole(plunged) {
            return;
        }
        let t = self.creature_type(Creature::Hero);
        let flies = self.flying() && plunged;
        if plunged && (flies || t.is_clinger()) {
            let how = if flies { "swoop" } else { "deliberately drop" };
            let place = if trapdoor {
                "through the trap door"
            } else {
                "into the gaping hole"
            };
            self.you(&format!("{how} down {place}!"));
        }
        // Don't fall beyond the bottom, in case this came from a bones file
        // with different dungeon size.
        // C does not fall beyond the bottom, in case this came from a bones
        // file with different dungeon size.
        let to = self
            .topology
            .limit_fall_destination(&self.hero, self.level.traps[trap].destination);
        self.hero_drops_to(to, flies, None);
    }

    /// The hero falls or, if `flies`, flies down to level `to`; `message` is for
    /// when they arrive. From the castle, all ways lead to the Valley.
    /// C: trap.c:fall_through()
    /// C: dungeon.c:find_hell()
    fn hero_drops_to(
        &mut self,
        to: crate::dungeon::LevelAddress,
        flies: bool,
        message: Option<&str>,
    ) {
        if self.hero.shops[0] != 0 {
            self.shopkeeper_sees_digging(true);
        }
        let here = self.hero.level;
        let mut to = to;
        if self.topology.is_named(here, "castle") {
            to = self.topology.named_levels["valley"];
            to.level = 1;
        } else {
            let levels = self.topology.depth(to) - self.topology.depth(here);
            if levels > 1 {
                let how = if flies { "fly" } else { "fall" };
                let very = if levels > 3 { "very " } else { "" };
                let deep = if levels > 2 { "deep " } else { "" };
                self.you(&format!("{how} down a {very}{deep}shaft!"));
            }
        }
        let how = if self.flying() {
            crate::action::stairs::UTOTYPE_NONE
        } else {
            crate::action::stairs::UTOTYPE_FALLING
        };
        self.hero
            .schedule_level_change(&mut self.context, to, how, None, message);
    }

    /// Whether the hero doesn't fall through the hole under them, though what
    /// lies there might; `plunged` if they mean to.
    /// C: trap.c:fall_through()
    fn hero_stays_above_hole(&mut self, plunged: bool) -> bool {
        let t = self.creature_type(Creature::Hero);
        let here = self.hero.level;
        let stays = if self.sokoban_rules() && self.level.can_fall_through(&self.topology, here) {
            None // KMH -- You can't escape the Sokoban level traps.
        } else if self.hero.levitation()
            || self.hero.stuck_to.is_some()
            || !(self.level.can_fall_through(&self.topology, here)
                || self
                    .level
                    .cell(self.hero.position)
                    .is_ok_and(|cell| cell.can_dig))
            || ((self.flying() || t.is_clinger() || (t.ceiling_hider() && self.hero.undetected))
                && !plunged)
        {
            Some("don't fall in.")
        } else if t.size >= MZ_HUGE {
            Some("don't fit through.")
        } else if self.leashed_pet_is_away() {
            Some("are jerked back by your pet!")
        } else {
            None
        };
        let Some(why) = stays else {
            return false;
        };
        self.you(why);
        // Hero didn't fall through, but any objects here might.
        let hero = self.hero.position;
        self.impact_drop(None, hero.x, hero.y, None);
        true
    }

    /// The floor opens under the hero, where there is no trap, and closes again.
    /// C: trap.c:fall_through(), without a trap
    pub(crate) fn floor_opens_under_hero(&mut self) {
        if self.hero.blind() && self.hero.levitation() && !self.sokoban_rules() {
            return;
        }
        let hero = self.hero.position;
        let surface = self.surface(hero.x, hero.y);
        self.print_message_the(&format!("{surface} opens up under you!"));
        if self.hero_stays_above_hole(false) {
            self.show_messages();
            self.print_message_the("opening under you closes up.");
            return;
        }
        let here = self.hero.level;
        let to = crate::dungeon::LevelAddress {
            dungeon: here.dungeon,
            level: here.level + 1,
        };
        let ceiling = self.ceiling(hero);
        let message = format!("The hole in the {ceiling} above you closes up.");
        self.hero_drops_to(to, false, Some(&message));
    }

    /// C: trap.c:trapeffect_web()
    /// C: trap.c:mu_maybe_destroy_web()
    fn web_catches_hero(&mut self, trap: usize, flags: u32) {
        self.feel_trap(trap);
        let own = self.level.traps[trap].made_by_hero;
        let whose = if own { "your" } else { "a" };
        let t = self.creature_type(Creature::Hero);
        let mut tells = flags & NOWEBMSG == 0;
        if t.amorphous()
            || t.is_whirly()
            || t.flaming()
            || t.unsolid()
            || t.index == i32::from(PM_GELATINOUS_CUBE.0)
        {
            if t.flaming() || t.acidic() {
                let how = if t.flaming() { "burn" } else { "dissolve" };
                if tells {
                    self.you(&format!("{how} {whose} spider web!"));
                }
                self.remove_trap_under_hero(trap);
            } else if tells {
                self.you(&format!("flow through {whose} spider web."));
            }
            return;
        }
        if t.webmaker() {
            if tells {
                self.print_message(if own {
                    "You take a walk on your web."
                } else {
                    "There is a spider web here."
                });
            }
            return;
        }
        if tells {
            let how = if flags & (FORCETRAP | FAILEDUNTRAP | VIASITTING) != 0 {
                "are caught by".to_owned()
            } else if let Some(steed) = self.hero.steed {
                format!("lead {} into", self.poor_steed_name(steed))
            } else {
                format!("{} into", self.hero_locomotion("stumble"))
            };
            self.you(&format!("{how} {whose} spider web!"));
        }
        // Time will be adjusted below.
        self.set_hero_trapped(1, HOLD_WEB);
        // Time stuck in the web depends on your/steed strength.
        let mut strength = i32::from(self.current_attribute(A_STR));
        // If mounted, the steed gets trapped. Use mintrap to do all the work.
        // If it is trapped as a result, unset that and trap the hero instead.
        // Monsters have no specific strength, so use player strength, except
        // for a strong one.
        if let Some(steed) = self.hero.steed.filter(|_| tells) {
            self.monsters.steed_shares_position(&self.hero);
            if self.trigger_monster_trap(steed, flags)
                == crate::monster::movement::TrapResult::Finished
            {
                self.free_hero_from_trap(false);
                return;
            }
            self.monsters.get_mut(steed).trapped = false;
            if self
                .monsters
                .monster_type_of(&self.catalog, steed)
                .is_strong()
            {
                strength = 17;
            }
            tells = false; // That gave the messages.
        }
        let turns = match strength {
            ..=3 => self.rng.range(6, 6),
            4..6 => self.rng.range(6, 4),
            6..9 => self.rng.range(4, 4),
            9..12 => self.rng.range(4, 2),
            12..15 => self.rng.range(2, 2),
            15..18 => self.rng.roll(2),
            18..69 => 1,
            _ => {
                if tells {
                    self.you(&format!("tear through {whose} web!"));
                }
                self.remove_trap_under_hero(trap); // Get rid of trap symbol.
                0
            }
        };
        self.set_hero_trapped(turns as u32, HOLD_WEB);
    }

    /// C: trap.c:trapeffect_magic_trap()
    /// C: trap.c:domagictrap()
    fn magic_trap_affects_hero(&mut self, trap: usize) {
        self.see_trap(trap);
        if self.rng.below(30) == 0 {
            self.remove_trap_under_hero(trap); // Trap disappears.
            self.you("are caught in a magical explosion!");
            let damage = self.rng.roll(10);
            self.lose_hit_points(damage, "magical explosion");
            self.your("body absorbs some of the magical energy!");
            let hero = &mut self.hero;
            hero.max_energy += 2;
            hero.energy = hero.max_energy;
            hero.peak_energy = hero.peak_energy.max(hero.max_energy);
            return;
        }
        let fate = self.rng.roll(20);
        match fate {
            ..10 => self.magic_trap_makes_monsters(),
            13 => {
                let spine = self.hero.body_part(&self.catalog, SPINE);
                self.print_message(&format!("A shiver runs up and down your {spine}!"));
            }
            14 => self.you_hear(if self.hero.hallucination() {
                "the moon howling at you."
            } else {
                "distant howling."
            }),
            16 => self.your("pack shakes violently!"),
            17 => self.you(if self.hero.hallucination() {
                "smell hamburgers."
            } else {
                "smell charred flesh."
            }),
            18 => self.you_feel("tired."),
            11 => self.magic_trap_toggles_invisibility(),
            12 => self.fire_trap_burns_hero(None), // A flash of fire.
            15 => {
                let home = if self.hero.hallucination() {
                    "Cleveland"
                } else if self.topology.in_quest(self.hero.level)
                    || self.hero.at_quest_entrance(&self.topology)
                {
                    "your nearby homeland"
                } else {
                    "your distant homeland"
                };
                if self.topology.is_named(self.hero.level, "x-strt") {
                    let odd = self.flags.female
                        || self.hero.is_polymorphed()
                            && self.creature_type(Creature::Hero).is_neuter();
                    let oddly = if odd { "oddly " } else { "" };
                    self.you_feel(&format!("{oddly}like the prodigal son."));
                } else {
                    self.you(&format!("suddenly yearn for {home}."));
                }
            }
            19 => {
                // Tame nearby monsters.
                self.adjust_attribute(A_CHA, 1, 0);
                let hero = self.hero.position;
                for x in hero.x - 1..=hero.x + 1 {
                    for y in hero.y - 1..=hero.y + 1 {
                        if crate::dungeon::level::is_on_map(x, y)
                            && let Some(monster) = self.level.monster_at_position(x, y)
                        {
                            self.tame_monster(monster, None, true);
                        }
                    }
                }
            }
            20 => {
                // Uncurse stuff; a fake spellbook, so that the hero doesn't
                // discover the scroll.
                let book = self.objects.insert(crate::object::Object {
                    kind: SPE_REMOVE_CURSE,
                    class: SPBOOK_CLASS,
                    ..Default::default()
                });
                let confusion = std::mem::take(&mut self.hero.properties[CONFUSION].intrinsic);
                self.scroll_effects(book);
                self.hero.properties[CONFUSION].intrinsic = confusion;
                self.objects.remove(book);
            }
            10 => {} // Sometimes nothing happens.
            _ => unreachable!("rnd(20) gives 1 to 20, each matched above"),
        }
    }

    /// A magic trap toggles the hero's intrinsic invisibility.
    /// C: trap.c:domagictrap()
    fn magic_trap_toggles_invisibility(&mut self) {
        self.you_hear("a low hum.");
        let p = self.hero.properties[INVIS];
        let form = self.creature_type(Creature::Hero).species_invisible();
        if !self.hero.invisible() {
            if !self.hero.blind() {
                self.self_invisibility_message();
            }
        } else if p.extrinsic.is_empty() && !form {
            if !self.hero.blind() {
                if self.hero.has_property(SEE_INVIS) {
                    self.you_cant("see through yourself anymore.");
                } else {
                    self.you("can see yourself again!");
                }
            }
        } else {
            // If we're invisible from another source.
            let how = if p.intrinsic != 0 {
                "obvious"
            } else {
                "hidden"
            };
            self.you_feel(&format!("a little more {how} now."));
        }
        self.hero.properties[INVIS].intrinsic = if p.intrinsic != 0 { 0 } else { FROMOUTSIDE };
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
    }

    /// Most of the time, a magic trap creates some monsters.
    /// C: trap.c:domagictrap()
    fn magic_trap_makes_monsters(&mut self) {
        let count = self.rng.roll(4);
        // Blindness effects.
        if !self.resists_blinding(Creature::Hero) {
            self.you("are momentarily blinded by a flash of light!");
            let turns = self.rng.range(5, 10);
            self.make_blinded(i64::from(turns), false);
            if !self.hero.blind() {
                self.your("vision quickly clears.");
            }
        } else if !self.hero.blind() {
            self.you_see("a flash of light!");
        }
        // Deafness effects.
        let turns = if self.hero.deaf() {
            // Magic vibrations still hit you.
            self.you_feel("rankled.");
            self.rng.range(5, 15)
        } else {
            self.you_hear("a deafening roar!");
            self.rng.range(20, 30)
        };
        self.hero
            .increment_intrinsic_timeout(DEAF, i64::from(turns));
        self.display.state.update_status = true;
        let hero = self.hero.position;
        for _ in 0..count {
            self.make_monster(None, hero, NO_MM_FLAGS);
        }
        // Roar: wake monsters in vicinity, after placing trap-created ones.
        self.wake_monsters_near(hero.x, hero.y, 7 * 7);
    }

    /// C: trap.c:trapeffect_anti_magic()
    fn anti_magic_field_affects_hero(&mut self, trap: usize) {
        // Iron shoes protect against antimagic traps only if positively
        // enchanted; the trap drains the enchantment rather than the wearer.
        if let Some(boots) = self.hero_extras.worn.boots.filter(|&boots| {
            self.objects.material(&self.catalog, boots) == IRON
                && self.objects.get(boots).special > 0
        }) {
            self.see_trap(trap);
            let what = self.your_object_name(boots);
            self.print_message(&format!("A lethargic aura surrounds {what}."));
            self.pay_for_alteration(boots, crate::shop::goods::Alteration::Disenchant);
            self.objects.get_mut(boots).special -= 1;
            self.update_inventory();
            return;
        }
        self.see_trap(trap);
        if self.hero.has_property(ANTIMAGIC) {
            // Having more than one protection doesn't add up.
            let mut damage = self.rng.roll(4);
            if self.hero.has_property(HALF_PHDAM) || self.hero.has_property(HALF_SPDAM) {
                damage += self.rng.roll(4);
            }
            // Give Magicbane wielder dose of own medicine.
            if self
                .hero_extras
                .wields_artifact(&self.objects, ART_MAGICBANE)
            {
                damage += self.rng.roll(4);
            }
            // Having an artifact--other than own quest one--which confers
            // magic resistance simply by being carried also increases the
            // effect.
            let carries = self
                .objects
                .object_chain(self.hero_extras.inventory)
                .into_iter()
                .any(|o| {
                    self.objects.get(o).artifact != 0
                        && !self.objects.is_quest_artifact(&self.hero_extras, o)
                        && self.objects.defends_when_carried(&self.catalog, AD_MAGM, o)
                });
            if carries {
                damage += self.rng.roll(4);
            }
            if self.hero.has_property(PASSES_WALLS) {
                damage = (damage + 3) / 4;
            }
            let left = self.hero.current_hit_points();
            self.you_feel(if damage >= left {
                "unbearably torpid!"
            } else if damage >= left / 4 {
                "very lethargic."
            } else {
                "sluggish."
            });
            // Opposite of magical explosion.
            self.lose_hit_points(damage, "anti-magic implosion");
        }
        // If the drain amount is more than hero's maximum energy then up to
        // half of the amount comes directly out of maximum, the rest comes out
        // of current energy.
        let mut drain = self.rng.dice(2, 6); // 2..12
        let half = self.rng.roll(drain / 2);
        let lowers = self.hero.max_energy > drain;
        if lowers {
            self.hero.max_energy -= half;
            drain -= half;
        }
        self.drain_hero_energy(drain, lowers);
    }

    /// The hero, held by a trap, tries to move to (`x`, `y`); true if they may
    /// go on.
    /// C: hack.c:trapmove()
    pub(super) fn hero_struggles(&mut self, x: i16, y: i16) -> bool {
        if self.hero.trap_turns == 0 {
            return true; // Sanity check.
        }
        let steed = self
            .hero
            .steed
            .map(|steed| crate::object::names::grammar::capitalized(self.monster_name_your(steed)));
        // "You are" or "Your pony is" held so.
        let held = |g: &mut Self, predicament: &str| {
            if g.flags.verbose {
                g.message_no_repeat(&match &steed {
                    Some(name) => format!("{name} is {predicament}."),
                    None => format!("You are {predicament}."),
                });
            }
        };
        match self.hero.trap_type {
            HOLD_BEAR_TRAP => {
                held(self, "caught in a bear trap");
                // [Why does diagonal movement give quickest escape?]
                if (self.hero.dx != 0 && self.hero.dy != 0) || self.rng.below(5) == 0 {
                    self.hero.trap_turns -= 1;
                }
                if self.hero.trap_turns == 0 {
                    match &steed {
                        Some(name) => self.print_message(&format!("{name} finally lurches free.")),
                        None => self.you("finally wriggle free."),
                    }
                }
            }
            HOLD_PIT => {
                // Try to escape; position stays same regardless of success,
                // even if there is an adjacent pit to move into (UB-058,
                // bug-compatible with C).
                self.climb_out_of_pit();
            }
            HOLD_WEB => {
                if self.hero_extras.wields_artifact(&self.objects, ART_STING) {
                    // Escape trap but don't move and don't destroy it.
                    self.hero.trap_turns = 0; // Caller will call reset_utrap().
                    self.print_message("Sting cuts through the web!");
                    return false;
                }
                self.hero.trap_turns -= 1;
                if self.hero.trap_turns != 0 {
                    held(self, "stuck to the web");
                } else {
                    match &steed {
                        Some(name) => {
                            self.print_message(&format!("{name} breaks out of the web."));
                        }
                        None => self.you("disentangle yourself."),
                    }
                }
            }
            HOLD_LAVA => {
                held(self, "stuck in the lava");
                if !self.level.is_lava(x, y) {
                    self.hero.trap_turns -= 1;
                    if self.hero.trap_turns & 0xff == 0 {
                        self.hero.trap_turns = 0;
                        let lava =
                            self.hero
                                .hallucination_liquid(&self.program, &mut self.rng, "lava");
                        match self.hero.steed {
                            Some(steed) => {
                                let name = self.monster_name_your(steed);
                                self.you(&format!("lead {name} to the edge of the {lava}."));
                            }
                            None => {
                                self.you(&format!("pull yourself to the edge of the {lava}."));
                            }
                        }
                    }
                }
                self.hero.moved = true;
            }
            kind @ (HOLD_IN_FLOOR | HOLD_BURIED_BALL) => {
                return self.hero_strains_at_anchor(Coord { x, y }, kind == HOLD_BURIED_BALL);
            }
            _ => self.impossible(&format!(
                "trapmove: stuck in unknown trap? ({})",
                self.hero.trap_type.0
            )),
        }
        false
    }

    /// The hero, stuck in the floor or tethered to a buried ball (`anchored`),
    /// tries to move to `at`; true if they may go on.
    /// C: hack.c:trapmove()
    fn hero_strains_at_anchor(&mut self, at: Coord, anchored: bool) -> bool {
        let Coord { x, y } = at;
        let steed = self.hero.steed.map(|steed| self.monster_name_your(steed));
        if anchored {
            // Can move normally within radius 1 of buried ball.
            let near = self
                .buried_ball_near(self.hero.position)
                .is_some_and(|ball| {
                    let o = self.objects.get(ball);
                    nethack_data::support::util::distance_squared(Coord { x, y }, o.position) <= 2
                });
            if near {
                // We need to issue some message here in case "you are chained
                // to the buried ball" was the most recent message given,
                // otherwise our next attempt to move out of tether range after
                // this successful move would have its can't-do-that message
                // suppressed.
                if self.flags.verbose {
                    self.message_no_repeat("You move within the chain's reach.");
                }
                return true;
            }
        }
        self.hero.trap_turns -= 1;
        if self.hero.trap_turns != 0 {
            if self.flags.verbose {
                let hero = self.hero.position;
                let held = if anchored {
                    "chained to the buried ball".to_owned()
                } else {
                    format!("stuck in the {}", self.surface(hero.x, hero.y))
                };
                self.message_no_repeat(&match steed {
                    Some(name) if anchored => format!("You and {name} are {held}."),
                    Some(name) => {
                        format!(
                            "{} is {held}.",
                            crate::object::names::grammar::capitalized(name)
                        )
                    }
                    None => format!("You are {held}."),
                });
            }
            return false;
        }
        match steed {
            Some(name) => {
                let name = crate::object::names::grammar::capitalized(name);
                let how = if anchored {
                    "wrenches the ball"
                } else {
                    "lurches"
                };
                self.print_message(&format!("{name} finally {how} free."));
            }
            None => {
                let how = if anchored {
                    "wrench the ball"
                } else {
                    "wriggle"
                };
                self.you(&format!("finally {how} free."));
            }
        }
        if anchored {
            self.buried_ball_to_punishment();
        }
        false
    }

    /// The hero tries to climb out of a pit.
    /// C: trap.c:climb_pit()
    pub(crate) fn climb_out_of_pit(&mut self) {
        if self.hero.trap_turns == 0 || self.hero.trap_type != HOLD_PIT {
            return;
        }
        let pit = self.trap_name(PIT as u8, false);
        let hero = self.hero.position;
        let sokoban = self.sokoban_rules();
        let t = self.creature_type(Creature::Hero);
        if self.hero.has_property(PASSES_WALLS) {
            // Marked as trapped so they can pick things up.
            self.you(&format!("ascend from the {pit}."));
            self.free_hero_from_trap(false);
        } else if self.rng.below(2) == 0
            && self
                .level
                .object_kind_at(&self.objects, BOULDER, hero.x, hero.y)
        {
            let leg = self.hero.body_part(&self.catalog, LEG);
            self.your(&format!("{leg} gets stuck in a crevice."));
            let messages = self.interface.windows.message;
            self.window.display_window(messages, false);
            self.clear_window(messages);
            self.you(&format!("free your {leg}."));
            return;
        } else if (self.flying() || t.is_clinger()) && !sokoban {
            // Eg fell in pit, then poly'd to a flying monster; or used '>' to
            // deliberately enter it.
            let climb = self.hero_locomotion("climb");
            self.you(&format!("{climb} from the {pit}."));
            self.free_hero_from_trap(false);
        } else {
            self.hero.trap_turns -= 1;
            let easily = t.size >= MZ_HUGE || self.hero.current_species == PM_PIT_FIEND;
            if self.hero.trap_turns != 0 && !easily {
                if self.hero.dz != 0 || self.flags.verbose {
                    if let Some(steed) = self.hero.steed {
                        let name = self.monster_name_your_upper(steed);
                        self.message_no_repeat(&format!("{name} is still in a pit."));
                        return;
                    }
                    let line = if self.hero.hallucination() && self.rng.below(5) == 0 {
                        "You've fallen, and you can't get up."
                    } else {
                        "You are still in a pit."
                    };
                    self.message_no_repeat(line);
                }
                return;
            }
            self.free_hero_from_trap(false);
            let how = if sokoban && self.hero.levitation() {
                "struggle against the air currents and float"
            } else if self.hero.steed.is_some() {
                "ride"
            } else {
                "crawl"
            };
            self.you(&format!("{how} to the edge of the {pit}."));
        }
        self.fill_pit(hero.x, hero.y);
        self.display.vision.full_recalc = true; // Vision limits change.
    }

    /// Whether a trap of `kind` clearly cannot hurt the hero.
    /// C: trap.c:immune_to_trap(), for the hero
    fn hero_is_clearly_immune_to_trap(&self, kind: i32) -> bool {
        let t = self.creature_type(Creature::Hero);
        let insubstantial = t.amorphous() || t.is_whirly() || t.unsolid();
        match kind {
            BEAR_TRAP if t.size <= MZ_SMALL || insubstantial => true,
            BEAR_TRAP | SQKY_BOARD | LANDMINE | ROLLING_BOULDER_TRAP | HOLE | TRAPDOOR | PIT
            | SPIKED_PIT => {
                // Ground-based traps, which can be evaded by levitation,
                // flying, or hanging to the ceiling.
                if self.sokoban_rules() && (is_pit(kind) || is_hole(kind)) {
                    return false;
                }
                if self.topology.in_sokoban(self.hero.level) && kind == ROLLING_BOULDER_TRAP {
                    return true; // Not dangerous in Sokoban.
                }
                t.is_floater()
                    || t.is_flyer()
                    || (t.is_clinger() && self.topology.has_ceiling(self.hero.level))
                    || self.hero.levitation()
                    || self.flying()
            }
            SLP_GAS_TRAP => t.breathless(),
            // Upstream bug UB-073 (docs/upstream-bugs.md): bug-compatible with
            // C, which does not find the Amulet when the hero has it.
            LEVEL_TELEP | TELEP_TRAP => self.topology.in_endgame(self.hero.level),
            WEB => {
                t.webmaker()
                    || insubstantial
                    || t.flaming()
                    || t.index == i32::from(PM_GELATINOUS_CUBE.0)
            }
            RUST_TRAP => {
                // Harmful if wearing anything rustable.
                t.index != i32::from(PM_IRON_GOLEM.0)
                    && !self
                        .objects
                        .object_chain(self.hero_extras.inventory)
                        .into_iter()
                        .any(|o| {
                            let w = &self.hero_extras.worn;
                            let idle = w.quiver == Some(o)
                                || (w.swap_weapon == Some(o) && !self.hero.two_weapon);
                            self.objects.is_rust_prone(&self.catalog, o)
                                && !self.objects.get(o).worn_mask.is_empty()
                                && !idle
                        })
            }
            VIBRATING_SQUARE => true, // No adverse effects.
            _ => false,
        }
    }

    /// Asks before the hero steps on known trap `trap`; true if they don't.
    /// C: hack.c:avoid_trap_andor_region()
    pub(super) fn declines_to_enter_trap(&mut self, trap: usize) -> bool {
        let kind = i32::from(self.level.traps[trap].kind);
        let hallucinating = self.hero.hallucination();
        if self.hero_is_clearly_immune_to_trap(kind) && !hallucinating {
            return false;
        }
        let kind = if hallucinating {
            self.rng.roll(TRAPNUM - 1)
        } else {
            kind
        };
        let how = if enters_into(kind) { "into" } else { "onto" };
        let step = self.hero_locomotion("step");
        let what = self.trap_name(kind as u8, true);
        if self.ask_if(
            crate::flags::PARANOID_CONFIRM,
            &format!("Really {step} {how} that {what}?"),
        ) {
            return false;
        }
        self.set_multi_turn(0);
        self.context.action.hero_moved = false;
        true
    }

    /// Hidden piercer `monster` drops on the hero at `at`.
    /// C: hack.c:spoteffects()
    fn piercer_drops_on_hero(&mut self, monster: crate::game::MonsterId, at: Coord) {
        let tame = self.monsters.get(monster).tameness != 0;
        let name = self.a_monster_name_upper(monster);
        let ceiling = self.ceiling(at);
        self.print_message(&format!("{name} suddenly drops from the {ceiling}!"));
        if tame {
            return; // Jumps to greet you, not attack.
        }
        if let Some(helmet) = self
            .hero_extras
            .worn
            .helmet
            .filter(|&h| self.objects.hard_helmet(&self.catalog, Some(h)))
        {
            let what = self.armor_simple_name(helmet);
            self.print_message(&format!("Its blow glances off your {what}."));
            return;
        }
        let misses = i32::from(self.hero.armor_class) + 3 <= self.rng.roll(20);
        let name = self.monster_name_with(
            monster,
            crate::monster::names::Article::A,
            Some("falling"),
            crate::monster::names::NameSuppression::empty(),
            true,
        );
        if misses {
            self.you(&format!("are almost hit by {name}!"));
        } else {
            self.you(&format!("are hit by {name}!"));
            let damage = self.rng.dice(4, 6);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.monster_damages_hero(monster, damage);
        }
    }

    /// A hidden monster is where the hero has moved to.
    /// C: hack.c:spoteffects()
    pub(super) fn monster_surprises_hero(&mut self, at: Coord) {
        let Some(monster) = self.level.monster_at_position(at.x, at.y) else {
            return;
        };
        if self.hero.swallowed {
            return;
        }
        let m = self.monsters.get_mut(monster);
        m.undetected = false;
        m.sleeping = false;
        let (tame, peaceful) = (m.tameness != 0, m.peaceful);
        if self.monsters.monster_type_of(&self.catalog, monster).symbol == S_PIERCER {
            self.piercer_drops_on_hero(monster, at);
        } else if tame {
            let name = self.a_monster_name_upper(monster);
            let ceiling = self.ceiling(at);
            self.print_message(&format!("{name} jumps near you from the {ceiling}."));
        } else if peaceful {
            let name = if self.hero.blind() && !self.senses_monster(monster) {
                "something".to_owned()
            } else {
                self.a_monster_name(monster)
            };
            self.you(&format!("surprise {name}!"));
            self.monsters.get_mut(monster).peaceful = false;
        } else {
            let name = self.a_monster_name_upper(monster);
            self.print_message(&format!("{name} attacks you by surprise!"));
        }
        self.move_monster_next_to(monster); // Have to move the monster.
    }

    /// Land mine `trap` goes off under the hero.
    /// C: trap.c:trapeffect_landmine(), for the hero
    pub(crate) fn mine_explodes_under_hero(&mut self, trap: usize, flags: u32) {
        let damage = self.mine_damage(Creature::Hero);
        let (seen, own) = (
            self.level.traps[trap].seen,
            self.level.traps[trap].made_by_hero,
        );
        let whose = if own { "your" } else { "a" };
        let forced = flags & (FORCETRAP | FAILEDUNTRAP) != 0;
        let hero = self.hero.position;
        let mut lost_steed = None;
        if (self.hero.levitation() || self.flying()) && !forced {
            if !seen && self.rng.below(3) != 0 {
                return;
            }
            self.feel_trap(trap);
            let how = if seen { "There is" } else { "You discover" };
            let what = if own {
                "the trigger of your mine"
            } else {
                "a trigger"
            };
            self.print_message(&format!("{how} {what} in a pile of soil below you."));
            if seen && self.rng.below(3) != 0 {
                return;
            }
            let how = if flags & FORCEBUNGLE != 0 {
                "Your inept attempt sets"
            } else {
                "The air currents set"
            };
            let what = if seen {
                format!("{whose} land mine")
            } else {
                "it".to_owned()
            };
            self.print_message(&format!("KAABLAMM!!!  {how} {what} off!"));
        } else {
            if self.context.loop_state.mine_exploding {
                return; // It killed the steed, and the hero landed on it.
            }
            self.feel_trap(trap);
            self.print_message(&format!("KAABLAMM!!!  You triggered {whose} land mine!"));
            let steed = self.hero.steed.map(|steed| self.monsters.get(steed).id);
            self.context.loop_state.mine_exploding = true;
            self.trap_affects_steed(trap, None);
            self.context.loop_state.mine_exploding = false;
            let saddle = self
                .level
                .object_kind_id_at(&self.objects, SADDLE, hero.x, hero.y);
            lost_steed = steed.zip(saddle);
            for side in [LEFT_SIDE, RIGHT_SIDE] {
                let turns = self.rng.range(35, 41);
                self.set_wounded_legs(side, turns);
            }
            self.exercise(A_DEX, false);
        }
        // Add a pit before the hero is hurt so bones won't keep the land mine.
        let t = &mut self.level.traps[trap];
        t.kind = PIT as u8;
        t.made_by_hero = false;
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, "land mine");
        self.blow_up_mine(trap);
        // The blast can throw the saddle into lava, where it burns up: look
        // for it again on the floor.
        if let Some((steed, saddle)) = lost_steed.filter(|&(_, saddle)| {
            self.hero.steed.is_none()
                && self
                    .objects
                    .object_chain(self.level.floor_objects)
                    .contains(&saddle)
        }) {
            self.keep_saddle_with_steed_corpse(steed, self.level.floor_objects, saddle);
        }
        self.update_location(hero.x, hero.y); // Update trap symbol.
        // Fall recursively into the pit...
        if let Some(pit) = self.level.trap_at(hero) {
            self.trigger_trap(pit, crate::monster::trap_effects::RECURSIVETRAP);
        }
        self.fill_pit(hero.x, hero.y);
    }

    /// Rolling boulder trap `trap` goes off under the hero.
    /// C: trap.c:trapeffect_rolling_boulder_trap(), for the hero
    pub(crate) fn boulder_rolls_at_hero(&mut self, trap: usize) {
        let known = self.level.traps[trap].seen;
        self.feel_trap(trap);
        let click = if self.hero.deaf() { "" } else { "Click!  " };
        self.print_message(&format!("{click}You trigger a rolling boulder trap!"));
        let launch = if known { Launch::Known } else { Launch::Plain };
        if !self.launch_boulder(trap, launch) {
            // If this is a known trap, the player may have known there wasn't
            // a lined up boulder, so use a shorter message.
            self.print_message(if known {
                "No boulder was released."
            } else {
                "Fortunately for you, no boulder was released."
            });
        }
    }

    /// Fire burns the hero, from a trap in the floor or in `box_`.
    /// C: trap.c:dofiretrap()
    pub(crate) fn fire_trap_burns_hero(&mut self, box_: Option<ObjectId>) {
        let hero = self.hero.position;
        let sees = !self.hero.blind();
        let first = self.rng.dice(2, 4);
        let source = match box_ {
            Some(box_) => self.object_name(box_),
            None => self.surface(hero.x, hero.y).to_owned(),
        };
        let source = self.catalog.the(&mut self.program, &source);
        let under_water = match box_.filter(|&box_| !self.objects.carried(box_)) {
            Some(box_) => {
                let o = self.objects.get(box_);
                self.is_pool(o.position.x, o.position.y)
            }
            None => self.underwater(),
        };
        if under_water {
            self.print_message(&format!(
                "A cascade of steamy bubbles erupts from {source}!"
            ));
            if self.resists_fire(Creature::Hero) {
                self.you("are uninjured.");
            } else {
                let damage = self.rng.roll(3);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By("boiling water"));
            }
            return;
        }
        let how = if box_.is_some() { "bursts" } else { "erupts" };
        self.print_message(&format!("A {TOWER_OF_FLAME} {how} from {source}!"));
        let damage;
        if self.resists_fire(Creature::Hero) {
            self.shield_effect(hero.x, hero.y);
            self.monsters_notice_resistance(M_SEEN_FIRE);
            damage = self.rng.below(2);
        } else if self.hero.is_polymorphed() {
            let most = self.hero.polymorph_max_hit_points;
            let golem = match self.hero.current_species {
                PM_PAPER_GOLEM => most,
                PM_STRAW_GOLEM => most / 2,
                PM_WOOD_GOLEM => most / 4,
                PM_LEATHER_GOLEM => most / 8,
                _ => 0,
            };
            damage = first.max(golem);
            let level = self.creature_type(Creature::Hero).level;
            if most > i32::from(level) {
                let loss = self.rng.below(most.min(damage + 1));
                self.hero.polymorph_max_hit_points -= loss;
                self.display.state.update_status = true;
            }
            let hero = &mut self.hero;
            hero.polymorph_hit_points =
                hero.polymorph_hit_points.min(hero.polymorph_max_hit_points);
            self.monsters_forget_resistance(M_SEEN_FIRE);
        } else {
            let least = self.hero.least_max_hit_points(1);
            let old_most = self.hero.max_hit_points;
            damage = self.rng.dice(2, 4);
            if old_most > least {
                self.hero.max_hit_points -= self.rng.below(old_most.min(damage + 1));
                self.display.state.update_status = true;
            }
            if self.hero.max_hit_points < least {
                self.hero
                    .set_max_hit_points(&mut self.display, old_most.min(least));
                if !self.hero.has_property(DRAIN_RES) {
                    self.lose_experience_level(None); // Never fatal.
                }
            }
            if self.hero.hit_points > self.hero.max_hit_points {
                self.hero.hit_points = self.hero.max_hit_points;
                self.display.state.update_status = true;
            }
            self.monsters_forget_resistance(M_SEEN_FIRE);
        }
        if damage == 0 {
            self.you("are uninjured.");
        } else {
            self.lose_hit_points(damage, TOWER_OF_FLAME); // Fire damage.
        }
        self.burn_away_slime();
        if self.burn_armor(Creature::Hero) || self.rng.below(3) != 0 {
            self.destroy_items(AD_FIRE, first);
            let head = self.hero_extras.inventory;
            self.ignite_items(head);
        }
        if box_.is_none() && self.burn_floor_objects(hero, sees, true) && !sees {
            self.you("smell paper burning.");
        }
        if self.level.is_ice(hero.x, hero.y) {
            self.melt_ice(hero, None);
        }
    }
}

impl Level {
    /// An old trap is used up; true if so.
    /// C: trap.c:trapeffect_arrow_trap()
    fn trap_is_empty(&self, rng: &mut GameRng, trap: usize) -> bool {
        let t = &self.traps[trap];
        t.once && t.seen && rng.below(15) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's into_vs_onto() in trap.c: one falls into pits, holes, webs,
    /// bear traps and the teleporting traps, and onto the rest.
    #[test]
    fn some_traps_are_entered_not_stepped_on() {
        for kind in [
            BEAR_TRAP,
            PIT,
            SPIKED_PIT,
            HOLE,
            TELEP_TRAP,
            LEVEL_TELEP,
            MAGIC_PORTAL,
            WEB,
        ] {
            assert!(enters_into(kind), "{kind}");
        }
        for kind in [
            NO_TRAP,
            ARROW_TRAP,
            SQKY_BOARD,
            LANDMINE,
            TRAPDOOR,
            ANTI_MAGIC,
            VIBRATING_SQUARE,
        ] {
            assert!(!enters_into(kind), "{kind}");
        }
    }
}

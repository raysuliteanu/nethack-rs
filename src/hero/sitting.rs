// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sit.c and mon.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Sitting down, on thrones above all, and laying eggs.
//!
//! C: sit.c

use crate::command::CommandResult;
use crate::dungeon::level::{Terrain, cell_index};
use crate::dungeon::trap::{
    HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_PIT, HOLD_WEB, is_hole,
};
use crate::end_of_game::Killer;
use crate::game::Game;
use crate::monster::body_parts::{EYE, FOOT, HEAD};
use crate::monster::genocide::Genocide;
use crate::monster::traits::Creature;
use crate::monster::trap_effects::VIASITTING;
use crate::object::names::grammar::plural;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// The species that the egg of a `mother` hatches into, always the common one
/// if `ordinary`.
/// C: mon.c:egg_type_from_parent()
fn egg_species_of_parent(
    rng: &mut nethack_data::rng::GameRng,
    mother: Species,
    ordinary: bool,
) -> Species {
    if ordinary || rng.below(77) != 0 {
        match mother {
            PM_QUEEN_BEE => return PM_KILLER_BEE,
            PM_WINGED_GARGOYLE => return PM_GARGOYLE,
            _ => {}
        }
    }
    mother
}

impl Game {
    /// All the hero's gold goes.
    /// C: sit.c:take_gold()
    pub(super) fn lose_all_gold(&mut self) {
        let mut lost = false;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.get(object).class == COIN_CLASS {
                lost = true;
                self.remove_worn_item(object);
                self.destroy_object(object);
            }
        }
        if lost {
            self.you("notice you have no gold!");
            self.display.state.update_status = true;
        } else {
            self.you_feel("a strange sensation.");
        }
    }

    /// The throne where the hero is, at (`x`, `y`), is gone.
    fn throne_disappears(&mut self, x: i16, y: i16) {
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("the throne is under the hero, on the map");
        cell.terrain = Terrain::Room;
        cell.door_flags = 0;
        self.map_background(x, y, false);
        self.update_location_forced(x, y);
    }

    /// C: sit.c:throne_sit_effect()
    fn throne_acts(&mut self) {
        let Coord { x, y } = self.hero.position;
        let special = self.topology.in_v_tower(self.hero.level);
        if self.rng.roll(6) > 4 {
            let mut effect = self.rng.roll(13);
            if self.options.wizard_mode {
                let answer = self.ask_line("Throne sit effect (1..13) [0=random]");
                if answer.starts_with('\x1b') {
                    self.print_message("Never mind.");
                    return; // Caller will still cause a move to elapse.
                }
                let which = nethack_data::support::util::leading_integer(&answer);
                if (1..=13).contains(&which) {
                    effect = which;
                }
            }
            if special {
                self.vlads_throne_acts(effect);
                return;
            }
            self.throne_has_effect(effect);
        } else if self.creature_type(Creature::Hero).is_prince()
            || self.hero.events.hand_of_elbereth != 0
        {
            self.you_feel("very comfortable here.");
        } else {
            self.you_feel("somehow out of place...");
        }
        if !special
            && self.rng.below(3) == 0
            && (!self.options.wizard_mode || self.ask_yes_or_no("Analyze throne?") == b'y')
        {
            // May have teleported.
            self.throne_disappears(x, y);
            let how = if self.display.vision.can_see_location(x, y) {
                "vanishes"
            } else {
                "has vanished"
            };
            self.print_message_the(&format!("throne {how} in a puff of logic."));
        }
    }

    /// A voice from the throne calls the hero, and says `words`.
    fn throne_speaks(&mut self, words: &str) {
        // Magical voice not affected by deafness.
        self.print_message("A voice echoes:");
        self.verbalize(words);
    }

    /// C: sit.c:throne_sit_effect()
    fn throne_has_effect(&mut self, effect: i32) {
        let Coord { x, y } = self.hero.position;
        match effect {
            1 => {
                let (attribute, loss) =
                    self.in_call_order(|g| g.rng.below(A_MAX as i32), |g| g.rng.range(4, 3));
                self.adjust_attribute(attribute as usize, -loss, 0);
                let damage = self.rng.roll(10);
                self.lose_hit_points(damage, "cursed throne");
            }
            2 => {
                let attribute = self.rng.below(A_MAX as i32) as usize;
                self.adjust_attribute(attribute, 1, 0);
            }
            3 => {
                let resists = self.hero.has_property(SHOCK_RES);
                let massive = if resists { "n" } else { " massive" };
                self.print_message(&format!(
                    "A{massive} electric shock shoots through your body!"
                ));
                let damage = self.rng.roll(if resists { 6 } else { 30 });
                self.lose_hit_points(damage, "electric chair");
                self.exercise(A_CON, false);
            }
            4 => {
                self.you_feel("much, much better!");
                let polymorphed = self.hero.is_polymorphed();
                let hero = &mut self.hero;
                if polymorphed {
                    if hero.polymorph_hit_points >= hero.polymorph_max_hit_points - 5 {
                        hero.polymorph_max_hit_points += 4;
                    }
                    hero.polymorph_hit_points = hero.polymorph_max_hit_points;
                }
                if hero.hit_points >= hero.max_hit_points - 5 {
                    hero.max_hit_points += 4;
                    hero.peak_hit_points = hero.peak_hit_points.max(hero.max_hit_points);
                }
                hero.hit_points = hero.max_hit_points;
                hero.creamed = 0;
                self.make_blinded(0, true);
                self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
                self.heal_legs(0);
                self.display.state.update_status = true;
            }
            5 => self.lose_all_gold(),
            6 => {
                if i32::from(self.hero.luck) + self.rng.below(5) < 0 {
                    self.you_feel("your luck is changing.");
                    self.hero.change_luck(1);
                } else {
                    self.make_wish();
                }
            }
            7 => {
                let count = self.rng.roll(10);
                let title = if self.flags.female { "Dame" } else { "Sire" };
                self.throne_speaks(&format!("Thine audience hath been summoned, {title}!"));
                for _ in 0..count {
                    let species = self.court_monster();
                    self.make_monster(species, Coord { x, y }, NO_MM_FLAGS);
                }
            }
            8 => {
                let title = if self.flags.female { "Dame" } else { "Sire" };
                self.throne_speaks(&format!("By thine Imperious order, {title}..."));
                self.genocide_species(Genocide::OnThrone);
            }
            9 => {
                self.throne_speaks("A curse upon thee for sitting upon this most holy throne!");
                if self.luck() > 0 {
                    let turns = self.rng.range(100, 250);
                    let turns = self.hero.timeout_plus(BLINDED, turns);
                    self.make_blinded(turns, true);
                    let loss = if self.luck() > 1 { self.rng.roll(2) } else { 1 };
                    self.hero.change_luck(-loss as i8);
                } else {
                    self.random_curse();
                }
            }
            10 => self.throne_gives_sight(),
            11 => {
                if self.luck() < 0 {
                    self.you_feel("threatened.");
                    self.aggravate();
                } else {
                    self.you_feel("a wrenching sensation.");
                    self.teleport_hero(None);
                }
            }
            12 => {
                self.you("are granted an insight!");
                if self.hero_extras.inventory.is_some() {
                    // Agrees with scrolls.
                    let limit = self.rng.below(5);
                    self.identify_pack(limit, false);
                }
            }
            _ => {
                self.your("mind turns into a pretzel!");
                let turns = self.rng.range(7, 16);
                let turns = self.hero.timeout_plus(CONFUSION, turns);
                self.make_confused(turns, false);
            }
        }
    }

    /// C: sit.c:throne_sit_effect()
    fn throne_gives_sight(&mut self) {
        const INTRINSIC: i64 = 0x0700_0000;
        if self.luck() < 0 || self.hero.properties[SEE_INVIS].intrinsic & INTRINSIC != 0 {
            if self.level.no_magic_mapping {
                self.print_message("A terrible drone fills your head!");
                let turns = self.rng.roll(30);
                let turns = self.hero.timeout_plus(CONFUSION, turns);
                self.make_confused(turns, false);
            } else {
                self.print_message("An image forms in your mind.");
                self.map_level();
            }
            return;
        }
        // Avoid "vision clears" if hero can't see.
        if !self.hero.blind() {
            self.your("vision becomes clear.");
        } else {
            let eye = self.hero.body_part(&self.catalog, EYE);
            match self.creature_type(Creature::Hero).eye_count() {
                // No eyes.
                0 => {
                    let head = self.hero.body_part(&self.catalog, HEAD);
                    self.you(&format!("have a very strange feeling in your {head}."));
                }
                // One eye (Cyclops, floating eye), or more.
                count => {
                    let eye = if count == 1 {
                        eye.to_owned()
                    } else {
                        plural(eye)
                    };
                    let tingle = crate::object::names::grammar::verb_tense(Some(&eye), "tingle");
                    self.your(&format!("{eye} {tingle}..."));
                }
            }
        }
        self.hero.properties[SEE_INVIS].intrinsic |= FROMOUTSIDE;
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
    }

    /// The throne in Vlad's Tower, which is worse.
    /// C: sit.c:special_throne_effect()
    fn vlads_throne_acts(&mut self, effect: i32) {
        let Coord { x, y } = self.hero.position;
        match effect {
            1..=4 => {
                self.make_wish();
                // Magical throne.
                self.throne_disappears(x, y);
                self.print_message_the("throne disintegrates, having spent its power.");
            }
            5 => {
                // Permanent level drain.
                self.print_message("Sitting on the throne was a terrible experience.");
                if !self.hero.has_property(DRAIN_RES) {
                    self.lose_experience_level(Some("a bad experience sitting on a throne"));
                    if self.hero.max_experience_level > self.hero.experience_level {
                        self.hero.max_experience_level -= 1;
                    }
                }
            }
            6 => {
                self.print_message("A greasy liquid sprays all over you!");
                for object in self.objects.object_chain(self.hero_extras.inventory) {
                    let o = self.objects.get_mut(object);
                    if o.class != COIN_CLASS {
                        o.greased = true;
                    }
                }
                let turns = self.rng.range(101, 100);
                self.make_glib(i64::from(turns));
                self.update_inventory();
            }
            7 => {
                // Lose an intrinsic.
                self.lose_random_intrinsic();
                self.print_message_the("throne somehow seems to be amused.");
            }
            8 => {
                // Level teleport to Vibrating Square level.
                if self.hero.special_items.amulet {
                    self.you_feel("extremely disoriented for a moment.");
                } else {
                    let hell = self.topology.named_levels["valley"].dungeon;
                    let level = crate::dungeon::LevelAddress {
                        dungeon: hell,
                        level: self.topology.dungeons[hell as usize].level_count - 1,
                    };
                    self.hero.schedule_level_change(
                        &mut self.context,
                        level,
                        0,
                        None,
                        Some("You feel extremely out of place."),
                    );
                }
            }
            9 => {
                // C misspells this (UB-053, bug-compatible with C).
                self.print_message_the("throne seeems to be calling for help!");
                for _ in 0..3 {
                    self.summon_kin(None);
                }
            }
            10 => {
                // Confused blessed remove curse effect.
                let confusion = self.hero.properties[CONFUSION].intrinsic;
                self.hero.properties[CONFUSION].intrinsic = 1;
                let book = self.objects.insert(crate::object::Object {
                    kind: SPE_REMOVE_CURSE,
                    class: SPBOOK_CLASS,
                    blessed: true,
                    ..Default::default()
                });
                self.scroll_effects(book);
                self.objects.remove(book);
                self.hero.properties[CONFUSION].intrinsic = confusion;
            }
            11 => {
                if self.creature_type(Creature::Hero).is_vampire() {
                    self.you_feel("unworthy.");
                } else {
                    self.print_message("This throne was not meant for those such as you!");
                    self.you_feel("a change coming over you.");
                    self.polymorph_hero(Default::default());
                }
            }
            12 => {
                // Acid damage.
                self.print_message("The throne is covered in acid!");
                let resists = self.hero.has_property(ACID_RES);
                let damage = self.rng.roll(if resists { 16 } else { 80 });
                self.lose_hit_points(damage, "acidic chair");
                self.exercise(A_CON, false);
            }
            _ => {
                // Ability shuffle.
                self.print_message("As you sit on the throne, your body and mind start to warp.");
                for attribute in 0..A_MAX {
                    let change = self.rng.below(5) - 2;
                    self.adjust_attribute(attribute, change, -1);
                }
            }
        }
    }

    /// The hero lays an egg, if they can.
    /// C: sit.c:lay_an_egg()
    fn lay_egg(&mut self) -> CommandResult {
        let nutrition = i32::from(self.catalog.object_types.types[EGG.index()].nutrition);
        let in_water = self.creature_type(Creature::Hero).eggs_in_water();
        if !self.flags.female {
            let who = if self.hero.hallucination() {
                "You may think you are a platypus, but a male still"
            } else {
                "Males"
            };
            self.print_message(&format!("{who} can't lay eggs!"));
            return CommandResult::OK;
        }
        if self.hero.nutrition < nutrition {
            self.you("don't have enough energy to lay an egg.");
            return CommandResult::OK;
        }
        if in_water {
            if !self.underwater() && !self.topology.is_water_plane(self.hero.level) {
                self.print_message("A splash tetra you are not.");
                return CommandResult::OK;
            }
            if self.hero.is_polymorphed()
                && matches!(self.hero.current_species, PM_GIANT_EEL | PM_ELECTRIC_EEL)
            {
                self.you("yearn for the Sargasso Sea.");
                return CommandResult::OK;
            }
        }
        let egg = self.make_object(EGG, false, false);
        let o = self.objects.get_mut(egg);
        o.special = 1;
        o.quantity = 1;
        let weight = self.objects.weight(&self.catalog, egg);
        self.objects.get_mut(egg).weight = weight as u32;
        // This sets hatch timers if appropriate.
        let species = egg_species_of_parent(&mut self.rng, self.hero.current_species, false);
        self.set_corpse_species(egg, i32::from(species.0));
        self.objects.get_mut(egg).known = true;
        self.observe_object(egg);
        let how = if in_water { "spawn" } else { "lay" };
        self.you(&format!("{how} an egg."));
        self.drop_free(egg, false);
        self.stack_object(egg);
        self.more_hungry(nutrition);
        CommandResult::TIME
    }

    /// The `#sit` command.
    /// C: sit.c:dosit()
    pub(crate) fn sit_command(&mut self) -> CommandResult {
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name(steed);
            self.you(&format!("are already sitting on {name}."));
            return CommandResult::OK;
        }
        let t = self.creature_type(Creature::Hero);
        let species = self.hero.current_species;
        if self.hero.undetected && t.is_hider() && species != PM_TRAPPER {
            // Trapper can stay hidden on floor.
            self.hero.undetected = false; // No longer on the ceiling.
        }
        let Coord { x, y } = self.hero.position;
        if !self.can_reach_floor(false) {
            if self.hero.swallowed {
                self.there("are no seats in here!");
            } else if self.hero.levitation() {
                self.you("tumble in place.");
            } else {
                self.you("are sitting on air.");
            }
            return CommandResult::OK;
        }
        if let Some(holder) = self.hero.stuck_to.filter(|_| !t.sticks()) {
            // Holding monster is next to hero rather than beneath, but hero is
            // in no condition to actually sit at has/her own spot.
            let name = self.monster_name_upper(holder);
            if self
                .monsters
                .monster_type_of(&self.catalog, holder)
                .humanoid()
            {
                let his = self.monster_his(holder);
                self.print_message(&format!("{name} won't offer {his} lap."));
            } else {
                self.print_message(&format!("{name} has no lap."));
            }
            return CommandResult::OK;
        }
        let terrain = self.level.terrain_at(x, y);
        let gremlin = self.hero.is_polymorphed() && species == PM_GREMLIN;
        if (self.is_pool(x, y) && !self.underwater())
            || (gremlin && (terrain == Terrain::Fountain || self.is_pool(x, y)))
        {
            // Water walking.
            self.sit_in_water();
            return CommandResult::TIME;
        }
        let trap = self.level.trap_at(self.hero.position);
        // Ensure we're not standing on the precipice.
        let on_edge = trap.is_some_and(|trap| {
            let t = &self.level.traps[trap];
            self.hero.teeters_at_pit(&self.level, trap) || (is_hole(i32::from(t.kind)) && t.seen)
        });
        if let Some(object) = self.level.objects_at[cell_index(x, y)].filter(|_| !on_edge) {
            self.sit_on_object(object);
        } else if trap.is_some()
            || (self.hero.trap_turns != 0 && self.hero.trap_type.0 >= HOLD_LAVA.0)
        {
            self.sit_in_trap(trap);
        } else if (self.underwater() || self.topology.is_water_plane(self.hero.level))
            && !t.eggs_in_water()
        {
            if self.topology.is_water_plane(self.hero.level) {
                self.there("are no cushions floating nearby.");
            } else {
                self.you("sit down on the muddy bottom.");
            }
        } else if self.is_pool(x, y) && !t.eggs_in_water() {
            self.sit_in_water();
        } else {
            return self.sit_on_terrain(terrain);
        }
        CommandResult::TIME
    }

    /// C: sit.c:dosit()
    fn sit_on_object(&mut self, object: crate::game::ObjectId) {
        let o = self.objects.get(object);
        let (kind, class, quantity, species) = (o.kind, o.class, o.quantity, o.corpse_species);
        let t = self.creature_type(Creature::Hero);
        if t.symbol == S_DRAGON && class == COIN_CLASS {
            let wealth = quantity + self.hero_extras.money_count(&self.objects);
            let meager = if wealth < i64::from(self.hero.experience_level) * 1000 {
                "meager "
            } else {
                ""
            };
            self.you(&format!("coil up around your {meager}hoard."));
            return;
        }
        if kind == TOWEL {
            self.print_message("It's probably not a good time for a picnic...");
            return;
        }
        let name = self.object_name(object);
        let name = self.catalog.the(&mut self.program, &name);
        let how = if t.slithy() {
            "coil up around"
        } else {
            "sit on"
        };
        self.you(&format!("{how} {name}."));
        if kind == CORPSE && self.catalog.monster_types[species as usize].amorphous() {
            self.print_message("It's squishy...");
        } else if kind == CREAM_PIE {
            if !self.hero.deaf() {
                self.print_message("Squelch!");
            }
            self.use_up_count(object, quantity);
        } else if !matches!(kind, LARGE_BOX | CHEST)
            && self.catalog.object_types.types[kind.index()].material != CLOTH
        {
            self.print_message("It's not very comfortable...");
        }
    }

    /// C: sit.c:dosit()
    fn sit_in_trap(&mut self, trap: Option<usize>) {
        if self.hero.trap_turns == 0 {
            let how = if self.flying() { "land" } else { "sit down" };
            self.you(&format!("{how}."));
            if let Some(trap) = trap {
                self.trigger_trap(trap, VIASITTING);
            }
            return;
        }
        self.exercise(A_WIS, false); // You're getting stuck longer.
        match self.hero.trap_type {
            HOLD_BEAR_TRAP => {
                let foot = self.hero.body_part(&self.catalog, FOOT);
                self.you_cant(&format!("sit down with your {foot} in the bear trap."));
                self.hero.trap_turns += 1;
            }
            HOLD_PIT => {
                let spiked =
                    trap.is_some_and(|t| i32::from(self.level.traps[t].kind) == SPIKED_PIT);
                if spiked {
                    self.you("sit down on a spike.  Ouch!");
                    let damage = if self.hero.has_property(HALF_PHDAM) {
                        self.rng.below(2)
                    } else {
                        1
                    };
                    self.lose_hit_points(damage, Killer::By("sitting on an iron spike"));
                    self.exercise(A_STR, false);
                } else {
                    self.you("sit down in the pit.");
                }
                self.hero.trap_turns += self.rng.below(5) as u32;
            }
            HOLD_WEB => {
                self.you("sit in the spider web and get entangled further!");
                self.hero.trap_turns += self.rng.range(10, 5) as u32;
            }
            HOLD_LAVA => {
                // Must have fire resistance or they'd be dead already.
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                self.you(&format!("sit in the {lava}!"));
                if self.hero.has_property(SLIMED) {
                    self.burn_away_slime();
                }
                self.hero.trap_turns += self.rng.roll(4) as u32;
                let damage = self.rng.dice(2, 10); // Lava damage.
                self.lose_hit_points(damage, Killer::By("sitting in lava"));
            }
            HOLD_IN_FLOOR | HOLD_BURIED_BALL => {
                self.you_cant("maneuver to sit!");
                self.hero.trap_turns += 1;
            }
            _ => {}
        }
    }

    /// C: sit.c:dosit()
    fn sit_in_water(&mut self) {
        let water = self
            .hero
            .hallucination_liquid(&self.program, &mut self.rng, "water");
        self.you(&format!("sit in the {water}."));
        let Coord { x, y } = self.hero.position;
        if self.hero.is_polymorphed() && self.hero.current_species == PM_GREMLIN {
            // Splitting--or failing to do so--protects gear from the water.
            if self.split_monster(Creature::Hero, None).is_some()
                && self.level.terrain_at(x, y) == Terrain::Fountain
            {
                self.dry_up_fountain(x, y, true);
            }
            return;
        }
        if self.rng.below(10) == 0
            && let Some(armor) = self.hero_extras.worn.body_armor
        {
            self.water_damage_called(armor, Some("armor"), true);
        }
        if self.rng.below(10) == 0
            && self
                .hero_extras.worn
                .boots
                .is_some_and(|boots| self.objects.get(boots).kind != WATER_WALKING_BOOTS)
            // C wets the body armor again here, not the boots (UB-054,
            // bug-compatible with C).
            && let Some(armor) = self.hero_extras.worn.body_armor
        {
            self.water_damage_called(armor, Some("armor"), true);
        }
    }

    /// C: sit.c:dosit()
    fn sit_on_terrain(&mut self, terrain: Terrain) -> CommandResult {
        let Coord { x, y } = self.hero.position;
        let t = self.creature_type(Creature::Hero);
        let sit_on = |g: &mut Self, what: &str| g.you(&format!("sit on the {what}."));
        match terrain {
            Terrain::Sink => {
                sit_on(self, "sink");
                let what = if t.humanoid() { "rump" } else { "underside" };
                self.your(&format!("{what} gets wet."));
            }
            Terrain::Altar => {
                sit_on(self, "altar");
                self.altar_wrath(x, y);
            }
            Terrain::Grave => sit_on(self, "grave"),
            Terrain::Stairs => sit_on(self, "stairs"),
            Terrain::Ladder => sit_on(self, "ladder"),
            _ if self.level.is_lava(x, y) => {
                // Must be WWalking.
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                sit_on(self, lava);
                self.burn_away_slime();
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                if t.likes_lava() {
                    self.print_message_the(&format!("{lava} feels warm."));
                    return CommandResult::TIME;
                }
                self.print_message_the(&format!("{lava} burns you!"));
                let dice = if self.hero.has_property(FIRE_RES) {
                    2
                } else {
                    10
                };
                let damage = self.rng.dice(dice, 10); // Lava damage.
                self.lose_hit_points(damage, Killer::By("sitting on lava"));
            }
            _ if self.level.is_ice(x, y) => {
                sit_on(self, "ice");
                if !self.hero.has_property(COLD_RES) {
                    self.print_message_the("ice feels cold.");
                }
            }
            Terrain::DrawbridgeDown => sit_on(self, "drawbridge"),
            Terrain::Throne => {
                sit_on(self, "opulent throne");
                self.throne_acts();
            }
            _ if t.lays_eggs() => return self.lay_egg(),
            _ => {
                let surface = self.surface(x, y);
                self.print_message(&format!("Having fun sitting on the {surface}?"));
            }
        }
        CommandResult::TIME
    }
}

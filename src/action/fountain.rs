// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from fountain.c and do.c. The Git history
// records each change and its date.
//
// Copyright Scott R. Turner, srt@ucla, 10/27/86
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Drinking from fountains and sinks, dipping things into them, and
//! fountains drying up.
//!
//! C: fountain.c

use crate::combat::theft::some_gold;
use crate::command::enlightenment::LookedAt;
use crate::dungeon::level::Level;
use crate::dungeon::level::Terrain;
use crate::end_of_game::Killer;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::monster::body_parts::{ARM, FACE, HAND, HEAD};
use crate::monster::movement::NO_TRAP_FLAGS;
use crate::monster::traits::Creature;
use crate::object::erosion::ErosionOutcome;
use crate::object::names::grammar::make_plural;
use crate::object::names::grammar::plural;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// In a fountain's flags: there is nothing more to find in it.
/// C: F_LOOTED
const LOOTED: u8 = 1;
/// In a fountain's flags: the watch has warned the hero.
/// C: F_WARNED
pub(super) const WARNED: u8 = 2;
/// In a sink's flags: its ring has been found.
/// C: S_LRING
const SINK_RING_FOUND: u8 = 4;

/// What the hero dips into a fountain or sink.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Dipped {
    /// C: &pseudoobj[pseudo_hands]
    Hands,
    Object(ObjectId),
}

impl Game {
    /// The fountain at (`x`, `y`) may dry up, through the doing of the hero
    /// or of a monster.
    /// C: fountain.c:dryup()
    pub(crate) fn dry_up_fountain(&mut self, x: i16, y: i16, by_hero: bool) {
        let at = Coord { x, y };
        if self.level.terrain_at(x, y) != Terrain::Fountain {
            return;
        }
        let warned = |g: &Self| {
            g.level
                .cell(at)
                .expect("terrain_at() found a fountain there, so it is on the map")
                .door_flags
                & WARNED
                != 0
        };
        if self.rng.below(3) != 0 && !warned(self) {
            return;
        }
        if by_hero && self.level.in_town(at) && !warned(self) {
            self.level
                .cell_mut(at)
                .expect("terrain_at() found a fountain there, so it is on the map")
                .door_flags |= WARNED;
            // Warn about future fountain use.
            let told = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .any(|m| !self.monsters.get(m).is_dead() && self.watchman_warns_of_fountain(m));
            // You can see or hear this effect.
            if !told {
                self.print_message_the("flow reduces to a trickle.");
            }
            return;
        }
        if by_hero && self.options.wizard_mode && self.ask_yes_or_no("Dry up fountain?") == b'n' {
            return;
        }
        if self.display.vision.can_see_location(x, y) {
            let glyph = self.glyph_at(x, y);
            let cloud = crate::display::glyph_is_map_symbol(glyph)
                && crate::display::glyph_map_symbol(glyph) == nethack_data::tables::ids::S_cloud;
            if !cloud {
                self.print_message_the("fountain dries up!");
            }
        }
        // Replace the fountain with ordinary floor.
        self.set_terrain_if_allowed(x, y, Terrain::Room as i8);
        let cell = self
            .level
            .cell_mut(at)
            .expect("terrain_at() found a fountain there, so it is on the map");
        cell.door_flags = 0;
        cell.horizontal = false; // It is no longer blessed.
        // The location is seen if the hero/monster is invisible or felt if the
        // hero is blind.
        self.update_location(x, y);
        if by_hero && self.level.in_town(at) {
            self.anger_guards(false);
        }
    }

    /// `monster` warns the hero, if it is a watchman who can.
    /// C: fountain.c:watchman_warn_fountain()
    fn watchman_warns_of_fountain(&mut self, monster: MonsterId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        if !t.is_watch()
            || !self.display.vision.could_see(m.position.x, m.position.y)
            || !m.peaceful
        {
            return false;
        }
        let name = self.a_monster_name_upper(monster);
        if !self.hero.deaf() {
            self.print_message(&format!("{name} yells:"));
            self.verbalize("Hey, stop using that fountain!");
            return true;
        }
        let his = self.monster_his(monster);
        let how = if t.has_no_limbs() {
            let head = self
                .monsters
                .monster_body_part(&self.catalog, monster, HEAD);
            format!("shakes {his} {head}")
        } else {
            let arm = self.monsters.monster_body_part(&self.catalog, monster, ARM);
            let arms = String::from_utf8_lossy(&make_plural(arm.as_bytes())).into_owned();
            format!("waves {his} {arms}")
        };
        self.print_message(&format!("{name} earnestly {how}!"));
        true
    }

    /// The hero floats too high above the `what` to reach it.
    /// C: fountain.c:floating_above()
    pub(super) fn report_floating_above(&mut self, what: &str) {
        let hero = self.hero.position;
        if self.hero.trap_turns != 0
            && matches!(
                self.hero.trap_type,
                crate::dungeon::trap::TT_INFLOOR | crate::dungeon::trap::TT_LAVA
            )
        {
            // When stuck in floor (not possible at fountain or sink location,
            // so must be attempting to move down stairs), surface could be the
            // one below.
            let surface = self.surface(hero.x, hero.y);
            self.you(&format!("are trapped in the {surface}."));
            return;
        }
        self.you(&format!("are floating high above the {what}."));
    }

    /// Where a new `monster` is, a trap may go off.
    fn newcomer_meets_trap(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        if self.level.trap_at(m.position).is_some() {
            self.trigger_monster_trap(monster, NO_TRAP_FLAGS);
        }
    }

    /// C: fountain.c:dowatersnakes()
    fn water_snakes_appear(&mut self) {
        let count = self.rng.range(5, 2);
        if self.catalog.species_is_gone(PM_WATER_MOCCASIN) {
            self.print_message_the("fountain bubbles furiously for a moment, then calms.");
            return;
        }
        if self.hero.blind() {
            self.you_hear("something hissing!");
        } else {
            let what = if self.hero.hallucination() {
                plural(
                    &self
                        .program
                        .random_monster_name(&self.catalog, &mut self.rng),
                )
            } else {
                "snakes".to_owned()
            };
            self.print_message(&format!("An endless stream of {what} pours forth!"));
        }
        let hero = self.hero.position;
        for _ in 0..count {
            if let Some(snake) = self.make_monster(Some(PM_WATER_MOCCASIN), hero, MM_NOMSG) {
                self.newcomer_meets_trap(snake);
            }
        }
    }

    /// C: fountain.c:dowaterdemon()
    fn water_demon_appears(&mut self) {
        if self.catalog.species_is_gone(PM_WATER_DEMON) {
            self.print_message_the("fountain bubbles furiously for a moment, then calms.");
            return;
        }
        let hero = self.hero.position;
        let Some(demon) = self.make_monster(Some(PM_WATER_DEMON), hero, MM_NOMSG) else {
            return;
        };
        if self.hero.blind() {
            self.you_feel("the presence of evil.");
        } else {
            let name = self.a_monster_name(demon);
            self.you(&format!("unleash {name}!"));
        }
        // Give those on low levels a (slightly) better chance of survival.
        if self.rng.roll(100) > 80 + self.hero.level_difficulty(&self.topology) {
            let (his, he) = self.in_call_order(|g| g.monster_his(demon), |g| g.monster_he(demon));
            self.print_message(&format!(
                "Grateful for {his} release, {he} grants you a wish!"
            ));
            // Give a wish and discard the monster.
            self.monster_grants_wish(demon);
        } else {
            self.newcomer_meets_trap(demon);
        }
    }

    /// C: fountain.c:dowaternymph()
    fn water_nymph_appears(&mut self) {
        let hero = self.hero.position;
        let nymph = if self.catalog.species_is_gone(PM_WATER_NYMPH) {
            None
        } else {
            self.make_monster(Some(PM_WATER_NYMPH), hero, MM_NOMSG)
        };
        if let Some(nymph) = nymph {
            if self.hero.blind() {
                self.you_hear("a seductive voice.");
            } else {
                let name = self.a_monster_name(nymph);
                self.you(&format!("attract {name}!"));
            }
            self.monsters.get_mut(nymph).sleeping = false;
            self.newcomer_meets_trap(nymph);
        } else if self.hero.blind() {
            self.you_hear("a loud pop.");
        } else {
            self.print_message("A large bubble rises to the surface and pops.");
        }
    }

    /// Water gushes forth along the level from the fountain where the hero is,
    /// who is `drinking` from it or not.
    /// C: fountain.c:dogushforth()
    pub(super) fn fountain_gushes(&mut self, drinking: bool) {
        let hero = self.hero.position;
        let mut pools = 0;
        self.do_clear_area(hero.x, hero.y, 7, false, |game, x, y| {
            game.water_gushes_to(x, y, &mut pools);
        });
        if pools == 0 {
            if drinking {
                self.your("thirst is quenched.");
            } else {
                self.print_message("Water sprays all over you.");
            }
        }
    }

    /// C: fountain.c:gush()
    fn water_gushes_to(&mut self, x: i16, y: i16, pools: &mut i32) {
        let hero = self.hero.position;
        if (x + y) % 2 != 0
            || self.hero.is_at(x, y)
            || self
                .rng
                .below(1 + nethack_data::support::util::chebyshev_distance(hero, Coord { x, y }))
                != 0
            || self.level.terrain_at(x, y) != Terrain::Room
            || self.level.object_kind_at(&self.objects, BOULDER, x, y)
            || self.level.adjacent_to_door(x, y)
        {
            return;
        }
        let at = Coord { x, y };
        if let Some(trap) = self.level.trap_at(at)
            && !self.remove_floor_trap(trap)
        {
            return;
        }
        if *pools == 0 {
            self.print_message("Water gushes forth from the overflowing fountain!");
        }
        *pools += 1;
        // Put a pool at x, y.
        self.set_terrain_if_allowed(x, y, Terrain::Pool as i8);
        self.level
            .cell_mut(at)
            .expect("do_clear_area() visits only spots on the map")
            .door_flags = 0;
        // No kelp!
        self.level.delete_engraving_at(x, y);
        let pile = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        self.water_damage_chain(pile, true);
        if let Some(monster) = self.level.monster_at_position(x, y) {
            self.monster_in_liquid(monster);
        } else {
            self.update_location(x, y);
        }
    }

    /// C: fountain.c:dofindgem()
    fn find_fountain_gem(&mut self) {
        if self.hero.blind() {
            self.you_feel("a gem here!");
        } else {
            self.you("spot a gem in the sparkling waters!");
        }
        let hero = self.hero.position;
        let kind = self.catalog.random_type_in_range(
            &mut self.rng,
            DILITHIUM_CRYSTAL,
            ObjectTypeId(LUCKSTONE.0 - 1),
        );
        self.make_object_at(kind, hero.x, hero.y, false, false);
        *self.level.furniture_flags_mut(&self.hero) |= LOOTED;
        self.update_location(hero.x, hero.y);
        self.exercise(A_WIS, true); // A discovery!
    }

    /// The hero drinks from the fountain where they are.
    /// C: fountain.c:drinkfountain()
    pub(super) fn drink_from_fountain(&mut self) {
        // What happens when you drink from a fountain?
        let hero = self.hero.position;
        let magic = self
            .level
            .cell(hero)
            .expect("the hero's place is on the map")
            .horizontal;
        let fate = self.rng.roll(30);
        if self.hero.levitation() {
            self.report_floating_above("fountain");
            return;
        }
        if magic && self.hero.luck >= 0 && fate >= 10 {
            self.blessed_fountain_helps();
            return;
        }
        let water = |g: &mut Self| g.hero.hallucination_liquid(&g.program, &mut g.rng, "water");
        match fate {
            ..10 => {
                self.print_message_the("cool draught refreshes you.");
                self.hero.nutrition += self.rng.roll(10); // Don't choke on water.
                self.update_hunger_state(false);
                if magic {
                    return;
                }
            }
            19 => {
                self.you_feel("self-knowledgeable...");
                self.show_messages();
                self.show_enlightenment(false, true, LookedAt::Playing);
                self.exercise(A_WIS, true);
                self.print_message_the("feeling subsides.");
            }
            20 => {
                self.print_message_the("water is foul!  You gag and vomit.");
                let hunger = self.rng.range(20, 11);
                self.more_hungry(hunger);
                self.vomit();
            }
            21 => {
                self.print_message_the("water is contaminated!");
                if self.resists_poison(Creature::Hero) {
                    let fruit = self.catalog.fruit_name(&self.context, false);
                    self.print_message(&format!(
                        "Perhaps it is runoff from the nearby {fruit} farm."
                    ));
                    let damage = self.rng.roll(4);
                    self.lose_hit_points(damage, "unrefrigerated sip of juice");
                } else {
                    let (loss, damage) =
                        self.in_call_order(|g| g.rng.range(4, 3), |g| g.rng.roll(10));
                    let killer = crate::end_of_game::Killer::By("contaminated water");
                    self.poison_strength_damage(loss, damage, killer);
                    self.exercise(A_CON, false);
                }
            }
            22 => self.water_snakes_appear(),
            23 => self.water_demon_appears(),
            24 => self.fountain_curses_items(),
            25 => {
                if !self.hero.blind() {
                    self.you_see("an image of someone stalking you.");
                    self.print_message("But it disappears.");
                } else if self.hero.invisible() {
                    self.you("feel transparent.");
                } else {
                    self.you("feel very self-conscious.");
                    self.print_message("Then it passes.");
                }
                self.hero.properties[SEE_INVIS].intrinsic |= FROMOUTSIDE;
                self.update_location(hero.x, hero.y);
                self.exercise(A_WIS, true);
            }
            26 => {
                if self.detect_monsters_on_level(None, 0) {
                    let water = water(self);
                    self.print_message_the(&format!("{water} tastes like nothing."));
                }
                self.exercise(A_WIS, true);
            }
            27 if self.level.furniture_flags(&self.hero) & LOOTED == 0 => self.find_fountain_gem(),
            27 | 28 => self.water_nymph_appears(),
            29 => {
                let water = water(self);
                self.print_message(&format!("This {water} gives you bad breath!"));
                for monster in self.monsters.monster_chain(self.level.monsters) {
                    if !self.monsters.get(monster).is_dead() {
                        self.monster_flees(monster, 0, false, false);
                    }
                }
            }
            30 => self.fountain_gushes(true),
            _ => {
                let water = water(self);
                self.print_message(&format!("This tepid {water} is tasteless."));
            }
        }
        let hero = self.hero.position;
        self.dry_up_fountain(hero.x, hero.y, true);
    }

    /// Shows the messages so far before going on.
    pub(crate) fn show_messages(&mut self) {
        let messages = self.interface.windows.message;
        self.window.display_window(messages, false);
    }

    /// C: fountain.c:drinkfountain()
    fn blessed_fountain_helps(&mut self) {
        let little_luck = self.hero.luck < 4;
        self.print_message("Wow!  This makes you feel great!");
        // Blessed restore ability.
        for i in 0..A_MAX {
            let limit = self.hero.attribute_max.values[i];
            if self.hero.attributes.values[i] < limit {
                self.hero.attributes.values[i] = limit;
                self.display.state.update_status = true;
            }
        }
        // Gain ability, blessed if "natural" luck is high.
        let mut i = self.rng.below(A_MAX as i32) as usize;
        for _ in 0..A_MAX {
            if self.adjust_attribute(i, 1, if little_luck { -1 } else { 0 }) && little_luck {
                break;
            }
            i = (i + 1) % A_MAX;
        }
        self.show_messages();
        self.print_message("A wisp of vapor escapes the fountain...");
        self.exercise(A_WIS, true);
        let hero = self.hero.position;
        self.level
            .cell_mut(hero)
            .expect("the hero's place is on the map")
            .horizontal = false;
    }

    /// C: fountain.c:drinkfountain()
    fn fountain_curses_items(&mut self) {
        self.print_message("This water's no good!");
        let hunger = self.rng.range(20, 11);
        self.more_hungry(hunger);
        self.exercise(A_CON, false);
        // This is more severe than rndcurse().
        let mut changed = false;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get(object);
            if o.class != COIN_CLASS && !o.cursed && self.rng.below(5) == 0 {
                self.curse(object);
                changed = true;
            }
        }
        if changed {
            self.update_inventory();
        }
    }

    /// The hero dips `what` into the fountain where they are.
    /// C: fountain.c:dipfountain()
    pub(super) fn dip_into_fountain(&mut self, what: Dipped) {
        if self.hero.levitation() {
            self.report_floating_above("fountain");
            return;
        }
        let object = match what {
            Dipped::Hands => None,
            Dipped::Object(object) => Some(object),
        };
        if let Some(sword) = object.filter(|&o| self.lady_of_the_lake_notices(o)) {
            self.lady_of_the_lake_acts(sword);
            return;
        }
        let outcome = match object {
            Some(object) if Some(object) != self.hero_extras.worn.gloves => {
                self.water_damage(object, true)
            }
            _ => self.wash_hands(),
        };
        if outcome == ErosionOutcome::Destroyed
            || (outcome != ErosionOutcome::Nothing && self.rng.below(2) == 0)
        {
            return; // No further effect.
        }
        let hero = self.hero.position;
        match self.rng.roll(30) {
            16 => {
                let curses = object.filter(|&o| {
                    let o = self.objects.get(o);
                    o.class != COIN_CLASS && !o.cursed
                });
                if let Some(object) = curses {
                    self.curse(object);
                }
            }
            17..=20 => {
                if let Some(object) = object.filter(|&o| self.objects.get(o).cursed) {
                    if !self.hero.blind() {
                        let water =
                            self.hero
                                .hallucination_liquid(&self.program, &mut self.rng, "water");
                        self.print_message_the(&format!("{water} glows for a moment."));
                    }
                    self.uncurse(object);
                } else {
                    self.print_message("A feeling of loss comes over you.");
                }
            }
            21 => self.water_demon_appears(),
            22 => self.water_nymph_appears(),
            23 => self.water_snakes_appear(),
            24 if self.level.furniture_flags(&self.hero) & LOOTED == 0 => self.find_fountain_gem(),
            24 | 25 => self.fountain_gushes(false),
            26 => {
                let arm = self.hero.body_part(&self.catalog, ARM);
                self.print_message(&format!("A strange tingling runs up your {arm}."));
            }
            27 => self.you_feel("a sudden chill."),
            28 => {
                self.print_message("An urge to take a bath overwhelms you.");
                self.lose_gold_in_fountain();
            }
            29 => {
                if self.level.furniture_flags(&self.hero) & LOOTED == 0 {
                    *self.level.furniture_flags_mut(&self.hero) |= LOOTED;
                    let level = self.hero.level;
                    let count = self.topology.dungeon(level).level_count;
                    let below = i32::from(count - level.level) + 1;
                    let amount = self.rng.roll(below * 2) + 5;
                    self.make_gold(i64::from(amount), hero.x, hero.y);
                    if !self.hero.blind() {
                        let water =
                            self.hero
                                .hallucination_liquid(&self.program, &mut self.rng, "water");
                        self.print_message(&format!(
                            "Far below you, you see coins glistening in the {water}."
                        ));
                    }
                    self.exercise(A_WIS, true);
                    self.update_location(hero.x, hero.y);
                }
            }
            _ => {
                if outcome == ErosionOutcome::Nothing {
                    self.print_message("Nothing seems to happen.");
                }
            }
        }
        self.update_inventory();
        let hero = self.hero.position;
        self.dry_up_fountain(hero.x, hero.y, true);
    }

    /// Whether dipping `object` brings the Lady of the Lake.
    /// C: fountain.c:dipfountain()
    fn lady_of_the_lake_notices(&mut self, object: ObjectId) -> bool {
        let knight = self.hero_extras.role.species == PM_KNIGHT;
        if self.objects.get(object).kind != LONG_SWORD
            || self.hero.experience_level < 5
            || self.rng.below(if knight { 6 } else { 30 }) != 0
        {
            return false;
        }
        let o = self.objects.get(object);
        // Once upon a time it was possible to poly N daggers into N swords.
        if o.quantity != 1 || o.artifact != 0 {
            return false;
        }
        let name = crate::object::artifact::artifact_name(
            &self.catalog.artifacts.list,
            i32::from(ART_EXCALIBUR.0),
        );
        !self.catalog.exist_artifact(LONG_SWORD, name)
    }

    /// The Lady of the Lake blesses `sword`, or curses it.
    /// C: fountain.c:dipfountain()
    fn lady_of_the_lake_acts(&mut self, sword: ObjectId) {
        if self.hero.alignment.kind != 1 {
            // Ha! Trying to cheat her.
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.print_message(&format!(
                "A freezing mist rises from the {water} and envelopes the sword."
            ));
            self.print_message_the("fountain disappears!");
            self.curse(sword);
            if self.objects.get(sword).special > -6 && self.rng.below(3) == 0 {
                self.objects.get_mut(sword).special -= 1;
            }
            self.objects.get_mut(sword).erosion_proof = false;
            self.exercise(A_WIS, false);
            let name = crate::object::artifact::artifact_name(
                &self.catalog.artifacts.list,
                i32::from(ART_EXCALIBUR.0),
            );
            let him = if self.flags.female { "her" } else { "him" };
            let text =
                format!("was denied {name}!  The Lady of the Lake has deemed {him} unworthy");
            self.live_log(crate::command::chronicle::LOG_ARTIFACT, &text);
        } else {
            // The lady of the lake acts! - Eric Backus. Be *REAL* nice.
            self.print_message("From the murky depths, a hand reaches up to bless the sword.");
            self.print_message("As the hand retreats, the fountain disappears!");
            let name = crate::object::artifact::artifact_name(
                &self.catalog.artifacts.list,
                i32::from(ART_EXCALIBUR.0),
            );
            let sword = self.name_object(sword, name, ONAME_VIA_DIP | ONAME_KNOW_ARTI);
            self.catalog.discover_artifact(ART_EXCALIBUR);
            self.bless(sword);
            let o = self.objects.get_mut(sword);
            o.erosion = 0;
            o.corrosion = 0;
            o.erosion_proof = true;
            self.exercise(A_WIS, true);
            let text = format!("was given {name} by the Lady of the Lake");
            self.live_log(crate::command::chronicle::LOG_ARTIFACT, &text);
        }
        self.update_inventory();
        let hero = self.hero.position;
        self.set_terrain_if_allowed(hero.x, hero.y, Terrain::Room as i8);
        *self.level.furniture_flags_mut(&self.hero) = 0;
        self.update_location(hero.x, hero.y);
        if self.level.in_town(hero) {
            self.anger_guards(false);
        }
    }

    /// C: fountain.c:dipfountain()
    fn lose_gold_in_fountain(&mut self) {
        let money = self.hero_extras.money_count(&self.objects);
        if money <= 10 {
            return;
        }
        let mut lost = some_gold(&mut self.rng, money) / 10;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if lost <= 0 {
                break;
            }
            let o = self.objects.get(object);
            if o.class != COIN_CLASS {
                continue;
            }
            let worth = i64::from(self.catalog.object_types.types[o.kind.index()].cost);
            let coins = ((lost + worth - 1) / worth).min(o.quantity);
            lost -= coins * worth;
            let o = self.objects.get_mut(object);
            o.quantity -= coins;
            if o.quantity == 0 {
                self.destroy_object(object);
            }
        }
        self.you("lost some of your gold in the fountain!");
        *self.level.furniture_flags_mut(&self.hero) &= !LOOTED;
        self.exercise(A_WIS, false);
    }

    /// The hero washes their hands, or gloves, in water.
    /// C: fountain.c:wash_hands()
    pub(super) fn wash_hands(&mut self) -> ErosionOutcome {
        let hands = plural(self.hero.body_part(&self.catalog, HAND));
        let was_slippery = self.hero.glib();
        let gloved = if self.hero_extras.worn.gloves.is_some() {
            "gloved "
        } else {
            ""
        };
        let water = self
            .hero
            .hallucination_liquid(&self.program, &mut self.rng, "water");
        self.you(&format!("wash your {gloved}{hands} in the {water}."));
        if was_slippery {
            self.make_glib(0);
            let what = self.fingers_or_gloves(true);
            self.your(&format!("{what} are no longer slippery."));
        }
        // Not what ER_GREASED was intended for, but suits our purpose.
        let outcome = match self.hero_extras.worn.gloves {
            Some(gloves) => self.water_damage(gloves, true),
            None => ErosionOutcome::Nothing,
        };
        if was_slippery && outcome == ErosionOutcome::Nothing {
            ErosionOutcome::Greased
        } else {
            outcome
        }
    }

    /// The sink at `at` breaks and becomes a fountain.
    /// C: fountain.c:breaksink()
    pub(super) fn break_sink(&mut self, at: Coord) {
        let Coord { x, y } = at;
        if self.display.vision.can_see_location(x, y) || self.hero.is_at(x, y) {
            self.print_message_the("pipes break!  Water spurts out!");
        }
        self.set_terrain_if_allowed(x, y, Terrain::Fountain as i8);
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("break_sink() is given a sink, which is on the map");
        cell.horizontal = false;
        cell.door_flags = LOOTED;
        self.update_location(x, y);
    }

    /// The hero drinks from the sink where they are.
    /// C: fountain.c:drinksink()
    pub(super) fn drink_from_sink(&mut self) {
        if self.hero.levitation() {
            self.report_floating_above("sink");
            return;
        }
        let hero = self.hero.position;
        let water = |g: &mut Self| g.hero.hallucination_liquid(&g.program, &mut g.rng, "water");
        let fate = self.rng.below(20);
        match fate {
            0..=2 => {
                let how = ["very cold", "very warm", "scalding hot"][fate as usize];
                let water = water(self);
                self.you(&format!("take a sip of {how} {water}."));
                if fate == 2 {
                    if self.hero.has_property(FIRE_RES) {
                        self.print_message("It seems quite tasty.");
                        self.monsters_notice_resistance(M_SEEN_FIRE);
                    } else {
                        let damage = self.rng.roll(6);
                        self.lose_hit_points(damage, Killer::By("sipping boiling water"));
                        self.monsters_forget_resistance(M_SEEN_FIRE);
                    }
                }
            }
            3 => {
                if self.catalog.species_is_gone(PM_SEWER_RAT) {
                    self.print_message_the("sink seems quite dirty.");
                } else if let Some(rat) = self.make_monster(Some(PM_SEWER_RAT), hero, MM_NOMSG) {
                    let what = if self.hero.blind() || !self.can_spot_monster(rat) {
                        "something squirmy".to_owned()
                    } else {
                        self.a_monster_name(rat)
                    };
                    self.print_message(&format!("Eek!  There's {what} in the sink!"));
                }
            }
            4 => self.drink_potion_from_sink(),
            5 => {
                if self.level.furniture_flags(&self.hero) & SINK_RING_FOUND == 0 {
                    self.you("find a ring in the sink!");
                    self.make_random_object_at(RING_CLASS, hero.x, hero.y, true);
                    *self.level.furniture_flags_mut(&self.hero) |= SINK_RING_FOUND;
                    self.exercise(A_WIS, true);
                    self.update_location(hero.x, hero.y);
                } else {
                    let water = water(self);
                    self.print_message(&format!("Some dirty {water} backs up in the drain."));
                }
            }
            6 => self.break_sink(hero),
            7 => {
                let water = water(self);
                self.print_message_the(&format!("{water} moves as though of its own will!"));
                if self.catalog.species_is_gone(PM_WATER_ELEMENTAL)
                    || self
                        .make_monster(Some(PM_WATER_ELEMENTAL), hero, MM_NOMSG)
                        .is_none()
                {
                    self.print_message("But it quiets down.");
                }
            }
            8 => {
                let water = water(self);
                self.print_message(&format!("Yuk, this {water} tastes awful."));
                self.more_experienced(1, 0);
                self.check_new_experience_level();
            }
            9 => {
                self.print_message("Gaggg... this tastes like sewage!  You vomit.");
                let most = 30 - i32::from(self.current_attribute(A_CON));
                let hunger = self.rng.range(most, 11);
                self.more_hungry(hunger);
                self.vomit();
            }
            10 => {
                let water = water(self);
                self.print_message(&format!("This {water} contains toxic wastes!"));
                if !self.hero.unchanging() {
                    self.you("undergo a freakish metamorphosis!");
                    self.polymorph_hero(Default::default());
                }
            }
            11 => self.you_hear("clanking from the pipes..."),
            12 => self.you_hear("snatches of song from among the sewers..."),
            13 => {
                self.print_message("Ew, what a stench!");
                self.create_gas_cloud(hero.x, hero.y, 1, 4);
            }
            19 if self.hero.hallucination() => {
                self.print_message("From the murky drain, a hand reaches up... --oops--");
            }
            _ => {
                let (how, water) = self.in_call_order(
                    |g| {
                        if g.rng.below(3) == 0 {
                            "hot"
                        } else if g.rng.below(2) != 0 {
                            "cold"
                        } else {
                            "warm"
                        }
                    },
                    water,
                );
                self.you(&format!("take a sip of {how} {water}."));
            }
        }
    }

    /// C: fountain.c:drinksink()
    fn drink_potion_from_sink(&mut self) {
        let potion = loop {
            let potion = self.make_random_object(POTION_CLASS, false);
            if self.objects.get(potion).kind != POT_WATER {
                break potion;
            }
            // Reject water and try again.
            self.delete_object(potion, None);
        };
        let o = self.objects.get_mut(potion);
        o.cursed = false;
        o.blessed = false;
        let kind = o.kind;
        let color = if self.hero.blind() {
            "odd"
        } else {
            let color = self.catalog.object_types.description(kind.index());
            self.hero.hallucination_color(&mut self.rng, color)
        };
        self.print_message(&format!("Some {color} liquid flows from the faucet."));
        if !self.hero.blind() && !self.hero.hallucination() {
            self.observe_object(potion);
        }
        let o = self.objects.get_mut(potion);
        o.quantity += 1; // Avoid panic upon using it up.
        o.corpse_species = 1; // C `fromsink`, for docall().
        self.drink_potion(potion);
        self.delete_object(potion, None);
    }

    /// The hero dips `what` into the sink where they are.
    /// C: fountain.c:dipsink()
    pub(super) fn dip_into_sink(&mut self, what: Dipped) {
        let hero = self.hero.position;
        let ring_there = self.level.furniture_flags(&self.hero) & SINK_RING_FOUND == 0;
        let object = match what {
            Dipped::Object(object) if Some(object) != self.hero_extras.worn.gloves => Some(object),
            _ => None,
        };
        if self.rng.below(if ring_there { 25 } else { 15 }) == 0 {
            // Can't rely on using sink for unlimited scroll blanking; however,
            // since sink will be converted into a fountain, hero can dip again.
            self.break_sink(hero);
            if self.hero.glib() && object.is_none() {
                let what = self.fingers_or_gloves(true);
                self.your(&format!("{what} are still slippery."));
            }
            return;
        }
        let Some(object) = object else {
            self.wash_hands();
            return;
        };
        if self.objects.get(object).class != POTION_CLASS {
            let name = self.object_name(object);
            let name = self.catalog.the(&mut self.program, &name);
            self.you(&format!("hold {name} under the tap."));
            if self.water_damage(object, true) == ErosionOutcome::Nothing {
                self.print_message("Nothing seems to happen.");
            }
            return;
        }
        // At this point the object must be a potion.
        let one = if self.objects.get(object).quantity > 1 {
            "one of "
        } else {
            ""
        };
        let name = self.object_name(object);
        let name = self.catalog.the(&mut self.program, &name);
        self.you(&format!("pour {one}{name} down the drain."));
        let mut names_it = true;
        match self.objects.get(object).kind {
            POT_POLYMORPH => self.polymorph_sink(),
            POT_OIL if !self.hero.blind() => {
                self.print_message("It leaves an oily film on the basin.");
            }
            // Acts like a drain cleaner product.
            POT_ACID if !self.hero.blind() => self.print_message_the("drain seems less clogged."),
            POT_ACID if !self.hero.deaf() => self.you_hear("a sucking sound."),
            POT_LEVITATION => self.sink_backs_up(hero),
            POT_OBJECT_DETECTION if ring_there => {
                self.you("sense a ring lost down the drain.");
            }
            POT_OIL
            | POT_ACID
            | POT_OBJECT_DETECTION
            | POT_GAIN_LEVEL
            | POT_GAIN_ENERGY
            | POT_MONSTER_DETECTION
            | POT_FRUIT_JUICE
            | POT_WATER => {
                self.print_message("Nothing seems to happen.");
                names_it = false;
            }
            _ => {
                self.print_message("A wisp of vapor rises up...");
                // Breathing it names it as appropriate.
                let t = self.creature_type(Creature::Hero);
                if !t.breathless() || t.has_eyes() {
                    self.potion_vapors(object);
                }
                names_it = false;
            }
        }
        if names_it && self.objects.get(object).description_known {
            self.try_call(object);
        }
        self.use_up(object);
    }

    /// The sink at `at` backs up, or has been kicked hard enough to.
    /// C: fountain.c:sink_backs_up()
    pub(super) fn sink_backs_up(&mut self, at: Coord) {
        let Coord { x, y } = at;
        let what = if !self.hero.blind() {
            "Muddy waste pops up from the drain".to_owned()
        } else if !self.hero.deaf() {
            "You hear a sloshing sound".to_owned()
        } else {
            let face = self.hero.body_part(&self.catalog, FACE);
            format!("Something splashes you in the {face}")
        };
        let sound = if self.hero.deaf() { "" } else { "Flupp!  " };
        self.print_message(&format!("{sound}{what}."));
        if self.level.door_flags_at(x, y) & SINK_RING_FOUND != 0 {
            return;
        }
        // Once per sink.
        if !self.hero.blind() {
            self.you_see("a ring shining in its midst.");
        }
        self.make_random_object_at(RING_CLASS, x, y, true);
        self.update_location(x, y);
        self.exercise(A_DEX, true);
        self.exercise(A_WIS, true); // A discovery!
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("sink_backs_up() is given a sink, which is on the map");
        cell.door_flags |= SINK_RING_FOUND;
    }

    /// Magic turns the sink where the hero is into something else.
    /// C: do.c:polymorph_sink()
    fn polymorph_sink(&mut self) {
        let Coord { x, y } = self.hero.position;
        if self.level.terrain_at(x, y) != Terrain::Sink {
            return;
        }
        let looted = self.level.furniture_flags(&self.hero) != 0;
        *self.level.furniture_flags_mut(&self.hero) = 0;
        let symbol = match self.rng.below(4) {
            0 => {
                self.set_terrain_if_allowed(x, y, Terrain::Fountain as i8);
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("the hero's place is on the map");
                cell.horizontal = false;
                if looted {
                    cell.door_flags |= LOOTED;
                }
                S_fountain
            }
            1 => {
                self.set_terrain_if_allowed(x, y, Terrain::Throne as i8);
                if looted {
                    *self.level.furniture_flags_mut(&self.hero) = LOOTED;
                }
                S_throne
            }
            2 => {
                self.set_terrain_if_allowed(x, y, Terrain::Altar as i8);
                // -1 chaotic, 0 neutral or +1 lawful.
                let alignment = self.rng.below(3) - 1;
                let unaligned = self.topology.in_hell(self.hero.level) && self.rng.below(3) != 0;
                *self.level.furniture_flags_mut(&self.hero) = if unaligned {
                    0
                } else {
                    crate::lua::des::alignment_to_mask(alignment as i8) as u8
                };
                S_altar
            }
            _ => {
                self.set_terrain_if_allowed(x, y, Terrain::Room as i8);
                self.make_grave_at(Coord { x, y }, None);
                if self.level.terrain_at(x, y) == Terrain::Grave {
                    S_grave
                } else {
                    S_room
                }
            }
        };
        // Give message even if blind; we know we're not levitating, so can
        // feel the outcome.
        if self.level.terrain_at(x, y) == Terrain::Room {
            self.print_message_the("sink vanishes.");
        } else {
            let what = nethack_data::tables::DEFSYMS[symbol as usize]
                .explanation
                .unwrap_or_default();
            let what = crate::object::names::grammar::an(what);
            self.print_message_the(&format!("sink transforms into {what}!"));
        }
        self.update_location(x, y);
    }

    /// Magic moves the sink where the hero is elsewhere: whether it found a
    /// place.
    /// C: do.c:teleport_sink()
    fn teleport_sink(&mut self) -> bool {
        use crate::dungeon::level::{COLNO, ROWNO};
        let hero = self.hero.position;
        for _ in 0..200 {
            let x = 1 + self.rng.roll(COLNO as i32 - 3) as i16;
            let y = 1 + self.rng.below(ROWNO as i32 - 2) as i16;
            let at = Coord { x, y };
            if self.level.terrain_at(x, y) != Terrain::Room
                || self.level.trap_at(at).is_some()
                || self.level.engraving_at(x, y).is_some()
                || (self.display.vision.can_see_location(x, y) && self.hero.distance_to(x, y) <= 9)
            {
                continue;
            }
            let looted = self.level.furniture_flags(&self.hero);
            // Remove old sink.
            self.set_terrain_if_allowed(hero.x, hero.y, Terrain::Room as i8);
            *self.level.furniture_flags_mut(&self.hero) = 0;
            self.update_location(hero.x, hero.y);
            // Create sink at new position.
            self.set_terrain_if_allowed(x, y, Terrain::Sink as i8);
            self.level
                .cell_mut(at)
                .expect("terrain_at() found floor there, so it is on the map")
                .door_flags = u8::from(looted != 0);
            self.update_location(x, y);
            return true;
        }
        false
    }

    /// The hero drops ring `ring` down the sink where they are.
    /// C: do.c:dosinkring()
    pub(super) fn drop_ring_down_sink(&mut self, ring: ObjectId) {
        let name = self.full_object_name(ring);
        self.you(&format!("drop {name} down the drain."));
        // Block free identification via interrupt.
        self.objects.get_mut(ring).in_use = true;
        let o = self.objects.get(ring);
        let (kind, negative) = (o.kind, o.special < 0);
        if matches!(kind, RIN_SEARCHING | RIN_SLOW_DIGESTION) {
            if kind == RIN_SEARCHING {
                let name = self.your_object_name(ring);
                self.you(&format!(
                    "thought {name} got lost in the sink, but there it is!"
                ));
            } else {
                self.print_message_the("ring is regurgitated!");
            }
            self.objects.get_mut(ring).in_use = false;
            self.drop_carried(ring);
            self.try_call(ring);
            return;
        }
        let (mut tells, sink_gone) = self.sink_shows_ring_effect(kind, negative);
        if !self.hero.blind() && !tells {
            // Effects that need eyes.
            tells = true;
            self.sink_shows_ring_by_sight(kind, negative);
        }
        if tells {
            self.try_call(ring);
        } else if !sink_gone {
            self.you_hear("the ring bouncing down the drainpipe.");
        }
        if self.rng.below(20) == 0 && !sink_gone {
            let name = self.full_object_name(ring);
            self.print_message_the(&format!("sink backs up, leaving {name}."));
            self.objects.get_mut(ring).in_use = false;
            self.drop_carried(ring);
        } else if self.rng.below(5) == 0 {
            self.remove_from_inventory(ring);
            let hero = self.hero.position;
            let o = self.objects.get_mut(ring);
            o.in_use = false;
            o.position.x = hero.x;
            o.position.y = hero.y;
            self.objects.add_to_buried(&mut self.level, ring);
        } else {
            self.use_up(ring);
        }
    }

    /// What a ring of `kind` does in a sink that can be noticed without eyes:
    /// whether that tells something, and whether the sink goes.
    /// C: do.c:dosinkring()
    fn sink_shows_ring_effect(&mut self, kind: ObjectTypeId, negative: bool) -> (bool, bool) {
        let flow = |g: &mut Self, what: &str| {
            let water = g.hero.hallucination_liquid(&g.program, &mut g.rng, "water");
            g.print_message_the(&format!("{water} flow {what}."));
        };
        match kind {
            RIN_LEVITATION => self.print_message_the("sink quivers upward for a moment."),
            RIN_POISON_RESISTANCE => {
                let fruit = plural(&self.catalog.fruit_name(&self.context, false));
                self.you(&format!("smell rotten {fruit}."));
            }
            RIN_AGGRAVATE_MONSTER => {
                let what = if self.hero.hallucination() {
                    plural(
                        &self
                            .program
                            .random_monster_name(&self.catalog, &mut self.rng),
                    )
                } else {
                    "flies".to_owned()
                };
                self.print_message(&format!("Several {what} buzz angrily around the sink."));
            }
            RIN_SHOCK_RESISTANCE => {
                self.print_message("Static electricity surrounds the sink.");
            }
            RIN_CONFLICT => self.you_hear("loud noises coming from the drain."),
            RIN_SUSTAIN_ABILITY => flow(self, "seems fixed"),
            RIN_GAIN_STRENGTH => flow(
                self,
                if negative {
                    "seems weaker now"
                } else {
                    "seems stronger now"
                },
            ),
            RIN_GAIN_CONSTITUTION => flow(
                self,
                if negative {
                    "seems lesser now"
                } else {
                    "seems greater now"
                },
            ),
            RIN_INCREASE_ACCURACY => flow(
                self,
                if negative {
                    "misses the drain"
                } else {
                    "hits the drain"
                },
            ),
            RIN_INCREASE_DAMAGE => {
                let how = if negative { "smaller" } else { "greater" };
                self.print_message_the(&format!("water's force seems {how} now."));
            }
            RIN_HUNGER => {
                let mut tells = false;
                let hero = self.hero.position;
                let pile = self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
                for object in self.objects.next_here_chain(pile) {
                    if Some(object) == self.hero_extras.worn.ball
                        || Some(object) == self.hero_extras.worn.chain
                        || self
                            .objects
                            .object_resists(&self.catalog, &mut self.rng, object, 1, 99)
                    {
                        continue;
                    }
                    if !self.hero.blind() {
                        let (name, vanish) = self.in_call_order(
                            |g| g.full_object_name(object),
                            |g| g.objects.object_tense(&g.catalog, object, "vanish"),
                        );
                        self.print_message(&format!("Suddenly, {name} {vanish} from the sink!"));
                        tells = true;
                    }
                    self.destroy_object(object);
                }
                return (tells, false);
            }
            // Not the same as aggravate monster; besides, it's obvious.
            MEAT_RING => self.print_message("Several flies buzz around the sink."),
            RIN_TELEPORTATION => {
                let sink_gone = self.teleport_sink();
                let how = if sink_gone { "" } else { "momentarily " };
                self.print_message_the(&format!("sink {how}vanishes."));
                return (false, sink_gone);
            }
            RIN_POLYMORPH => {
                self.polymorph_sink();
                // For ordinary floor, same message as for teleportation is
                // given.
                let hero = self.hero.position;
                return (self.level.terrain_at(hero.x, hero.y) != Terrain::Room, true);
            }
            _ => return (false, false),
        }
        (true, false)
    }

    /// C: do.c:dosinkring()
    fn sink_shows_ring_by_sight(&mut self, kind: ObjectTypeId, negative: bool) {
        let glows = |g: &mut Self, color: &'static str| {
            let color = g.hero.hallucination_color(&mut g.rng, Some(color));
            g.print_message_the(&format!("sink glows {color} for a moment."));
        };
        match kind {
            RIN_ADORNMENT => self.print_message_the("faucets flash brightly for a moment."),
            RIN_REGENERATION => self.print_message_the("sink looks as good as new."),
            RIN_INVISIBILITY => self.you("don't see anything happen to the sink."),
            RIN_FREE_ACTION => self.you_see("the ring slide right down the drain!"),
            RIN_SEE_INVISIBLE => {
                let what = if self.hero.hallucination() {
                    "oxygen molecules"
                } else {
                    "air"
                };
                self.you_see(&format!("some {what} in the sink."));
            }
            RIN_STEALTH => {
                self.print_message_the("sink seems to blend into the floor for a moment.");
            }
            RIN_FIRE_RESISTANCE | RIN_COLD_RESISTANCE => {
                let how = if kind == RIN_FIRE_RESISTANCE {
                    "hot"
                } else {
                    "cold"
                };
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.print_message_the(&format!(
                    "{how} {water} faucet flashes brightly for a moment."
                ));
            }
            RIN_PROTECTION_FROM_SHAPE_CHAN => {
                self.print_message_the("sink looks nothing like a fountain.");
            }
            RIN_PROTECTION => glows(self, if negative { "black" } else { "silver" }),
            RIN_WARNING => glows(self, "white"),
            RIN_TELEPORT_CONTROL => {
                self.print_message_the("sink looks like it is being beamed aboard somewhere.");
            }
            RIN_POLYMORPH_CONTROL => {
                self.print_message_the("sink momentarily looks like a regularly erupting geyser.")
            }
            _ => {}
        }
    }
}

impl Level {
    /// The flags of the furniture where the hero is.
    fn furniture_flags(&self, hero: &Hero) -> u8 {
        let hero = hero.position;
        self.door_flags_at(hero.x, hero.y)
    }

    fn furniture_flags_mut(&mut self, hero: &Hero) -> &mut u8 {
        let hero = hero.position;
        &mut self
            .cell_mut(hero)
            .expect("the hero's place is on the map")
            .door_flags
    }
}

impl Hero {
    /// Whether the hero's confusion or the like has `turns` left, plus more.
    pub(crate) fn timeout_plus(&self, property: u8, turns: i32) -> i64 {
        (self.properties[property].intrinsic & TIMEOUT) + i64::from(turns)
    }
}

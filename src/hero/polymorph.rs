// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from polyself.c, were.c, mon.c, mondata.c,
// hack.c, attrib.c, makemon.c, role.c, do_wear.c, mhitu.c and zap.c. The Git
// history records each change and its date.
//
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985-1999.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The hero's changes of form.
//!
//! - [`Game::polymorph_hero`] becomes a monster, or fails to and becomes a
//!   new person ([`Game::become_new_person`]).
//! - [`Game::return_to_own_form`] ends it.
//! - [`Game::become_monster`] is the change itself.
//!
//! The hero's light source, if any, uses `LightId::Hero`.
//!
//! C: polyself.c
//! C: were.c
//! C: mon.c
//! C: mondata.c

use crate::action::wear::ArmorSlot;
use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::combat::monster_attacks_monster::attack_protection;
use crate::display::light::{LS_MONSTER, LightId};
use crate::dungeon::trap::{
    HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_PIT, HOLD_WEB,
};
use crate::end_of_game::{Death, Killer};
use crate::game::HeroExtras;
use crate::game::{Catalog, Context, Game, Hero, MonsterId, ObjectId};
use crate::monster::body_parts::NECK;
use crate::monster::death::XKILL_NOMSG;
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::artifact_powers::DropUntouchable;
use crate::object::names::formatting::the_unique_monster;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::{an, make_plural, verb_tense};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

const NO_LONGER_RESISTANT: &str = "No longer petrify-resistant, you";

/// How the hero polymorphs.
/// C: POLY_NOFLAGS
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PolymorphOptions {
    /// The player chooses.
    /// C: POLY_CONTROLLED
    pub(crate) controlled: bool,
    /// Into what the hero's kind can: a vampire's shapes.
    /// C: POLY_MONSTER
    pub(crate) monster: bool,
    /// Back into a vampire.
    /// C: POLY_REVERT
    pub(crate) revert: bool,
    /// Dragon armor, lycanthropy and vampirism come before the choice.
    /// C: POLY_LOW_CTRL
    pub(crate) low_control: bool,
}

/// What is to be done once the form has been settled.
enum Settled {
    /// Nothing more.
    Cancelled,
    /// The form did change, or it at least was tried.
    Changed,
    /// Become a monster of this type, or something random for `NON_PM`.
    Form(Species),
}

/// `x / y`, rounded to the nearest.
/// C: hack.c:rounddiv()
fn rounded_division(x: i64, y: i32) -> i32 {
    if y == 0 {
        crate::end_of_game::game_panic("division by zero in rounddiv");
    }
    let sign = if (x < 0) != (y < 0) { -1 } else { 1 };
    let (x, y) = (x.unsigned_abs(), u64::from(y.unsigned_abs()));
    let rounded = x / y + u64::from(2 * (x % y) >= y);
    sign * rounded as i32
}

/// The dragon that dragon armor of type `kind` is from.
/// C: polyself.c:armor_to_dragon()
pub(crate) fn armor_to_dragon(kind: ObjectTypeId) -> Species {
    match kind {
        GRAY_DRAGON_SCALE_MAIL | GRAY_DRAGON_SCALES => PM_GRAY_DRAGON,
        SILVER_DRAGON_SCALE_MAIL | SILVER_DRAGON_SCALES => PM_SILVER_DRAGON,
        GOLD_DRAGON_SCALE_MAIL | GOLD_DRAGON_SCALES => PM_GOLD_DRAGON,
        RED_DRAGON_SCALE_MAIL | RED_DRAGON_SCALES => PM_RED_DRAGON,
        ORANGE_DRAGON_SCALE_MAIL | ORANGE_DRAGON_SCALES => PM_ORANGE_DRAGON,
        WHITE_DRAGON_SCALE_MAIL | WHITE_DRAGON_SCALES => PM_WHITE_DRAGON,
        BLACK_DRAGON_SCALE_MAIL | BLACK_DRAGON_SCALES => PM_BLACK_DRAGON,
        BLUE_DRAGON_SCALE_MAIL | BLUE_DRAGON_SCALES => PM_BLUE_DRAGON,
        GREEN_DRAGON_SCALE_MAIL | GREEN_DRAGON_SCALES => PM_GREEN_DRAGON,
        YELLOW_DRAGON_SCALE_MAIL | YELLOW_DRAGON_SCALES => PM_YELLOW_DRAGON,
        _ => NON_PM,
    }
}

impl Game {
    fn hero_type(&self) -> nethack_data::tables::MonsterType {
        self.creature_type(Creature::Hero)
    }

    /// Strangling stops or starts (`on`) for a hero whose new form can or
    /// can't be strangled.
    /// C: polyself.c:check_strangling()
    fn check_strangling(&mut self, on: bool) {
        let strangled = self.hero.properties[STRANGLED].intrinsic != 0;
        if on {
            // Polymorphing from one vulnerable form into another causes the
            // counter to be reset.
            let Some(amulet) = self
                .hero_extras
                .worn
                .amulet
                .filter(|&a| self.objects.get(a).kind == AMULET_OF_STRANGULATION)
            else {
                return;
            };
            if !self.can_be_strangled(Creature::Hero) {
                return;
            }
            self.hero.properties[STRANGLED].intrinsic = 6;
            self.display.state.update_status = true;
            let name = self.simple_object_names(amulet);
            let how = if strangled {
                "still constricts"
            } else {
                "begins constricting"
            };
            let neck = self.hero.body_part(&self.catalog, NECK);
            self.your(&format!("{name} {how} your {neck}!"));
            self.make_known(AMULET_OF_STRANGULATION);
        } else if strangled && !self.can_be_strangled(Creature::Hero) {
            self.hero.properties[STRANGLED].intrinsic = 0;
            self.display.state.update_status = true;
            self.you("are no longer being strangled.");
        }
    }

    /// The hero is a person again, which `message` says.
    /// C: polyself.c:polyman()
    fn become_person(&mut self, message: &str) {
        let sticking =
            self.hero_type().sticks() && self.hero.stuck_to.is_some() && !self.hero.swallowed;
        let was_mimicking = self.hero.appearance_type != 0;
        let was_blind = self.hero.blind();
        let saw_invisible = self.hero.see_invisible();
        let old_light = self.hero_type().emits_light();
        if self.hero.is_polymorphed() {
            // Restore old attributes.
            self.hero.attributes = self.hero.own_attributes;
            self.hero.attribute_max = self.hero.own_attribute_max;
            self.hero.current_species = self.hero.original_species;
            self.flags.female = self.hero.own_female;
        }
        self.set_hero_as_monster();
        self.update_form_light(old_light);
        self.hero.polymorph_hit_points = 0;
        self.hero.polymorph_max_hit_points = 0;
        self.hero.polymorph_turns_left = 0;
        self.skin_turns_to_armor(false);
        self.hero.undetected = false;
        if sticking {
            self.release_held_monster();
        }
        self.find_armor_class();
        if was_mimicking {
            if self.context.multi_turn < 0 {
                self.end_multi_turn(Some(""));
            }
            self.hero.appearance_type = 0;
            self.hero.appearance = 0;
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.update_location(x, y);
        self.urgent_message(message);
        // Whether player foolishly genocided self while polymorphed.
        if self.hero_extras.is_genocided(&self.catalog) {
            let killer = self.context.delayed_killer_of(POLYMORPH);
            self.context.free_killer(POLYMORPH);
            let name = killer
                .map(|k| k.name)
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "self-genocide".to_owned());
            self.hero_dies(Death::Genocided, Killer::By(&name));
        }
        if self.hero.see_invisible() != saw_invisible {
            self.set_mimic_blocking();
        }
        self.finish_change_of_form(was_blind);
        self.check_strangling(true);
        if !self.hero.levitation()
            && self.hero.stuck_to.is_none()
            && (self.is_pool(x, y) || self.level.is_lava(x, y))
        {
            self.spot_effects(true);
        }
        self.see_monsters();
    }

    /// What any change of form does to the hero in a pit or with no eyes.
    fn finish_change_of_form(&mut self, was_blind: bool) {
        if self.hero.two_weapon && !self.hero_type().could_two_weapon() {
            self.stop_two_weapon();
        }
        self.restart_pit_escape();
        self.eyes_grow_back(was_blind);
    }

    /// Time to escape resets.
    fn restart_pit_escape(&mut self) {
        if self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_PIT {
            let turns = self.rng.range(6, 2) as u32;
            self.set_hero_trapped(turns, HOLD_PIT);
        }
    }

    /// Reverting from eyeless.
    fn eyes_grow_back(&mut self, was_blind: bool) {
        if was_blind && !self.hero.blind() {
            self.hero.set_intrinsic_timeout(BLINDED, 1);
            self.make_blinded(0, true); // Remove blindness.
        }
    }

    /// How it feels when the hero's own kind is no more.
    /// C: polyself.c:udeadinside()
    pub(crate) fn dead_inside(&self) -> &'static str {
        // Saying "you feel dead inside" is silly for something undead.
        let t = self.hero_type();
        if !t.nonliving() {
            "dead" // Living, including demons.
        } else if t.is_golem() || t.symbol == S_VORTEX {
            "empty"
        } else {
            "condemned" // Undead plus manes.
        }
    }

    /// The hero becomes a new person, perhaps of another level and sex.
    /// C: polyself.c:newman()
    /// C: attrib.c:redist_attr()
    fn become_new_person(&mut self, may_change_sex: bool) {
        let old_gender = self.hero_form_gender();
        let old_level = self.hero.experience_level;
        let mut new_level = old_level + self.rng.range(5, -2);
        if !(1..=127).contains(&new_level) {
            // Level went below 0? The old level is still intact.
            self.new_form_is_unhealthy();
            return;
        }
        new_level = new_level.min(MAXULEV as i32);
        // If your level goes down, your peak level goes down by the same
        // amount so that you can't simply use blessed full healing to undo the
        // decrease.
        if new_level < old_level {
            self.hero.max_experience_level -= old_level - new_level;
        }
        self.hero.max_experience_level = self.hero.max_experience_level.max(new_level);
        self.hero.experience_level = new_level;
        if may_change_sex && self.rng.below(10) == 0 {
            self.change_sex();
        }
        self.adjust_abilities(old_level, new_level);
        // Random experience points for the new experience level.
        self.hero.experience = self.hero.random_experience(&mut self.rng, false);

        // Set up new attribute points (particularly Con).
        for i in 0..6 {
            // Polymorphing doesn't change your mind.
            if i == A_INT || i == A_WIS {
                continue;
            }
            let before = i32::from(self.hero.attribute_max.values[i]);
            let change = self.rng.below(5) - 2;
            let after = (before + change)
                .min(self.attribute_maximum(i))
                .max(self.hero_extras.attribute_minimum(i));
            self.hero.attribute_max.values[i] = after as i8;
            let value = i32::from(self.hero.attributes.values[i]) * after / before;
            self.hero.attributes.values[i] = value.max(self.hero_extras.attribute_minimum(i)) as i8;
        }

        // New hit points: remove what levels gave from any extra accumulated,
        // keep most of the extra, and add what new levels give.
        let gained = |increases: &[i16]| -> i32 {
            increases[..old_level as usize]
                .iter()
                .map(|&n| i32::from(n))
                .sum()
        };
        let extra = self.hero.max_hit_points - gained(&self.hero.hit_point_increases);
        let percent = i64::from(self.rng.range(4, 8));
        let mut most = rounded_division(i64::from(extra) * percent, 10);
        for level in 0..new_level {
            self.hero.experience_level = level;
            most += self.new_hit_points();
        }
        self.hero.experience_level = new_level;
        most = most.max(new_level); // Min of 1 HP per level.
        // Retain same proportion for current HP.
        self.hero.hit_points = rounded_division(
            i64::from(self.hero.hit_points) * i64::from(most),
            self.hero.max_hit_points,
        );
        self.hero.set_own_max_hit_points(&mut self.display, most);

        // Do the same for spell power.
        let extra = self.hero.max_energy - gained(&self.hero.energy_increases);
        let percent = i64::from(self.rng.range(4, 8));
        let mut most = rounded_division(i64::from(extra) * percent, 10);
        for level in 0..new_level {
            self.hero.experience_level = level;
            most += self.new_energy();
        }
        self.hero.experience_level = new_level;
        most = most.max(new_level);
        self.hero.energy = rounded_division(
            i64::from(self.hero.energy) * i64::from(most),
            self.hero.max_energy.max(1),
        );
        self.hero.max_energy = most;

        self.hero.nutrition = self.rng.range(500, 500);
        if self.hero.properties[SICK].intrinsic != 0 {
            self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
        }
        if self.hero.properties[STONED].intrinsic != 0 {
            self.make_stoned(0, None, None);
        }
        if self.hero.hit_points <= 0 {
            if self.hero.has_property(POLYMORPH_CONTROL) {
                self.hero.hit_points = 1; // Even when stunned or unaware.
            } else {
                self.new_form_is_unhealthy();
                return;
            }
        }
        self.update_hunger_state(false);
        // Use saved gender we're about to revert to, not current.
        let female = if self.hero.is_polymorphed() {
            self.hero.own_female
        } else {
            self.flags.female
        };
        let names = self.hero_extras.race.individual;
        let form = names
            .female
            .filter(|_| female)
            .or(names.male)
            .or(self.hero_extras.race.noun)
            .expect("every race has a noun");
        self.become_person(&format!("You feel like a new {form}!"));
        if new_level != old_level {
            let text = format!("became experience level {new_level} as a new {form}");
            self.live_log(crate::command::chronicle::LOG_MINOR_ACHIEVEMENT, &text);
        } else {
            let gender = self.hero_form_gender();
            self.log_new_form(true, old_gender, gender);
        }
        if self.hero.properties[SLIMED].intrinsic != 0 {
            self.your("body transforms, but there is still slime on you.");
            self.make_slimed(10, None);
        }
        self.display.state.update_status = true;
        self.see_monsters();
        self.encumbrance_message();
        self.retouch_equipment(DropUntouchable::Weapons);
        if self.hero_extras.worn.gloves.is_none() {
            self.self_touch_as(NO_LONGER_RESISTANT);
        }
    }

    /// C: polyself.c:newman()
    fn new_form_is_unhealthy(&mut self) {
        self.urgent_message("Your new form doesn't seem healthy enough to survive.");
        self.hero_dies(Death::Died, Killer::An("unsuccessful polymorph"));
        // Must have been life-saved to get here.
        self.update_hunger_state(false);
        self.encumbrance_message();
    }

    /// The hero polymorphs.
    /// C: polyself.c:polyself()
    pub(crate) fn polymorph_hero(&mut self, options: PolymorphOptions) {
        let draconian = self
            .hero_extras
            .worn
            .body_armor
            .is_some_and(|a| armor_to_dragon(self.objects.get(a).kind) != NON_PM);
        let is_were = self.hero.lycanthropy >= LOW_PM;
        let is_vampire =
            self.hero_type().is_vampire() || self.hero.is_shifted_vampire(&self.catalog);
        if self.hero.unchanging() {
            self.you("fail to transform!");
            return;
        }
        // Being stunned or unaware doesn't negate this aspect of control.
        if !self.hero.has_property(POLYMORPH_CONTROL)
            && !options.controlled
            && !draconian
            && !is_were
            && !is_vampire
            && self.rng.below(20) > i32::from(self.current_attribute(A_CON))
        {
            self.you("shudder for a moment.");
            let damage = self.rng.roll(30);
            self.lose_hit_points(damage, Killer::An("system shock"));
            self.exercise(A_CON, false);
            return;
        }
        let settled = self.settle_form(options, draconian, is_were, is_vampire);
        if let Settled::Form(species) = settled {
            self.take_form(species, options.controlled);
        }
    }

    /// Makes the hero's light source match the form that
    /// [`Game::set_hero_as_monster`] has just installed; `old_light` is what
    /// the form being replaced emits. Every change of form calls this at
    /// once, so that the form's light and the light source always agree.
    /// C: polyself.c:uasmon_light()
    fn update_form_light(&mut self, old_light: i32) {
        let new_light = self.hero_type().emits_light();
        if old_light != new_light {
            if old_light != 0 {
                self.delete_light_source(LS_MONSTER, LightId::Hero);
            }
            if new_light != 0 {
                // A radius of 1 is undetectable.
                let radius = new_light.max(2);
                let (x, y) = (self.hero.position.x, self.hero.position.y);
                self.level_extras.new_light_source(
                    &mut self.display,
                    x,
                    y,
                    radius as i16,
                    LS_MONSTER,
                    LightId::Hero,
                );
            }
        }
    }

    /// The hero becomes a `species`, or something random for `NON_PM`, if it
    /// works.
    /// C: polyself.c:polyself()
    fn take_form(&mut self, species: Species, controlled: bool) {
        let mut species = species;
        if species < LOW_PM {
            for _ in 0..200 {
                // Randomly pick an "ordinary" monster.
                species = Species(
                    self.rng
                        .range(i32::from(SPECIAL_PM.0 - LOW_PM.0), i32::from(LOW_PM.0))
                        as i16,
                );
                let t = &self.catalog.monster_types[species.index()];
                if t.can_polymorph_into() && !t.is_placeholder() {
                    break;
                }
            }
        }
        // This fails either if everything is genocided, or if we deliberately
        // chose something illegal to force becoming a new person.
        let t = self.catalog.monster_types[species.index()];
        if !t.can_polymorph_into()
            || (!controlled && self.rng.below(5) == 0)
            || t.your_race(self.hero_extras.race.self_mask)
        {
            self.become_new_person(true);
        } else {
            self.become_monster_perhaps_changing_sex(species, true);
        }
    }

    /// Chooses the form that the hero takes, or makes one of the special
    /// changes.
    /// C: polyself.c:polyself()
    fn settle_form(
        &mut self,
        options: PolymorphOptions,
        draconian: bool,
        is_were: bool,
        is_vampire: bool,
    ) -> Settled {
        let mut species = NON_PM;
        let mut controllable = self.hero.controls_polymorph(&self.context);
        let mut as_monster = options.monster;
        if options.revert {
            species = self.hero.shapeshifter_species;
            as_monster = true;
            controllable = false;
        }
        let controlled = options.controlled
            && !(options.low_control && (draconian || as_monster || is_vampire || is_were));
        if as_monster && is_vampire {
            return self.take_vampire_form(species, controllable);
        }
        if controllable || controlled {
            let mut tries = 5;
            while tries > 0 {
                let answer = self.ask_line("Become what kind of monster? [type the name]");
                let answer = String::from_utf8_lossy(
                    &nethack_data::support::util::collapse_spaces(answer.as_bytes()),
                )
                .into_owned();
                species = NON_PM;
                if answer.starts_with('\x1b') && controlled {
                    self.print_message("Never mind.");
                    return Settled::Cancelled;
                }
                // Cancelling resorts to random.
                if answer.starts_with('\x1b') || answer == "*" || answer == "random" {
                    tries = -1; // Without the message.
                    break;
                }
                match self.named_form(&answer, &mut tries, draconian, is_were) {
                    Ok(Some(settled)) => return settled,
                    Ok(None) => tries -= 1,
                    Err(chosen) => {
                        species = chosen;
                        break;
                    }
                }
            }
            if tries == 0 {
                self.print_message("That's enough tries!");
            }
            // Allow skin merging, even when polymorph is controlled.
            let armor = self.hero_extras.worn.body_armor;
            if draconian
                && (tries <= 0
                    || armor.is_some_and(|a| armor_to_dragon(self.objects.get(a).kind) == species))
            {
                return self.merge_with_armor();
            }
            if is_vampire
                && (tries <= 0
                    || matches!(species, PM_WOLF | PM_FOG_CLOUD)
                    || self.catalog.monster_types[species.index()].is_bat())
            {
                return self.take_vampire_form(species, controllable);
            }
            return Settled::Form(species);
        }
        if draconian {
            self.merge_with_armor()
        } else if is_were {
            self.take_beast_form(species)
        } else if is_vampire {
            self.take_vampire_form(species, controllable)
        } else {
            Settled::Form(species)
        }
    }

    /// What the form that the player asked for by `name` comes to: something
    /// special, nothing (ask again), or `Err` with a suitable type.
    /// C: polyself.c:polyself()
    fn named_form(
        &mut self,
        name: &str,
        tries: &mut i32,
        draconian: bool,
        is_were: bool,
    ) -> Result<Option<Settled>, Species> {
        let mut species = crate::monster::monster_type::name_to_monster(name, None);
        let mut class = None;
        loop {
            if class.is_some() || species < LOW_PM {
                let (found, exact) = self.catalog.name_to_monster_class(name);
                class = found;
                species = exact;
                if let Some(class) = class
                    && species == NON_PM
                {
                    let armor = self.hero_extras.worn.body_armor.filter(|_| draconian);
                    species = match armor {
                        Some(armor) if class == S_DRAGON => {
                            armor_to_dragon(self.objects.get(armor).kind)
                        }
                        _ => self.random_form_of_class(class),
                    };
                }
            } else {
                // Placeholder monsters are for corpses; pick a suitable
                // substitute.
                let t = &self.catalog.monster_types[species.index()];
                if t.is_placeholder()
                    && !t.your_race(self.hero_extras.race.self_mask)
                    && species != PM_HUMAN
                {
                    let pair = match species {
                        PM_ORC => Some((PM_HILL_ORC, PM_MORDOR_ORC)),
                        PM_ELF => Some((PM_GREEN_ELF, PM_GREY_ELF)),
                        PM_GIANT => Some((PM_STONE_GIANT, PM_HILL_GIANT)),
                        _ => None,
                    };
                    if let Some((usual, other)) = pair {
                        species = if self.rng.below(3) != 0 { usual } else { other };
                    }
                }
            }
            if species < LOW_PM {
                if class.is_none() {
                    self.print_message("I've never heard of such monsters.");
                } else {
                    self.you_cant("polymorph into any of those.");
                }
                return Ok(None);
            }
            let original = self.hero.original_species;
            if self.options.wizard_mode
                && self.hero.is_polymorphed()
                && (species == original
                    || (original == PM_CLERIC
                        && species == PM_ALIGNED_CLERIC
                        && !name.to_ascii_lowercase().contains("aligned")))
            {
                // Picking own role while polymorphed reverts to normal.
                self.return_to_own_form();
                return Ok(Some(Settled::Changed));
            }
            let lycanthropy = self.hero.lycanthropy;
            if is_were
                && (crate::monster::lycanthropy::were_form_like(species) == lycanthropy
                    || species == crate::monster::lycanthropy::other_were_form(lycanthropy)
                    || (self.hero.is_polymorphed() && species == PM_HUMAN))
            {
                return Ok(Some(self.take_beast_form(species)));
            }
            let t = self.catalog.monster_types[species.index()];
            let ordinary = !t.generation_flags.intersects(G_UNIQ);
            if t.can_polymorph_into()
                // An illegal monster forces a new person, which is what we
                // want if they specified a human.
                || species == PM_HUMAN
                || (t.your_race(self.hero_extras.race.self_mask) && ordinary)
                || species == self.hero_extras.role.species
            {
                return Err(species);
            }
            // A class can give an unsuitable type; if so, usually try again.
            if class.is_some() {
                if self.rng.below(3) != 0 {
                    continue;
                }
                *tries -= 1;
                if *tries > 0 {
                    continue;
                }
                *tries += 1;
            }
            let form = species_name(&t, self.flags.female).to_owned();
            let form = if the_unique_monster(&t) {
                self.catalog.the(&mut self.program, &form)
            } else if t.type_is_proper_name() {
                form
            } else {
                an(&form)
            };
            self.you_cant(&format!("polymorph into {form}."));
            return Ok(None);
        }
    }

    /// A random type of class `class` to become.
    /// C: makemon.c:mkclass_poly()
    pub(crate) fn random_form_of_class(&mut self, class: i8) -> Species {
        let types = &self.catalog.monster_types;
        let Some(first) = (LOW_PM.0..SPECIAL_PM.0)
            .map(Species)
            .find(|&s| types[s.index()].symbol == class)
        else {
            return NON_PM;
        };
        let mut mask = G_NOGEN | G_UNIQ;
        if self.rng.below(9) != 0 || class == S_LICH {
            mask |= if self.hero.is_in_gehennom(&self.topology) {
                G_NOHELL
            } else {
                G_HELL
            };
        }
        let frequency = |g: &Self, species: Species| {
            if g.catalog.can_generate(species.index(), G_GENOD, mask) {
                i32::from(
                    g.catalog.monster_types[species.index()]
                        .generation_flags
                        .frequency(),
                )
            } else {
                0
            }
        };
        let members: Vec<Species> = (first.0..SPECIAL_PM.0)
            .map(Species)
            .take_while(|&s| self.catalog.monster_types[s.index()].symbol == class)
            .collect();
        let total: i32 = members.iter().map(|&s| frequency(self, s)).sum();
        if total == 0 {
            return NON_PM;
        }
        let mut left = self.rng.roll(total);
        for &species in &members {
            left -= frequency(self, species);
            if left <= 0 {
                return species;
            }
        }
        unreachable!("the roll is at most the total of the frequencies")
    }

    /// The hero's dragon armor becomes their skin, as they become a dragon.
    /// C: polyself.c:polyself()
    fn merge_with_armor(&mut self) -> Settled {
        let armor = self
            .hero_extras
            .worn
            .body_armor
            .expect("callers check for dragon armor");
        let species = armor_to_dragon(self.objects.get(armor).kind);
        // Allow extinct.
        if !self.catalog.genocided(species) {
            let lit = self.objects.get(armor).lit;
            let light = self.objects.artifact_light_radius(&self.hero_extras, armor);
            let kind = self.objects.get(armor).kind;
            if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&kind) {
                // Dragon scales remain intact as skin.
                self.you("merge with your scaly armor.");
            } else {
                // Dragon scale mail reverts to scales.
                let name = self.simple_object_names(armor).replacen(" dragon ", " ", 1);
                self.your(&format!("{name} reverts to scales as you merge with them."));
                self.objects.get_mut(armor).kind.0 +=
                    GRAY_DRAGON_SCALES.0 - GRAY_DRAGON_SCALE_MAIL.0;
                self.observe_object(armor);
                self.display.state.update_status = true; // AC is changing.
            }
            self.hero_extras.worn.skin = Some(armor);
            self.hero_extras.worn.body_armor = None;
            // Save/restore hack.
            self.objects.get_mut(armor).worn_mask |= WornSlots::SPECIAL;
            if lit {
                self.adjust_artifact_light(armor, light);
            }
            self.update_inventory();
        }
        self.become_monster(species);
        Settled::Changed
    }

    /// A lycanthrope turns into the beast, or a person.
    /// C: polyself.c:polyself()
    fn take_beast_form(&mut self, species: Species) -> Settled {
        let lycanthropy = self.hero.lycanthropy;
        if self.hero.is_polymorphed()
            && crate::monster::lycanthropy::were_form_like(species) != lycanthropy
        {
            // Illegal; force a new person.
            self.become_new_person(false);
        } else {
            self.become_monster(lycanthropy);
        }
        Settled::Changed
    }

    /// A vampire turns into a `species`, or one of their usual shapes.
    /// C: polyself.c:polyself()
    fn take_vampire_form(&mut self, species: Species, controllable: bool) -> Settled {
        let mut species = species;
        if species < LOW_PM
            || self.catalog.monster_types[species.index()]
                .generation_flags
                .intersects(G_UNIQ)
        {
            species = if self.hero.current_species == PM_VAMPIRE_LEADER && self.rng.below(10) == 0 {
                PM_WOLF
            } else if self.rng.below(4) == 0 {
                PM_FOG_CLOUD
            } else {
                PM_VAMPIRE_BAT
            };
            if self.hero.shapeshifter_species >= LOW_PM
                && !self.hero_type().is_vampire()
                && self.rng.below(2) == 0
            {
                species = self.hero.shapeshifter_species;
            }
        }
        if controllable {
            // C names the gender that the player typed, if any.
            let name = self.catalog.monster_types[species.index()].names[2]
                .expect("every monster type has a neuter name");
            if self.ask_yes_or_no(&format!("Become {}?", an(name))) != b'y' {
                return Settled::Cancelled;
            }
        }
        self.become_monster(species);
        Settled::Changed
    }

    /// The hero turns into a `species`; false if that failed.
    /// C: polyself.c:polymon()
    pub fn become_monster(&mut self, species: Species) -> bool {
        self.become_monster_perhaps_changing_sex(species, false)
    }

    /// [`Game::become_monster`], for a change that may be of sex too.
    /// C: polyself.c:polymon()
    fn become_monster_perhaps_changing_sex(
        &mut self,
        species: Species,
        may_change_sex: bool,
    ) -> bool {
        let mut species = species;
        let old_type = self.hero_type();
        let sticking = old_type.sticks() && self.hero.stuck_to.is_some() && !self.hero.swallowed;
        let was_blind = self.hero.blind();
        let was_hiding_under = self.hero.undetected && old_type.hides_under();
        let mut t = self.catalog.monster_types[species.index()];
        // Allow extinct.
        if self.catalog.genocided(species) {
            let name = species_name(&t, self.flags.female);
            self.you_feel(&format!("rather {name}-ish."));
            self.exercise(A_WIS, true);
            return false;
        }
        if self.hero.first_breach(|c| &mut c.polymorphed_self) {
            let what = crate::object::names::grammar::an(species_name(&t, self.flags.female));
            let text = format!("changed form for the first time, becoming {what}");
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        // Exercise used to be at the very end but only Wis was affected there
        // since the polymorph was always in effect by then.
        self.exercise(A_CON, false);
        self.exercise(A_WIS, true);
        if !self.hero.is_polymorphed() {
            // Human to monster; save human stats.
            self.hero.own_attributes = self.hero.attributes;
            self.hero.own_attribute_max = self.hero.attribute_max;
            self.hero.own_female = self.flags.female;
        } else {
            // Monster to monster; restore human stats, to be immediately
            // changed to provide stats for the new monster.
            self.hero.attributes = self.hero.own_attributes;
            self.hero.attribute_max = self.hero.own_attribute_max;
            self.flags.female = self.hero.own_female;
        }
        // If stuck mimicking gold, stop immediately.
        if self.context.multi_turn < 0
            && self.hero.appearance_type == crate::monster::creation::APPEARANCE_OBJECT
            && old_type.symbol != S_MIMIC
        {
            self.end_multi_turn(Some(""));
        }
        // If becoming a non-mimic, stop mimicking anything.
        if t.symbol != S_MIMIC {
            self.hero.appearance_type = 0;
            self.hero.appearance = 0;
        }
        let changes_sex = if t.is_male() {
            self.flags.female
        } else if t.is_female() {
            !self.flags.female
        } else {
            !t.is_neuter()
                && species != self.hero.lycanthropy
                && may_change_sex
                && self.rng.below(10) == 0
        };
        let mut holder_name = match self.hero.stuck_to {
            Some(holder) => self.monster_name_or_someone_upper(holder),
            None => String::new(),
        };
        let same = self.hero.current_species == species;
        let mut form = if same { "new " } else { "" }.to_owned();
        if changes_sex {
            self.flags.female = !self.flags.female;
            if !t.is_male() && !t.is_female() {
                form.push_str(if self.flags.female {
                    "female "
                } else {
                    "male "
                });
            }
        }
        form.push_str(species_name(&t, self.flags.female));
        let verb = if same { "feel like" } else { "turn into" };
        self.you(&format!("{verb} {}!", an(&form)));
        if self.hero.properties[STONED].intrinsic != 0
            && t.polymorphs_when_stoned(self.catalog.genocided(PM_STONE_GOLEM))
        {
            species = PM_STONE_GOLEM;
            t = self.catalog.monster_types[species.index()];
            self.make_stoned(0, Some("You turn to stone!"), None);
        }
        self.hero.polymorph_turns_left = self.rng.range(500, 500);
        let old_light = self.hero_type().emits_light();
        self.hero.current_species = species;
        self.set_hero_as_monster();
        self.update_form_light(old_light);
        let generation = self.context.loop_state.form_generation;
        // Several of the calls below can change the hero's form again
        // (reverting through lose_hit_points(), or polymorphing again through
        // petrification). Once that has happened, what is left would set up
        // a form the hero no longer has, and redo the cleanup the nested
        // change has done, so it stops at each such point.
        let form_changed = |g: &Self| g.context.loop_state.form_generation != generation;

        // New stats for monster, to last only as long as polymorphed.
        let most = self.form_maximum_strength();
        self.hero.attribute_max.values[A_STR] = most as i8;
        if t.is_strong() || i32::from(self.hero.attributes.values[A_STR]) > most {
            self.hero.attributes.values[A_STR] = most as i8;
        }
        if self.resists_stoning(Creature::Hero) && self.hero.properties[STONED].intrinsic != 0 {
            self.make_stoned(0, Some("You no longer seem to be petrifying."), None);
        }
        if self.resists_sickness() && self.hero.properties[SICK].intrinsic != 0 {
            self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
            self.you("no longer feel sick.");
        }
        if self.hero.properties[SLIMED].intrinsic != 0 {
            if t.flaming() {
                self.make_slimed(0, Some("The slime burns away!"));
            } else if species == PM_GREEN_SLIME {
                self.make_slimed(0, None); // Do it silently.
            }
        }
        self.check_strangling(false); // Maybe stop strangling.
        if t.has_no_hands() {
            self.make_glib(0);
        }

        // There's no such thing as an experience level of you as a monster.
        let level = i32::from(t.level);
        let most = if t.symbol == S_DRAGON && species >= PM_GRAY_DRAGON {
            if self.topology.in_endgame(self.hero.level) {
                8 * level
            } else {
                4 * level + self.rng.dice(level, 4)
            }
        } else if t.is_golem() {
            crate::monster::creation::golem_hit_points(species)
        } else {
            let most = if level == 0 {
                self.rng.roll(4)
            } else {
                self.rng.dice(level, 8)
            };
            if self.hero.is_home_elemental(&self.topology, &t) {
                most * 3
            } else {
                most
            }
        };
        self.hero.polymorph_max_hit_points = most;
        self.hero.polymorph_hit_points = most;
        if self.hero.experience_level < level {
            // Low level characters can't become high level monsters for long.
            self.hero.polymorph_turns_left =
                self.hero.polymorph_turns_left * self.hero.experience_level / level;
        }
        if let Some(skin) = self.hero_extras.worn.skin
            && species != armor_to_dragon(self.objects.get(skin).kind)
        {
            self.skin_turns_to_armor(false);
        }
        self.hero_breaks_armor();
        self.form_drops_weapon(true);
        if form_changed(self) {
            return true;
        }
        self.find_armor_class();
        // If hiding under something and can't hide anymore, unhide now.
        if was_hiding_under {
            self.hero_hide_under();
        }
        self.restart_pit_escape();
        self.eyes_grow_back(was_blind);
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.update_location(x, y); // Change symbol.
        // You now know what an egg of your type looks like.
        if self.hero_type().lays_eggs() {
            let species = self.hero.current_species;
            self.learn_egg_type(i32::from(species.0));
            // Make queen bees recognize killer bee eggs.
            self.learn_egg_type(i32::from(
                match species {
                    PM_QUEEN_BEE => PM_KILLER_BEE,
                    PM_WINGED_GARGOYLE => PM_GARGOYLE,
                    _ => species,
                }
                .0,
            ));
        }
        let expelled = self.new_form_and_holder(sticking, &mut holder_name);
        // Being expelled has the effects of the spot, which can revert the
        // hero.
        if expelled && form_changed(self) {
            return true;
        }
        if let Some(steed) = self.hero.steed {
            if self
                .monsters
                .monster_type_of(&self.catalog, steed)
                .touch_petrifies()
                && !self.resists_stoning(Creature::Hero)
                && {
                    let luck = self.luck();
                    self.rng.luck_adjusted(3, luck)
                } != 0
            {
                let name = self.monster_name(steed);
                self.print_message(&format!("No longer petrify-resistant, you touch {name}."));
                let name = crate::object::names::grammar::an(
                    self.monsters.monster_species_name(&self.catalog, steed),
                );
                self.petrify_hero(&format!("riding {name}"));
            }
            if !self.can_ride(steed) {
                self.dismount(crate::monster::death::DismountReason::Polymorph);
            }
        }
        // Dismounting has the effects of the spot, and petrification can
        // polymorph the hero.
        if form_changed(self) {
            return true;
        }
        self.find_armor_class();
        let over_liquid = !self.hero.levitation()
            && self.hero.stuck_to.is_none()
            && !self.flying()
            && (self.is_pool(x, y) || self.level.is_lava(x, y));
        // If expelled above, that already had the effects of the spot.
        if (over_liquid || (self.underwater() && !self.swimming())) && !expelled {
            self.spot_effects(true);
            if form_changed(self) {
                return true;
            }
        }
        self.new_form_escapes_trap();
        self.check_strangling(true); // Maybe start strangling.
        self.display.state.update_status = true;
        self.display.vision.full_recalc = true;
        self.see_monsters();
        self.encumbrance_message();
        self.retouch_equipment(DropUntouchable::Weapons);
        // That might polymorph the hero again, or an artifact's blast might
        // revert them.
        if form_changed(self) {
            return true;
        }
        if self.hero_extras.worn.gloves.is_none() {
            self.self_touch_as(NO_LONGER_RESISTANT);
        }
        if self.flags.verbose {
            self.explain_form_abilities();
        }
        true
    }

    /// The hero's new form gets out of an engulfer, or a hold; true if
    /// expelled.
    /// C: polyself.c:polymon()
    fn new_form_and_holder(&mut self, sticking: bool, holder_name: &mut String) -> bool {
        let Some(holder) = self.hero.stuck_to else {
            return false;
        };
        let t = self.hero_type();
        if self.hero.swallowed {
            // If new form can't be swallowed, make engulfer expel hero.
            let engulfer = self.monsters.monster_type_of(&self.catalog, holder);
            if !(t.unsolid()
                || t.size >= MZ_HUGE
                || (engulfer.size < t.size && !engulfer.is_whirly()))
            {
                return false;
            }
            if t.unsolid() {
                if self.can_spot_monster(holder) {
                    *holder_name = self.monster_name_upper(holder);
                }
                self.print_message(&format!("{holder_name} can no longer contain you."));
            }
            self.expel_hero(holder, !t.unsolid());
            return true;
        }
        if !sticking && (t.sticks() || t.unsolid()) {
            // Being held; if now capable of holding, make holder release so
            // that hero doesn't automagically start holding it; or, release if
            // no longer capable of being held.
            if self.can_spot_monster(holder) {
                *holder_name = self.monster_name_upper(holder);
            }
            self.hero.set_stuck_to(&mut self.display, None);
            self.print_message(&format!("{holder_name} loses its grip on you."));
        } else if sticking && !t.sticks() {
            // Was holding but no longer capable of that.
            self.release_held_monster();
        }
        false
    }

    /// The hero's new form may not fit the trap that the hero is in.
    /// C: polyself.c:polymon()
    fn new_form_escapes_trap(&mut self) {
        let t = self.hero_type();
        let kind = self.hero.trap_type;
        let trapped = |g: &Self| g.hero.trap_turns != 0;
        let shapeless = t.amorphous() || t.is_whirly() || t.unsolid();
        if self.hero.passes_walls()
            && trapped(self)
            && matches!(kind, HOLD_IN_FLOOR | HOLD_BURIED_BALL)
        {
            if kind == HOLD_IN_FLOOR {
                self.print_message_the("rock seems to no longer trap you.");
            } else {
                self.print_message_the("buried ball is no longer bound to you.");
                self.buried_ball_to_freedom();
            }
            self.free_hero_from_trap(true);
        } else if t.likes_lava() && trapped(self) && kind == HOLD_LAVA {
            let lava = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "lava");
            self.print_message_the(&format!("{lava} now feels soothing."));
            self.free_hero_from_trap(true);
        }
        if shapeless {
            if self.hero_extras.worn.ball.is_some() {
                self.you("slip out of the iron chain.");
                self.unpunish();
            } else if trapped(self) && self.hero.trap_type == HOLD_BURIED_BALL {
                self.you("slip free of the buried ball and chain.");
                self.buried_ball_to_freedom();
            }
        }
        if trapped(self)
            && matches!(kind, HOLD_WEB | HOLD_BEAR_TRAP)
            && (shapeless || (t.size <= MZ_SMALL && kind == HOLD_BEAR_TRAP))
        {
            let what = if kind == HOLD_WEB { "web" } else { "bear trap" };
            self.you(&format!("are no longer stuck in the {what}."));
            self.free_hero_from_trap(true);
        }
        if t.webmaker() && trapped(self) && kind == HOLD_WEB {
            self.you("orient yourself on the web.");
            self.free_hero_from_trap(true);
        }
    }

    /// Tells what the hero's form can do.
    /// C: polyself.c:polymon()
    fn explain_form_abilities(&mut self) {
        let t = self.hero_type();
        let species = Species(t.index as i16);
        let hides = t.is_hider() || t.hides_under();
        let abilities = [
            (t.can_breathe(), "use your breath weapon"),
            (t.has_attack_type(AT_SPIT), "spit venom"),
            (t.symbol == S_NYMPH, "remove an iron ball"),
            (t.has_attack_type(AT_GAZE), "gaze at monsters"),
            (hides && t.webmaker(), "hide or to spin a web"),
            (hides && !t.webmaker(), "hide"),
            (!hides && t.webmaker(), "spin a web"),
            (t.is_were(), "summon help"),
            (species == PM_GREMLIN, "multiply in a fountain"),
            (t.is_unicorn(), "use your horn"),
            (t.is_mind_flayer(), "emit a mental blast"),
            (t.sound == MS_SHRIEK, "shriek"),
            (
                t.is_vampire() || self.hero.is_shifted_vampire(&self.catalog),
                "change shape",
            ),
        ];
        for (_, what) in abilities.iter().filter(|(can, _)| *can) {
            self.print_message(&format!("Use the command #monster to {what}."));
        }
        if t.lays_eggs() && self.flags.female && !matches!(species, PM_GIANT_EEL | PM_ELECTRIC_EEL)
        {
            let what = if t.eggs_in_water() {
                "spawn in the water"
            } else {
                "lay an egg"
            };
            self.print_message(&format!("Use the command #sit to {what}."));
        }
    }

    /// The most strength that the hero's form can have.
    /// C: polyself.c:uasmon_maxStr()
    /// C: role.c:character_race()
    pub(super) fn form_maximum_strength(&self) -> i32 {
        let t = self.hero_type();
        let mut species = self.hero.current_species;
        if t.is_orc() {
            if species != PM_URUK_HAI && species != PM_ORC_CAPTAIN {
                species = PM_ORC;
            }
        } else if t.is_elf() {
            species = PM_ELF;
        } else if t.is_dwarf() {
            species = PM_DWARF;
        } else if t.is_gnome() {
            species = PM_GNOME;
        }
        let race = nethack_data::tables::RACES
            .iter()
            .take_while(|r| r.noun.is_some())
            .find(|r| r.species == species);
        match race {
            Some(race) => i32::from(race.attribute_max[A_STR]),
            // Ettins, titans and minotaurs don't pass the is_giant() test;
            // giant mummies and giant zombies do but we throttle those.
            None if t.is_strong() && t.is_giant() && !t.is_undead() => 119, // STR19(19)
            None if t.is_strong() => 118,                                   // STR18(100)
            None => 18,
        }
    }

    /// Drops armor that came off, if it is still carried.
    /// C: polyself.c:dropp()
    fn drop_if_carried(&mut self, object: ObjectId) {
        if self
            .objects
            .object_chain(self.hero_extras.inventory)
            .contains(&object)
        {
            self.drop_carried(object);
        }
    }

    /// Body armor goes, not by the hero's choice.
    /// C: do_wear.c:Armor_gone()
    fn suit_gone(&mut self, object: ObjectId) {
        let was = std::mem::replace(&mut self.objects.get_mut(object).in_use, true);
        self.armor_off(ArmorSlot::Suit);
        self.objects.get_mut(object).in_use = was;
    }

    /// The hero's cloak, unless it is a mummy wrapping, which adapts to small
    /// and very big sizes.
    fn ill_fitting_hero_cloak(&self) -> Option<ObjectId> {
        let fits = self.hero_type().wrapping_allowed();
        self.hero_extras
            .worn
            .cloak
            .filter(|&c| self.objects.get(c).kind != MUMMY_WRAPPING || !fits)
    }

    /// The hero's new form bursts or slips out of the armor that doesn't fit.
    /// C: polyself.c:break_armor()
    fn hero_breaks_armor(&mut self) {
        let t = self.hero_type();
        let generation = self.context.loop_state.form_generation;
        // Dropping the weapon can end the levitation of an invoked artifact
        // and land the hero in water or lava, whose damage reverts the form;
        // what follows asks about the form the hero no longer has, so it
        // stops, at points that leave no item half removed.
        let form_changed = |g: &Self| g.context.loop_state.form_generation != generation;
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if t.breaks_armor() {
            if let Some(armor) = self.hero_extras.worn.body_armor {
                self.context.stop_donning_if(&self.hero_extras, armor);
                // For gold dragon scale mail, we don't want to hear that it
                // stops shining _after_ we've been told that it is destroyed.
                if self.objects.get(armor).lit {
                    self.end_burn(armor, false);
                }
                self.you("break out of your armor!");
                self.exercise(A_STR, false);
                self.suit_gone(armor);
                self.use_up(armor);
            }
            if let Some(cloak) = self.ill_fitting_hero_cloak() {
                let name = self.armor_simple_name(cloak);
                let kind = self.objects.get(cloak).kind;
                if kind == MUMMY_WRAPPING {
                    // Doesn't have a clasp to break open.
                    self.your(&format!("{name} tears apart!"));
                    self.armor_off(ArmorSlot::Cloak);
                    self.use_up(cloak);
                } else {
                    self.print_message_the(&if kind == ALCHEMY_SMOCK {
                        format!("knot on your {name} is pulled apart!")
                    } else {
                        format!("clasp on your {name} breaks open!")
                    });
                    self.armor_off(ArmorSlot::Cloak);
                    self.drop_if_carried(cloak);
                }
            }
            if let Some(shirt) = self.hero_extras.worn.shirt {
                self.your("shirt rips to shreds!");
                self.use_up(shirt);
            }
        } else if t.slips_out_of_armor() {
            if let Some(armor) = self.hero_extras.worn.body_armor
                && self.racial_exception(Creature::Hero, armor) < 1
            {
                self.context.stop_donning_if(&self.hero_extras, armor);
                self.your("armor falls around you!");
                self.suit_gone(armor);
                self.drop_if_carried(armor);
            }
            if let Some(cloak) = self.ill_fitting_hero_cloak() {
                let name = self.armor_simple_name(cloak);
                if t.is_whirly() {
                    self.your(&format!("{name} falls, unsupported!"));
                } else {
                    self.you(&format!("shrink out of your {name}!"));
                }
                self.armor_off(ArmorSlot::Cloak);
                self.drop_if_carried(cloak);
            }
            if let Some(shirt) = self.hero_extras.worn.shirt {
                self.you(if t.is_whirly() {
                    "seep right through your shirt!"
                } else {
                    "become much too small for your shirt!"
                });
                self.set_worn(None, W_ARMU);
                self.drop_if_carried(shirt);
            }
        }
        if t.has_horns()
            && let Some(helmet) = self.hero_extras.worn.helmet
        {
            if self.objects.is_flimsy(&self.catalog, helmet)
                && !self.hero_extras.donning(&self.context, helmet)
            {
                // Future possibilities: This could damage/destroy helmet.
                let horns = if t.horn_count() == 1 { "horn" } else { "horns" };
                let pierce = verb_tense(Some(horns), "pierce");
                let name = self.your_object_name(helmet);
                self.your(&format!("{horns} {pierce} through {name}."));
            } else {
                self.helmet_falls(helmet, hero_x, hero_y);
            }
        }
        let handless = t.has_no_hands() || t.is_very_small();
        if handless {
            if let Some(gloves) = self.hero_extras.worn.gloves {
                self.context.stop_donning_if(&self.hero_extras, gloves);
                // Drop weapon along with gloves.
                let weapon = if self.hero_extras.worn.weapon.is_some() {
                    " and weapon"
                } else {
                    ""
                };
                self.you(&format!("drop your gloves{weapon}!"));
                self.form_drops_weapon(false);
                self.armor_off(ArmorSlot::Gloves);
                self.drop_if_carried(gloves);
            }
            if form_changed(self) {
                return;
            }
            if let Some(shield) = self.hero_extras.worn.shield {
                self.you("can no longer hold your shield!");
                self.armor_off(ArmorSlot::Shield);
                self.drop_if_carried(shield);
            }
            if let Some(helmet) = self.hero_extras.worn.helmet {
                self.helmet_falls(helmet, hero_x, hero_y);
            }
        }
        if form_changed(self) {
            return;
        }
        if (handless || t.slithy() || t.symbol == S_CENTAUR)
            && let Some(boots) = self.hero_extras.worn.boots
        {
            self.context.stop_donning_if(&self.hero_extras, boots);
            self.your(if t.is_whirly() {
                "boots fall away!"
            } else if t.is_very_small() {
                "boots slide off your feet!"
            } else {
                "boots are pushed off your feet!"
            });
            self.armor_off(ArmorSlot::Boots);
            self.drop_if_carried(boots);
        }
        // Taking off boots has the effects of the spot, too.
        if form_changed(self) {
            return;
        }
        // Not armor, but eyewear shouldn't stay worn without a head to wear it
        // on; amulet stays worn.
        if !t.has_head()
            && let Some(eyewear) = self.hero_extras.worn.blindfold
        {
            let name = self.simple_object_names(eyewear);
            let name = name.strip_prefix("pair of ").unwrap_or(&name).to_owned();
            let fall = verb_tense(Some(&name), "fall");
            self.your(&format!("{name} {fall} off!"));
            self.blindfold_off_quietly();
            self.drop_if_carried(eyewear);
        }
        // Rings stay worn even when no hands.
    }

    /// C: polyself.c:break_armor()
    fn helmet_falls(&mut self, helmet: ObjectId, x: i16, y: i16) {
        self.context.stop_donning_if(&self.hero_extras, helmet);
        let name = self.armor_simple_name(helmet);
        let surface = self.surface(x, y);
        self.your(&format!("{name} falls to the {surface}!"));
        self.armor_off(ArmorSlot::Helmet);
        self.drop_if_carried(helmet);
    }

    /// The hero's form can't hold a weapon, or (not `alone`) has lost its
    /// gloves.
    /// C: polyself.c:drop_weapon()
    fn form_drops_weapon(&mut self, alone: bool) {
        let Some(weapon) = self.hero_extras.worn.weapon else {
            return;
        };
        if alone && !self.hero_type().cant_wield() {
            if !self.hero_type().could_two_weapon() {
                self.stop_two_weapon();
            }
            return;
        }
        let second = self
            .hero_extras
            .worn
            .swap_weapon
            .filter(|_| self.hero.two_weapon);
        let can_drop = self.can_let_go(weapon, "");
        let can_drop_second = second.is_none_or(|w| self.can_let_go(w, ""));
        if alone {
            let what = if can_drop && can_drop_second {
                "drop"
            } else {
                "release"
            };
            let kind = |g: &Self, w: ObjectId| {
                if g.objects.is_sword(&g.catalog, w) {
                    "sword".to_owned()
                } else {
                    g.objects.weapon_description(&g.catalog, w)
                }
            };
            let mut which = kind(self, weapon);
            if let Some(second) = second
                && kind(self, second) != which
            {
                which = "weapon".to_owned();
            }
            if self.objects.get(weapon).quantity != 1 || second.is_some() {
                which = String::from_utf8_lossy(&make_plural(which.as_bytes())).into_owned();
            }
            let your = if which.starts_with("corpse") {
                "the"
            } else {
                "your"
            };
            self.you(&format!("find you must {what} {your} {which}!"));
        }
        // If a weapon is flagged as 'in_use' then don't drop it or update
        // inventory; leave those actions to caller.
        let mut update = true;
        for (object, mask, can_drop) in [
            (second, W_SWAPWEP, can_drop_second),
            (Some(weapon), W_WEP, can_drop),
        ] {
            let Some(object) = object else { continue };
            self.weapon_slot_gone(mask);
            if self.objects.get(object).in_use {
                update = false;
            } else if can_drop {
                self.drop_carried(object);
            }
        }
        if update {
            self.update_inventory();
        }
    }

    /// The hero returns to their original form, usually either due to
    /// polymorph timing out or dying from loss of hit points while being
    /// polymorphed.
    /// C: polyself.c:rehumanize()
    pub(crate) fn return_to_own_form(&mut self) {
        let was_flying = self.flying();
        // You can't revert back while unchanging.
        if self.hero.unchanging() {
            if self.hero.polymorph_hit_points < 1 {
                self.hero_dies(
                    Death::Died,
                    Killer::Plain("killed while stuck in creature form"),
                );
                return;
            }
            if let Some(amulet) = self
                .hero_extras
                .worn
                .amulet
                .filter(|&a| self.objects.get(a).kind == AMULET_OF_UNCHANGING)
            {
                let name = self.simple_object_names(amulet);
                let fails = self.objects.object_tense(&self.catalog, amulet, "fail");
                self.your(&format!("{name} {fails}!"));
                self.observe_object(amulet);
                self.make_known(AMULET_OF_UNCHANGING);
            }
        }
        // Dying while being a shifted vampire reverts to human rather than to
        // vampire.
        let race = self
            .hero_extras
            .race
            .adjective
            .expect("every race has an adjective");
        self.become_person(&format!("You return to {race} form!"));
        if self.hero.hit_points < 1 {
            self.your("old form was not healthy enough to survive.");
            let cause = format!("reverting to unhealthy {race} form");
            self.hero_dies(Death::Died, Killer::By(&cause));
        }
        self.set_multi_turn(0);
        self.display.state.update_status = true;
        self.display.vision.full_recalc = true;
        self.encumbrance_message();
        self.update_inventory();
        if let Some(steed) = self.hero.steed.filter(|_| was_flying && !self.flying()) {
            let name = self.monster_name(steed);
            let hero = self.hero.position;
            let surface = self.surface(hero.x, hero.y);
            self.you(&format!("and {name} return gently to the {surface}."));
        }
        self.retouch_equipment(DropUntouchable::Weapons);
        if self.hero_extras.worn.gloves.is_none() {
            self.self_touch_as(NO_LONGER_RESISTANT);
        }
    }

    /// What the hero holds gets away.
    /// C: polyself.c:uunstick()
    pub(crate) fn release_held_monster(&mut self) {
        let Some(monster) = self.hero.stuck_to else {
            self.impossible("uunstick: no ustuck?");
            return;
        };
        self.hero.set_stuck_to(&mut self.display, None); // Before the message.
        let name = self.monster_name_upper(monster);
        self.print_message(&format!("{name} is no longer in your clutches."));
    }

    /// A dragon hero's skin becomes the armor that it was.
    /// C: polyself.c:skinback()
    fn skin_turns_to_armor(&mut self, silently: bool) {
        let Some(skin) = self.hero_extras.worn.skin else {
            return;
        };
        let light = self.objects.artifact_light_radius(&self.hero_extras, skin);
        if !silently {
            self.your("skin returns to its original form.");
        }
        self.hero_extras.worn.body_armor = Some(skin);
        self.hero_extras.worn.skin = None;
        // Undo save/restore hack.
        self.objects.get_mut(skin).worn_mask &= !WornSlots::SPECIAL;
        if self.objects.artifact_light(skin) {
            self.adjust_artifact_light(skin, light);
        }
    }

    /// A lycanthrope hero turns into the beast.
    /// C: were.c:you_were()
    pub(crate) fn hero_turns_beast(&mut self) {
        let lycanthropy = self.hero.lycanthropy;
        if self.hero.unchanging() || self.hero.current_species == lycanthropy {
            return;
        }
        if self.hero.controls_polymorph(&self.context) {
            let name = self.catalog.monster_types[lycanthropy.index()].names[2]
                .expect("every monster type has a neuter name");
            // Skip "were" prefix to get name of beast.
            let beast = an(name.strip_prefix("were").unwrap_or(name));
            if !self.ask_if(
                crate::flags::PARANOID_WERE_CHANGE,
                &format!("Do you want to change into {beast}?"),
            ) {
                return;
            }
        } else if self.monster_nearby() {
            return;
        }
        self.context.loop_state.lycanthropy_changes += 1;
        self.become_monster(lycanthropy);
    }

    /// A lycanthrope hero turns back, and is cured with `purify`.
    /// C: were.c:you_unwere()
    pub(crate) fn hero_turns_back(&mut self, purify: bool) {
        let controllable = self.hero.controls_polymorph(&self.context);
        if purify {
            self.you_feel("purified.");
            self.set_hero_lycanthropy(NON_PM); // Cure lycanthropy.
        }
        if !self.hero_type().is_were() {
            return;
        }
        if !self.hero.unchanging()
            && !self.monster_nearby()
            && (!controllable
                || !self.ask_if(crate::flags::PARANOID_WERE_CHANGE, "Remain in beast form?"))
        {
            self.return_to_own_form();
        } else if self.hero.polymorph_turns_left == 0 {
            // 40% of initial were change.
            self.hero.polymorph_turns_left = self.rng.range(200, 200);
        }
    }

    /// A gremlin or pudding hero makes another of their kind.
    /// C: mhitu.c:cloneu()
    pub(crate) fn clone_hero(&mut self) -> Option<crate::game::MonsterId> {
        let species = self.hero.current_species;
        if self.hero.polymorph_hit_points <= 1
            || self.catalog.monster_vitals[species.index()]
                .flags
                .intersects(G_EXTINCT)
        {
            return None;
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let clone = self.make_monster(
            Some(species),
            Coord { x, y },
            NO_MINVENT | MM_EDOG | MM_NOMSG,
        )?;
        self.monsters.get_mut(clone).cloned = true;
        let name = self.hero_extras.player_name.clone();
        self.monsters.name_monster(clone, &name);
        self.init_pet_memory(clone, true);
        let level = self.hero_type().level;
        let half = self.hero.polymorph_hit_points / 2;
        let m = self.monsters.get_mut(clone);
        m.level = level as u8;
        m.max_hit_points = self.hero.polymorph_max_hit_points;
        m.hit_points = half;
        self.hero.polymorph_hit_points -= half;
        self.display.state.update_status = true;
        Some(clone)
    }

    /// What the hero's form, `form` before `monster` hit them with `attack`,
    /// does to the attacker: whether it is stopped.
    /// C: mhitu.c:passiveum()
    pub(crate) fn hero_form_responds(
        &mut self,
        form: nethack_data::tables::MonsterType,
        monster: MonsterId,
        attack: &nethack_data::tables::Attack,
    ) -> AttackOutcome {
        let creature = Creature::Monster(monster);
        let Some(passive) = form
            .attacks
            .iter()
            .find(|a| matches!(a.kind, AT_NONE | AT_BOOM))
        else {
            return AttackOutcome::HIT;
        };
        let (count, sides) = (i32::from(passive.dice_count), i32::from(passive.dice_sides));
        let damage_type = passive.damage_type;
        let mut damage = if count != 0 {
            self.rng.dice(count, sides)
        } else if sides != 0 {
            self.rng.dice(i32::from(form.level) + 1, sides)
        } else {
            0
        };
        // These affect the enemy even if the hero went back to normal.
        match damage_type {
            AD_ACID => {
                if self.rng.below(2) == 0 {
                    // "Your acid" looks strange coming immediately after the
                    // player has been told that the hero changed back.
                    let your = if self.hero.is_polymorphed() {
                        "your "
                    } else {
                        ""
                    };
                    let (name, acid) = self.in_call_order(
                        |g| g.monster_name_upper(monster),
                        |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "acid"),
                    );
                    self.print_monster_message(
                        Some(monster),
                        &format!("{name} is splashed by {your}{acid}!"),
                    );
                    if self.resists_acid(creature) {
                        self.report_form(monster, "is not affected.");
                        damage = 0;
                    }
                } else {
                    damage = 0;
                }
                if self.rng.below(30) == 0 {
                    self.erode_monster_armor(monster, crate::object::erosion::ErosionType::Corrode);
                }
                if self.rng.below(6) == 0
                    && let Some(weapon) = self.monsters.get(monster).weapon
                {
                    self.acid_damages(weapon);
                }
                return self.attacker_takes_damage(monster, damage);
            }
            AD_STON => return self.cockatrice_hero_responds(monster, attack),
            AD_ENCH => {
                if let Some(weapon) = self.context.fight_state.weapon {
                    self.drain_item(weapon, true);
                }
                return AttackOutcome::HIT;
            }
            _ => {}
        }
        // These affect the enemy only if the hero is still a monster.
        if !self.hero.is_polymorphed() {
            return AttackOutcome::HIT;
        }
        if self.rng.below(3) == 0 {
            return self.attacker_takes_damage(monster, 0);
        }
        match damage_type {
            AD_PHYS if passive.kind == AT_BOOM => {
                self.you("explode!");
                self.return_to_own_form();
            }
            AD_PHYS => {}
            AD_PLYS => return self.form_paralyzes_attacker(monster, damage),
            AD_STUN => {
                if !self.monsters.get(monster).stunned {
                    self.monsters.get_mut(monster).stunned = true;
                    let stagger = self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .stagger("stagger");
                    self.report_form(monster, &format!("{}.", plural(stagger)));
                }
                damage = 0;
            }
            AD_COLD | AD_FIRE | AD_ELEC => {
                let (resists, unhurt, hurt) = match damage_type {
                    AD_COLD => (
                        self.resists_cold(creature),
                        "is mildly chilly.",
                        "is suddenly very cold!",
                    ),
                    AD_FIRE => (
                        self.resists_fire(creature),
                        "is mildly warm.",
                        "is suddenly very hot!",
                    ),
                    _ => (
                        self.resists_shock(creature),
                        "is slightly tingled.",
                        "is jolted with your electricity!",
                    ),
                };
                if resists {
                    let m = self.monsters.get(monster);
                    let (x, y) = (m.position.x, m.position.y);
                    self.shield_effect(x, y);
                    self.report_form(monster, unhurt);
                    self.golem_absorbs(monster, damage_type, damage);
                    damage = 0;
                } else {
                    self.report_form(monster, hurt);
                    if damage_type == AD_COLD {
                        let more = (damage + self.rng.below(2)) / 2;
                        let hero = &mut self.hero;
                        hero.polymorph_hit_points += more;
                        hero.polymorph_max_hit_points =
                            hero.polymorph_max_hit_points.max(hero.polymorph_hit_points);
                        let level = i32::from(self.hero_type().level);
                        if self.hero.polymorph_max_hit_points > (level + 1) * 8 {
                            self.split_monster(Creature::Hero, Some(creature));
                        }
                    }
                }
            }
            _ => damage = 0,
        }
        self.attacker_takes_damage(monster, damage)
    }

    fn report_form(&mut self, monster: MonsterId, what: &str) {
        let name = self.monster_name_upper(monster);
        self.print_monster_message(Some(monster), &format!("{name} {what}"));
    }

    /// Touching a cockatrice may turn the attacker to stone.
    /// C: mhitu.c:passiveum()
    fn cockatrice_hero_responds(
        &mut self,
        monster: MonsterId,
        attack: &nethack_data::tables::Attack,
    ) -> AttackOutcome {
        let protector = attack_protection(attack.kind);
        let m = self.monsters.get(monster);
        let mut worn = m.worn_mask;
        if m.weapon.is_some() {
            worn |= W_ARMG; // A wielded weapon is as good as gloves here.
        }
        let touches =
            protector.is_empty() || (protector != WornSlots::all() && !worn.contains(protector));
        if !touches || self.resists_stoning(Creature::Monster(monster)) {
            return AttackOutcome::HIT;
        }
        if self.becomes_golem_when_stoned(Creature::Monster(monster)) {
            self.golem_turns_to_stone(monster);
            return AttackOutcome::HIT;
        }
        self.report_form(monster, "turns to stone!");
        self.context.death_state.stoned = true;
        self.hero_kills_monster(monster, XKILL_NOMSG);
        if self.monsters.get(monster).is_dead() {
            AttackOutcome::AGGRESSOR_DIED
        } else {
            AttackOutcome::HIT
        }
    }

    /// A floating eye or gelatinous cube hero paralyzes the attacker.
    /// C: mhitu.c:passiveum()
    fn form_paralyzes_attacker(&mut self, monster: MonsterId, turns: i32) -> AttackOutcome {
        let mut turns = turns.min(127);
        if self.hero.current_species != PM_FLOATING_EYE {
            self.report_form(monster, "is frozen by you.");
            self.monsters.paralyze_monster(monster, turns);
            return AttackOutcome::AGGRESSOR_DONE;
        }
        if self.rng.below(4) == 0 {
            turns = 127;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.monsters.get(monster).can_see
            && t.has_eyes()
            && self.rng.below(3) != 0
            && (t.perceives() || !self.hero.invisible())
        {
            if self.hero.blind() {
                let kind = species_name(&self.hero_type(), self.flags.female);
                self.print_message(&format!("As a blind {kind}, you cannot defend yourself."));
            } else {
                if self.monster_reflects(monster) {
                    self.report_reflection(monster, "Your gaze is reflected by ", ".");
                    return AttackOutcome::HIT;
                }
                self.report_form(monster, "is frozen by your gaze!");
                self.monsters.paralyze_monster(monster, turns);
                return AttackOutcome::AGGRESSOR_DONE;
            }
        }
        AttackOutcome::HIT
    }

    /// Whether the hero counts as a `race` (`PM_*`): by `test` of their form,
    /// if polymorphed, else by birth.
    /// C macro: youprop.h:maybe_polyd()
    pub(crate) fn hero_counts_as(
        &self,
        race: Species,
        test: fn(&nethack_data::tables::MonsterType) -> bool,
    ) -> bool {
        if self.hero.is_polymorphed() {
            test(&self.hero_type())
        } else {
            self.hero_extras.race.species == race
        }
    }

    /// What the hero's form is called for one of the form's own sex.
    pub(crate) fn hero_form_name_by_current_sex(&self) -> &'static str {
        species_name(&self.hero_type(), self.flags.female)
    }

    /// What the hero's form is called for one of the sex they had before.
    /// C macro: you.h:Ugender()
    pub(crate) fn hero_form_name(&self) -> &'static str {
        species_name(&self.hero_type(), self.hero.own_form_is_female(&self.flags))
    }

    /// Cancelling the hero ends their form, unless it is unchanging. A clay
    /// golem then dies. This does not cure lycanthropy.
    /// C: zap.c:cancel_monst()
    pub(crate) fn cancel_hero_form(&mut self) {
        if !self.hero.is_polymorphed() {
            return;
        }
        if self.hero.current_species == PM_CLAY_GOLEM {
            if self.hero.blind() {
                let how = if self.hero.hallucination() {
                    "dark"
                } else {
                    "light"
                };
                self.you_feel(&format!("{how} headed."));
            } else {
                self.print_message("Some writing vanishes from your head!");
            }
            self.hero.polymorph_hit_points = 0; // Fatal.
        }
        if self.hero.unchanging() && self.hero.polymorph_hit_points > 0 {
            self.your("amulet grows hot for a moment, then cools.");
        } else {
            self.return_to_own_form();
        }
    }

    /// A golem's form turns into a stone golem instead of a statue: whether it
    /// did.
    pub(crate) fn stone_makes_golem(&mut self) -> bool {
        self.becomes_golem_when_stoned(Creature::Hero) && self.become_monster(PM_STONE_GOLEM)
    }

    /// Whether `creature` is a golem that petrification makes a stone golem.
    pub(crate) fn becomes_golem_when_stoned(&self, creature: Creature) -> bool {
        let genocided = self.catalog.monster_vitals[PM_STONE_GOLEM.index()]
            .flags
            .intersects(G_GENOD);
        self.creature_type(creature)
            .polymorphs_when_stoned(genocided)
    }

    /// The hero's gender in the current form: 0 male, 1 female, 2 none.
    /// C: polyself.c:poly_gender()
    pub(crate) fn hero_form_gender(&self) -> i32 {
        let t = self.creature_type(Creature::Hero);
        if t.is_neuter() || !t.humanoid() {
            2
        } else {
            i32::from(self.flags.female)
        }
    }

    /// Whether levitation blocks flying, and being stuck in the floor
    /// blocks levitation.
    /// C: polyself.c:float_vs_flight()
    pub(crate) fn float_vs_flight(&mut self) {
        let stuck_in_floor = self.hero.trap_turns != 0 && self.hero.trap_type != HOLD_PIT;
        let level = self.hero.properties[LEVITATION];
        let flying_property = self.hero.properties[FLYING];
        let levitating = level.intrinsic != 0 || !level.extrinsic.is_empty();
        if levitating
            || ((flying_property.intrinsic != 0 || !flying_property.extrinsic.is_empty())
                && stuck_in_floor)
        {
            self.hero.properties[FLYING].blocked |= WornSlots::SPECIAL;
        } else {
            self.hero.properties[FLYING].blocked &= !WornSlots::SPECIAL;
        }
        if levitating && stuck_in_floor {
            self.hero.properties[LEVITATION].blocked |= WornSlots::SPECIAL;
        } else {
            self.hero.properties[LEVITATION].blocked &= !WornSlots::SPECIAL;
        }
        self.steed_vs_stealth();
        self.display.state.update_status = true;
    }

    /// Sets the hero's form-given properties from `u.umonnum`.
    /// C: polyself.c:set_uasmon()
    /// C: mondata.c:set_mon_data()
    /// C: mon.c:valid_vampshiftform()
    pub(crate) fn set_hero_as_monster(&mut self) {
        let monster_type = self.catalog.monster_types[self.hero.current_species.index()];
        // Prorate unused movement if the new form is slower.
        let old_speed = std::mem::replace(&mut self.hero.form_speed, i32::from(monster_type.speed));
        if self.hero.form_speed < old_speed {
            self.hero.movement =
                (i32::from(self.hero.movement) * self.hero.form_speed / old_speed) as i16;
        }
        let shifter_species = self.hero.shapeshifter_species;
        let was_shifted_vampire = shifter_species >= LOW_PM
            && self.catalog.monster_types[shifter_species.index()].is_vampire()
            && (self.hero.current_species == PM_VAMPIRE_BAT
                || self.hero.current_species == PM_FOG_CLOUD
                || (self.hero.current_species == PM_WOLF && shifter_species != PM_VAMPIRE));
        if !self.hero.properties[PROT_FROM_SHAPE_CHANGERS]
            .extrinsic
            .is_empty()
            || self.hero.properties[PROT_FROM_SHAPE_CHANGERS].intrinsic != 0
        {
            self.hero.shapeshifter_species = NON_PM;
        } else if monster_type.is_vampire() {
            self.hero.shapeshifter_species = self.hero.current_species;
        } else if !was_shifted_vampire {
            self.hero.shapeshifter_species = NON_PM;
        }
        self.hero.vampire_species = self.hero.shapeshifter_species;

        let resistances = monster_type.resists;
        // What the wielded weapon does is not due to the form.
        let weapon = self.hero_extras.worn.weapon.take();
        let resists_drain = self.resists_level_drain(crate::monster::traits::Creature::Hero);
        self.hero_extras.worn.weapon = weapon;
        let props = [
            (FIRE_RES, resistances & MR_FIRE != 0),
            (COLD_RES, resistances & MR_COLD != 0),
            (SLEEP_RES, resistances & MR_SLEEP != 0),
            (DISINT_RES, resistances & MR_DISINT != 0),
            (SHOCK_RES, resistances & MR_ELEC != 0),
            (POISON_RES, resistances & MR_POISON != 0),
            (ACID_RES, resistances & MR_ACID != 0),
            (STONE_RES, resistances & MR_STONE != 0),
            (DRAIN_RES, resists_drain),
            (
                ANTIMAGIC,
                monster_type.has_damage_type(AD_MAGM)
                    || self.hero.current_species == PM_BABY_GRAY_DRAGON
                    || monster_type.has_damage_type(AD_RBRE),
            ),
            (
                SICK_RES,
                monster_type.symbol == S_FUNGUS || self.hero.current_species == PM_GHOUL,
            ),
            (
                STUNNED,
                self.hero.current_species == PM_STALKER || monster_type.is_bat(),
            ),
            (HALLUC_RES, monster_type.has_damage_type(AD_HALU)),
            (SEE_INVIS, monster_type.perceives()),
            (TELEPAT, monster_type.telepathic()),
            (INFRAVISION, {
                let form = if self.hero.is_polymorphed() {
                    monster_type
                } else {
                    self.catalog.monster_types[self.hero_extras.race.species.index()]
                };
                form.infravision()
            }),
            (INVIS, monster_type.species_invisible()),
            (TELEPORT, monster_type.can_teleport()),
            (TELEPORT_CONTROL, monster_type.control_teleport()),
            (LEVITATION, monster_type.is_floater()),
            (
                FLYING,
                monster_type.is_flyer() && !monster_type.is_floater(),
            ),
            (SWIMMING, monster_type.is_swimmer()),
            (PASSES_WALLS, monster_type.passes_walls()),
            (REGENERATION, monster_type.regenerates()),
            (REFLECTING, self.hero.current_species == PM_SILVER_DRAGON),
            (BLINDED, !monster_type.has_eyes()),
            (
                BLND_RES,
                monster_type
                    .damage_type_from_attack(AD_BLND, Some(AT_EXPL))
                    .is_some()
                    || monster_type
                        .damage_type_from_attack(AD_BLND, Some(AT_GAZE))
                        .is_some(),
            ),
        ];
        for (prop, on) in props {
            let p = &mut self.hero.properties[prop];
            if on {
                p.intrinsic |= FROMFORM;
            } else {
                p.intrinsic &= !FROMFORM;
            }
        }
        // Whether the hero flies depends on their steed, which is not known yet
        // in a game that is being restored; what it blocks is saved.
        if self.program.state.restoring == crate::game::Restoring::No {
            self.float_vs_flight();
        }
        self.hero.polymorph_senses(&mut self.context);
        if self.interface.status_lines.initialized {
            self.status_initialize(true);
        } else {
            self.display.state.redraw_status = true;
        }
        self.context.note_form_installed();
        // This has just done what that is meant to trigger.
        self.context.loop_state.lycanthropy_changes = 0;
    }
}

impl Context {
    /// Stops putting on `object`, if the hero was.
    fn stop_donning_if(&mut self, hero_extras: &HeroExtras, object: ObjectId) {
        if hero_extras.donning(self, object) {
            self.cancel_don();
        }
    }
}

impl Hero {
    /// Whether the hero is a vampire in another shape.
    /// C macro: monst.h:is_vampshifter()
    pub(crate) fn is_shifted_vampire(&self, catalog: &Catalog) -> bool {
        self.shapeshifter_species >= LOW_PM
            && catalog.monster_types[self.shapeshifter_species.index()].is_vampire()
    }

    /// Whether the hero can choose a form when awake.
    fn controls_polymorph(&self, context: &Context) -> bool {
        self.has_property(POLYMORPH_CONTROL) && !(self.stunned() || self.unaware(context))
    }
}

impl HeroExtras {
    /// Whether the hero's role or race has been genocided.
    /// C: polyself.c:ugenocided()
    pub(crate) fn is_genocided(&self, catalog: &Catalog) -> bool {
        [self.role.species, self.race.species]
            .iter()
            .any(|&s| catalog.genocided(s))
    }
}

impl Catalog {
    /// The monster class that `name` (a symbol, a description or a type)
    /// means, and the type if it is that exact.
    /// C: mondata.c:name_to_monclass()
    pub(crate) fn name_to_monster_class(&self, name: &str) -> (Option<i8>, Species) {
        let mut letters = name.chars();
        let Some(first) = letters.next() else {
            return (None, NON_PM);
        };
        if letters.next().is_none() {
            let symbol = first as u32 as i8;
            let class = nethack_data::tables::DEF_MONSYMS
                .iter()
                .skip(1)
                .position(|s| s.symbol == symbol)
                .map(|i| i as i8 + 1);
            return match class {
                Some(S_MIMIC_DEF) => (Some(S_MIMIC), NON_PM), // ']' -> 'm'
                Some(S_WORM_TAIL) => (Some(S_WORM), PM_LONG_WORM), // '~' -> 'w'
                class => (class, NON_PM),
            };
        }
        if name.eq_ignore_ascii_case("long") {
            return (None, NON_PM); // Avoid a match with "long worm tail".
        }
        let name = crate::object::names::grammar::make_singular(name.as_bytes());
        let name = String::from_utf8_lossy(&name).to_ascii_lowercase();
        match name.as_str() {
            "an" | "the" | "or" | "other" | "or other" => return (None, NON_PM),
            "long worm" => return (Some(S_WORM), PM_LONG_WORM),
            "demon" | "devil" => return (Some(S_DEMON), NON_PM),
            "bug" => return (Some(S_XAN), NON_PM),
            "fish" => return (Some(S_EEL), NON_PM),
            _ => {}
        }
        // Check monster class descriptions, at whole words.
        for (i, symbol) in nethack_data::tables::DEF_MONSYMS.iter().enumerate().skip(1) {
            let text = symbol.explanation.unwrap_or_default().to_ascii_lowercase();
            if let Some(at) = text.find(&name)
                && (at == 0 || text.as_bytes()[at - 1] == b' ')
                && matches!(text.as_bytes().get(at + name.len()), None | Some(b' '))
            {
                return (Some(i as i8), NON_PM);
            }
        }
        // Check individual species names.
        let species = crate::monster::monster_type::name_to_monster(&name, None);
        if species != NON_PM {
            return (Some(self.monster_types[species.index()].symbol), species);
        }
        (None, NON_PM)
    }
}

impl Context {
    /// Gives each completed installation of a form of the hero its own
    /// serial number.
    /// C: polyself.c:note_uasmon_install()
    fn note_form_installed(&mut self) {
        let generation = &mut self.loop_state.form_generation;
        *generation = generation
            .checked_add(1)
            .expect("a 64-bit count of forms does not overflow in a game");
    }
}

impl Hero {
    /// C macro: you.h:Upolyd
    pub fn is_polymorphed(&self) -> bool {
        self.current_species != self.original_species
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's rounddiv() in hack.c: the quotient of the magnitudes, rounded
    /// half up, with the sign of the true quotient.
    #[test]
    fn division_rounds_to_the_nearest() {
        for (x, y, expected) in [
            (7, 2, 4),
            (5, 2, 3),
            (4, 3, 1),
            (5, 3, 2),
            (1, 3, 0),
            (3, 6, 1),
            (0, 5, 0),
            (-7, 2, -4),
            (7, -2, -4),
            (-7, -2, 4),
            (-4, 3, -1),
        ] {
            assert_eq!(rounded_division(x, y), expected, "{x} / {y}");
        }
    }

    /// C's armor_to_dragon() in polyself.c: scales and scale mail of a
    /// colour are that dragon; other armor is no dragon.
    #[test]
    fn dragon_armor_names_its_dragon() {
        for (kind, expected) in [
            (GRAY_DRAGON_SCALES, PM_GRAY_DRAGON),
            (GRAY_DRAGON_SCALE_MAIL, PM_GRAY_DRAGON),
            (SILVER_DRAGON_SCALE_MAIL, PM_SILVER_DRAGON),
            (GOLD_DRAGON_SCALES, PM_GOLD_DRAGON),
            (RED_DRAGON_SCALES, PM_RED_DRAGON),
            (BLACK_DRAGON_SCALE_MAIL, PM_BLACK_DRAGON),
            (YELLOW_DRAGON_SCALES, PM_YELLOW_DRAGON),
            (LEATHER_ARMOR, NON_PM),
        ] {
            assert_eq!(armor_to_dragon(kind), expected, "{kind:?}");
        }
    }

    /// C's name_to_monclass() in mondata.c: a single symbol, the special
    /// words, a whole word of a class description, then a monster name.
    #[test]
    fn class_names_read_as_c_reads_them() {
        let catalog = Catalog::default();
        for (name, class, species) in [
            ("", None, NON_PM),
            ("d", Some(S_DOG), NON_PM),
            ("]", Some(S_MIMIC), NON_PM),
            ("~", Some(S_WORM), PM_LONG_WORM),
            ("I", Some(S_invisible), NON_PM),
            ("!", None, NON_PM),
            ("long", None, NON_PM),
            ("Long", None, NON_PM),
            ("the", None, NON_PM),
            ("long worms", Some(S_WORM), PM_LONG_WORM),
            ("devils", Some(S_DEMON), NON_PM),
            ("bug", Some(S_XAN), NON_PM),
            ("fish", Some(S_EEL), NON_PM),
            ("dog", Some(S_DOG), NON_PM),
            ("canines", Some(S_DOG), NON_PM),
            ("insect", Some(S_ANT), NON_PM),
            ("horse", Some(S_UNICORN), NON_PM),
            ("Keystone Kop", Some(S_KOP), NON_PM),
            ("mimic", Some(S_MIMIC), NON_PM),
            ("newt", Some(S_LIZARD), PM_NEWT),
            ("gnome lord", Some(S_GNOME), PM_GNOME_LEADER),
            ("wolves", Some(S_DOG), PM_WOLF),
            ("xyzzy", None, NON_PM),
        ] {
            assert_eq!(
                catalog.name_to_monster_class(name),
                (class, species),
                "{name}"
            );
        }
    }
}

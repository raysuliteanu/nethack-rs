// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from eat.c, rumors.c, timeout.c, do.c,
// attrib.c and trap.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Derek S. Ray, 2015.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! What other food does before and after it is eaten, and the changes
//! of hit points and strength it can bring.
//! C: eat.c
//! C: rumors.c
//! C: timeout.c
//! C: do.c
//! C: attrib.c
//! C: trap.c

use super::SICK_ALL;
use crate::command::item_actions::plural;
use crate::end_of_game::{Death, Killer};
use crate::game::{Game, ObjectId};
use crate::monster::traits::Creature;
use crate::tables::MonsterType;
use crate::tables::ids::*;

impl Game {
    /// Monsters near the hero that can smell flee from garlic.
    /// C: eat.c:garlic_breath()
    fn breathe_garlic(&mut self) {
        let mut next = self.level.monsters;
        while let Some(monster) = next {
            let m = self.monsters.get(monster);
            next = m.next;
            if !m.is_dead()
                && !m.is_off_map()
                && self.monster_type_of(monster).olfaction()
                && self.distance_to_hero(m.x, m.y) < 7
            {
                self.monster_flees(monster, 0, false, false);
            }
        }
    }

    /// What food `object`, not a corpse or a tin, does at the first bite:
    /// false to stop.
    /// C: eat.c:fprefx()
    pub(super) fn food_pre_effects(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (object_type, cursed, special) = (o.kind, o.cursed, o.special);
        let (age, species) = (o.age, o.corpse_species);
        let hallucinating = self.hallucination();
        let orc = self.hero_counts_as(PM_ORC, MonsterType::is_orc);
        let elf = self.hero_counts_as(PM_ELF, MonsterType::is_elf);
        let you = self.monster_types[self.hero.current_species as usize];
        match object_type {
            EGG if species == i32::from(PM_PYROLISK) => {
                if self.carried(object) {
                    self.use_up(object);
                } else {
                    self.use_up_count(object, 1);
                }
                let damage = self.rng.dice(3, 6);
                let hero = self.hero.position;
                self.explode(
                    hero.x,
                    hero.y,
                    crate::combat::explosions::MONSTER_FIREBALL,
                    damage,
                    crate::combat::explosions::BlastSource::Magic,
                    crate::combat::explosions::BlastLook::Fiery,
                    false,
                );
                return false;
            }
            EGG => {
                // C stale_egg()
                if self.moves - age > 2 * 200 {
                    self.print_message("Ugh.  Rotten egg.");
                    let n = self.intrinsic_timeout_of(VOMITING) + i64::from(self.rng.dice(10, 4));
                    self.make_vomiting(n, true);
                } else {
                    self.food_feedback(object);
                }
            }
            FOOD_RATION => {
                if self.hero.nutrition <= 200 {
                    self.print_message(if hallucinating {
                        "Oh wow, like, superior, man!"
                    } else {
                        "This food really hits the spot!"
                    });
                } else if self.hero.nutrition < 700 {
                    let stomach = self.body_part(crate::object::names::body_parts::STOMACH);
                    self.print_message(&format!("This satiates your {stomach}!"));
                }
            }
            TRIPE_RATION => {
                if you.carnivorous() && !you.humanoid() {
                    self.print_message("This tripe ration is surprisingly good!");
                } else if orc {
                    self.print_message(if hallucinating {
                        "Tastes great!  Less filling!"
                    } else {
                        "Mmm, tripe... not bad!"
                    });
                } else {
                    self.print_message("Yak - dog food!");
                    self.more_experienced(1, 0);
                    self.check_new_experience_level();
                    if self.rng.below(2) != 0 && !self.cannibal_allowed() {
                        let n = self.rng.range(self.action_context.meal.required_time, 14);
                        self.make_vomiting(i64::from(n), false);
                    }
                }
            }
            LEMBAS_WAFER if orc => self.print_message("!#?&* elf kibble!"),
            LEMBAS_WAFER if elf => self.print_message("A little goes a long way."),
            LEMBAS_WAFER | MEATBALL | MEAT_STICK | ENORMOUS_MEATBALL | MEAT_RING => {
                self.food_feedback(object);
            }
            CLOVE_OF_GARLIC if you.is_undead() => {
                let n = self.rng.range(self.action_context.meal.required_time, 5);
                self.make_vomiting(i64::from(n), false);
            }
            CLOVE_OF_GARLIC => {
                self.breathe_garlic();
                self.food_feedback(object);
            }
            SLIME_MOLD if !cursed && i32::from(special) == self.action_context.current_fruit => {
                let name = self.singular(object, Game::object_name);
                let how = if hallucinating { "primo" } else { "yummy" };
                self.print_message(&format!("My, this is a {how} {name}!"));
            }
            APPLE if cursed && !self.has_property(SLEEP_RES) => {}
            // Only a Mac's C prints this.
            APPLE if cfg!(target_os = "macos") => {
                self.print_message("Delicious!  Must be a Macintosh!");
            }
            APPLE | PEAR => {
                if hallucinating {
                    let x = self.rng.roll(100);
                    let what = if x <= 75 {
                        "Segmentation fault"
                    } else if x <= 99 {
                        "Bus error"
                    } else {
                        "Yo' mama"
                    };
                    self.print_message(&format!("{what} -- core dumped."));
                } else {
                    self.print_message("Core dumped.");
                }
            }
            _ => self.food_feedback(object),
        }
        true
    }

    /// How food `object` tastes.
    fn food_feedback(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let hallucinating = self.hallucination();
        let how = if o.cursed {
            if hallucinating { "grody!" } else { "terrible!" }
        } else if matches!(o.kind, CRAM_RATION | K_RATION | C_RATION) {
            "bland."
        } else if hallucinating {
            "gnarly!"
        } else {
            "delicious!"
        };
        let name = self.singular(object, Game::object_name);
        self.print_message(&format!("This {name} is {how}"));
    }

    /// What food `object`, not a corpse, does when it is all eaten.
    /// C: eat.c:fpostfx()
    pub(super) fn food_post_effects(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, cursed, species) = (o.kind, o.cursed, o.corpse_species);
        match object_type {
            SPRIG_OF_WOLFSBANE => {
                let you = &self.monster_types[self.hero.current_species as usize];
                if self.hero.lycanthropy >= LOW_PM || you.is_were() {
                    self.hero_turns_back(true);
                }
            }
            CARROT if self.engulfer_can_blind_hero() => {}
            CARROT => {
                let n = i64::from(self.hero.creamed);
                self.make_blinded(n, true);
            }
            FORTUNE_COOKIE => {
                let truth = self.blessing_sign(object);
                self.read_fortune_cookie(truth);
                if !self.blind() {
                    self.becomes_literate("reading the fortune inside a cookie");
                }
            }
            LUMP_OF_ROYAL_JELLY => {
                if self.hero.current_species == PM_KILLER_BEE
                    && !self.unchanging()
                    && self.become_monster(PM_QUEEN_BEE)
                {
                    return;
                }
                self.gain_strength(Some(object), 1, true);
                let n = self.rng.roll(20);
                if self.hero_polymorphed() {
                    self.royal_jelly_heals_form(if cursed { -n } else { n });
                    if !cursed {
                        self.heal_legs(0);
                    }
                    return;
                }
                self.hero.hit_points += if cursed { -n } else { n };
                self.display_state.update_status = true;
                if self.hero.hit_points > self.hero.max_hit_points {
                    if self.rng.below(17) == 0 {
                        self.set_max_hit_points(self.hero.max_hit_points + 1);
                    }
                    self.hero.hit_points = self.hero.max_hit_points;
                } else {
                    if self.hero.hit_points <= 0 {
                        self.hero_dies(Death::Poisoned, Killer::An("rotten lump of royal jelly"));
                    }
                }
                if !cursed {
                    self.heal_legs(0);
                }
            }
            EGG => {
                if species >= 0
                    && self.monster_types[species as usize].flesh_petrifies()
                    && !self.resists_stoning(Creature::Hero)
                    && !self.stone_makes_golem()
                    && !self.resists_stoning(Creature::Hero)
                    && self.hero.properties[STONED].intrinsic == 0
                {
                    let name = self.monster_types[species as usize].names[2].expect("a name");
                    self.make_stoned(5, None, Some(Killer::An(&format!("{name} egg"))));
                }
            }
            EUCALYPTUS_LEAF => {
                if self.hero.properties[SICK].intrinsic != 0 && !cursed {
                    self.make_sick(0, None, true, SICK_ALL);
                }
                if self.hero.properties[VOMITING].intrinsic != 0 && !cursed {
                    self.make_vomiting(0, true);
                }
            }
            APPLE if cursed && !self.has_property(SLEEP_RES) => {
                if self.race.species == PM_DWARF && self.hallucination() {
                    self.verbalize("Heigh-ho, ho-hum, I think I'll skip work today.");
                } else if self.deaf() || !self.flags.acoustics {
                    self.you("fall asleep.");
                } else {
                    self.you_hear("sinister laughter as you fall asleep...");
                }
                let n = self.rng.range(11, 20);
                self.fall_asleep(-n, true);
            }
            _ => {}
        }
    }

    /// Reads the fortune in a cookie: true or false as `truth` says.
    /// C: rumors.c:outrumor()
    pub(in crate::action) fn read_fortune_cookie(&mut self, truth: i32) {
        const FORTUNE: &str = "This cookie has a scrap of paper inside.";
        if self.hero.hunger_state == FAINTED {
            return;
        }
        self.print_message(FORTUNE);
        if self.blind() {
            self.print_message("What a pity that you cannot read it!");
            return;
        }
        let line = {
            // C works out the rumor before it says anything.
            self.get_rumor(truth, false)
        };
        self.print_message("It reads:");
        self.print_message(&line);
    }

    /// The hero falls asleep for `-how_long` turns.
    /// C: timeout.c:fall_asleep()
    pub(crate) fn fall_asleep(&mut self, how_long: i32, wake_message: bool) {
        self.stop_occupation();
        self.set_multi_turn(how_long);
        self.loop_state.multi_reason = Some("sleeping".to_owned());
        self.hero.fell_asleep_at = self.moves;
        self.loop_state.can_move_message = Some(
            if wake_message {
                "You wake up."
            } else {
                "You can move again."
            }
            .to_owned(),
        );
    }

    /// Heals the hero's wounded legs.
    /// C: do.c:heal_legs()
    pub(crate) fn heal_legs(&mut self, how: i32) {
        let legs = self.hero.properties[WOUNDED_LEGS];
        if legs.intrinsic == 0 && legs.extrinsic == 0 {
            return;
        }
        self.display_state.update_status = true;
        if self.hero.attribute_temporary.values[A_DEX] < 0 {
            self.hero.attribute_temporary.values[A_DEX] += 1;
        }
        if how != 2 && self.hero.steed.is_none() {
            let both = W_RINGL | W_RINGR;
            let mut name = self
                .body_part(crate::object::names::body_parts::LEG)
                .to_owned();
            if legs.extrinsic & both == both {
                name = plural(&name);
            }
            let feel = crate::object::names::grammar::verb_tense(Some(&name), "feel");
            self.your(&format!("{name} {feel} better."));
        }
        self.hero.properties[WOUNDED_LEGS].intrinsic = 0;
        self.hero.properties[WOUNDED_LEGS].extrinsic = 0;
        if how == 0 {
            self.encumbrance_message();
        }
    }

    /// Sets the hero's most hit points.
    /// C: attrib.c:setuhpmax()
    pub(crate) fn set_max_hit_points(&mut self, new_max: i32) {
        if !self.hero_polymorphed() {
            self.set_own_max_hit_points(new_max);
            return;
        }
        let hero = &mut self.hero;
        if new_max != hero.polymorph_max_hit_points || hero.polymorph_hit_points > new_max {
            hero.polymorph_max_hit_points = new_max;
            hero.polymorph_hit_points = hero.polymorph_hit_points.min(new_max);
            self.display_state.update_status = true;
        }
    }

    /// The fewest that the hero's own maximum of hit points may be cut to;
    /// `least` at a low level.
    /// C: attrib.c:minuhpmax()
    pub(crate) fn least_max_hit_points(&self, least: i32) -> i32 {
        self.hero.experience_level.max(least).max(1)
    }

    /// The hit points of the hero's present form.
    pub(crate) fn current_hit_points(&self) -> i32 {
        if self.hero_polymorphed() {
            self.hero.polymorph_hit_points
        } else {
            self.hero.hit_points
        }
    }

    /// What is left of `loss` when cutting the maximum has already taken some
    /// of the `before` hit points there were.
    /// C: attrib.c:adjuhploss()
    pub(crate) fn loss_after_lower_maximum(&self, loss: i32, before: i32) -> i32 {
        (loss - (before - self.current_hit_points()).max(0)).max(1)
    }

    /// Sets the most hit points of the hero's own form, even when polymorphed.
    /// C: attrib.c:setuhpmax()
    pub(crate) fn set_own_max_hit_points(&mut self, new_max: i32) {
        if new_max != self.hero.max_hit_points {
            self.hero.max_hit_points = new_max;
            self.hero.peak_hit_points = self.hero.peak_hit_points.max(new_max);
            self.display_state.update_status = true;
        }
        if self.hero.hit_points > self.hero.max_hit_points {
            self.hero.hit_points = self.hero.max_hit_points;
            self.display_state.update_status = true;
        }
    }

    /// The hero gains `increase` strength (a random amount if 0), or loses it
    /// to cursed `object`.
    /// C: attrib.c:gainstr()
    pub(super) fn gain_strength(
        &mut self,
        object: Option<ObjectId>,
        increase: i32,
        give_message: bool,
    ) {
        let str = i32::from(self.hero.attributes.values[A_STR]);
        let mut count = increase;
        if count == 0 {
            // C STR18(85)
            count = if str < 18 {
                if self.rng.below(4) != 0 {
                    1
                } else {
                    self.rng.roll(6)
                }
            } else if str < 18 + 85 {
                self.rng.roll(10)
            } else {
                1
            };
        }
        if object.is_some_and(|o| self.objects.get(o).cursed) {
            count = -count;
        }
        self.adjust_attribute(A_STR, count, if give_message { -1 } else { 1 });
    }

    /// The hero loses `count` strength to `killer`, and hit points if there
    /// is not that much to lose.
    /// C: attrib.c:losestr()
    pub(crate) fn lose_strength<'a>(
        &mut self,
        count: i32,
        killer: impl Into<crate::end_of_game::Killer<'a>>,
    ) {
        let mut count = count;
        let min = self.attribute_minimum(A_STR);
        let least_hit_points = self.least_max_hit_points(1);
        let was_polymorphed = self.hero_polymorphed();
        let mut str = i32::from(self.hero.attributes.values[A_STR]) - count;
        let mut damage = 0;
        while str < min {
            str += 1;
            count -= 1;
            damage += self.rng.range(4, 3);
        }
        if damage != 0 {
            self.lose_hit_points(damage, killer);
            if self.hero_polymorphed() {
                // When still polymorphed, reduce the form's maximum; never
                // below 1.
                self.set_max_hit_points((self.hero.polymorph_max_hit_points - damage).max(1));
            } else if !was_polymorphed && self.hero.max_hit_points > least_hit_points {
                // Not polymorphed now and didn't change back when taking
                // damage.
                self.set_max_hit_points((self.hero.max_hit_points - damage).max(least_hit_points));
            }
            self.display_state.update_status = true;
        }
        if count > 0 && (self.hero_polymorphed() || !was_polymorphed) {
            self.adjust_attribute(A_STR, -count, 1);
        }
    }

    /// C: attrib.c:poison_strdmg()
    pub(crate) fn poison_strength_damage<'a>(
        &mut self,
        strength_loss: i32,
        damage: i32,
        killer: impl Into<crate::end_of_game::Killer<'a>>,
    ) {
        let killer = killer.into();
        self.lose_strength(strength_loss, killer);
        self.lose_hit_points(damage, killer);
    }

    /// Something the hero opened, `item`, explodes.
    /// C: trap.c:b_trapped()
    pub(in crate::action) fn body_part_trapped(&mut self, item: &str, body_part: bool) {
        let level = self.level_difficulty();
        let damage = self
            .rng
            .roll(5 + if level < 5 { level } else { 2 + level / 2 });
        let the = self.the_upper(item);
        self.print_message(&format!("KABOOM!!  {the} was booby-trapped!"));
        self.wake_nearby_monsters(false);
        let hurts = self.maybe_half_physical_damage(damage);
        self.lose_hit_points(hurts, "explosion");
        self.exercise(A_STR, false);
        if body_part {
            self.exercise(A_CON, false);
        }
        let n = self.intrinsic_timeout_of(STUNNED) + i64::from(damage);
        self.make_stunned(n, true);
    }

    /// Damage `damage`, or half of it for a hero who resists.
    /// C macro: hack.h:Maybe_Half_Phys()
    pub(crate) fn maybe_half_physical_damage(&self, damage: i32) -> i32 {
        if self.has_property(HALF_PHDAM) {
            (damage + 1) / 2
        } else {
            damage
        }
    }
}

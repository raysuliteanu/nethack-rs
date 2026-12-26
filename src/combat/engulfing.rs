// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mhitu.c, do.c and polyself.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! Monsters that swallow the hero, gaze at them or blow up next to them.
//!
//! C: mhitu.c

use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::dungeon::teleport::RLOC_NOMSG;
use crate::end_of_game::{Death, Killer};
use crate::game::{Game, MonsterId, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::names::grammar::possessive;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Attack;
use nethack_data::tables::DamageType;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// How a monster looks whose gaze fails.
/// C: gazemu(), reactions[]
const REACTIONS: [&str; 8] = [
    "confused",
    "stunned",
    "puzzled",
    "dazzled",
    "irritated",
    "inflamed",
    "tired",
    "dulled",
];

impl Game {
    /// Monster `monster` lets the engulfed hero out, saying so if `message`.
    /// C: mhitu.c:expels()
    pub(crate) fn expel_hero(&mut self, monster: MonsterId, message: bool) {
        self.display.state.update_status = true;
        if message {
            self.report_expulsion(monster);
        }
        self.unstick_monster(monster);
        self.move_monster_next_to_with(monster, RLOC_NOMSG);
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
        // To cover for a case where it is not in a next square.
        let m = self.monsters.get(monster);
        if nethack_data::support::util::chebyshev_distance(hero, m.position) > 1 {
            self.print_message("Brrooaa...  You land hard at some distance.");
        }
        self.spot_effects(true);
    }

    /// Purple worm `engulfer` eats dropped `object` at once, if it is meat:
    /// whether it did.
    /// C: do.c:engulfer_digests_food()
    pub(crate) fn engulfer_digests_food(&mut self, engulfer: MonsterId, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (kind, species) = (o.kind, Species(o.corpse_species as i16));
        if !self
            .monsters
            .monster_type_of(&self.catalog, engulfer)
            .digests()
            || !(o.globby
                || matches!(
                    kind,
                    CORPSE | MEATBALL | ENORMOUS_MEATBALL | MEAT_RING | MEAT_STICK
                ))
        {
            return false;
        }
        // See or feel the effect.
        let what = self.the_object_with_verb(object, Some("are"));
        self.print_message(&format!("{what} instantly digested!"));
        let corpse = kind == CORPSE;
        // C macro: obj.h:polyfood()
        let polymorphs = corpse
            && (crate::monster::shapechange::shapeshifter_of(species).is_some()
                || self.catalog.monster_types[species.index()].has_damage_type(AD_POLY));
        if kind == GLOB_OF_GREEN_SLIME {
            self.change_shape(engulfer, Some(PM_GREEN_SLIME), true, false);
        } else if polymorphs {
            self.change_shape(engulfer, None, false, false);
        } else if self.objects.is_petrifying_corpse(&self.catalog, object) {
            self.petrify_monster(engulfer, true);
        } else if corpse && species == PM_WRAITH {
            self.grow_up_monster(engulfer, None);
        } else if corpse && species == PM_NURSE {
            let amount = self.monsters.get(engulfer).max_hit_points;
            self.monsters.heal_monster(engulfer, amount, 0);
            // Don't realize that sight is cured from inside.
            self.cure_monster_blindness(engulfer, false);
        }
        self.destroy_object(object); // Always used up.
        true
    }

    /// C: mhitu.c:expels()
    fn report_expulsion(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.digests() {
            self.you("get regurgitated!");
        } else if t.enfolds() {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} unfolds and you are released!"),
            );
        } else {
            let attack = t.attacks.iter().find(|a| a.kind == AT_ENGL);
            let blast = match attack.map(|a| a.damage_type) {
                _ if !t.is_whirly() => " with a squelch",
                Some(AD_ELEC) => " in a shower of sparks",
                Some(AD_COLD) => " in a blast of frost",
                _ => "",
            };
            let name = self.monster_name(monster);
            self.you(&format!("get expelled from {name}{blast}!"));
        }
    }

    /// Monster `monster` engulfs the hero, or goes on hurting them inside it.
    /// C: mhitu.c:gulpmu()
    pub(super) fn monster_engulfs_hero(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        let mut damage = self
            .rng
            .dice(attack.dice_count.into(), attack.dice_sides.into());
        let damage_type = attack.damage_type;
        if !self.hero.swallowed && !self.monster_swallows_hero(monster, attack) {
            return AttackOutcome::MISSED;
        }
        if self.hero.stuck_to != Some(monster) {
            return AttackOutcome::MISSED;
        }
        if self.hero.swallow_turns > 0 {
            self.hero.swallow_turns -= 1;
        }
        let mut physical = false;
        let mut being_digested = false;
        match damage_type {
            AD_DGST => {
                physical = true;
                being_digested = true;
                let name = self.monster_name_upper(monster);
                if self.hero.has_property(SLOW_DIGESTION) {
                    // Messages are handled below.
                    self.hero.swallow_turns = 0;
                    damage = 0;
                } else if self.hero.swallow_turns == 0 {
                    self.print_message(&format!("{name} totally digests you!"));
                    damage = self.hero.hit_points;
                    if self.hero.has_property(HALF_PHDAM) {
                        damage *= 2; // Sorry.
                    }
                } else {
                    let how = match self.hero.swallow_turns {
                        2 => " thoroughly",
                        1 => " utterly",
                        _ => "",
                    };
                    self.print_message(&format!("{name}{how} digests you!"));
                    self.exercise(A_STR, false);
                }
            }
            AD_PHYS => {
                physical = true;
                if self.monsters.get(monster).species == PM_FOG_CLOUD {
                    let breathless = self.hero.breathless(&self.catalog);
                    let t = self.creature_type(Creature::Hero);
                    let what = if t.flaming() {
                        "are smoldering out!"
                    } else if breathless {
                        "find it mildly uncomfortable."
                    } else if t.amphibious() {
                        "feel comforted."
                    } else {
                        "can barely breathe!"
                    };
                    self.you(&format!("are laden with moisture and {what}"));
                    if (self.hero.amphibious(&self.catalog) || breathless) && !t.flaming() {
                        damage = 0;
                    }
                } else {
                    let how = if self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .enfolds()
                    {
                        "being squashed"
                    } else {
                        "pummeled with debris"
                    };
                    self.you(&format!("are {how}!"));
                    self.exercise(A_STR, false);
                }
            }
            AD_ACID => {
                if self.hero.has_property(ACID_RES) {
                    self.you("are covered with a seemingly harmless goo.");
                    damage = 0;
                } else {
                    if self.hero.hallucination() {
                        self.print_message("Ouch!  You've been slimed!");
                    } else {
                        self.you("are covered in slime!  It burns!");
                    }
                    self.exercise(A_STR, false);
                }
            }
            AD_BLND => {
                self.engulfer_blinds_hero(monster, attack, damage);
                damage = 0;
            }
            AD_ELEC | AD_COLD | AD_FIRE => {
                if self.monsters.get(monster).cancelled || self.rng.below(2) == 0 {
                    damage = 0;
                } else if self.engulfer_burns_hero(damage_type) {
                    self.golem_hero_absorbs(damage_type, damage);
                    damage = 0;
                }
            }
            AD_DISE => {
                if !self.monster_infects_hero(monster) {
                    damage = 0;
                }
            }
            AD_DREN => {
                // AC magic cancellation doesn't help when engulfed.
                if !self.monsters.get(monster).cancelled && self.rng.below(4) != 0 {
                    self.drain_hero_energy(damage, false);
                }
                damage = 0;
            }
            _ => {
                physical = true;
                damage = 0;
            }
        }
        if physical {
            // Don't undo what slow and total digestion set above.
            if !being_digested {
                // Same damage reduction for AC as in hitmu().
                let armor_class = i32::from(self.hero.armor_class);
                if armor_class < 0 {
                    damage -= self.rng.roll(-armor_class);
                }
                if damage < 0 {
                    damage = 1;
                }
            }
            damage = self.hero.maybe_half_physical_damage(damage);
        }
        self.context.death_state.swallower = Some(Creature::Monster(monster));
        self.monster_damages_hero(monster, damage);
        self.context.death_state.swallower = None;
        if damage != 0 {
            self.stop_occupation();
        }
        self.engulfer_may_release_hero(monster);
        AttackOutcome::HIT
    }

    /// C: mhitu.c:gulpmu()
    fn engulfer_may_release_hero(&mut self, monster: MonsterId) {
        if !self.hero.swallowed {
            return; // Life-saving has already expelled swallowed hero.
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let hero = self.creature_type(Creature::Hero);
        if hero.touch_petrifies() && !self.resists_stoning(Creature::Monster(monster)) {
            let name = self.monster_name_upper(monster);
            let how = if t.digests() {
                "regurgitates"
            } else if t.enfolds() {
                "releases"
            } else {
                "expels"
            };
            self.print_message(&format!("{name} very hurriedly {how} you!"));
            self.expel_hero(monster, false);
        } else if self.hero.swallow_turns == 0 || hero.size >= MZ_HUGE {
            self.you(if t.digests() {
                "get regurgitated!"
            } else if t.enfolds() {
                "get released!"
            } else {
                "get expelled!"
            });
            if self.flags.verbose && t.digests() && self.hero.has_property(SLOW_DIGESTION) {
                let name = self.monster_name(monster);
                self.print_message(&format!("Obviously {name} doesn't like your taste."));
            }
            self.expel_hero(monster, false);
        }
    }

    /// Monster `monster` swallows the hero whole with `attack`; false if it
    /// fails.
    /// C: mhitu.c:gulpmu()
    fn monster_swallows_hero(&mut self, monster: MonsterId, attack: &Attack) -> bool {
        let creature = Creature::Monster(monster);
        let hero = self.hero.position;
        if !self.can_engulf(creature, Creature::Hero) {
            return false;
        }
        let in_pit = self
            .level
            .trap_at(hero)
            .is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
        if in_pit
            && self
                .level
                .object_kind_at(&self.objects, BOULDER, hero.x, hero.y)
        {
            return false;
        }
        if self.grab_fails(creature, Creature::Hero, attack) {
            return false;
        }
        if self.hero_extras.worn.ball.is_some() {
            self.lift_ball_and_chain(); // Ball&chain go away.
        }
        let m = self.monsters.get(monster);
        let (from_x, from_y) = (m.position.x, m.position.y);
        self.level.take_monster_off_map(from_x, from_y);
        self.monsters.get_mut(monster).trapped = false; // No longer on old trap.
        self.monsters
            .place_monster(&mut self.level, monster, hero.x, hero.y);
        self.hero.set_stuck_to(&mut self.display, Some(monster));
        self.update_location(hero.x, hero.y);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if let Some(steed) = self.hero.steed {
            let steed_name = self.monster_name(steed);
            let name = self.monster_name_or_someone_upper(monster);
            let how = if t.is_animal() {
                "lunges"
            } else if t.is_whirly() {
                "whirls"
            } else if t.unsolid() {
                "flows"
            } else if t.amorphous() {
                "oozes"
            } else {
                "surges"
            };
            self.urgent_message(&format!(
                "{name} {how} forward and plucks you off {steed_name}!"
            ));
            self.dismount(crate::monster::death::DismountReason::Engulfed);
        } else {
            let name = self.monster_name_upper(monster);
            let how = if t.digests() {
                "swallows you whole"
            } else if t.enfolds() {
                "folds itself around you"
            } else {
                "engulfs you"
            };
            self.urgent_message(&format!("{name} {how}!"));
        }
        self.stop_occupation();
        self.context.reset_occupations(); // Behave as if you had moved.
        if self.hero.trap_turns != 0 {
            let what = if self.hero.trap_type == crate::dungeon::trap::HOLD_WEB {
                "web"
            } else {
                "trap"
            };
            self.you(&format!("are released from the {what}!"));
            self.free_hero_from_trap(false);
        }
        self.leashes_snap_loose();
        if self.creature_type(Creature::Hero).touch_petrifies() && !self.resists_stoning(creature) {
            // Put the attacker back where it started; the resulting statue
            // will end up there.
            self.level.take_monster_off_map(hero.x, hero.y); // u.ux,u.uy
            self.monsters
                .place_monster(&mut self.level, monster, from_x, from_y);
            self.petrify_monster(monster, true);
            // Normally unstuck() would do this, but we're not fully swallowed
            // yet so that won't work here.
            if self.hero_extras.worn.ball.is_some() {
                self.place_ball_and_chain();
            }
            self.hero.set_stuck_to(&mut self.display, None);
            return true;
        }
        let messages = self.interface.windows.message;
        self.window.display_window(messages, false);
        self.recalculate_vision(2); // Hero can't see anything.
        self.hero.swallowed = true;
        // For digestion, shorter time is more dangerous; for other
        // swallowings, longer time means more chances for the swallower to
        // attack.
        let level = i32::from(self.monsters.get(monster).level);
        let turns = if attack.damage_type == AD_DGST {
            // Having good armor & high constitution makes it take longer for
            // you to be digested, but you'll end up trapped inside for longer
            // too.
            let toughness =
                i32::from(self.current_attribute(A_CON)) + 10 - i32::from(self.hero.armor_class);
            (toughness + self.rng.below(20)).max(0) / level + 3
        } else {
            // Higher level attacker takes longer to eject hero.
            self.rng.roll(level + 10 / 2)
        };
        self.hero.swallow_turns = turns.max(2) as _;
        self.swallowed(true); // Update the map display.
        if !t.flaming() {
            for object in self.objects.object_chain(self.hero_extras.inventory) {
                self.snuff_lit(object);
            }
        }
        true
    }

    /// Whether what engulfs the hero, if anything, can blind them.
    pub(crate) fn engulfer_can_blind_hero(&self) -> bool {
        self.hero
            .stuck_to
            .filter(|_| self.hero.swallowed)
            .is_some_and(|m| {
                let t = self.monsters.monster_type_of(&self.catalog, m);
                t.attack_for_damage_type(AT_ENGL, Some(AD_BLND)).is_some()
            })
    }

    /// A hero who could see again is blinded by what engulfs them; true if so.
    /// C: mhitu.c:gulp_blnd_check()
    pub(crate) fn engulfer_blinds_hero_again(&mut self) -> bool {
        if self.hero.eyes_blinded() || !self.hero.swallowed {
            return false;
        }
        let engulfer = self
            .hero
            .stuck_to
            .expect("a swallowed hero is held by the engulfer");
        let t = self.monsters.monster_type_of(&self.catalog, engulfer);
        let Some(attack) = t.attack_for_damage_type(AT_ENGL, Some(AD_BLND)).copied() else {
            return false;
        };
        let creature = Some(Creature::Monster(engulfer));
        if !self.can_blind(creature, Creature::Hero, attack.kind, None) {
            return false;
        }
        self.hero.swallow_turns += 1; // Make up for the engulfer's turn.
        self.monster_engulfs_hero(engulfer, &attack);
        true
    }

    /// C: mhitu.c:gulpmu()
    fn engulfer_blinds_hero(&mut self, monster: MonsterId, attack: &Attack, turns: i32) {
        let creature = Some(Creature::Monster(monster));
        if !self.can_blind(creature, Creature::Hero, attack.kind, None) {
            return;
        }
        let was_blinded = self.hero.eyes_blinded();
        if self.hero.blind() {
            // Keep them blind until disgorged.
            self.hero.increment_intrinsic_timeout(BLINDED, 1);
        } else {
            if !was_blinded {
                self.you_cant("see in here!");
            }
            self.make_blinded(turns.into(), false);
            if !was_blinded && !self.hero.blind() {
                self.your("vision quickly clears.");
            }
        }
    }

    /// The engulfed hero is shocked, frozen or burned: whether they resist.
    /// C: mhitu.c:gulpmu()
    fn engulfer_burns_hero(&mut self, damage_type: DamageType) -> bool {
        let hero = self.hero.position;
        if damage_type == AD_ELEC {
            self.print_message_the("air around you crackles with electricity.");
        }
        let (property, harmless, harmful) = match damage_type {
            AD_ELEC => (SHOCK_RES, "seem unhurt.", ""),
            AD_COLD => (COLD_RES, "mildly chilly.", "are freezing to death!"),
            _ => (FIRE_RES, "mildly hot.", "are burning to a crisp!"),
        };
        let resists = self.hero.has_property(property);
        if resists {
            self.shield_effect(hero.x, hero.y);
            if damage_type == AD_ELEC {
                self.you(harmless);
            } else {
                self.you_feel(harmless);
            }
        } else if damage_type != AD_ELEC {
            self.you(harmful);
        }
        if damage_type == AD_FIRE {
            self.burn_away_slime();
        }
        resists
    }

    /// A hero in the form of a golem is healed by `damage` of `damage_type`.
    /// C: polyself.c:ugolemeffects()
    pub(crate) fn golem_hero_absorbs(&mut self, damage_type: DamageType, damage: i32) {
        let healed = match (self.hero.current_species, damage_type) {
            (PM_FLESH_GOLEM, AD_ELEC) => (damage + 5) / 6, // Approx 1 per die.
            (PM_IRON_GOLEM, AD_FIRE) => damage,
            _ => 0,
        };
        let form = &mut self.hero;
        if healed != 0 && form.polymorph_hit_points < form.polymorph_max_hit_points {
            form.polymorph_hit_points =
                (form.polymorph_hit_points + healed).min(form.polymorph_max_hit_points);
            self.display.state.update_status = true;
            self.print_message("Strangely, you feel better than before.");
            self.exercise(A_STR, true);
        }
    }

    /// Monster `monster` explodes with `attack`, at the hero if it
    /// `found_hero`.
    /// C: mhitu.c:explmu()
    pub(super) fn monster_explodes_at_hero(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        found_hero: bool,
    ) -> AttackOutcome {
        if self.monsters.get(monster).cancelled {
            return AttackOutcome::MISSED;
        }
        let damage_type = attack.damage_type;
        let mut damage = self
            .rng
            .dice(attack.dice_count.into(), attack.dice_sides.into());
        // C asks whether the monster is protected, not the hero.
        let mut unaffected = self.is_defended(Creature::Monster(monster), damage_type);
        if found_hero {
            self.report_hit(monster, attack);
        } else {
            let m = self.monsters.get(monster);
            let (x, y) = (m.believed_hero_position.x, m.believed_hero_position.y);
            let name = if self.can_see_monster(monster) {
                self.monster_name_upper(monster)
            } else {
                "It".to_owned()
            };
            let what = if self.level.is_water_wall(x, y) {
                "empty water"
            } else {
                "thin air"
            };
            self.print_message(&format!("{name} explodes at a spot in {what}!"));
        }
        let mut dies = true;
        match damage_type {
            AD_COLD | AD_FIRE | AD_ELEC => {
                self.monster_explodes(monster, attack);
                dies = self.monsters.get(monster).is_dead(); // Lifesaving?
            }
            AD_BLND => {
                unaffected = self.resists_blinding(Creature::Hero);
                if found_hero && !unaffected {
                    // Sometimes you're affected even if it's invisible.
                    let level = self.hero.experience_level;
                    let bright = self.monsters.monster_visible(&self.hero, monster) || {
                        damage /= 2;
                        self.rng.roll(damage) > level
                    };
                    if bright {
                        self.you("are blinded by a blast of light!");
                        self.make_blinded(damage.into(), false);
                        if !self.hero.blind() {
                            self.your("vision quickly clears.");
                        }
                    } else if self.flags.verbose {
                        self.you("get the impression it was not terribly bright.");
                    }
                }
            }
            AD_HALU => {
                unaffected |= self.hero.blind()
                    || matches!(self.hero.current_species, PM_BLACK_LIGHT | PM_VIOLET_FUNGUS)
                    || self.creature_type(Creature::Hero).has_damage_type(AD_STUN);
                if found_hero && !unaffected {
                    if !self.hero.hallucination() {
                        self.you("are caught in a blast of kaleidoscopic light!");
                    }
                    // Avoid hallucinating the black light as it dies.
                    self.kill_monster(monster); // Remove it from map now.
                    dies = false; // Already killed (maybe lifesaved).
                    let already = self.hero.properties[HALLUC].intrinsic;
                    let changed = self.make_hallucinated(
                        already + i64::from(damage),
                        false,
                        WornSlots::empty(),
                    );
                    self.you(if changed {
                        "are freaked out."
                    } else {
                        "seem unaffected."
                    });
                }
            }
            _ => self.impossible(&format!("unknown exploder damage type {}", damage_type.0)),
        }
        if unaffected {
            self.you("seem unaffected by it.");
            self.golem_hero_absorbs(damage_type, damage);
        }
        if dies && !self.monsters.get(monster).is_dead() {
            self.kill_monster(monster);
        }
        let m = self.monsters.get(monster);
        let (x, y, dead) = (m.position.x, m.position.y, m.is_dead());
        self.wake_monsters_near(x, y, 7 * 7);
        if dead {
            AttackOutcome::AGGRESSOR_DIED
        } else {
            AttackOutcome::MISSED
        }
    }

    /// Monster `monster` gazes at the hero.
    /// C: mhitu.c:gazemu()
    pub(crate) fn monster_gazes_at_hero(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        let m = self.monsters.get(monster).clone();
        let level = i32::from(m.level);
        let meets = self.can_see_monster(monster)
            && self.display.vision.could_see(m.position.x, m.position.y)
            && m.can_see;
        if m.seen_resistances
            & crate::monster::monster_type::damage_type_seen_resistance(attack.damage_type)
            != 0
        {
            return AttackOutcome::MISSED;
        }
        let medusa = m.species == PM_MEDUSA;
        let reflects = self.hero.has_property(REFLECTING)
            && self.display.vision.could_see(m.position.x, m.position.y)
            && medusa;
        // Assumes that hero has to see monster's gaze in order to be affected.
        // When hallucinating, hero's brain doesn't register what it's seeing
        // correctly so the gaze is usually ineffective.
        let fails = (self.hero.hallucination() && self.rng.below(4) != 0)
            || (self.hero.unaware(&self.context) && !reflects)
            || m.cancelled;
        // What its failure looks like, and whether it is like that already.
        let mut reaction: Option<(usize, bool)> = None;
        match attack.damage_type {
            AD_STON => {
                if fails || !m.can_see {
                    if !self.can_see_monster(monster) {
                        // Silently.
                    } else if self.hero.unaware(&self.context) {
                        // Can't see attacker even though not blind.
                        reaction = Some((if medusa { 4 } else { 2 }, false));
                    } else if medusa && self.hero.hallucination() && self.rng.below(3) == 0 {
                        self.print_message("Someone seems overdue for a serpent cut.");
                    } else {
                        // C means to say that a cancelled Medusa "doesn't look
                        // all that ugly", but tests a variable that is -1
                        // here. UB-038, bug-compatible with C.
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} gazes ineffectually."),
                        );
                    }
                } else if reflects {
                    return self.medusa_meets_reflection(monster);
                } else if self.can_see_monster(monster)
                    && self.display.vision.could_see(m.position.x, m.position.y)
                    && !self.hero.has_property(STONE_RES)
                    && !self.hero.unaware(&self.context)
                {
                    let name = possessive(&self.monster_name(monster));
                    self.you(&format!("meet {name} gaze."));
                    self.stop_occupation();
                    if !self.stone_makes_golem() {
                        let t = self.monsters.monster_type_of(&self.catalog, monster);
                        let killer = species_name(&t, m.female);
                        self.urgent_message("You turn to stone...");
                        self.hero_dies(Death::Petrified, Killer::By(killer));
                    }
                }
            }
            AD_CONF => {
                if meets && m.special_attack_timeout == 0 && self.rng.below(5) != 0 {
                    if fails {
                        reaction = Some((0, m.confused));
                    } else {
                        let turns = self.rng.dice(3, 4);
                        let delay = turns + self.rng.below(6);
                        self.monsters.get_mut(monster).special_attack_timeout += delay;
                        if self.hero.confusion() {
                            self.you("are getting more and more confused.");
                        } else {
                            let name = possessive(&self.monster_name_upper(monster));
                            self.print_monster_message(
                                Some(monster),
                                &format!("{name} gaze confuses you!"),
                            );
                        }
                        let already = self.hero.properties[CONFUSION].intrinsic;
                        self.make_confused(already + i64::from(turns), false);
                        self.stop_occupation();
                    }
                }
            }
            AD_STUN => {
                if meets && m.special_attack_timeout == 0 && self.rng.below(5) != 0 {
                    if fails {
                        reaction = Some((1, m.stunned));
                    } else {
                        let turns = self.rng.dice(2, 6);
                        let delay = turns + self.rng.below(6);
                        self.monsters.get_mut(monster).special_attack_timeout += delay;
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} stares piercingly at you!"),
                        );
                        let already = self.hero.properties[STUNNED].intrinsic & TIMEOUT;
                        self.make_stunned(already + i64::from(turns), true);
                        self.stop_occupation();
                    }
                }
            }
            AD_BLND => {
                if self.can_see_monster(monster)
                    && !self.resists_blinding(Creature::Hero)
                    && self.hero.distance_to(m.position.x, m.position.y) <= BOLT_LIM * BOLT_LIM
                {
                    if fails {
                        let look = self.rng.range(2, 2) as usize;
                        // Archons gaze every round; we don't want cancelled
                        // ones giving the message that often.
                        let quiet = m.cancelled && m.species == PM_ARCHON && self.rng.below(5) != 0;
                        reaction = (!quiet).then_some((look, !m.can_see));
                    } else {
                        self.radiance_blinds_hero(monster, attack);
                    }
                }
            }
            AD_FIRE => {
                if meets && m.special_attack_timeout == 0 && self.rng.below(5) != 0 {
                    if fails {
                        reaction = Some((self.rng.range(2, 4) as usize, false));
                    } else {
                        self.fiery_gaze_burns_hero(monster, level);
                    }
                }
            }
            kind => self.impossible(&format!("Gaze attack {}?", kind.0)),
        }
        if let Some((look, already)) = reaction {
            let look = if self.hero.hallucination() && self.rng.below(3) != 0 {
                self.rng.below(REACTIONS.len() as i32) as usize
            } else {
                look
            };
            // Cancelled/hallucinatory feedback; monster might look "confused",
            // "stunned",&c but we don't actually set corresponding attribute.
            let name = self.monster_name_upper(monster);
            let much = if self.rng.below(3) == 0 {
                ""
            } else if already {
                "quite "
            } else if self.rng.below(2) == 0 {
                "a bit "
            } else {
                "somewhat "
            };
            let look = REACTIONS[look];
            self.print_monster_message(Some(monster), &format!("{name} looks {much}{look}."));
        }
        AttackOutcome::MISSED
    }

    /// The hero has line of sight to Medusa and reflects her gaze.
    /// C: mhitu.c:gazemu()
    fn medusa_meets_reflection(&mut self, monster: MonsterId) -> AttackOutcome {
        let seen = self.can_see_monster(monster);
        if seen {
            let name = possessive(&self.monster_name_upper(monster));
            self.hero_reflects(&format!("{name} gaze is reflected by your"), ".");
        }
        if self.monster_reflects(monster) {
            if seen {
                self.report_reflection(monster, "The gaze is reflected away by ", "!");
            }
            return AttackOutcome::MISSED;
        }
        if !self.monster_can_see_hero(monster) {
            // Probably you're invisible.
            if seen {
                let name = self.monster_name_upper(monster);
                let his = self.monster_his(monster);
                self.print_message(&format!(
                    "{name} doesn't seem to notice that {his} gaze was reflected."
                ));
            }
            return AttackOutcome::MISSED;
        }
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} is turned to stone!"));
        }
        self.context.death_state.stoned = true;
        self.hero_killed(monster);
        if self.monsters.get(monster).is_dead() {
            AttackOutcome::AGGRESSOR_DIED
        } else {
            AttackOutcome::MISSED
        }
    }

    /// C: mhitu.c:gazemu()
    fn radiance_blinds_hero(&mut self, monster: MonsterId, attack: &Attack) {
        let turns = self
            .rng
            .dice(attack.dice_count.into(), attack.dice_sides.into());
        let name = possessive(&self.monster_name(monster));
        self.you(&format!("are blinded by {name} radiance!"));
        self.make_blinded(turns.into(), false);
        self.stop_occupation();
        // Not blind at this point implies you're wearing the Eyes of the
        // Overworld; make them block this particular stun attack too.
        if self.hero.blind() {
            // We don't want to increment stun duration every time or sighted
            // hero will become incapacitated.
            let already = self.hero.properties[STUNNED].intrinsic & TIMEOUT;
            let turns = i64::from(self.rng.roll(3));
            self.make_stunned(already.max(turns), true);
        } else {
            self.your("vision quickly clears.");
        }
    }

    /// C: mhitu.c:gazemu()
    fn fiery_gaze_burns_hero(&mut self, monster: MonsterId, level: i32) {
        let damage = self.rng.dice(2, 6);
        let name = self.monster_name_upper(monster);
        self.print_monster_message(
            Some(monster),
            &format!("{name} attacks you with a fiery gaze!"),
        );
        self.stop_occupation();
        let resists = self.hero.has_property(FIRE_RES);
        if resists {
            let Coord { x, y } = self.hero.position;
            self.shield_effect(x, y);
            self.print_message_the("fire doesn't feel hot!");
            self.monsters_notice_resistance(M_SEEN_FIRE);
            let healing = self.rng.dice(12, 6);
            self.golem_hero_absorbs(AD_FIRE, healing);
        } else {
            self.monsters_forget_resistance(M_SEEN_FIRE);
        }
        self.burn_away_slime();
        if level > self.rng.below(20) {
            self.burn_armor(Creature::Hero);
        }
        if level > self.rng.below(20) {
            self.destroy_items(AD_FIRE, damage);
            let inventory = self.hero_extras.inventory;
            self.ignite_items(inventory);
        }
        if !resists {
            self.monster_damages_hero(monster, damage);
        }
    }
}

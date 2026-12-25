// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from muse.c. The Git history records each
// change and its date.
//
// Copyright (C) 1990 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! A monster burns away the green slime that is taking it over.
//!
//! C: muse.c

use crate::combat::explosions::{BlastLook, BlastSource};
use crate::combat::monster_missiles::exclamation;
use crate::display::{CLR_BRIGHT_GREEN, CLR_GREEN};
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::death::{XKILL_NOCONDUCT, XKILL_NOMSG};
use crate::monster::traits::Creature;
use crate::monster::trap_effects::FORCETRAP;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{capitalized, verb_tense};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// What burns the slime away.
enum Cure {
    Breath,
    Trap(usize),
    Object(ObjectId),
}

impl Game {
    /// `monster`, which is being slimed, tries to burn the slime away. With
    /// `by_hero` the hero gets credit and blame if it kills itself. False if it
    /// is not cured.
    /// C: muse.c:munslime()
    pub(crate) fn monster_cures_slime(&mut self, monster: MonsterId, by_hero: bool) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        if t.slimeproof() || m.eating_timeout != 0 || m.is_helpless() {
            return false;
        }
        self.monsters.get_mut(monster).strategy &= !STRAT_WAITFORU;
        let m = self.monsters.get(monster);
        // If monster can breathe fire, do so upon self.
        if !m.cancelled
            && m.special_attack_timeout == 0
            && t.attack_for_damage_type(AT_BREA, Some(AD_FIRE)).is_some()
        {
            return self.monster_burns_slime(monster, Cure::Breath, by_hero);
        }
        // Same criteria as for using defensive items.
        if t.is_animal() || t.mindless() {
            return false;
        }
        let (x, y, trapped) = (m.position.x, m.position.y, m.trapped);
        let cure = self
            .objects
            .object_chain(m.inventory)
            .into_iter()
            .find(|&o| self.burns_slime(monster, o));
        if let Some(cure) = cure {
            return self.monster_burns_slime(monster, Cure::Object(cure), by_hero);
        }
        let fire_trap = |g: &Self, at: Coord| {
            g.level
                .trap_at(at)
                .filter(|&t| i32::from(g.level.traps[t].kind) == FIRE_TRAP)
        };
        let mut trap = fire_trap(self, Coord { x, y });
        if trap.is_none() && t.speed != 0 && !trapped {
            let mut spots = Vec::new();
            for x in x - 1..=x + 1 {
                for y in y - 1..=y + 1 {
                    if crate::dungeon::level::is_on_map(x, y)
                        && self.level.accessible(x, y)
                        && self.level.monster_at_position(x, y).is_none()
                        && !self.hero.hero_at(x, y)
                    {
                        spots.push(Coord { x, y });
                    }
                }
            }
            for i in 0..spots.len() {
                let other = self.rng.range((spots.len() - i) as i32, i as i32) as usize;
                spots.swap(i, other);
                trap = fire_trap(self, spots[i]);
                if trap.is_some() {
                    break;
                }
            }
        }
        trap.is_some_and(|trap| self.monster_burns_slime(monster, Cure::Trap(trap), by_hero))
    }

    /// Whether `monster` can use `object` to burn slime away.
    /// C: muse.c:cures_sliming()
    fn burns_slime(&self, monster: MonsterId, object: ObjectId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let o = self.objects.get(object);
        match o.kind {
            SCR_FIRE => t.has_eyes() && self.monsters.get(monster).can_see && !t.has_no_hands(),
            // It will be set burning if not already.
            POT_OIL => !t.has_no_hands(),
            // Non-empty wand or horn of fire; it doesn't need hands to zap.
            WAN_FIRE => o.special > 0,
            FIRE_HORN => self.can_blow(Creature::Monster(monster)) && o.special > 0,
            _ => false,
        }
    }

    /// C: muse.c:muse_unslime()
    /// C: muse.c:green_mon()
    fn monster_burns_slime(&mut self, monster: MonsterId, cure: Cure, by_hero: bool) -> bool {
        let mut seen = self.can_see_monster(monster);
        let mut cured = true;
        let mut damage = 0;
        let mut kind = STRANGE_OBJECT;
        if seen {
            let green = !self.hero.hallucination()
                && matches!(
                    self.monsters.monster_type_of(&self.catalog, monster).color,
                    CLR_GREEN | CLR_BRIGHT_GREEN
                );
            let (name, what) = self.in_call_order(
                |g| g.monster_name_upper(monster),
                |g| {
                    if green {
                        "into ooze"
                    } else {
                        g.hero.hallucination_color(&mut g.rng, Some("green"))
                    }
                },
            );
            self.print_monster_message(Some(monster), &format!("{name} starts turning {what}."));
        }
        // Sliming causes quiet loss of enhanced speed.
        self.monster_adjust_speed(monster, -4);
        match cure {
            Cure::Trap(trap) => self.monster_uses_fire_trap(monster, trap, seen),
            Cure::Breath => {
                if seen {
                    let name = self.monster_name_upper(monster);
                    let action =
                        self.monster_verb_itself(monster, &name, "breath", Some("fire on"));
                    self.print_monster_message(Some(monster), &format!("{action}."));
                }
                if self.rng.below(3) == 0 {
                    let wait = self.rng.range(10, 5);
                    self.monsters.get_mut(monster).special_attack_timeout = wait;
                }
                let ray = if by_hero { 21 } else { -21 };
                damage = self.ray_burns_monster(monster, ray, 1);
            }
            Cure::Object(object) => {
                kind = self.objects.get(object).kind;
                match kind {
                    SCR_FIRE => {
                        self.report_reading(monster, object);
                        let m = self.monsters.get(monster);
                        let (x, y, confused) = (m.position.x, m.position.y, m.confused);
                        if confused {
                            if self.display.vision.can_see_location(x, y) {
                                self.print_message("Oh, what a pretty fire!");
                            }
                            if seen {
                                self.try_call(object);
                            }
                            self.monster_uses_up(monster, object);
                            seen = false; // Don't make it known below.
                            cured = false;
                        } else {
                            let o = self.objects.get(object);
                            let luck = i32::from(o.blessed) - i32::from(o.cursed);
                            let blast = (2 * (self.rng.range(3, 3) + 2 * luck) + 1) / 3;
                            self.monster_uses_up(monster, object);
                            // A monster's fireball, which applies the damage.
                            self.explode(
                                x,
                                y,
                                -11,
                                blast,
                                BlastSource::Scroll,
                                BlastLook::Fiery,
                                by_hero,
                            );
                        }
                    }
                    POT_OIL => {
                        let potion;
                        (potion, seen) = self.monster_drinks_burning_oil(monster, object, seen);
                        damage = self.rng.dice(3, 4);
                        self.monster_uses_up(monster, potion);
                    }
                    _ => {
                        if kind == FIRE_HORN {
                            self.monster_plays_horn(monster, object, true);
                        } else {
                            self.monster_zaps_wand(monster, object, true);
                        }
                        damage = self.ray_burns_monster(monster, if by_hero { 1 } else { -1 }, 2);
                    }
                }
            }
        }
        if damage != 0 {
            self.slime_fire_hurts(monster, damage, seen, by_hero);
        }
        if seen {
            if cured && !self.monsters.get(monster).is_dead() {
                let whose = possessive(&self.monster_name_upper(monster));
                self.print_monster_message(
                    Some(monster),
                    &format!("{whose} slime is burned away!"),
                );
            }
            if kind != STRANGE_OBJECT {
                self.make_known(kind);
            }
        }
        // Use up monster's next move.
        let moves = self.clock.moves;
        let m = self.monsters.get_mut(monster);
        m.movement -= crate::game_loop::NORMAL_SPEED as i16;
        m.last_move = moves;
        cured
    }

    /// `monster` goes into fire trap `trap`.
    /// C: muse.c:muse_unslime()
    fn monster_uses_fire_trap(&mut self, monster: MonsterId, trap: usize, seen: bool) {
        let name = if seen {
            self.monster_name_upper(monster)
        } else {
            String::new()
        };
        let t = &self.level.traps[trap];
        let (to_x, to_y) = (t.position.x, t.position.y);
        let article = if t.seen { "the" } else { "a" };
        let m = self.monsters.get(monster);
        let (x, y, worm) = (m.position.x, m.position.y, m.worm_number != 0);
        if (x, y) == (to_x, to_y) {
            if seen {
                self.print_message(&format!("{name} triggers {article} fire trap!"));
            }
        } else {
            self.level.take_monster_off_map(x, y);
            self.update_location(x, y);
            self.monsters
                .place_monster(&mut self.level, monster, to_x, to_y);
            if worm {
                self.worm_moves(monster);
            }
            self.update_location(to_x, to_y);
            if seen {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                let moves = verb_tense(Some("mon"), t.locomotion("move"));
                let onto = if t.is_floater() { "over" } else { "onto" };
                self.print_message(&format!("{name} {moves} {onto} {article} fire trap!"));
            }
        }
        self.trigger_monster_trap(monster, FORCETRAP);
    }

    /// `monster` drinks oil `potion`, lighting it first: the one it drank, and
    /// whether the hero sees that.
    /// C: muse.c:muse_unslime()
    fn monster_drinks_burning_oil(
        &mut self,
        monster: MonsterId,
        potion: ObjectId,
        seen: bool,
    ) -> (ObjectId, bool) {
        let o = self.objects.get(potion);
        let (was_lit, several) = (o.lit, o.quantity > 1);
        let potion = if several {
            self.split_object(potion, 1)
        } else {
            potion
        };
        let saw_lit = seen && !was_lit;
        if saw_lit {
            let name = self.monster_name_upper(monster);
            let what = self.a_simple_object_name(potion);
            self.print_monster_message(Some(monster), &format!("{name} ignites {what}."));
        }
        self.begin_burn(potion, was_lit);
        // Burning potion may improve visibility.
        let seen = seen || self.can_see_monster(monster);
        if seen {
            if !self.hero.unaware(&self.context) {
                self.observe_object(potion);
            }
            let who = if saw_lit {
                capitalized(self.monster_he(monster).to_owned())
            } else {
                self.monster_name_upper(monster)
            };
            let what = self.simple_object_names(potion);
            // UB-043: no period, bug-compatible with C.
            self.print_message(&format!("{who} quaffs a burning {what}"));
            self.make_known(POT_OIL);
        }
        (potion, seen)
    }

    /// `monster` has taken `damage` from burning its slime.
    /// C: muse.c:muse_unslime()
    fn slime_fire_hurts(&mut self, monster: MonsterId, damage: i32, seen: bool, by_hero: bool) {
        if !self.monsters.get(monster).is_dead() {
            if seen {
                let name = self.monster_name_upper(monster);
                let end = exclamation(damage);
                self.print_monster_message(Some(monster), &format!("{name} is burned{end}"));
            }
        } else if by_hero {
            // It killed itself but hero gets credit and blame (except for
            // pacifist conduct), so give our own message.
            if seen {
                let name = self.monster_name_upper(monster);
                let how = if self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .nonliving()
                {
                    "destroyed"
                } else {
                    "killed"
                };
                self.print_monster_message(Some(monster), &format!("{name} is {how} by the fire!"));
            }
            self.hero_kills_monster(monster, XKILL_NOMSG | XKILL_NOCONDUCT);
        } else {
            self.monster_killed(monster, Some("fire"), i32::from(AD_FIRE.0));
        }
    }
}

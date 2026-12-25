// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from were.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Werecreatures (`were.c`): changing between their human and animal forms,
//! and the animals they call.
//!
//! C: were.c

use crate::game::{Game, MonsterId};
use crate::monster::names::species_name;
use crate::monster::pet_movement::FULL_MOON;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// The other form of werecreature `species`, or `NON_PM`: not an `Option`,
/// as a caller orders it against `LOW_PM`.
/// C: were.c:counter_were()
pub(crate) fn other_were_form(species: Species) -> Species {
    match species {
        PM_WEREWOLF => PM_HUMAN_WEREWOLF,
        PM_HUMAN_WEREWOLF => PM_WEREWOLF,
        PM_WEREJACKAL => PM_HUMAN_WEREJACKAL,
        PM_HUMAN_WEREJACKAL => PM_WEREJACKAL,
        PM_WERERAT => PM_HUMAN_WERERAT,
        PM_HUMAN_WERERAT => PM_WERERAT,
        _ => NON_PM,
    }
}

/// The werecreature whose animal form is like `species`, or `NON_PM`: not
/// an `Option`, as callers compare it with `Hero::lycanthropy`, which may
/// be `NON_PM` too.
/// C: were.c:were_beastie()
pub(crate) fn were_form_like(species: Species) -> Species {
    match species {
        PM_WERERAT | PM_SEWER_RAT | PM_GIANT_RAT | PM_RABID_RAT => PM_WERERAT,
        PM_WEREJACKAL | PM_JACKAL | PM_FOX | PM_COYOTE => PM_WEREJACKAL,
        PM_WEREWOLF | PM_WOLF | PM_WARG | PM_WINTER_WOLF | PM_WINTER_WOLF_CUB => PM_WEREWOLF,
        _ => NON_PM,
    }
}

impl Game {
    /// The hero is a lycanthrope of type `species`, or no longer one if
    /// `NON_PM`.
    /// C: were.c:set_ulycn()
    pub(crate) fn set_hero_lycanthropy(&mut self, species: Species) {
        self.hero.lycanthropy = species;
        // Add or remove lycanthrope's innate intrinsics (Drain_resistance).
        self.set_hero_as_monster();
    }

    /// Once a turn, werecreature `monster` may change form.
    /// C: were.c:were_change()
    pub(super) fn maybe_change_were(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !t.is_were() {
            return;
        }
        if !t.is_human() {
            if self.rng.below(30) == 0 || self.hero.protected_from_shape_changers() {
                self.change_were(monster);
                self.context.loop_state.lycanthropy_changes += 1;
            }
            return;
        }
        if self.hero.protected_from_shape_changers() {
            return;
        }
        let full_moon = self.flags.moon_phase as i32 == FULL_MOON;
        let odds = match (self.clock.night(), full_moon) {
            (true, true) => 3,
            (true, false) => 30,
            (false, true) => 10,
            (false, false) => 50,
        };
        if self.rng.below(odds) != 0 {
            return;
        }
        self.change_were(monster);
        self.context.loop_state.lycanthropy_changes += 1;
        if !self.hero.deaf() && !self.can_see_monster(monster) {
            let howler = match self.monsters.get(monster).species {
                PM_WEREWOLF => "wolf",
                PM_WEREJACKAL => "jackal",
                _ => return,
            };
            self.you_hear(&format!("a {howler} howling at the moon."));
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.wake_monsters_near(x, y, 4 * 4);
        }
    }

    /// Changes werecreature `monster` into its other form.
    /// C: were.c:new_were()
    pub(crate) fn change_were(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Don't change to the animal form when that is prevented.
        if self.hero.protected_from_shape_changers() && t.is_human() {
            return;
        }
        let species = other_were_form(t.species_index_of());
        if species < LOW_PM {
            let name = t.names[2].unwrap_or_default();
            self.impossible(&format!("unknown lycanthrope {name}."));
            return;
        }
        if self.can_see_monster(monster) && !self.hero.hallucination() {
            let new = self.catalog.monster_types[species.index()];
            let what = if new.is_human() {
                "human"
            } else {
                // The type's name without "were".
                &species_name(&new, self.monsters.get(monster).female)[4..]
            };
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} changes into a {what}."));
        }
        self.monsters
            .get_mut(monster)
            .set_monster_species(&self.catalog.monster_types, species);
        let m = self.monsters.get_mut(monster);
        if m.is_helpless() {
            // Transformation wakens and revitalizes.
            m.sleeping = false;
            m.frozen_timeout = 0;
            m.can_move = true;
        }
        let quarter = (m.max_hit_points - m.hit_points) / 4;
        let (x, y) = (m.position.x, m.position.y);
        self.monsters.heal_monster(monster, quarter, 0);
        self.update_location(x, y);
        self.monster_breaks_armor(monster, false);
        self.monster_may_unwield(monster, false);
        self.flee_if_scared_after_change(monster);
    }

    /// Werecreature type `species` calls up to five animals next to the hero,
    /// tame if it is the hero who calls. Returns how many came, how many the
    /// hero sees, and what they are.
    /// C: were.c:were_summon()
    pub(crate) fn summon_for_were(
        &mut self,
        species: Species,
        by_hero: bool,
    ) -> (i32, i32, &'static str) {
        let (mut total, mut visible, mut kind) = (0, 0, "");
        if self.hero.protected_from_shape_changers() && !by_hero {
            return (0, 0, kind);
        }
        for _ in 0..self.rng.roll(5) {
            let animal = match species {
                PM_WERERAT | PM_HUMAN_WERERAT => {
                    kind = "rat";
                    if self.rng.below(3) != 0 {
                        PM_SEWER_RAT
                    } else if self.rng.below(3) != 0 {
                        PM_GIANT_RAT
                    } else {
                        PM_RABID_RAT
                    }
                }
                PM_WEREJACKAL | PM_HUMAN_WEREJACKAL => {
                    kind = "jackal";
                    if self.rng.below(7) != 0 {
                        PM_JACKAL
                    } else if self.rng.below(3) != 0 {
                        PM_COYOTE
                    } else {
                        PM_FOX
                    }
                }
                PM_WEREWOLF | PM_HUMAN_WEREWOLF => {
                    kind = "wolf";
                    if self.rng.below(5) != 0 {
                        PM_WOLF
                    } else if self.rng.below(2) != 0 {
                        PM_WARG
                    } else {
                        PM_WINTER_WOLF
                    }
                }
                _ => continue,
            };
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            let made = self.make_monster(
                Some(animal),
                Coord {
                    x: hero_x,
                    y: hero_y,
                },
                NO_MM_FLAGS,
            );
            if let Some(made) = made {
                total += 1;
                if self.can_see_monster(made) {
                    visible += 1;
                }
                if by_hero {
                    self.tame_monster(made, None, false);
                }
            }
        }
        (total, visible, kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn were_forms_come_in_pairs() {
        for species in [PM_WEREWOLF, PM_WEREJACKAL, PM_WERERAT] {
            let human = other_were_form(species);
            assert_ne!(human, NON_PM);
            assert_eq!(other_were_form(human), species);
            assert_eq!(were_form_like(species), species);
        }
        assert_eq!(other_were_form(PM_NEWT), NON_PM);
        assert_eq!(were_form_like(PM_LITTLE_DOG), NON_PM);
    }
}

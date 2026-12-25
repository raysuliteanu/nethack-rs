// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Statues that come to life.
//!
//! C: trap.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::object::OBJ_INVENT;
use crate::object::names::grammar::capitalized;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What brings a statue to life.
/// C: ANIMATE_NORMAL, ANIMATE_SHATTER, ANIMATE_SPELL
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationCause {
    /// A statue trap that is found or stepped on.
    Trap,
    /// A statue trap whose statue would break.
    Shattering,
    /// Stone to flesh.
    Spell,
}

/// Why a statue stays a statue.
/// C: AS_NO_MON, AS_MON_IS_UNIQUE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationFailure {
    NoMonster,
    Unique,
}

impl Game {
    /// Statue trap `trap` at `at` goes off: its first statue that can comes to
    /// life, instead of `shattering`.
    /// C: trap.c:activate_statue_trap()
    /// C: trap.c:trapeffect_statue_trap()
    pub(crate) fn statue_trap_goes_off(
        &mut self,
        trap: usize,
        at: Coord,
        shattering: bool,
    ) -> Option<MonsterId> {
        let cause = if shattering {
            AnimationCause::Shattering
        } else {
            AnimationCause::Trap
        };
        self.delete_trap(trap);
        let head = self.level.objects_at[crate::dungeon::level::cell_index(at.x, at.y)];
        let statues: Vec<_> = self
            .objects
            .next_here_chain(head)
            .into_iter()
            .filter(|&o| self.objects.get(o).kind == STATUE)
            .collect();
        let mut animated = None;
        for statue in statues {
            match self.animate_statue(statue, at, cause) {
                Ok(monster) => animated = Some(monster),
                Err(AnimationFailure::Unique) => continue,
                Err(AnimationFailure::NoMonster) => {}
            }
            break;
        }
        self.feel_or_update_location(at.x, at.y);
        animated
    }

    /// Statue `statue` comes to life at `at`, and is gone.
    /// C: trap.c:animate_statue()
    pub(crate) fn animate_statue(
        &mut self,
        statue: ObjectId,
        at: Coord,
        cause: AnimationCause,
    ) -> Result<MonsterId, AnimationFailure> {
        const GONE: &str = "that the historic statue is now gone";
        let Coord { x, y } = at;
        let o = self.objects.get(statue);
        let species = Species(o.corpse_species as i16);
        let spell = cause == AnimationCause::Spell;
        let historic =
            self.hero_extras.role.species == PM_ARCHEOLOGIST && o.special & CORPSTAT_HISTORIC != 0;
        let gender = o.special & CORPSTAT_GENDER;
        let has_traits = o.extensions.as_ref().is_some_and(|x| x.monster.is_some());
        let given_name = o.given_name().map(str::to_owned);
        let mut becomes_flesh = false;
        let other = crate::monster::revival::revives_as_other(
            &self.catalog.monster_types,
            species,
            true,
            has_traits,
        );
        // `born` is what is made, `form` what it should look like.
        let (born, form, use_traits) = if let Some(other) = other {
            // We won't be animating this statue as itself.
            let form = if other == PM_DOPPELGANGER {
                species
            } else {
                other
            };
            (other, form, false)
        } else if self.catalog.monster_types[species.index()].is_golem() && spell {
            // Statue of any golem hit by stone-to-flesh becomes flesh golem.
            becomes_flesh = species != PM_FLESH_GOLEM;
            (PM_FLESH_GOLEM, PM_FLESH_GOLEM, has_traits && !becomes_flesh)
        } else {
            (species, species, has_traits)
        };
        let monster = if use_traits {
            // Restore a petrified monster.
            let monster = self.revive_remembered_monster(statue, at, spell);
            if let Some(m) = monster
                && self.monsters.get(m).tameness != 0
                && !self.monsters.get(m).is_minion
            {
                self.make_pet_wary(m, true);
            }
            monster
        } else {
            let mut flags = NO_MINVENT
                | MM_NOMSG
                | match gender {
                    CORPSTAT_MALE => MM_MALE,
                    CORPSTAT_FEMALE => MM_FEMALE,
                    _ => NO_MM_FLAGS,
                };
            let guardian = self.catalog.monster_types[form.index()].sound == MS_GUARDIAN
                && Species(self.hero_extras.quest_info(MS_GUARDIAN)) != born;
            if (born == PM_DOPPELGANGER && form != PM_DOPPELGANGER) || guardian {
                // Statues of unique monsters from bones or wishing, and quest
                // guards from other roles.
                flags |= MM_NOCOUNTBIRTH | MM_ADJACENTOK;
                let monster = self.make_monster(Some(PM_DOPPELGANGER), Coord { x, y }, flags);
                // If hero has protection from shape changers, it can't.
                if let Some(m) = monster
                    && self.monsters.get(m).shapeshifter_species >= LOW_PM
                {
                    self.change_shape(m, Some(form), false, false);
                }
                monster
            } else {
                if spell {
                    flags |= MM_ADJACENTOK;
                }
                self.make_monster(Some(form), Coord { x, y }, flags)
            }
        };
        let Some(monster) = monster else {
            let unique = self.catalog.monster_types[species.index()].unique_corpse_statue();
            return Err(if unique {
                AnimationFailure::Unique
            } else {
                AnimationFailure::NoMonster
            });
        };
        // If statue has been named, give same name to the monster.
        if let Some(name) = given_name
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .unique_corpse_statue()
        {
            self.monsters.name_monster(monster, &name);
        }
        // Mimic statue becomes seen mimic; other hiders won't be hidden.
        if self.monsters.get(monster).appearance_kind() != 0 {
            self.reveal_mimic(monster);
        } else {
            self.monsters.get_mut(monster).undetected = false;
        }
        let m = self.monsters.get_mut(monster);
        m.sleeping = false;
        if !spell {
            // Trap always releases hostile monster.
            m.tameness = 0;
            m.peaceful = false;
            self.set_malign(monster);
        }
        self.report_animation(statue, monster, at, cause, becomes_flesh);

        // If this isn't caused by a monster using a wand of striking, there
        // might be consequences for the hero.
        if !self.context.action.monster_moving {
            // If statue is owned by a shop, hero will have to pay for it.
            if cause != AnimationCause::Trap && self.is_costly_spot(x, y) {
                let o = self.objects.get(statue);
                let owned = if o.location == OBJ_INVENT {
                    o.unpaid
                } else {
                    !o.no_charge
                };
                let room = self.level.shop_room_at(x, y);
                if owned
                    && let Some(shopkeeper) = self.shopkeeper_of(room)
                    && shopkeeper != monster
                {
                    let peaceful = self.monsters.get(shopkeeper).peaceful;
                    self.steal_from_shop(statue, x, y, peaceful, false);
                }
            }
            if historic {
                self.you_feel(&format!("guilty {GONE}."));
                self.adjust_alignment(-1);
            }
        } else if historic && self.display.vision.can_see_location(x, y) {
            self.you_feel(&format!("regret {GONE}."));
        }

        // Transfer any statue contents to monster's inventory.
        while let Some(item) = self.objects.get(statue).contents {
            self.extract_object(item);
            self.monster_pick_up(monster, item);
        }
        self.monster_wear(monster, true);
        // In case statue is wielded and hero zaps stone-to-flesh at self.
        if !self.objects.get(statue).worn_mask.is_empty() {
            self.remove_worn_item_or_chain(statue, true);
        }
        self.destroy_object(statue);
        // Avoid hiding under nothing.
        if self.hero.hero_at(x, y)
            && self.hero.hero_polymorphed()
            && self.catalog.monster_types[self.hero.current_species.index()].hides_under()
            && self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_none()
        {
            self.hero.undetected = false;
        }
        Ok(monster)
    }

    /// Says that `statue` at `at` has become `monster`.
    /// C: trap.c:animate_statue()
    fn report_animation(
        &mut self,
        statue: ObjectId,
        monster: MonsterId,
        at: Coord,
        cause: AnimationCause,
        becomes_flesh: bool,
    ) {
        let Coord { x, y } = at;
        let seen = self.can_spot_monster(monster);
        let nonliving = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .nonliving()
            || self.monsters.get(monster).is_vampire_shapeshifter();
        let what = if !seen {
            "disappears"
        } else if becomes_flesh {
            "turns into flesh"
        } else if nonliving {
            "moves"
        } else {
            "comes to life"
        };
        if self.hero.hero_at(x, y) || cause == AnimationCause::Spell {
            let m = self.monsters.get(monster);
            let room = self.level.shop_room_at(m.position.x, m.position.y);
            let shopkeeper = self.shopkeeper_of(room);
            let your = self.shopkeeper_your(statue);
            // Avoid "of a shopkeeper" if it's the shopkeeper themself.
            let name = if cause == AnimationCause::Spell
                && (shopkeeper != Some(monster) || self.objects.carried(statue))
            {
                self.object_name(statue)
            } else {
                "statue".to_owned()
            };
            let line = capitalized(format!("{your}{name}"));
            self.print_message(&format!("{line} {what}!"));
        } else if self.hero.hallucination() {
            // They don't know it's a statue.
            let name = self
                .program
                .random_monster_name(&self.catalog, &mut self.rng);
            self.print_message_the(&format!("{name} suddenly seems more animated."));
        } else if cause == AnimationCause::Shattering {
            let name = if self.display.vision.can_see_location(x, y) {
                let your = self.shopkeeper_your(statue);
                let name = self.object_name(statue);
                format!("{your}{name}")
            } else {
                "a statue".to_owned()
            };
            self.print_message(&format!("Instead of shattering, {name} suddenly {what}!"));
        } else {
            self.interface.set_message_location(x, y);
            let name = if seen {
                self.a_monster_name(monster)
            } else {
                "something".to_owned()
            };
            self.you(&format!("find {name} posing as a statue."));
            if !self.can_spot_monster(monster) && self.hero.blind() {
                self.map_invisible(x, y);
            }
            self.stop_occupation();
        }
    }
}

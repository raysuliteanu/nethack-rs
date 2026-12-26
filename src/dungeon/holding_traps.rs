// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c, zap.c and invent.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Magic that opens and closes the traps under the hero, or under the steed
//! they ride.
//!
//! C: trap.c

use crate::dungeon::trap::{
    HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_PIT, HOLD_WEB, is_hole, is_pit,
};
use crate::game::Game;
use crate::monster::trap_effects::FORCETRAP;
use nethack_data::support::coord::Coord;
use nethack_data::tables::DEFSYMS;
use nethack_data::tables::ids::*;

impl Game {
    /// What holds the hero, or their steed, lets go: whether something did.
    /// C: trap.c:openholdingtrap(), for the hero
    pub(crate) fn holding_trap_frees_hero(&mut self) -> bool {
        if self.hero.trap_turns == 0 {
            return false;
        }
        let own = self.level.trap_at(self.hero.position).is_some_and(|t| {
            let trap = &self.level.traps[t];
            trap.seen && trap.made_by_hero
        });
        let whose = if own { "your " } else { "the " };
        let symbol = |index: u32| DEFSYMS[index as usize].explanation.unwrap_or_default();
        let kind = self.hero.trap_type;
        let what = match kind {
            HOLD_LAVA => format!("{whose}molten lava"),
            // Solidified lava, so not "floor" even if within a room.
            HOLD_IN_FLOOR => format!("{whose}ground"),
            HOLD_BURIED_BALL => "your anchor".to_owned(),
            HOLD_WEB => format!("{whose}{}", symbol(S_web)),
            HOLD_PIT => format!("{whose}{}", symbol(S_pit)),
            HOLD_BEAR_TRAP => format!("{whose}{}", symbol(S_bear_trap)),
            _ => format!("{whose}trap"),
        };
        let who = match self.hero.steed {
            None => "You are".to_owned(),
            Some(steed) if kind == HOLD_BURIED_BALL => {
                format!("You and {} are", self.monster_name_your(steed))
            }
            Some(steed) => format!("{} is", self.monster_name_never_it_upper(steed)),
        };
        // Give release message before untrap in case it triggers a message.
        self.print_message(&format!("{who} released from {what}."));
        // Might float up if Levitation is being unblocked.
        self.display.vision.full_recalc = true; // Vision limits can change (pit escape).
        self.free_hero_from_trap(true);
        if self.display.vision.full_recalc {
            self.recalculate_vision(0);
        }
        true
    }

    /// A bear trap or web under the hero closes around them: whether one did.
    /// `noticed` is set if there is one.
    /// C: trap.c:closeholdingtrap(), for the hero
    pub(crate) fn holding_trap_closes_on_hero(&mut self, noticed: &mut bool) -> bool {
        self.trap_springs_under_hero(noticed, |kind| matches!(kind, BEAR_TRAP | WEB))
    }

    /// The trap door, or the falling rock trap, under the hero opens, or
    /// unless `trapdoor_only`, a hole or pit takes them: whether they are
    /// trapped then. `noticed` is set if there is one.
    /// C: trap.c:openfallingtrap(), for the hero
    pub(crate) fn falling_trap_opens_under_hero(
        &mut self,
        trapdoor_only: bool,
        noticed: &mut bool,
    ) -> bool {
        let kinds = if trapdoor_only {
            |kind| matches!(kind, TRAPDOOR | ROCKTRAP)
        } else {
            |kind| matches!(kind, TRAPDOOR | ROCKTRAP) || is_hole(kind) || is_pit(kind)
        };
        self.trap_springs_under_hero(noticed, kinds)
    }

    fn trap_springs_under_hero(&mut self, noticed: &mut bool, kinds: fn(i32) -> bool) -> bool {
        let Some(trap) = self.level.trap_at(self.hero.position) else {
            return false;
        };
        if !kinds(i32::from(self.level.traps[trap].kind)) || self.hero.trap_turns != 0 {
            return false;
        }
        *noticed = true;
        self.trigger_trap(trap, FORCETRAP);
        self.hero.trap_turns != 0
    }

    /// The hero zaps `wand` down at a trap door or hole: locking makes a hole a
    /// trap door and, with `striking`, a trap door becomes a hole. Whether the
    /// hero sees what happens.
    /// C: zap.c:zap_updown()
    pub(crate) fn zap_changes_hole(&mut self, striking: bool) -> bool {
        let hero = self.hero.position;
        let Some(trap) = self.level.trap_at(hero) else {
            return false;
        };
        let kind = i32::from(self.level.traps[trap].kind);
        let seen = self.level.traps[trap].seen;
        if striking && kind == TRAPDOOR {
            // Striking transforms trapdoor into hole.
            self.print_message(if seen {
                "The trapdoor beneath you shatters."
            } else if self.hero.blind() {
                "Something beneath you shatters."
            } else {
                "There's a trapdoor beneath you; it shatters."
            });
            let t = &mut self.level.traps[trap];
            t.kind = HOLE as u8;
            t.seen = true;
            self.update_location(hero.x, hero.y);
            // Might fall down hole.
            self.trigger_trap(trap, crate::monster::movement::NO_TRAP_FLAGS);
            return seen;
        }
        if !striking && kind == HOLE {
            // Locking transforms hole into trapdoor.
            self.level.traps[trap].kind = TRAPDOOR as u8;
            if self.hero.blind() || !seen {
                let what = if self.level.is_ice(hero.x, hero.y) {
                    "frost"
                } else {
                    "dust"
                };
                self.print_message(&format!("Some {what} swirls beneath you."));
                return false;
            }
            self.update_location(hero.x, hero.y);
            self.print_message("A trapdoor appears beneath you.");
            // Hadn't fallen down hole; won't fall now.
            return true;
        }
        false
    }

    /// Shows what is buried at (`x`, `y`), or lies under water or lava there:
    /// how many things.
    /// C: invent.c:display_binventory()
    /// C: invent.c:only_here()
    pub(crate) fn display_buried_objects(&mut self, x: i16, y: i16, as_if_seen: bool) -> usize {
        use crate::object::pickup::ObjectListFlags;
        const PICK_NONE: i32 = 0;
        let mut below = 0;
        let mut under_what = "here";
        let pile = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        if self.is_pool_or_lava(x, y)
            && !self.underwater()
            && let Some(top) = pile
        {
            let liquid = if self.is_pool(x, y) { "water" } else { "lava" };
            let liquid = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, liquid);
            let things = self.objects.next_here_chain(pile);
            below = things.len();
            if below == 1 {
                let several = self.objects.is_plural(&self.catalog, top);
                let name = self.full_object_name(top);
                let are = if several { "are" } else { "is" };
                self.there(&format!("{are} {name} under the {liquid} here."));
                // "Pair of boots" is singular but "beneath it" sounds strange.
                under_what = if several || self.objects.pair_of(&self.catalog, top) {
                    "under them"
                } else {
                    "beneath it"
                };
            } else {
                let title = format!("Things that are under the {liquid} here:");
                self.query_object_list(
                    &title,
                    &things,
                    ObjectListFlags {
                        by_next_here: true,
                        ..Default::default()
                    },
                    PICK_NONE,
                );
                under_what = "beneath them";
            }
        }
        let buried: Vec<_> = self
            .objects
            .object_chain(self.level.buried_objects)
            .into_iter()
            .filter(|&o| {
                let o = self.objects.get(o);
                o.position == (Coord { x, y })
            })
            .collect();
        if as_if_seen {
            for &object in &buried {
                self.observe_object(object);
            }
        }
        if !buried.is_empty() {
            // "Buried here", but vary if we've already shown underwater items.
            let title = format!("Things that are buried {under_what}:");
            let flags = ObjectListFlags {
                in_inventory_order: true,
                ..Default::default()
            };
            self.query_object_list(&title, &buried, flags, PICK_NONE);
        }
        buried.len() + below
    }
}

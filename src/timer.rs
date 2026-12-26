// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from timeout.c, eat.c, mkobj.c, apply.c and
// dig.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The timer queue of `timeout.c`: events due on a later turn, attached to
//! an object, a monster, a location or the game, kept in C's order.
//!
//! C: timeout.c

use crate::display::Display;
use crate::end_of_game::game_panic;
use crate::game::Clock;
use crate::game::Hero;
use crate::game::{Game, LevelExtras, MonsterId, ObjectId};
use crate::hero::attributes::TIMEOUT;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;

/// What a timer does when it goes off.
/// C: enum timeout_types
pub(crate) const ROT_ORGANIC: i16 = 0;
pub(crate) const ROT_CORPSE: i16 = 1;
pub(crate) const REVIVE_MON: i16 = 2;
pub(crate) const ZOMBIFY_MON: i16 = 3;
pub const BURN_OBJECT: i16 = 4;
pub(crate) const HATCH_EGG: i16 = 5;
pub(crate) const FIG_TRANSFORM: i16 = 6;
pub(crate) const SHRINK_GLOB: i16 = 7;
pub(crate) const MELT_ICE_AWAY: i16 = 8;
const NUM_TIME_FUNCS: i16 = 9;

/// The names that reports have for these.
/// C: timeout_funcs[]
pub(crate) const TIMER_NAMES: [&str; NUM_TIME_FUNCS as usize] = [
    "rot_organic",
    "rot_corpse",
    "revive_mon",
    "zombify_mon",
    "burn_object",
    "hatch_egg",
    "fig_transform",
    "shrink_glob",
    "melt_ice_away",
];

/// What a timer belongs to.
/// C: TIMER_LEVEL and the other `TIMER_*`
pub const TIMER_LEVEL: i16 = 1;
pub const TIMER_GLOBAL: i16 = 2;
pub const TIMER_OBJECT: i16 = 3;
pub const TIMER_MONSTER: i16 = 4;

/// The longest an egg stays unhatched.
/// C: MAX_EGG_HATCH_TIME
const MAX_EGG_HATCH_TIME: i32 = 200;

/// What a timer is attached to; C keeps it in an `anything` union, chosen
/// by the timer's kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerArg {
    Object(ObjectId),
    Monster(MonsterId),
    /// A location, for level timers (C packs it into a long).
    Location(Coord),
    Global(i64),
}

/// One pending timer.
/// C: timer_element
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// The turn it goes off on.
    pub timeout: i64,
    /// C: tid
    pub id: u64,
    pub kind: i16,
    /// C: func_index
    pub function_index: i16,
    /// C: arg
    pub argument: TimerArg,
    pub needs_fixup: bool,
}

impl Game {
    /// Starts timer `function_index` of `kind` for `arg`, going off `when`
    /// turns from now, unless `arg` already has that timer. The queue is
    /// kept in timeout order, a new timer going before others due on the
    /// same turn.
    ///
    /// C reports a duplicate with impossible() and panics on a bad kind or
    /// function.
    /// C: timeout.c:start_timer()
    pub(crate) fn start_timer(
        &mut self,
        when: i64,
        kind: i16,
        index_of_function: i16,
        arg: TimerArg,
    ) -> bool {
        if !((TIMER_LEVEL..=TIMER_MONSTER).contains(&kind)
            && (0..NUM_TIME_FUNCS).contains(&index_of_function))
        {
            let kind_name = match kind {
                0 => "none",
                TIMER_LEVEL => "level",
                TIMER_GLOBAL => "global",
                TIMER_OBJECT => "object",
                TIMER_MONSTER => "monster",
                _ => "unknown",
            };
            game_panic(format_args!(
                "start_timer ({kind_name}: {index_of_function})"
            ));
        }
        if self
            .level_extras
            .timers
            .iter()
            .any(|t| t.kind == kind && t.function_index == index_of_function && t.argument == arg)
        {
            let name = TIMER_NAMES[index_of_function as usize];
            self.impossible(&format!(
                "Attempted to start duplicate {name} timer, aborted."
            ));
            return false;
        }
        let timer = Timer {
            timeout: self.clock.moves + when,
            id: self.level_extras.next_timer_id,
            kind,
            function_index: index_of_function,
            argument: arg,
            needs_fixup: false,
        };
        self.level_extras.next_timer_id = self.level_extras.next_timer_id.wrapping_add(1);
        self.level_extras.insert_timer(timer);
        if let (TIMER_OBJECT, TimerArg::Object(object)) = (kind, arg) {
            // C's 16-bit count, which a damaged file can start at its limit.
            let count = &mut self.objects.get_mut(object).timer_count;
            *count = count.wrapping_add(1);
        }
        true
    }

    /// Stops timer `function_index` for `arg`, returning the turns it had left,
    /// or 0 if there was none.
    /// C: timeout.c:stop_timer()
    pub(crate) fn stop_timer(&mut self, index_of_function: i16, arg: TimerArg) -> i64 {
        let Some(doomed) = self.level_extras.remove_timer(index_of_function, arg) else {
            return 0;
        };
        if let (TIMER_OBJECT, TimerArg::Object(object)) = (doomed.kind, arg) {
            let count = &mut self.objects.get_mut(object).timer_count;
            *count = count.wrapping_sub(1);
        }
        if let (BURN_OBJECT, TimerArg::Object(object)) = (doomed.function_index, arg) {
            self.cleanup_burn(object, doomed.timeout);
        }
        doomed.timeout - self.clock.moves
    }

    /// Stops every timer of object `object`.
    /// C: timeout.c:obj_stop_timers()
    pub(crate) fn object_stop_timers(&mut self, object: ObjectId) {
        let arg = TimerArg::Object(object);
        let burning = self
            .level_extras
            .timers
            .iter()
            .find(|t| {
                t.kind == TIMER_OBJECT && t.argument == arg && t.function_index == BURN_OBJECT
            })
            .copied();
        self.level_extras
            .timers
            .retain(|t| !(t.kind == TIMER_OBJECT && t.argument == arg));
        if let Some(burn) = burning {
            self.cleanup_burn(object, burn.timeout);
        }
        self.objects.get_mut(object).timer_count = 0;
    }

    /// Decides whether and when egg `egg` hatches, replacing any hatch
    /// timer it has; `when` 0 picks a random time.
    /// C: timeout.c:attach_egg_hatch_timeout()
    pub(crate) fn attach_egg_hatch_timeout(&mut self, egg: ObjectId, when: i64) {
        let arg = TimerArg::Object(egg);
        self.stop_timer(HATCH_EGG, arg);
        let mut when = when;
        if when == 0 {
            for i in (MAX_EGG_HATCH_TIME - 50 + 1)..=MAX_EGG_HATCH_TIME {
                if self.rng.roll(i) > 150 {
                    when = i64::from(i);
                    break;
                }
            }
        }
        if when != 0 {
            self.start_timer(when, TIMER_OBJECT, HATCH_EGG, arg);
        }
    }

    /// Gives object `destination` a copy of each timer of object `source`.
    /// C: timeout.c:obj_split_timers()
    pub(crate) fn object_split_timers(&mut self, source: ObjectId, destination: ObjectId) {
        let copies: Vec<Timer> = self
            .level_extras
            .timers
            .iter()
            .filter(|t| t.kind == TIMER_OBJECT && t.argument == TimerArg::Object(source))
            .copied()
            .collect();
        for t in copies {
            self.start_timer(
                t.timeout - self.clock.moves,
                TIMER_OBJECT,
                t.function_index,
                TimerArg::Object(destination),
            );
        }
    }
}

impl LevelExtras {
    /// C: timeout.c:insert_timer()
    pub(crate) fn insert_timer(&mut self, timer: Timer) {
        let at = self
            .timers
            .iter()
            .position(|t| t.timeout >= timer.timeout)
            .unwrap_or(self.timers.len());
        self.timers.insert(at, timer);
    }

    /// Removes the first timer `function_index` for `arg`.
    /// C: timeout.c:remove_timer()
    fn remove_timer(&mut self, index_of_function: i16, arg: TimerArg) -> Option<Timer> {
        let at = self
            .timers
            .iter()
            .position(|t| t.function_index == index_of_function && t.argument == arg)?;
        Some(self.timers.remove(at))
    }

    /// The turn timer `function_index` for `arg` goes off, or 0 if none.
    /// C: timeout.c:peek_timer()
    pub(crate) fn peek_timer(&self, index_of_function: i16, arg: TimerArg) -> i64 {
        self.timers
            .iter()
            .find(|t| t.function_index == index_of_function && t.argument == arg)
            .map_or(0, |t| t.timeout)
    }

    /// How long until level timer `function_index` at `at` goes off; 0
    /// if there is none.
    /// C: timeout.c:spot_time_left()
    /// C: timeout.c:spot_time_expires()
    pub(crate) fn spot_time_left(&self, clock: &Clock, at: Coord, function_index: i16) -> i64 {
        let arg = TimerArg::Location(at);
        self.timers
            .iter()
            .find(|t| {
                t.kind == TIMER_LEVEL && t.function_index == function_index && t.argument == arg
            })
            .map_or(0, |t| t.timeout - clock.moves)
    }

    /// Stops every level timer `function_index` at `(x, y)`. MELT_ICE_AWAY, the
    /// only level timer, has no cleanup function.
    /// C: timeout.c:spot_stop_timers()
    pub(crate) fn spot_stop_timers(&mut self, x: i16, y: i16, index_of_function: i16) {
        let arg = TimerArg::Location(Coord { x, y });
        self.timers.retain(|t| {
            !(t.kind == TIMER_LEVEL && t.function_index == index_of_function && t.argument == arg)
        });
    }
}

impl Game {
    /// Once a turn: luck times out, the hero's timed troubles count down
    /// and end, and the timers that are due go off.
    /// C: timeout.c:nh_timeout()
    /// C: timeout.c:sleep_dialogue()
    pub(crate) fn process_timeouts(&mut self) {
        use nethack_data::tables::ids::*;
        let mut base_luck = i8::from(self.flags.moon_phase == 4);
        if self.flags.friday_13th {
            base_luck -= 1;
        }
        if self.hero_extras.quest_status.killed_leader {
            base_luck -= 4;
        }
        if self.hero_extras.role.species == PM_ARCHEOLOGIST
            && self
                .hero_extras
                .worn
                .helmet
                .is_some_and(|h| self.objects.get(h).kind == FEDORA)
        {
            base_luck += 1;
        }
        let period = if self.hero.special_items.amulet || self.hero.god_anger != 0 {
            300
        } else {
            600
        };
        if self.hero.luck != base_luck && self.clock.moves % period == 0 {
            // Cursed luckstones stop bad luck from timing out, blessed
            // ones good luck, others both.
            let time_luck = self.stone_luck(false);
            let no_luckstone = self
                .hero_extras
                .carrying(&self.objects, LUCKSTONE)
                .is_none()
                && self.stone_luck(true) == 0;
            if self.hero.luck > base_luck && (no_luckstone || time_luck < 0) {
                self.hero.luck -= 1;
            } else if self.hero.luck < base_luck && (no_luckstone || time_luck > 0) {
                self.hero.luck += 1;
            }
        }
        if self.hero.invulnerable {
            // Things past this point could kill the hero.
            return;
        }
        let p = self.hero.properties;
        let timed = |prop: u8| p[prop].intrinsic & TIMEOUT != 0;
        if p[STONED].intrinsic != 0 {
            self.petrification_advances();
        }
        if self.hero.properties[SLIMED].intrinsic != 0 {
            self.slime_dialogue();
        }
        if self.hero.properties[VOMITING].intrinsic != 0 {
            self.vomiting_dialogue();
        }
        if p[STRANGLED].intrinsic != 0 {
            self.choke_dialogue();
        }
        if self.hero.properties[SICK].intrinsic != 0 {
            self.sickness_dialogue();
        }
        if timed(LEVITATION) {
            self.levitation_dialogue();
        }
        if timed(PASSES_WALLS) {
            self.phasing_dialogue();
        }
        if timed(MAGICAL_BREATHING) {
            self.gas_dialogue();
        }
        if self.hero.properties[SLEEPY].intrinsic & TIMEOUT == 4 {
            self.you("yawn.");
        }
        if self.hero.polymorph_turns_left != 0 {
            self.hero.polymorph_turns_left -= 1;
            if self.hero.polymorph_turns_left == 0 {
                let t = &self.catalog.monster_types[self.hero.current_species.index()];
                let (level, were) = (i32::from(t.level), t.is_were());
                if self.hero.unchanging() {
                    self.hero.polymorph_turns_left = self.rng.roll(100 * level + 1);
                } else if were {
                    self.hero_turns_back(false);
                } else {
                    self.return_to_own_form();
                }
            }
        }
        if self.hero.creamed != 0 {
            self.hero.creamed -= 1;
        }
        // Dissipate spell-based protection.
        if self.hero.spell_protection_timeout != 0 {
            self.hero.spell_protection_timeout -= 1;
            if self.hero.spell_protection_timeout == 0 && self.hero.spell_protection != 0 {
                self.hero.spell_protection_timeout = self.hero.spell_protection_period;
                self.hero.spell_protection -= 1;
                self.find_armor_class();
                if !self.hero.blind() {
                    let color = self.hero.hallucination_color(&mut self.rng, Some("golden"));
                    let msg = format!(
                        "The {color} haze around you {}.",
                        if self.hero.spell_protection != 0 {
                            "becomes less dense"
                        } else {
                            "disappears"
                        }
                    );
                    self.message_no_repeat(&msg);
                }
            }
        }
        if self.hero.gallop_turns != 0 {
            self.hero.gallop_turns -= 1;
            if let Some(steed) = self.hero.steed.filter(|_| self.hero.gallop_turns == 0) {
                let name = self.monster_name_upper(steed);
                self.print_message(&format!("{name} stops galloping."));
            }
        }
        let was_flying = self.flying();
        for i in 0..self.hero.properties.0.len() {
            let property = &mut self.hero.properties.0[i];
            if property.intrinsic & TIMEOUT != 0 {
                property.intrinsic -= 1;
                if property.intrinsic & TIMEOUT == 0 {
                    self.prop_times_out(i as u8, was_flying);
                }
            }
        }
        self.run_timers();
    }

    /// What turning to slime is like.
    /// C: timeout.c:slime_dialogue()
    fn slime_dialogue(&mut self) {
        use nethack_data::tables::ids::*;
        let turns = self.hero.properties[SLIMED].intrinsic & TIMEOUT;
        let half = turns / 2;
        if turns == 1 {
            // Display as green slime during "You have become green slime."
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_MONSTER;
            self.hero.appearance = PM_GREEN_SLIME.0 as u32;
            // No message given when turns is odd, so no automatic update of
            // self; force one.
            let hero = self.hero.position;
            self.update_location(hero.x, hero.y);
        }
        if turns % 2 != 0 && half < 5 {
            let no_limbs =
                self.catalog.monster_types[self.hero.current_species.index()].has_no_limbs();
            let text = match half {
                4 if self.hero.blind() => None,
                4 => {
                    let green = self.hero.hallucination_color(&mut self.rng, Some("green"));
                    Some(format!("You are turning a little {green}."))
                }
                3 if no_limbs => Some("Your extremities are getting oozy.".to_owned()),
                3 => Some("Your limbs are getting oozy.".to_owned()),
                2 => Some("Your skin begins to peel away.".to_owned()),
                _ => {
                    let what = if self.hero.hallucination() {
                        crate::object::names::grammar::an(
                            &self
                                .program
                                .random_monster_name(&self.catalog, &mut self.rng),
                        )
                    } else {
                        "a green slime".to_owned()
                    };
                    let how = if half == 1 {
                        "are turning into"
                    } else {
                        "have become"
                    };
                    Some(format!("You {how} {what}."))
                }
            };
            if let Some(text) = text {
                self.urgent_message(&text);
            }
        }
        match half {
            3 => {
                // Limbs becoming oozy: lose intrinsic speed.
                self.hero.properties[FAST].intrinsic = 0;
                if !self.popeye_hopes(SLIMED) {
                    self.stop_occupation();
                }
                if self.context.multi_turn > 0 {
                    self.set_multi_turn(0);
                }
            }
            2 => {
                // Skin begins to peel.
                let deaf = self.hero.properties[DEAF].intrinsic & TIMEOUT;
                if deaf > 0 && deaf < 5 {
                    self.hero.set_intrinsic_timeout(DEAF, 5);
                }
            }
            1 if self.hero.properties[STONED].intrinsic != 0 => {
                // If also turning to stone, stop doing that (no message).
                self.make_stoned(0, None, None);
            }
            _ => {}
        }
        self.exercise(A_DEX, false);
    }

    /// The hero has turned into slime.
    /// C: timeout.c:slimed_to_death()
    fn slimed_to_death(&mut self) {
        use crate::end_of_game::{Death, DelayedKiller, Killer};
        use nethack_data::tables::ids::*;
        let killer = self.context.delayed_killer_of(SLIMED);
        self.context.free_killer(SLIMED);
        // Redundant: becoming a green slime cures sliming.
        if self.hero.is_polymorphed() && self.hero.current_species == PM_GREEN_SLIME {
            return;
        }
        let named = killer.as_ref().filter(|killer| !killer.name.is_empty());
        let killer = named.map_or(
            Killer::Plain("turned into green slime"),
            DelayedKiller::as_killer,
        );
        // Polymorph into a green slime, which might destroy some worn armor
        // (potentially affecting bones); becoming one updates the hero's light
        // source to match the new form. Temporarily ungenocide if necessary.
        let slime = PM_GREEN_SLIME.index();
        let flags = self.catalog.monster_vitals[slime].flags;
        self.catalog.monster_vitals[slime].flags = flags & !G_GENOD;
        self.become_monster(PM_GREEN_SLIME);
        self.catalog.monster_vitals[slime].flags = flags;
        // Affects final disclosure.
        self.hero.properties[SLIMED].intrinsic |= I_SPECIAL;
        self.hero_dies(Death::Slimed, killer);
        // Life-saved; even so, hero still has turned into green slime.
        self.hero.properties[SLIMED].intrinsic &= !I_SPECIAL;
        self.display.state.update_status = true;
        if flags.intersects(G_GENOD) {
            let declined = crate::interface::message::PLNMSG_OK_DONT_DIE;
            self.urgent_message(if self.options.instance_flags.last_msg == declined {
                "Yes, you do.  Green slime has been genocided..."
            } else {
                "Unfortunately, green slime has been genocided..."
            });
            self.hero_dies(Death::Genocided, Killer::By("slimicide"));
        }
    }

    /// The hero's illness kills them.
    /// C: timeout.c:nh_timeout()
    /// C: timeout.c:done_timeout()
    fn hero_dies_of_illness(&mut self) {
        use crate::end_of_game::{Death, Killer};
        use nethack_data::tables::ids::{G_UNIQ, LOW_PM, SICK};
        self.urgent_message("You die from your illness.");
        let killer = self.context.delayed_killer_of(SICK);
        self.context.free_killer(SICK);
        let mut proper = killer.as_ref().is_some_and(|k| k.proper);
        let mut cause = killer.map(|k| k.name).unwrap_or_default();
        let species = crate::monster::monster_type::name_to_monster(&cause, None);
        if species >= LOW_PM {
            let t = self.catalog.monster_types[species.index()];
            if t.type_is_proper_name() {
                proper = true;
            } else if t.generation_flags.intersects(G_UNIQ) {
                cause = self.catalog.the(&mut self.program, &cause);
                proper = true;
            }
        }
        // Affects final disclosure.
        self.hero.properties[SICK].intrinsic |= nethack_data::tables::ids::I_SPECIAL;
        self.hero_dies(
            Death::Poisoned,
            if proper {
                Killer::By(&cause)
            } else {
                Killer::An(&cause)
            },
        );
        // Life-saved.
        self.hero.properties[SICK].intrinsic &= !nethack_data::tables::ids::I_SPECIAL;
        self.display.state.update_status = true;
        self.hero.sickness_type = 0;
    }

    /// The hero will soon stop passing through walls.
    /// C: timeout.c:phaze_dialogue()
    fn phasing_dialogue(&mut self) {
        let p = self.hero.properties[nethack_data::tables::ids::PASSES_WALLS];
        if p.extrinsic.is_empty() && p.intrinsic & !TIMEOUT == 0 {
            match p.intrinsic & TIMEOUT {
                5 => self.print_message("You start to feel bloated."),
                3 => self.print_message("You are feeling rather flabby."),
                _ => {}
            }
        }
    }

    /// The hero will soon need to breathe the gas around them again.
    /// C: timeout.c:region_dialogue()
    fn gas_dialogue(&mut self) {
        use nethack_data::tables::ids::MAGICAL_BREATHING;
        let turns = self.hero.properties[MAGICAL_BREATHING].intrinsic & TIMEOUT;
        // The hero might have moved out of the gas cloud, or not breathe.
        self.hero.properties[MAGICAL_BREATHING].intrinsic &= !TIMEOUT;
        let in_danger = !self.hero.breathless(&self.catalog) && self.region_danger();
        self.hero.properties[MAGICAL_BREATHING].intrinsic |= turns;
        match turns {
            5 if in_danger => self.print_message("You seem to have some trouble breathing."),
            3 if in_danger => self.print_message("The air here seems foul."),
            _ => {}
        }
    }

    /// Timed property `prop` runs out.
    /// C: timeout.c:nh_timeout()
    fn prop_times_out(&mut self, prop: u8, was_flying: bool) {
        use crate::action::eat::{SICK_ALL, SICK_NONVOMITABLE};
        use crate::end_of_game::{Death, DelayedKiller, Killer};
        use nethack_data::tables::ids::*;
        match prop {
            SLIMED => self.slimed_to_death(),
            STONED => {
                let killer = self.context.delayed_killer_of(STONED);
                self.context.free_killer(STONED);
                // Affects final disclosure.
                self.hero.properties[STONED].intrinsic |= I_SPECIAL;
                let killer = killer.as_ref().map_or(
                    Killer::Plain("killed by petrification"),
                    DelayedKiller::as_killer,
                );
                self.hero_dies(Death::Petrified, killer);
                self.hero.survive_timeout(&mut self.display, STONED);
            }
            STRANGLED => {
                let cause = if self.hero.buried {
                    "suffocation"
                } else {
                    "strangulation"
                };
                self.hero.properties[STRANGLED].intrinsic |= I_SPECIAL;
                self.hero_dies(Death::Died, Killer::By(cause));
                self.hero.survive_timeout(&mut self.display, STRANGLED);
                // Must be declining to die in wizard or explore mode; treat it
                // like being cured of strangulation by prayer.
                if let Some(amulet) = self.hero_extras.worn.amulet
                    && self.objects.get(amulet).kind == AMULET_OF_STRANGULATION
                {
                    self.your("amulet vanishes!");
                    self.use_up(amulet);
                }
            }
            VOMITING => self.make_vomiting(0, true),
            SICK => {
                // Only food poisoning can be survived.
                if self.hero.sickness_type & SICK_NONVOMITABLE != 0
                    || self.rng.below(100) >= i32::from(self.current_attribute(A_CON))
                {
                    return self.hero_dies_of_illness();
                }
                self.you("have recovered from your illness.");
                self.make_sick(0, None, false, SICK_ALL);
                self.exercise(A_CON, false);
                self.adjust_attribute(A_CON, -1, 1);
            }
            FAST => {
                if !self.hero.very_fast() {
                    let how = if self.hero.fast() { " a bit" } else { "" };
                    self.you_feel(&format!("yourself slow down{how}."));
                }
            }
            CONFUSION => {
                // For make_confused() to have something to end.
                self.hero.set_intrinsic_timeout(CONFUSION, 1);
                self.make_confused(0, true);
                if !self.hero.has_property(CONFUSION) {
                    self.stop_occupation();
                }
            }
            STUNNED => {
                self.hero.set_intrinsic_timeout(STUNNED, 1);
                self.make_stunned(0, true);
                if !self.hero.has_property(STUNNED) {
                    self.stop_occupation();
                }
            }
            BLINDED => {
                let was_blind = self.hero.blind();
                self.hero.set_intrinsic_timeout(BLINDED, 1);
                self.make_blinded(0, true);
                if was_blind && !self.hero.blind() {
                    self.stop_occupation();
                }
            }
            DEAF => {
                self.hero.set_intrinsic_timeout(DEAF, 1);
                self.make_deaf(0, true);
                self.display.state.update_status = true;
                if !self.hero.deaf() {
                    self.stop_occupation();
                }
            }
            INVIS => {
                self.update_location(self.hero.position.x, self.hero.position.y);
                if !self.hero.invisible()
                    && self.hero.properties[INVIS].blocked.is_empty()
                    && !self.hero.blind()
                {
                    self.you(if self.hero.see_invisible() {
                        "can no longer see through yourself."
                    } else {
                        "are no longer invisible."
                    });
                    self.stop_occupation();
                }
            }
            SEE_INVIS => {
                self.set_mimic_blocking();
                self.see_monsters();
                self.update_location(self.hero.position.x, self.hero.position.y);
                self.stop_occupation();
            }
            WOUNDED_LEGS => {
                self.heal_legs(0);
                self.stop_occupation();
            }
            HALLUC => {
                self.hero.set_intrinsic_timeout(HALLUC, 1);
                self.make_hallucinated(0, true, WornSlots::empty());
                if !self.hero.hallucination() {
                    self.stop_occupation();
                }
            }
            SLEEPY => {
                if self.hero.unconscious(&self.context) || self.hero.has_property(SLEEP_RES) {
                    let n = self.rng.roll(100);
                    self.hero.increment_intrinsic_timeout(SLEEPY, i64::from(n));
                } else if self.hero.has_property(SLEEPY) {
                    self.you("fall asleep.");
                    let sleep_time = self.rng.roll(20);
                    self.fall_asleep(-sleep_time, true);
                    let n = sleep_time + self.rng.roll(100);
                    self.hero.increment_intrinsic_timeout(SLEEPY, i64::from(n));
                }
            }
            LEVITATION => {
                // Flying that ends with it ends first, unsaid.
                if self.hero.properties[FLYING].intrinsic & TIMEOUT == 1 {
                    self.hero.set_intrinsic_timeout(FLYING, 0);
                }
                self.float_down(I_SPECIAL | TIMEOUT, WornSlots::empty());
            }
            FLYING => {
                if was_flying && !self.flying() {
                    self.display.state.update_status = true;
                    self.you("land.");
                    self.spot_effects(true);
                }
            }
            ACID_RES | STONE_RES => {
                if self.hero.has_property(prop) {
                    return;
                }
                if self.eating_dangerous_corpse(prop) {
                    // It lasts as long as the meal.
                    self.hero.set_intrinsic_timeout(prop, 1);
                    return;
                }
                if !self.hero.unaware(&self.context) {
                    self.you(if prop == ACID_RES {
                        "no longer feel safe from acid."
                    } else {
                        "no longer feel secure from petrification."
                    });
                }
                if prop == STONE_RES {
                    let weapon = self.hero_extras.worn.weapon;
                    self.wielded_corpse_petrifies(weapon, None, false);
                }
            }
            FIRE_RES => {
                if !self.hero.has_property(FIRE_RES) {
                    self.your("temporary ability to survive burning has ended.");
                }
            }
            WWALKING => {
                if !self.hero.has_property(WWALKING) {
                    self.your("temporary ability to walk on liquid has ended.");
                }
            }
            DISPLACED => {
                if !self.hero.has_property(DISPLACED) {
                    self.toggle_displacement(None, WornSlots::empty(), false);
                }
            }
            FUMBLING => {
                if self.hero.moved && !(self.hero.levitation() || self.flying()) {
                    self.slip_or_trip();
                    self.set_multi_turn(-2);
                    self.context.loop_state.multi_reason = Some("fumbling".to_owned());
                    self.context.loop_state.can_move_message = Some(String::new());
                    const WT_NOISY_INV: i32 = 500;
                    if self.inventory_weight() > -WT_NOISY_INV {
                        if !self.hero.deaf() {
                            self.you("make a lot of noise!");
                        }
                        self.wake_nearby_monsters(false);
                    }
                }
                // Slippery ice's share of it.
                self.hero.properties[FUMBLING].intrinsic &= !FROMOUTSIDE;
                if self.hero.has_property(FUMBLING) {
                    let n = self.rng.roll(20);
                    self.hero
                        .increment_intrinsic_timeout(FUMBLING, i64::from(n));
                }
                if self.options.instance_flags.defer_decor {
                    self.defer_decor(false);
                }
            }
            DETECT_MONSTERS => self.see_monsters(),
            GLIB => self.make_glib(0),
            PROT_FROM_SHAPE_CHANGERS => {
                if !self.hero.protected_from_shape_changers() {
                    self.release_shape_changers();
                }
            }
            WARN_OF_MON => {
                if !self.hero.has_property(WARN_OF_MON) {
                    let warning = &mut self.context.action.warning_type;
                    warning.species_index = NON_PM;
                    if let Some(species) = warning.species.take() {
                        let names = self.catalog.monster_types[species].names;
                        let name = names[nethack_data::tables::monster_type::NEUTRAL as usize];
                        let what = crate::object::names::grammar::plural(name.unwrap_or_default());
                        self.you(&format!("are no longer warned about {what}."));
                    }
                }
            }
            PASSES_WALLS => {
                if !self.hero.has_property(PASSES_WALLS) {
                    if self.hero_is_stuck_in_wall() {
                        self.you_feel("hemmed in again.");
                    } else {
                        let usual = if self.hero.is_polymorphed() {
                            "unusual"
                        } else {
                            "normal"
                        };
                        self.print_message(&format!("You're back to your {usual} self again."));
                    }
                }
            }
            MAGICAL_BREATHING if !self.hero.breathless(&self.catalog) && self.region_danger() => {
                let how = if self.hero.has_property(POISON_RES) {
                    "."
                } else {
                    " and spit blood!"
                };
                self.you(&format!("cough{how}"));
            }
            _ => {}
        }
    }

    /// The hero learns what eggs of monster `species` look like.
    /// C: timeout.c:learn_egg_type()
    pub(crate) fn learn_egg_type(&mut self, species: i32) {
        let species = crate::monster::monster_type::little_to_big(species);
        self.catalog.monster_vitals[species as usize].flags |=
            crate::object::names::formatting::MV_KNOWS_EGG;
        self.update_inventory();
    }

    /// A fumbling hero trips.
    /// C: timeout.c:slip_or_trip()
    fn slip_or_trip(&mut self) {
        use nethack_data::tables::ids::*;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let hallucinating = self.hero.hallucination();
        let object = self
            .level
            .visible_object_at(x, y)
            .filter(|_| self.hero.steed.is_none() && (self.hero.underwater || !self.is_pool(x, y)));
        if let Some(object) = object {
            let o = self.objects.get(object);
            let one = o.quantity == 1;
            let description_known = o.description_known;
            let what = if self.options.instance_flags.last_msg
                == crate::interface::message::PLNMSG_ONE_ITEM_HERE
            {
                if one {
                    "it"
                } else if hallucinating {
                    "they"
                } else {
                    "them"
                }
                .to_owned()
            } else if description_known || !self.hero.blind() {
                self.full_object_name(object)
            } else {
                match self.level.object_kind_id_at(&self.objects, ROCK, x, y) {
                    None => "something",
                    Some(r) if self.objects.get(r).quantity == 1 => "a rock",
                    Some(_) => "some rocks",
                }
                .to_owned()
            };
            if hallucinating {
                let what = crate::object::names::grammar::capitalized(what);
                let s = if one { "s" } else { "" };
                let foot = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::FOOT);
                self.print_message(&format!("Egads!  {what} bite{s} your {foot}!"));
            } else {
                self.you(&format!("trip over {what}."));
            }
            if self.hero_extras.worn.boots.is_none()
                && self.objects.is_petrifying_corpse(&self.catalog, object)
                && !self.resists_stoning(crate::monster::traits::Creature::Hero)
            {
                let species = self.objects.get(object).corpse_species;
                let name = self.catalog.monster_types[species as usize].names[2]
                    .expect("every monster type has a neutral name");
                let name = crate::object::names::grammar::an(name);
                self.petrify_hero(&format!("tripping over {name} corpse"));
            }
            return;
        }
        let outside = self.hero.properties[FUMBLING].intrinsic & FROMOUTSIDE != 0;
        if outside || (self.level.is_ice(x, y) && self.rng.below(3) == 0) {
            // Is fumbling from ice alone?
            let p = self.hero.properties[FUMBLING];
            let ice_only = p.extrinsic.is_empty() && p.intrinsic & !FROMOUTSIDE == 0;
            let who = self.hero.steed.map(|steed| {
                use crate::monster::names::{Article, SUPPRESS_SADDLE};
                let name =
                    self.monster_name_with(steed, Article::The, None, SUPPRESS_SADDLE, false);
                crate::object::names::grammar::capitalized(name)
            });
            let slips = self.rng.below(2) != 0;
            let verb = match (who.is_some(), slips) {
                (true, true) => "slips",
                (true, false) => "slides",
                (false, true) => "slip",
                (false, false) => "slide",
            };
            // Sometimes slipping due to ice occurs during turn that hero has
            // just moved off the ice.
            let on = if self.level.is_ice(x, y) { "on" } else { "off" };
            let riding = who.is_some();
            let who = who.unwrap_or_else(|| "You".to_owned());
            self.print_message(&format!("{who} {verb} {on} the ice."));
            if riding && !self.saddle_is_cursed() && (!ice_only || self.rng.below(3) == 0) {
                self.you("lose your balance.");
                self.dismount(crate::monster::death::DismountReason::Fell);
                return;
            }
            let dexterity = i32::from(self.current_attribute(A_DEX));
            if self.rng.below(10 + dexterity) == 0 {
                // Maybe slip in a random direction, after the hero has already
                // changed location.
                if self.hero.current_species != PM_GRID_BUG {
                    self.hero.confused_direction(&mut self.rng, true);
                }
                let (dx, dy) = (self.hero.dx, self.hero.dy);
                // Only hurtle if the random direction won't move hero back to
                // same spot where this move started.
                if (i32::from(x) + dx, i32::from(y) + dy)
                    != (
                        i32::from(self.hero.previous_position.x),
                        i32::from(self.hero.previous_position.y),
                    )
                {
                    self.hurtle(dx, dy, 1, false);
                }
            }
            return;
        }
        if self.hero.steed.is_some() {
            if !self.saddle_is_cursed() {
                let foot = crate::object::names::grammar::plural(
                    self.hero
                        .body_part(&self.catalog, crate::monster::body_parts::FOOT),
                );
                match self.rng.below(4) {
                    1 => self.your(&format!("{foot} slip out of the stirrups.")),
                    2 => self.you("let go of the reins."),
                    3 => self.you("bang into the saddle-horn."),
                    _ => self.you("slide to one side of the saddle."),
                }
                self.dismount(crate::monster::death::DismountReason::Fell);
            }
            return;
        }
        match self.rng.below(4) {
            1 => {
                let what = if hallucinating {
                    "elbow".to_owned()
                } else {
                    crate::object::names::grammar::plural(
                        self.hero
                            .body_part(&self.catalog, crate::monster::body_parts::FOOT),
                    )
                };
                self.you(&format!("trip over your own {what}."));
            }
            2 => self.you(if hallucinating {
                "slip on a banana peel."
            } else {
                "slip and nearly fall."
            }),
            3 => self.you("flounder."),
            _ => self.you("stumble."),
        }
    }

    /// Vomiting draws nearer.
    /// C: timeout.c:vomiting_dialogue()
    fn vomiting_dialogue(&mut self) {
        use nethack_data::tables::ids::*;
        let hallucinating = self.hero.hallucination();
        let cannot_vomit =
            self.catalog.monster_types[self.hero.current_species.index()].cant_vomit();
        let mut text = None;
        // This turn's count is still to come.
        let v = self.hero.intrinsic_timeout_of(VOMITING) - 1;
        match v {
            14 => text = Some("are feeling mildly nauseated."),
            11 => {
                text = Some(if self.hero.has_property(CONFUSION) {
                    "feel slightly more confused."
                } else {
                    "feel slightly confused."
                });
            }
            6 | 9 => {
                if v == 6 {
                    let n =
                        self.hero.intrinsic_timeout_of(STUNNED) + i64::from(self.rng.dice(2, 4));
                    self.make_stunned(n, false);
                    // C Popeye(): the tin being opened might help.
                    if !self.popeye_hopes(VOMITING) {
                        self.stop_occupation();
                    }
                }
                let n = self.hero.intrinsic_timeout_of(CONFUSION) + i64::from(self.rng.dice(2, 4));
                self.make_confused(n, false);
                if self.context.multi_turn > 0 {
                    self.set_multi_turn(0);
                }
            }
            8 => {
                text = Some(if self.hero.has_property(STUNNED) {
                    "can't think straight."
                } else {
                    "can't seem to think straight."
                });
            }
            5 => text = Some("feel incredibly sick."),
            2 => {
                text = Some(if cannot_vomit {
                    "gag uncontrollably."
                } else if hallucinating {
                    "are about to hurl!"
                } else {
                    "are about to vomit."
                });
            }
            0 => {
                self.stop_occupation();
                if !cannot_vomit {
                    self.more_hungry(20);
                    if self.hero.hunger_state < FAINTING {
                        self.you(if hallucinating {
                            "hurl chunks!"
                        } else {
                            "vomit!"
                        });
                    }
                }
                self.vomit();
            }
            _ => {}
        }
        if let Some(text) = text {
            self.you(text);
        }
        self.exercise(A_CON, false);
    }

    /// Whether the hero is opening a tin that might cure `threat`: one they do
    /// not know the contents of, or know to help.
    /// C: eat.c:Popeye()
    pub(crate) fn popeye_hopes(&self, threat: u8) -> bool {
        use crate::game_loop::OccupationAction;
        use nethack_data::tables::ids::{SLIMED, STONED};
        if !matches!(&self.context.loop_state.occupation, Some(o) if o.action == OccupationAction::OpenTin)
        {
            return false;
        }
        let tin = self
            .context
            .action
            .tin
            .tin
            .expect("the tin is set before the occupation of opening it starts");
        // Make sure hero still has access to tin.
        if !(self.objects.carried(tin) || (self.object_here(tin) && self.can_reach_floor(true))) {
            return false;
        }
        let o = self.objects.get(tin);
        let species = o.corpse_species;
        if !o.known {
            return true; // Unknown tin is assumed to be helpful.
        }
        if species < i32::from(nethack_data::tables::ids::LOW_PM.0) {
            return false;
        }
        match threat {
            // Flesh from lizards and acidic critters stops petrification.
            STONED => {
                species == i32::from(nethack_data::tables::ids::PM_LIZARD.0)
                    || self.catalog.monster_types[species as usize].acidic()
            }
            // Polymorph into a fiery monster.
            SLIMED => self.objects.is_polymorphing_food(&self.catalog, tin),
            _ => false,
        }
    }

    /// The hero is being strangled.
    /// C: timeout.c:choke_dialogue()
    fn choke_dialogue(&mut self) {
        use nethack_data::tables::ids::*;
        let i = self.hero.intrinsic_timeout_of(STRANGLED);
        if (1..=5).contains(&i) {
            if self.hero.breathless(&self.catalog) || self.rng.below(50) == 0 {
                let neck = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::NECK);
                let msg = match i {
                    5 => format!("Your {neck} is becoming constricted."),
                    4 => "Your blood is having trouble reaching your brain.".to_owned(),
                    3 => format!("The pressure on your {neck} increases."),
                    2 => "Your consciousness is fading.".to_owned(),
                    _ => "You suffocate.".to_owned(),
                };
                self.urgent_message(&msg);
            } else {
                let msg = match i {
                    5 => "You find it hard to breathe.".to_owned(),
                    4 => "You're gasping for air.".to_owned(),
                    3 => "You can no longer breathe.".to_owned(),
                    2 => format!(
                        "You're turning {}.",
                        self.hero.hallucination_color(&mut self.rng, Some("blue"))
                    ),
                    _ => "You suffocate.".to_owned(),
                };
                self.urgent_message(&msg);
                self.stop_occupation();
            }
        }
        self.exercise(A_STR, false);
    }

    /// An illness gets worse.
    /// C: timeout.c:sickness_dialogue()
    fn sickness_dialogue(&mut self) {
        use nethack_data::tables::ids::*;
        let j = self.hero.intrinsic_timeout_of(SICK);
        let i = j / 2;
        if (1..=3).contains(&i) && j % 2 != 0 {
            let what = if self.hero.sickness_type & crate::action::eat::SICK_NONVOMITABLE == 0 {
                "sickness"
            } else {
                "illness"
            };
            let mut msg = match i {
                3 => format!("Your {what} feels worse."),
                2 => format!("Your {what} is severe."),
                _ => "You are at Death's door.".to_owned(),
            };
            if i == 1 && self.hero.hallucination() {
                // C mhe(): a random pronoun.
                let who = ["He is", "She is", "It is", "They are"][self.rng.below(4) as usize];
                msg.push_str(&format!("  {who} inviting you in."));
            }
            self.urgent_message(&msg);
        }
        self.exercise(A_CON, false);
    }

    /// Levitation nears its end.
    /// C: timeout.c:levitation_dialogue()
    fn levitation_dialogue(&mut self) {
        use nethack_data::tables::ids::*;
        if !self.hero.properties[LEVITATION].extrinsic.is_empty() {
            return;
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let wet = self.is_pool(x, y) || self.level.is_lava(x, y);
        if self.level.terrain_at(x, y) < crate::dungeon::level::Terrain::Door && !wet {
            return;
        }
        let t = self.hero.intrinsic_timeout_of(LEVITATION);
        let i = (t - 1) / 2;
        if t % 2 == 0 || !(1..=2).contains(&i) {
            return;
        }
        if i == 1 {
            let danger = wet && !self.topology.is_named(self.hero.level, "water");
            let spot = if danger {
                format!("over the {}", self.surface(x, y))
            } else {
                "in the air".to_owned()
            };
            self.urgent_message(&format!("You wobble unsteadily {spot}."));
        } else {
            self.print_message("You float slightly lower.");
        }
        self.stop_occupation();
    }

    /// Whether the hero is eating a corpse that resistance `prop` makes
    /// safe.
    /// C: eat.c:eating_dangerous_corpse()
    fn eating_dangerous_corpse(&self, prop: u8) -> bool {
        use crate::game_loop::OccupationAction;
        use nethack_data::tables::ids::*;
        let eating = matches!(&self.context.loop_state.occupation, Some(o) if o.action == OccupationAction::Eat);
        let Some(food) = self.context.action.meal.piece.filter(|_| eating) else {
            return false;
        };
        let o = self.objects.get(food);
        if o.kind != CORPSE
            || o.corpse_species < 0
            || !(self.objects.carried(food) || self.object_here(food))
        {
            return false;
        }
        let monster_type = &self.catalog.monster_types[o.corpse_species as usize];
        (prop == ACID_RES && monster_type.acidic())
            || (prop == STONE_RES && monster_type.flesh_petrifies())
    }

    /// Glob `object` shrinks, or is gone; its timer should have gone off on
    /// turn `expired`.
    /// C: mkobj.c:shrink_glob()
    /// C: eat.c:eating_glob()
    fn shrink_glob(&mut self, object: ObjectId, expired: i64) {
        use crate::dungeon::ice::OnIce;
        use crate::object::{OBJ_CONTAINED, OBJ_FLOOR, OBJ_INVENT};
        let on_ice = self.objects.object_on_ice(&self.level, object);
        let container = self
            .objects
            .get(object)
            .container
            .filter(|_| self.objects.get(object).location == OBJ_CONTAINED);
        // If shrinkage occurred while we were on another level, catch up now.
        if expired < self.clock.moves && on_ice != OnIce::Under {
            // Number of units of weight to remove.
            let mut delta = (self.clock.moves - expired + 24) / 25;
            let left_over = 25 - delta % 25;
            if on_ice == OnIce::OnTop {
                delta = (delta + 2) / 3;
            }
            if delta >= i64::from(self.objects.get(object).weight) {
                self.objects.get_mut(object).weight = 0;
                self.shrunken_glob_gone(object);
            } else {
                let o = self.objects.get_mut(object);
                let old_weight = o.weight;
                o.weight -= delta as u32;
                // Reduce what is left to eat by the same percentage.
                if old_weight != 0 && o.nutrition_left != 0 {
                    let percent_lost = 100 - (o.weight * 100) / old_weight;
                    let nutrition_lost =
                        percent_lost.wrapping_mul(o.nutrition_left).wrapping_add(50) / 100;
                    if nutrition_lost <= o.nutrition_left {
                        o.nutrition_left -= nutrition_lost;
                    }
                }
                if let Some(container) = container {
                    self.objects.container_weight(&self.catalog, container);
                }
                self.start_glob_timeout(object, left_over);
            }
            return;
        }
        // When on ice, only shrink every third try, and not at all when buried
        // under it or while the hero eats the glob.
        let eaten = self.context.eating_now() && self.context.action.meal.piece == Some(object);
        if eaten || on_ice == OnIce::Under || (on_ice == OnIce::OnTop && self.clock.moves % 3 == 1)
        {
            self.start_glob_timeout(object, 0);
            return;
        }
        self.options.instance_flags.partly_eaten_hack = true;
        let name = self.your_object_name_capitalized(object);
        self.options.instance_flags.partly_eaten_hack = false;
        let o = self.objects.get(object);
        let mut shrinks = false;
        if o.weight > 0 {
            // Two messages per glob, when going from 20 to 19 and from 10 to 9.
            let base = self.catalog.object_types.types[o.kind.index()].weight;
            let threshold = base.max(1).div_ceil(2);
            let o = self.objects.get_mut(object);
            shrinks = o.weight.is_multiple_of(threshold);
            o.weight -= 1;
            // Not all the way to 0, which would change it back to untouched.
            if o.nutrition_left > 1 {
                o.nutrition_left -= 1;
            }
        }
        let gone = self.objects.get(object).weight == 0;
        let location = self.objects.get(object).location;
        let mut update = false;
        if location == OBJ_INVENT {
            if shrinks || gone {
                let how = if gone {
                    "dissolves completely"
                } else {
                    "shrinks"
                };
                self.print_message(&format!("{name} {how}."));
            }
            update = true;
        } else if let Some(container) = container {
            let mut outer = container;
            while self.objects.get(outer).location == OBJ_CONTAINED {
                outer = self
                    .objects
                    .get(outer)
                    .container
                    .expect("an object contained in another records its container");
            }
            let old_weight = self.objects.get(outer).weight;
            self.objects.container_weight(&self.catalog, container);
            if self.objects.get(outer).location == OBJ_INVENT {
                let lighter = self.objects.get(outer).weight != old_weight;
                // For a bag of holding the total weight might not change.
                if gone
                    || (shrinks && lighter)
                    || self.near_capacity() != self.hero_extras.last_encumbrance
                {
                    let name = self.your_object_name_capitalized(outer);
                    let becomes = if lighter { "becomes" } else { "seems" };
                    let slightly = if gone { "" } else { " slightly" };
                    self.print_message(&format!("{name} {becomes}{slightly} lighter."));
                }
                update = true;
            }
        }
        if gone {
            let o = self.objects.get(object);
            let (x, y) = (o.position.x, o.position.y);
            let seen = location == OBJ_FLOOR && self.display.vision.can_see_location(x, y);
            self.shrunken_glob_gone(object);
            if seen {
                self.update_location(x, y);
                let name = match name.strip_prefix("The ") {
                    Some(rest) if !self.hero.is_at(x, y) => format!("A {rest}"),
                    _ => name,
                };
                self.print_message(&format!("{name} fades away."));
            }
        } else {
            // Schedule next shrink about 25 turns from now.
            self.start_glob_timeout(object, 0);
        }
        if update {
            self.update_inventory();
            self.encumbrance_message();
        }
    }

    /// Glob `object` has shrunk to nothing.
    /// C: mkobj.c:shrinking_glob_gone()
    fn shrunken_glob_gone(&mut self, object: ObjectId) {
        use crate::object::{OBJ_FLOOR, OBJ_INVENT, OBJ_MIGRATING};
        let o = self.objects.get(object);
        let (location, x, y) = (o.location, o.position.x, o.position.y);
        if location == OBJ_INVENT {
            if !o.worn_mask.is_empty() {
                self.remove_worn_item(object);
                self.stop_occupation();
            }
            self.use_up_all(object);
            return;
        }
        if location == OBJ_MIGRATING {
            // Destination flag overloads the worn mask.
            self.objects.get_mut(object).worn_mask = WornSlots::empty();
        }
        self.extract_object(object);
        if location == OBJ_FLOOR {
            self.maybe_unhide_at(x, y);
        }
        self.delete_object(object, None);
    }

    /// Runs the timers that are due, earliest first.
    /// C: timeout.c:run_timers()
    pub(crate) fn run_timers(&mut self) {
        // The list is ordered: done when the first timer is in the
        // future. Each function may add or remove timers.
        while let Some(first) = self.level_extras.timers.first()
            && first.timeout <= self.clock.moves
        {
            let current = self.level_extras.timers.remove(0);
            if let TimerArg::Object(o) = current.argument {
                let count = &mut self.objects.get_mut(o).timer_count;
                *count = count.wrapping_sub(1);
            }
            match (current.function_index, current.argument) {
                (ROT_ORGANIC, TimerArg::Object(o)) => self.rot_organic(o),
                (ROT_CORPSE, TimerArg::Object(o)) => self.rot_corpse(o),
                (BURN_OBJECT, TimerArg::Object(o)) => self.burn_object(o, current.timeout),
                (FIG_TRANSFORM, TimerArg::Object(o)) => self.transform_figurine(o, current.timeout),
                (REVIVE_MON, TimerArg::Object(o)) => self.corpse_timer_revives(o),
                (ZOMBIFY_MON, TimerArg::Object(o)) => self.corpse_timer_zombifies(o),
                (HATCH_EGG, TimerArg::Object(o)) => self.hatch_egg(o, current.timeout),
                (SHRINK_GLOB, TimerArg::Object(o)) => self.shrink_glob(o, current.timeout),
                (MELT_ICE_AWAY, TimerArg::Location(at)) => self.ice_melts_away(at),
                (function, _) => unreachable!(
                    "timer function {function}: start_timer()'s callers and the save codec pair each function with its argument"
                ),
            }
        }
    }
}

impl Hero {
    /// The hero survived the end of deadly `property`.
    /// C: timeout.c:done_timeout()
    fn survive_timeout(&mut self, display: &mut Display, property: u8) {
        self.properties[property].intrinsic &= !nethack_data::tables::ids::I_SPECIAL;
        display.state.update_status = true;
    }
}

impl Game {
    /// Figurine `object` comes to life.
    /// C: apply.c:fig_transform()
    fn transform_figurine(&mut self, object: ObjectId, timeout: i64) {
        let o = self.objects.get(object);
        // A damaged file can put this timer on an object that is not a
        // figurine, whose field is no species (C makes a monster of it):
        // nothing comes to life.
        let species = nethack_data::tables::ids::LOW_PM.0..nethack_data::tables::ids::NUMMONS;
        if !i16::try_from(o.corpse_species).is_ok_and(|s| species.contains(&s)) {
            return;
        }
        let (carried, species) = (
            matches!(
                o.location,
                crate::object::OBJ_INVENT | crate::object::OBJ_MINVENT
            ),
            Species(o.corpse_species as i16),
        );
        let mut spot = self.object_location(object);
        if carried && let Some((x, y)) = spot {
            spot = self
                .nearby_position(Coord { x, y }, species)
                .map(|c| (c.x, c.y));
        }
        let spot = spot.filter(|&(x, y)| self.figurine_obstacle(object, x, y).is_none());
        let Some((x, y)) = spot else {
            let when = self.rng.roll(5000);
            let arg = TimerArg::Object(object);
            self.start_timer(when.into(), TIMER_OBJECT, FIG_TRANSFORM, arg);
            return;
        };
        // It may have happened while the hero was away.
        let visible = self.display.vision.can_see_location(x, y) && timeout == self.clock.moves;
        let monster = self.make_familiar(Some(object), x, y, true);
        let mut redraw = false;
        if let Some(monster) = monster {
            redraw = self.tell_of_figurine(object, monster, visible);
        }
        if self.objects.carried(object) {
            self.use_up(object);
        } else {
            self.extract_object(object);
            self.delete_object(object, None);
        }
        if redraw {
            self.update_location(x, y);
        }
    }

    /// Says that figurine `object` became `monster`, where it is `visible`:
    /// true if its place on the map changed.
    /// C: apply.c:fig_transform()
    fn tell_of_figurine(&mut self, object: ObjectId, monster: MonsterId, visible: bool) -> bool {
        let name = crate::object::names::grammar::an(&self.monster_exact_name(monster));
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let mimic = t.symbol == nethack_data::tables::ids::S_MIMIC;
        let mut hidden = (m.invisible && !self.hero.see_invisible())
            || (mimic && m.appearance_kind() != crate::monster::creation::APPEARANCE_NOTHING);
        let shelter =
            self.level.objects_at[crate::dungeon::level::cell_index(m.position.x, m.position.y)];
        let mut vanishes = String::new();
        if m.undetected {
            if t.hides_under()
                && let Some(shelter) = shelter
            {
                let how = t.locomotion("crawl");
                let what = self.full_object_name(shelter);
                vanishes = format!(" and {how} under {what}");
            } else if mimic || t.symbol == nethack_data::tables::ids::S_EEL {
                hidden = true;
            } else {
                vanishes = " and vanish".to_owned();
            }
        }
        let drop = t.locomotion("drop");
        match self.objects.get(object).location {
            crate::object::OBJ_INVENT => {
                if self.hero.blind() || hidden {
                    self.you_feel(&format!("something {drop} from your pack!"));
                } else {
                    self.you_see(&format!("{name} {drop} out of your pack{vanishes}!"));
                }
            }
            crate::object::OBJ_FLOOR if visible => {
                if hidden {
                    let what = crate::object::names::grammar::an(&self.object_name(object));
                    self.print_message(&format!("{what} suddenly vanishes!"));
                } else {
                    self.you_see(&format!("a figurine transform into {name}{vanishes}!"));
                }
                return true;
            }
            crate::object::OBJ_MINVENT if visible && !hidden => {
                let carrier = self
                    .objects
                    .get(object)
                    .carrier
                    .expect("an object in a monster's inventory records its carrier");
                let c = self.monsters.get(carrier);
                let (c_x, c_y) = (c.position.x, c.position.y);
                // The monster carrying the figurine might be invisible.
                let place = if self.can_see_monster(carrier)
                    && (c.worm_number == 0 || self.display.vision.can_see_location(c_x, c_y))
                {
                    let whose = self.a_monster_name(carrier);
                    format!("{} pack", crate::object::names::grammar::possessive(&whose))
                } else if self.is_pool(c_x, c_y) {
                    "empty water".to_owned()
                } else {
                    "thin air".to_owned()
                };
                self.you_see(&format!("{name} {drop} out of {place}{vanishes}!"));
            }
            _ => {}
        }
        false
    }

    /// An organic object rots away; its contents are buried.
    /// C: dig.c:rot_organic()
    fn rot_organic(&mut self, object: ObjectId) {
        while let Some(content) = self.objects.get(object).contents {
            // The contents need the map position, not to be placed.
            let (object_x, object_y) = (
                self.objects.get(object).position.x,
                self.objects.get(object).position.y,
            );
            let c = self.objects.get_mut(content);
            c.position.x = object_x;
            c.position.y = object_y;
            self.bury_an_object(content);
        }
        self.extract_object(object);
        self.delete_object(object, None);
    }

    /// A corpse rots away completely.
    /// C: dig.c:rot_corpse()
    pub(crate) fn rot_corpse(&mut self, object: ObjectId) {
        use crate::object::{OBJ_FLOOR, OBJ_INVENT, OBJ_MIGRATING, OBJ_MINVENT};
        let o = self.objects.get(object);
        let on_floor = o.location == OBJ_FLOOR;
        let (x, y) = (o.position.x, o.position.y);
        match o.location {
            OBJ_INVENT => {
                let worn = o.worn_mask;
                if self.flags.verbose {
                    let wielded = self.hero_extras.worn.weapon == Some(object);
                    let name = self.objects.corpse_name(
                        &self.catalog,
                        object,
                        None,
                        crate::object::names::formatting::CXN_NO_PFX,
                    );
                    let rot = self.objects.object_tense(&self.catalog, object, "rot");
                    let (w, end) = if wielded {
                        ("wielded ", '!')
                    } else {
                        ("", '.')
                    };
                    self.your(&format!("{w}{name} {rot} away{end}"));
                }
                if !worn.is_empty() {
                    self.remove_worn_item_or_chain(object, true);
                    self.stop_occupation();
                }
            }
            OBJ_MINVENT if !o.worn_mask.is_empty() => {
                let holder = self
                    .monsters
                    .monster_chain(self.level.monsters)
                    .into_iter()
                    .find(|&m| self.monsters.get(m).weapon == Some(object));
                if let Some(holder) = holder {
                    self.set_not_wielded(holder, Some(object));
                }
            }
            OBJ_MIGRATING => self.objects.get_mut(object).worn_mask = WornSlots::empty(),
            _ => {}
        }
        let in_invent = self.objects.get(object).location == OBJ_INVENT;
        self.rot_organic(object);
        if in_invent {
            self.update_inventory();
        }
        if on_floor {
            // A hiding monster may be exposed.
            if let Some(monster) = self.level.monster_at_position(x, y)
                && self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_none()
                && self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .hides_under()
            {
                self.monsters.get_mut(monster).undetected = false;
            }
            let you = &self.catalog.monster_types[self.hero.current_species.index()];
            if self.hero.is_at(x, y) && self.hero.undetected && you.hides_under() {
                self.hero_hide_under();
            }
            self.update_location(x, y);
        }
    }
}

impl Game {
    /// Lights object `object`, which burns until its fuel reaches the next
    /// point that says something; `already_lit` if it goes on burning.
    /// Its age becomes the fuel left then.
    /// C: timeout.c:begin_burn()
    pub(crate) fn begin_burn(&mut self, object: ObjectId, already_lit: bool) {
        use nethack_data::tables::ids::*;
        let o = self.objects.get(object);
        if o.age == 0 && o.kind != MAGIC_LAMP && !self.objects.artifact_light(object) {
            return;
        }
        let age = o.age;
        let (kind, carried) = (o.kind, o.location == crate::object::OBJ_INVENT);
        // The fuel over the highest of `marks` it is above.
        let over = |marks: &[i64]| age - marks.iter().find(|&&m| age > m).copied().unwrap_or(0);
        let (turns, radius) = match kind {
            MAGIC_LAMP => (None, 3),
            POT_OIL => {
                let turns = if o.lock_broken {
                    // C `odiluted`
                    (3 * age + 2) / 4
                } else {
                    age
                };
                (Some(turns), 1)
            }
            BRASS_LANTERN | OIL_LAMP => (Some(over(&[150, 100, 50, 25])), 3),
            CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE => (
                Some(over(&[75, 15])),
                self.objects.candle_light_range(object),
            ),
            _ if self.objects.artifact_light(object) => {
                // Its radius depends on its being lit.
                self.objects.get_mut(object).lit = true;
                (
                    None,
                    self.objects
                        .artifact_light_radius(&self.hero_extras, object),
                )
            }
            // Only a damaged file has another object burn: its timer.
            _ => {
                let name = self.object_name(object);
                self.impossible(&format!("begin burn: unexpected {name}"));
                (Some(age), 3)
            }
        };
        match turns {
            Some(turns) => {
                let arg = TimerArg::Object(object);
                if self.start_timer(turns, TIMER_OBJECT, BURN_OBJECT, arg) {
                    let o = self.objects.get_mut(object);
                    o.lit = true;
                    o.age -= turns;
                    if carried && !already_lit {
                        self.update_inventory();
                    }
                } else {
                    self.objects.get_mut(object).lit = false;
                }
            }
            None => {
                // Magic lamps burn forever.
                self.objects.get_mut(object).lit = true;
                if carried && !already_lit {
                    self.update_inventory();
                }
            }
        }
        if self.objects.get(object).lit && !already_lit {
            let (x, y) = self
                .object_location(object)
                .expect("begin_burn: can't get obj position");
            self.level_extras.new_light_source(
                &mut self.display,
                x,
                y,
                radius,
                crate::display::light::LS_OBJECT,
                crate::display::light::LightId::Object(object),
            );
        }
    }

    /// Puts out object `object`, stopping its timer if it has one.
    /// C: timeout.c:end_burn()
    pub(crate) fn end_burn(&mut self, object: ObjectId, timer_attached: bool) {
        let o = self.objects.get(object);
        if !o.lit {
            let name = self.object_name(object);
            self.impossible(&format!("end_burn: obj {name} not lit"));
            return;
        }
        let timed = timer_attached
            && o.kind != nethack_data::tables::ids::MAGIC_LAMP
            && !self.objects.artifact_light(object);
        if timed {
            self.stop_timer(BURN_OBJECT, TimerArg::Object(object));
        } else {
            self.darken(object);
        }
    }

    /// A burning object's timer stopped: it keeps the fuel it had left.
    /// C: timeout.c:cleanup_burn()
    fn cleanup_burn(&mut self, object: ObjectId, expire_time: i64) {
        let moves = self.clock.moves;
        self.objects.get_mut(object).age += expire_time - moves;
        self.darken(object);
    }

    /// Sets when cursed `figurine`, being carried, comes to life.
    /// C: timeout.c:attach_fig_transform_timeout()
    pub(crate) fn attach_figurine_transform_timeout(&mut self, figurine: ObjectId) {
        let arg = TimerArg::Object(figurine);
        self.stop_timer(FIG_TRANSFORM, arg);
        let i = self.rng.roll(9000) + 200;
        self.start_timer(i64::from(i), TIMER_OBJECT, FIG_TRANSFORM, arg);
    }

    /// Takes away lit object `object`'s light.
    fn darken(&mut self, object: ObjectId) {
        self.delete_light_source(
            crate::display::light::LS_OBJECT,
            crate::display::light::LightId::Object(object),
        );
        self.objects.get_mut(object).lit = false;
        if self.objects.get(object).location == crate::object::OBJ_INVENT {
            self.update_inventory();
        }
    }

    /// Uses up a burnt-out object.
    fn burnt_up(&mut self, object: ObjectId) {
        if self.objects.get(object).location == crate::object::OBJ_INVENT {
            self.use_up_all(object);
        } else {
            let o = self.objects.get(object);
            let (x, y) = (o.position.x, o.position.y);
            self.extract_object(object);
            // Clear hero's or a monster's undetected flag if this was hiding it.
            self.maybe_unhide_at(x, y);
            self.delete_object(object, None);
        }
    }

    /// Burning object `object` reaches the point its timer was set for:
    /// getting low, or going out.
    /// C: timeout.c:burn_object()
    /// C: timeout.c:see_lamp_flicker()
    /// C: timeout.c:lantern_message()
    fn burn_object(&mut self, object: ObjectId, timeout: i64) {
        use crate::object::names::grammar::an;
        use crate::object::{OBJ_FLOOR, OBJ_INVENT, OBJ_MINVENT};
        use nethack_data::tables::ids::*;
        let o = self.objects.get(object);
        let (object_type, where_) = (o.kind, o.location);
        let menorah = object_type == CANDELABRUM_OF_INVOCATION;
        let candle = object_type == TALLOW_CANDLE || object_type == WAX_CANDLE;
        let many = if menorah {
            o.special > 1
        } else {
            o.quantity > 1
        };
        // The time passed while the hero was away.
        if timeout != self.clock.moves {
            let how_long = self.clock.moves - timeout;
            if how_long >= o.age {
                self.objects.get_mut(object).age = 0;
                self.end_burn(object, false);
                if menorah {
                    self.objects.get_mut(object).special = 0;
                    self.objects.get_mut(object).weight =
                        self.objects.weight(&self.catalog, object) as u32;
                } else if candle || object_type == POT_OIL {
                    self.burnt_up(object);
                }
            } else {
                self.objects.get_mut(object).age -= how_long;
                self.begin_burn(object, true);
            }
            return;
        }
        let location = self.object_location(object);
        let can_see_it = location
            .is_some_and(|(x, y)| !self.hero.blind() && self.display.vision.can_see_location(x, y));
        let held = matches!(where_, OBJ_INVENT | OBJ_MINVENT);
        // The heat of a lit lamp or candle is felt, but not a lantern's.
        let by_touch = where_ == OBJ_INVENT && object_type != BRASS_LANTERN;
        let mut need_redraw = false;
        let mut need_inventory_update = false;
        // "Your " or "The goblin's ".
        let age = o.age;
        let whose = if location.is_some() {
            crate::object::names::grammar::capitalized(self.shopkeeper_your(object))
        } else {
            String::new()
        };
        match object_type {
            POT_OIL => {
                if can_see_it && held {
                    need_inventory_update = true;
                    self.print_message(&format!("{whose}potion of oil has burnt away."));
                } else if can_see_it && where_ == OBJ_FLOOR {
                    self.you_see("a burning potion of oil go out.");
                    need_redraw = true;
                }
                self.end_burn(object, false);
                self.burnt_up(object);
            }
            BRASS_LANTERN | OIL_LAMP => {
                let lantern = object_type == BRASS_LANTERN;
                match age {
                    150 | 100 | 50 | 25 if can_see_it => {
                        if lantern {
                            if held {
                                let whose = match self.objects.get(object).carrier {
                                    Some(m) if where_ == OBJ_MINVENT => {
                                        let name = self.monster_name_upper(m);
                                        crate::object::names::grammar::possessive(&name)
                                    }
                                    _ => "Your".to_owned(),
                                };
                                self.print_message(&format!("{whose} lantern is getting dim."));
                                if where_ == OBJ_INVENT && self.hero.hallucination() {
                                    self.print_message("Batteries have not been invented yet.");
                                }
                            } else {
                                self.you_see("a lantern getting dim.");
                            }
                        } else if held {
                            let name = self.your_object_name_capitalized(object);
                            self.print_message(&match age {
                                25 => format!("{name} seems about to go out."),
                                50 => format!("{name} flickers considerably."),
                                _ => format!("{name} flickers."),
                            });
                        } else {
                            let name = an(&self.object_name(object));
                            self.you_see(&match age {
                                25 => format!("{name} about to go out."),
                                50 => format!("{name} flicker considerably."),
                                _ => format!("{name} flicker."),
                            });
                        }
                    }
                    0 => {
                        // Holding it, the hero knows even when blind.
                        if can_see_it || by_touch {
                            if held {
                                need_inventory_update = true;
                                if lantern {
                                    self.print_message(&format!(
                                        "{whose}lantern has run out of power."
                                    ));
                                } else {
                                    let name = self.your_object_name_capitalized(object);
                                    self.print_message(&format!("{name} has gone out."));
                                }
                            } else if lantern {
                                self.you_see("a lantern run out of power.");
                            } else {
                                let name = an(&self.object_name(object));
                                self.you_see(&format!("{name} go out."));
                            }
                        }
                        self.end_burn(object, false);
                    }
                    // Refuelled while lit, or too dark to see.
                    _ => {}
                }
                if age != 0 {
                    self.begin_burn(object, true);
                }
            }
            CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE => {
                let mut gone = false;
                let candelabrums = if menorah { "candelabrum's " } else { "" };
                let floor = if menorah {
                    "a candelabrum's "
                } else if many {
                    "some "
                } else {
                    "a "
                };
                match age {
                    75 if can_see_it => {
                        if held {
                            let s = if many { "s are" } else { " is" };
                            self.print_message(&format!(
                                "{whose}{candelabrums}candle{s} getting short."
                            ));
                        } else {
                            let s = if many { "s" } else { "" };
                            self.you_see(&format!("{floor}candle{s} getting short."));
                        }
                    }
                    15 if can_see_it => {
                        let poss = if many { "s'" } else { "'s" };
                        let s = if many { "s" } else { "" };
                        if held {
                            let v = if many { "" } else { "s" };
                            self.print_message(&format!(
                                "{whose}{candelabrums}candle{poss} flame{s} flicker{v} low!"
                            ));
                        } else {
                            self.you_see(&format!("{floor}candle{poss} flame{s} flicker low!"));
                        }
                    }
                    0 => {
                        if can_see_it || by_touch {
                            if menorah {
                                if held {
                                    need_inventory_update = true;
                                    let s = if many { "s die" } else { " dies" };
                                    self.print_message(&format!("{whose}candelabrum's flame{s}."));
                                } else {
                                    let s = if many { "s" } else { "" };
                                    self.you_see(&format!("a candelabrum's flame{s} die."));
                                }
                            } else {
                                if held {
                                    let name = self.your_object_name_capitalized(object);
                                    let are = if many { "are" } else { "is" };
                                    self.print_message(&format!("{name} {are} consumed!"));
                                } else {
                                    let name = self.object_name(object);
                                    let name = if many {
                                        format!("some {name}")
                                    } else {
                                        an(&name)
                                    };
                                    self.you_see(&format!("{name} consumed!"));
                                    need_redraw = true;
                                }
                                let msg = match (self.hero.hallucination(), self.hero.blind(), many)
                                {
                                    (true, _, true) => "They shriek!",
                                    (true, _, false) => "It shrieks!",
                                    (_, true, _) => "",
                                    (_, _, true) => "Their flames die.",
                                    (_, _, false) => "Its flame dies.",
                                };
                                self.print_message(msg);
                            }
                        }
                        self.end_burn(object, false);
                        if menorah {
                            self.objects.get_mut(object).special = 0;
                            self.objects.get_mut(object).weight =
                                self.objects.weight(&self.catalog, object) as u32;
                            need_inventory_update |= where_ == OBJ_INVENT;
                        } else {
                            self.burnt_up(object);
                            gone = true;
                        }
                    }
                    _ => {}
                }
                if !gone && age != 0 {
                    self.begin_burn(object, true);
                }
            }
            _ => {
                let name = self.object_name(object);
                self.impossible(&format!("burn_object: unexpected obj {name}"));
            }
        }
        if need_redraw && let Some((x, y)) = location {
            self.update_location(x, y);
        }
        if need_inventory_update {
            self.update_inventory();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;

    fn at(x: i16, y: i16) -> Coord {
        Coord { x, y }
    }

    /// A timer `function_index` of `kind` for `argument`, going off on
    /// turn `timeout`, with id `id`.
    fn timer(timeout: i64, id: u64, kind: i16, function_index: i16, argument: TimerArg) -> Timer {
        Timer {
            timeout,
            id,
            kind,
            function_index,
            argument,
            needs_fixup: false,
        }
    }

    fn ids(extras: &LevelExtras) -> Vec<u64> {
        extras.timers.iter().map(|t| t.id).collect()
    }

    /// A game with objects of ids 1 to 3, on turn `moves`. Starting and
    /// stopping timers are `Game` methods: they count an object's timers
    /// in the object and read the turn from the clock.
    fn game_on_turn(moves: i64) -> Game {
        let mut game = Game::new(1, 1);
        game.clock.moves = moves;
        for id in 1..=3 {
            game.objects.insert(Object {
                id,
                kind: nethack_data::tables::ids::EGG,
                quantity: 1,
                ..Object::default()
            });
        }
        game
    }

    /// C's insert_timer() in timeout.c: the queue stays in timeout order,
    /// and a timer goes before those already due on the same turn.
    #[test]
    fn timers_queue_by_timeout_newest_first_on_a_turn() {
        let mut extras = LevelExtras::default();
        let arg = TimerArg::Global(0);
        for (timeout, id) in [(10, 1), (5, 2), (10, 3), (20, 4), (1, 5), (5, 6)] {
            extras.insert_timer(timer(timeout, id, TIMER_GLOBAL, ROT_ORGANIC, arg));
        }
        assert_eq!(ids(&extras), [5, 6, 2, 3, 1, 4]);
    }

    /// C's remove_timer() and peek_timer() in timeout.c: they find the
    /// first timer with the function and argument, whatever its kind;
    /// peek_timer() gives its timeout, or 0 if there is none.
    #[test]
    fn timers_are_found_by_function_and_argument() {
        let mut extras = LevelExtras::default();
        let egg = TimerArg::Object(ObjectId(7));
        let other = TimerArg::Object(ObjectId(8));
        extras.insert_timer(timer(30, 1, TIMER_OBJECT, HATCH_EGG, egg));
        extras.insert_timer(timer(40, 2, TIMER_OBJECT, HATCH_EGG, other));
        extras.insert_timer(timer(50, 3, TIMER_OBJECT, ROT_CORPSE, egg));
        assert_eq!(extras.peek_timer(HATCH_EGG, egg), 30);
        assert_eq!(extras.peek_timer(ROT_CORPSE, egg), 50);
        assert_eq!(extras.peek_timer(ROT_CORPSE, other), 0);
        assert_eq!(extras.peek_timer(BURN_OBJECT, egg), 0);
        assert_eq!(extras.remove_timer(ROT_CORPSE, other), None);
        assert_eq!(extras.remove_timer(HATCH_EGG, other).map(|t| t.id), Some(2));
        assert_eq!(ids(&extras), [1, 3]);
        assert_eq!(extras.peek_timer(HATCH_EGG, other), 0);
    }

    /// C's spot_time_left() and spot_time_expires() in timeout.c: the turns
    /// left of the level timer with that function at that spot, and 0 if
    /// there is none; timers of other kinds do not count.
    #[test]
    fn a_spot_timer_tells_the_turns_left() {
        let mut extras = LevelExtras::default();
        let clock = Clock {
            moves: 100,
            ..Clock::default()
        };
        let spot = TimerArg::Location(at(5, 6));
        extras.insert_timer(timer(150, 1, TIMER_LEVEL, MELT_ICE_AWAY, spot));
        extras.insert_timer(timer(
            170,
            2,
            TIMER_GLOBAL,
            MELT_ICE_AWAY,
            TimerArg::Location(at(7, 7)),
        ));
        assert_eq!(extras.spot_time_left(&clock, at(5, 6), MELT_ICE_AWAY), 50);
        assert_eq!(extras.spot_time_left(&clock, at(6, 5), MELT_ICE_AWAY), 0);
        assert_eq!(extras.spot_time_left(&clock, at(5, 6), ROT_ORGANIC), 0);
        assert_eq!(extras.spot_time_left(&clock, at(7, 7), MELT_ICE_AWAY), 0);
    }

    /// C's spot_stop_timers() in timeout.c: every level timer with that
    /// function at that spot goes; the rest stay.
    #[test]
    fn stopping_a_spot_removes_only_its_level_timers() {
        let mut extras = LevelExtras::default();
        let spot = TimerArg::Location(at(3, 4));
        extras.insert_timer(timer(10, 1, TIMER_LEVEL, MELT_ICE_AWAY, spot));
        extras.insert_timer(timer(
            20,
            2,
            TIMER_LEVEL,
            MELT_ICE_AWAY,
            TimerArg::Location(at(4, 3)),
        ));
        extras.insert_timer(timer(30, 3, TIMER_LEVEL, ROT_ORGANIC, spot));
        extras.insert_timer(timer(40, 4, TIMER_GLOBAL, MELT_ICE_AWAY, spot));
        extras.insert_timer(timer(50, 5, TIMER_LEVEL, MELT_ICE_AWAY, spot));
        extras.spot_stop_timers(3, 4, MELT_ICE_AWAY);
        assert_eq!(ids(&extras), [2, 3, 4]);
    }

    /// C's start_timer() in timeout.c: a timer goes off `when` turns from
    /// now, takes the next id, and counts in its object's `timed`; a
    /// second timer with the same kind, function and argument is refused
    /// without using up an id. Needs a whole `Game` (see `game_on_turn`).
    #[test]
    fn starting_a_timer_queues_it_once() {
        let mut game = game_on_turn(100);
        game.level_extras.next_timer_id = 7;
        let egg = TimerArg::Object(ObjectId(1));
        assert!(game.start_timer(50, TIMER_OBJECT, HATCH_EGG, egg));
        assert!(game.start_timer(10, TIMER_OBJECT, ROT_CORPSE, egg));
        assert!(game.start_timer(5, TIMER_GLOBAL, ROT_ORGANIC, TimerArg::Global(3)));
        assert!(!game.start_timer(1, TIMER_OBJECT, HATCH_EGG, egg));
        let queue: Vec<_> = game
            .level_extras
            .timers
            .iter()
            .map(|t| (t.timeout, t.id, t.function_index))
            .collect();
        assert_eq!(
            queue,
            [
                (105, 9, ROT_ORGANIC),
                (110, 8, ROT_CORPSE),
                (150, 7, HATCH_EGG)
            ]
        );
        assert_eq!(game.level_extras.next_timer_id, 10);
        assert_eq!(game.objects.get(ObjectId(1)).timer_count, 2);
    }

    /// C's stop_timer() in timeout.c: the turns the timer had left, or 0
    /// if there was none; its object counts one timer less. Needs a whole
    /// `Game` (see `game_on_turn`).
    #[test]
    fn stopping_a_timer_gives_the_turns_it_had_left() {
        let mut game = game_on_turn(100);
        let egg = TimerArg::Object(ObjectId(1));
        game.start_timer(50, TIMER_OBJECT, HATCH_EGG, egg);
        game.start_timer(80, TIMER_OBJECT, ROT_CORPSE, egg);
        game.clock.moves = 120;
        assert_eq!(game.stop_timer(HATCH_EGG, egg), 30);
        assert_eq!(game.objects.get(ObjectId(1)).timer_count, 1);
        assert_eq!(game.stop_timer(HATCH_EGG, egg), 0);
        assert_eq!(
            game.stop_timer(ROT_CORPSE, TimerArg::Object(ObjectId(2))),
            0
        );
        assert_eq!(game.objects.get(ObjectId(1)).timer_count, 1);
    }

    /// C's obj_split_timers() and obj_stop_timers() in timeout.c: a split
    /// stack gets a copy of each of the object's timers, due on the same
    /// turn; stopping an object's timers removes them all and clears its
    /// count, leaving other objects' timers. Needs a whole `Game` (see
    /// `game_on_turn`).
    #[test]
    fn split_objects_share_timers_and_stopped_ones_lose_them() {
        let mut game = game_on_turn(100);
        let (one, two, three) = (ObjectId(1), ObjectId(2), ObjectId(3));
        game.start_timer(50, TIMER_OBJECT, HATCH_EGG, TimerArg::Object(one));
        game.start_timer(80, TIMER_OBJECT, ROT_CORPSE, TimerArg::Object(one));
        game.start_timer(60, TIMER_OBJECT, ROT_CORPSE, TimerArg::Object(three));
        game.clock.moves = 110;
        game.object_split_timers(one, two);
        assert_eq!(
            game.level_extras
                .peek_timer(HATCH_EGG, TimerArg::Object(two)),
            150
        );
        assert_eq!(
            game.level_extras
                .peek_timer(ROT_CORPSE, TimerArg::Object(two)),
            180
        );
        assert_eq!(game.objects.get(two).timer_count, 2);
        game.object_stop_timers(one);
        assert_eq!(game.objects.get(one).timer_count, 0);
        let left: Vec<_> = game
            .level_extras
            .timers
            .iter()
            .map(|t| t.argument)
            .collect();
        assert_eq!(
            left,
            [
                TimerArg::Object(two),
                TimerArg::Object(three),
                TimerArg::Object(two)
            ]
        );
    }
}

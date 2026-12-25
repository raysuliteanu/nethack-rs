// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from botl.c and options.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! The conditions at the end of the status line: which there are, which the
//! player wants to see and which apply.
//! C: botl.c

use crate::game::Game;
use crate::interface::Interface;
use crate::interface::window_helpers::{MENU_ITEMFLAGS_SKIPINVERT, MenuChoice, PICK_ANY};
use crate::options::{OptionId, OptionResult, matches_name};
use nethack_data::tables::ids::*;

/// What is fixed about a condition.
/// C: struct conditions_t
/// C: struct condtests_t
pub(in crate::interface) struct Condition {
    /// The most urgent have the lowest.
    pub(crate) ranking: i32,
    /// Its name, and shorter ones for when there is little room.
    /// C: text
    pub(crate) names: [&'static str; 3],
    /// What follows `cond_` in its option.
    /// C: useroption
    option: &'static str,
    /// Whether it is shown unless the player turns it off.
    /// C: opt
    shown_by_default: bool,
}

const fn condition(
    ranking: i32,
    names: [&'static str; 3],
    option: &'static str,
    shown_by_default: bool,
) -> Condition {
    Condition {
        ranking,
        names,
        option,
        shown_by_default,
    }
}

pub(in crate::interface) const CONDITION_COUNT: usize = 30;

/// Every condition, by its number, which is also its bit in a mask.
/// C: conditions[], condtests[]
pub(in crate::interface) const CONDITIONS: [Condition; CONDITION_COUNT] = [
    condition(20, ["Bare", "Bar", "Bh"], "barehanded", false),
    condition(10, ["Blind", "Blnd", "Bl"], "blind", true),
    condition(20, ["Busy", "Bsy", "By"], "busy", false),
    condition(10, ["Conf", "Cnf", "Cf"], "conf", true),
    condition(10, ["Deaf", "Def", "Df"], "deaf", true),
    condition(15, ["Iron", "Irn", "Fe"], "iron", true),
    condition(10, ["Fly", "Fly", "Fl"], "fly", true),
    condition(6, ["FoodPois", "Fpois", "Poi"], "foodPois", true),
    condition(20, ["Glow", "Glo", "Gl"], "glowhands", false),
    condition(2, ["Grab", "Grb", "Gr"], "grab", true),
    condition(10, ["Hallu", "Hal", "Hl"], "hallucinat", true),
    condition(20, ["Held", "Hld", "Hd"], "held", false),
    condition(20, ["Icy", "Icy", "Ic"], "ice", false),
    condition(8, ["InLava", "Lav", "La"], "lava", true),
    condition(10, ["Lev", "Lev", "Lv"], "levitate", true),
    condition(20, ["Parlyz", "Para", "Par"], "paralyzed", false),
    condition(10, ["Ride", "Rid", "Rd"], "ride", true),
    condition(20, ["Zzz", "Zzz", "Zz"], "sleep", false),
    condition(6, ["Slime", "Slim", "Slm"], "slime", true),
    condition(20, ["Slip", "Slp", "Sl"], "slip", false),
    condition(6, ["Stone", "Ston", "Sto"], "stone", true),
    condition(4, ["Strngl", "Stngl", "Str"], "strngl", true),
    condition(10, ["Stun", "Stun", "St"], "stun", true),
    condition(15, ["Submrg", "Subm", "Sm"], "submerged", false),
    condition(6, ["TermIll", "Ill", "Ill"], "termIll", true),
    condition(20, ["Teth", "Tth", "Te"], "tethered", false),
    condition(20, ["Trap", "Trp", "Tr"], "trap", false),
    condition(20, ["Out", "Out", "KO"], "unconscious", false),
    condition(20, ["WLegs", "Leg", "Lg"], "woundedlegs", false),
    condition(20, ["UHold", "UHld", "UHd"], "holding", false),
];

/// The numbers of conditions.
/// C: enum blconditions
pub(crate) const BARE_HANDED: usize = 0;
const BLIND: usize = 1;
const BUSY: usize = 2;
const CONFUSED: usize = 3;
const DEAF: usize = 4;
const IRON: usize = 5;
const FLYING: usize = 6;
const FOOD_POISONED: usize = 7;
const GLOWING_HANDS: usize = 8;
const GRABBED: usize = 9;
const HALLUCINATING: usize = 10;
const HELD: usize = 11;
const ON_ICE: usize = 12;
const IN_LAVA: usize = 13;
const LEVITATING: usize = 14;
const PARALYZED: usize = 15;
const RIDING: usize = 16;
const SLEEPING: usize = 17;
const SLIMED: usize = 18;
const SLIPPERY: usize = 19;
const STONED: usize = 20;
const STRANGLED: usize = 21;
const STUNNED: usize = 22;
const SUBMERGED: usize = 23;
const TERMINALLY_ILL: usize = 24;
const TETHERED: usize = 25;
const TRAPPED: usize = 26;
const UNCONSCIOUS: usize = 27;
const WOUNDED_LEGS: usize = 28;
const HOLDING: usize = 29;

/// What changes about the conditions.
#[derive(Clone, Debug)]
pub(crate) struct ConditionState {
    /// C: condtests[].enabled
    pub(crate) enabled: [bool; CONDITION_COUNT],
    /// How the hero is helpless: unconscious, paralyzed, asleep or busy. Once
    /// one is seen it stays until the hero can act.
    /// C: condtests[].test
    helpless: [bool; CONDITION_COUNT],
    /// What was last found out from the messages about being helpless.
    /// C: cache_nomovemsg, cache_multi_reason
    seen_messages: (Option<String>, Option<String>),
    /// C: cache_avail[], cache_reslt[]
    is_unconscious: Option<bool>,
    is_paralyzed: Option<bool>,
    /// The menu of conditions is by ranking, not by name.
    /// C: gc.condmenu_sortorder
    sorts_by_ranking: bool,
}

impl Default for ConditionState {
    fn default() -> Self {
        Self {
            enabled: CONDITIONS.map(|condition| condition.shown_by_default),
            helpless: [false; CONDITION_COUNT],
            seen_messages: (None, None),
            is_unconscious: None,
            is_paralyzed: None,
            sorts_by_ranking: false,
        }
    }
}

/// The conditions' numbers, the most urgent first.
/// C: cond_idx[]
/// C: botl.c:cond_cmp()
pub(in crate::interface) fn conditions_by_rank() -> [usize; CONDITION_COUNT] {
    let mut order = conditions_in_name_order();
    order.sort_by_key(|&at| CONDITIONS[at].ranking);
    order
}

/// C: botl.c:menualpha_cmp()
fn conditions_in_name_order() -> [usize; CONDITION_COUNT] {
    let mut order = std::array::from_fn(|at| at);
    order.sort_by_key(|&at: &usize| CONDITIONS[at].option.to_ascii_lowercase());
    order
}

impl Game {
    /// The conditions that apply and that the player wants to see, as a mask.
    /// C: botl.c:bot_via_windowport()
    pub(super) fn condition_mask(&mut self) -> u64 {
        // What is worn does not count for these.
        let has = |property: u8| self.hero.properties[property].intrinsic != 0;
        let enabled = self.interface.status_lines.conditions.enabled;
        let mut applies = [false; CONDITION_COUNT];
        if self.hero.trap_turns != 0 {
            let kind = self.hero.trap_type;
            applies[IN_LAVA] = enabled[IN_LAVA] && kind == crate::dungeon::trap::TT_LAVA;
            applies[TETHERED] = enabled[TETHERED] && kind == crate::dungeon::trap::TT_BURIEDBALL;
            applies[TRAPPED] = !applies[IN_LAVA] && !applies[TETHERED];
        }
        if let Some(stuck) = self.hero.stuck_to {
            let form = &self.catalog.monster_types[self.hero.current_species.index()];
            if self.hero.swallowed {
                applies[HELD] = true;
            } else if self.hero.hero_polymorphed() && form.sticks() {
                applies[HOLDING] = true;
            } else {
                let holder = self.monsters.get(stuck).species;
                let is_eel = self.catalog.monster_types[holder.index()].symbol == S_EEL;
                applies[GRABBED] = enabled[GRABBED] && is_eel;
                applies[HELD] = !applies[GRABBED];
            }
        }
        if has(SICK) {
            use crate::action::eat::{SICK_NONVOMITABLE, SICK_VOMITABLE};
            applies[FOOD_POISONED] = self.hero.sickness_type & SICK_VOMITABLE != 0;
            applies[TERMINALLY_ILL] = self.hero.sickness_type & SICK_NONVOMITABLE != 0;
        }
        applies[BLIND] = self.hero.blind();
        applies[CONFUSED] = has(CONFUSION);
        applies[DEAF] = self.hero.deaf();
        applies[FLYING] = self.flying();
        applies[GLOWING_HANDS] = self.hero.confusing_touch != 0;
        applies[HALLUCINATING] = self.hero.hallucination();
        applies[LEVITATING] = self.hero.levitation();
        applies[RIDING] = self.hero.steed.is_some();
        applies[SLIMED] = has(nethack_data::tables::ids::SLIMED);
        applies[STONED] = has(nethack_data::tables::ids::STONED);
        applies[STRANGLED] = has(nethack_data::tables::ids::STRANGLED);
        applies[STUNNED] = has(nethack_data::tables::ids::STUNNED);
        applies[SUBMERGED] = self.underwater();
        applies[BARE_HANDED] =
            self.hero_extras.worn.gloves.is_none() && self.hero_extras.worn.weapon.is_none();
        let place = self.hero.position;
        applies[ON_ICE] =
            self.level.terrain_at(place.x, place.y) == crate::dungeon::level::Terrain::Ice;
        applies[SLIPPERY] = self.hero.glib();
        // C has no test for an elf touching iron yet.
        applies[IRON] = false;
        let legs = self.hero.properties[nethack_data::tables::ids::WOUNDED_LEGS];
        applies[WOUNDED_LEGS] = legs.intrinsic != 0 || !legs.extrinsic.is_empty();
        self.note_helplessness();
        let helpless = &self.interface.status_lines.conditions.helpless;
        (0..CONDITION_COUNT)
            .filter(|&at| enabled[at] && (applies[at] || helpless[at]))
            .fold(0, |mask, at| mask | 1 << at)
    }

    /// Finds out how the hero is helpless, if at all.
    /// C: botl.c:bot_via_windowport()
    fn note_helplessness(&mut self) {
        if self.context.multi_turn >= 0 {
            self.interface.status_lines.conditions.helpless = [false; CONDITION_COUNT];
            return;
        }
        let messages = (
            self.context.loop_state.can_move_message.clone(),
            self.context.loop_state.multi_reason.clone(),
        );
        let is_unconscious = self.hero.unconscious(&self.context);
        let is_asleep = self.hero.fell_asleep_at != 0;
        let state = &mut self.interface.status_lines.conditions;
        if messages == (None, None) || messages != state.seen_messages {
            state.is_unconscious = None;
            state.is_paralyzed = None;
            state.seen_messages = messages;
        }
        if state.enabled[UNCONSCIOUS] && state.seen_messages.0.is_some() {
            state
                .is_unconscious
                .get_or_insert(!is_asleep && is_unconscious);
        }
        if state.enabled[PARALYZED]
            && let Some(reason) = &state.seen_messages.1
        {
            let paralyzed = reason.starts_with("paralyzed") || reason.starts_with("frozen");
            state.is_paralyzed.get_or_insert(paralyzed);
        }
        let how = if state.is_unconscious == Some(true) {
            UNCONSCIOUS
        } else if state.is_paralyzed == Some(true) {
            PARALYZED
        } else if state.enabled[SLEEPING] && is_asleep {
            SLEEPING
        } else {
            BUSY
        };
        state.helpless[how] = true;
    }

    /// Sets option `text`, `cond_` and the name of a condition.
    /// C: botl.c:parse_cond_option()
    /// C: botl.c:condopt()
    /// C: options.c:pfxfn_cond_()
    pub(crate) fn set_condition_option(&mut self, negated: bool, text: &str) -> OptionResult {
        let found = text.get(5..).filter(|name| !name.is_empty()).map(|name| {
            CONDITIONS.iter().position(|condition| {
                let shortest = condition.option.len().min(4);
                matches_name(name, condition.option, shortest, false)
            })
        });
        let error = match found {
            Some(Some(at)) => {
                self.interface.status_lines.conditions.enabled[at] = !negated;
                self.interface.status_lines.conditions.helpless[at] = false;
                self.options.state.status[OptionId::CondPrefix as usize].set_by_player = true;
                self.options.state.needs_redraw = true;
                return OptionResult::Ok;
            }
            Some(None) => 1,
            None => 2,
        };
        self.config_error(&format!("Unknown condition option {text} ({error})"));
        OptionResult::Error
    }

    /// Asks which conditions to show. True if that changes any.
    /// C: botl.c:cond_menu()
    pub(crate) fn edit_conditions(&mut self) -> bool {
        let picks = loop {
            const ORDERS: [&str; 2] = ["alphabetically", "by ranking"];
            let state = &self.interface.status_lines.conditions;
            let sorted = usize::from(state.sorts_by_ranking);
            let order = if state.sorts_by_ranking {
                conditions_by_rank()
            } else {
                conditions_in_name_order()
            };
            let change = format!(
                "change sort order from \"{}\" to \"{}\"",
                ORDERS[sorted],
                ORDERS[1 - sorted]
            );
            let heading = format!("sorted {}", ORDERS[sorted]);
            let names = order.map(|at| format!("cond_{:<14}", CONDITIONS[at].option));
            let mut choices = vec![
                MenuChoice {
                    flags: MENU_ITEMFLAGS_SKIPINVERT,
                    ..MenuChoice::new(b'S', &change)
                },
                MenuChoice::heading(&heading),
            ];
            choices.extend(order.iter().zip(&names).map(|(&at, name)| MenuChoice {
                selected: state.enabled[at],
                ..MenuChoice::new(0, name)
            }));
            let picks =
                self.choose_from_menu(&choices, "Choose status conditions to toggle", PICK_ANY);
            let Some(picks) = picks else {
                return false;
            };
            if picks.contains(&0) {
                let state = &mut self.interface.status_lines.conditions;
                state.sorts_by_ranking = !state.sorts_by_ranking;
            } else {
                break picks
                    .iter()
                    .map(|&line| order[line - 2])
                    .collect::<Vec<_>>();
            }
        };
        let state = &mut self.interface.status_lines.conditions;
        let chosen = std::array::from_fn(|at| picks.contains(&at));
        let changes = state.enabled != chosen;
        state.enabled = chosen;
        if changes {
            self.display.state.update_status = true;
        }
        changes
    }
}

impl Interface {
    /// Has the choices of conditions be what they are by default.
    /// C: botl.c:condopt()
    pub(crate) fn reset_condition_choices(&mut self) {
        self.status_lines.conditions.sorts_by_ranking = false;
    }

    /// How many conditions are shown when they apply.
    /// C: options.c:count_cond()
    pub(crate) fn enabled_condition_count(&self) -> usize {
        let enabled = &self.status_lines.conditions.enabled;
        enabled.iter().filter(|&&enabled| enabled).count()
    }

    /// The options that are not as they are by default; an empty text for each
    /// of the others.
    /// C: botl.c:opt_next_cond()
    pub(crate) fn condition_settings(&self) -> Vec<String> {
        let enabled = &self.status_lines.conditions.enabled;
        CONDITIONS
            .iter()
            .zip(enabled)
            .map(|(condition, &enabled)| {
                if enabled == condition.shown_by_default {
                    return String::new();
                }
                let not = if enabled { "" } else { "!" };
                format!("{not}cond_{}", condition.option)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_urgent_conditions_are_first() {
        let order = conditions_by_rank();
        assert_eq!(order[..4], [GRABBED, STRANGLED, FOOD_POISONED, SLIMED]);
        assert_eq!(order[CONDITION_COUNT - 1], WOUNDED_LEGS);
    }

    #[test]
    fn only_changed_conditions_are_saved() {
        let mut game = Game::new(1, 1);
        assert_eq!(
            game.set_condition_option(false, "cond_barehanded"),
            OptionResult::Ok
        );
        assert_eq!(
            game.set_condition_option(true, "cond_fly"),
            OptionResult::Ok
        );
        let saved: Vec<String> = game.interface.condition_settings();
        let saved: Vec<&String> = saved.iter().filter(|text| !text.is_empty()).collect();
        assert_eq!(saved, ["cond_barehanded", "!cond_fly"]);
    }
}

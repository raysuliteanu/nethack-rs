// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from role.c, insight.c and pray.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985-1999.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2024.
// Copyright (c) Benson I. Margulies, Mike Stephenson, Steve Linhart, 1989.
// NetHack may be freely redistributed.  See license for details.

//! The hero's role, race, gender and alignment: matching names, the
//! constraints between them, random choices and `role_init()`.
//! C: role.c
//! C: insight.c

use crate::flags::Flags;
use crate::game::Game;
use crate::game::HeroExtras;
use crate::monster::MonsterStore;
use nethack_data::rng::GameRng;
use nethack_data::support::util::compare_ignore_case_n;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::Species;
use nethack_data::tables::ids::{
    M2_FEMALE, M2_HOSTILE, M2_MALE, M2_NASTY, M2_NEUTER, M2_PEACEFUL, M2_STALK, M3_CLOSE,
    M3_WAITFORU, M3_WANTSARTI, MS_LEADER, MS_NEMESIS, P_CLERIC_SPELL, PM_CLERIC, SPE_LIGHT,
};
use nethack_data::tables::{ALIGNS, GENDERS, RACES, ROLES, Role};

/// No choice made.
/// C: ROLE_NONE
pub const ROLE_NONE: i32 = -1;
/// Choose at random.
/// C: ROLE_RANDOM
pub const ROLE_RANDOM: i32 = -2;
/// The `allow` bits of the races, genders and alignments.
pub const ROLE_RACEMASK: i16 = 0x0ff8;
pub const ROLE_GENDMASK: i16 = -0x1000; // 0xf000 as C's short
pub const ROLE_ALIGNMASK: i16 = 0x0007;
/// The number of genders and alignments a hero can have.
pub const ROLE_GENDERS: i32 = 2;
pub const ROLE_ALIGNS: i32 = 3;
/// The number of roles, without C's terminating entry.
pub const NUM_ROLES: usize = 13;

/// The roles, races, genders and alignments the player excluded from random
/// choices.
/// C: struct role_filter
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RoleFilter {
    /// Excluded roles, by index; the last entry matches C's terminator.
    pub roles: [bool; NUM_ROLES + 1],
    /// Excluded races, genders and alignments, as `allow` bits.
    pub mask: i16,
}

/// What of a hero's makeup the player can choose.
/// C: RS_ROLE, RS_RACE, RS_GENDER, RS_ALGNMNT
pub(super) const ASPECT_ROLE: usize = 0;
pub(super) const ASPECT_RACE: usize = 1;
pub(super) const ASPECT_GENDER: usize = 2;
pub(super) const ASPECT_ALIGNMENT: usize = 3;

impl RoleFilter {
    /// Excludes the role, race, gender or alignment that `name` names. False
    /// if it names none.
    /// C: role.c:setrolefilter()
    pub(crate) fn exclude(&mut self, name: &str) -> bool {
        let is_one = |at: &i32| *at >= 0;
        if let Some(at) = Some(role_from_name(name)).filter(is_one) {
            self.roles[at as usize] = true;
        } else if let Some(at) = Some(race_from_name(name)).filter(is_one) {
            self.mask |= RACES[at as usize].self_mask;
        } else if let Some(at) = Some(gender_from_name(name)).filter(is_one) {
            self.mask |= GENDERS[at as usize].allow;
        } else if let Some(at) = Some(alignment_from_name(name)).filter(is_one) {
            self.mask |= ALIGNS[at as usize].allow;
        } else {
            return false;
        }
        true
    }

    /// Excludes nothing any more of aspect `which`, or at all for a larger
    /// number.
    /// C: role.c:clearrolefilter()
    pub(crate) fn clear(&mut self, which: usize) {
        match which {
            ASPECT_ROLE => self.roles = Default::default(),
            ASPECT_RACE => self.mask &= !ROLE_RACEMASK,
            ASPECT_GENDER => self.mask &= !ROLE_GENDMASK,
            ASPECT_ALIGNMENT => self.mask &= !ROLE_ALIGNMASK,
            _ => *self = Self::default(),
        }
    }

    /// Whether anything is excluded.
    /// C: role.c:gotrolefilter()
    pub(super) fn is_set(&self) -> bool {
        *self != Self::default()
    }

    /// What is excluded of aspect `which`, as an option has it.
    /// C: role.c:rolefilterstring()
    pub(crate) fn describe(&self, which: usize) -> String {
        let names: Vec<String> = match which {
            ASPECT_ROLE => (0..NUM_ROLES)
                .filter(|&at| self.roles[at])
                .map(|at| ROLES[at].name.male.unwrap_or_default())
                .map(|name| name[..name.floor_char_boundary(3)].to_owned())
                .collect(),
            ASPECT_RACE => RACES[..RACES.len() - 1]
                .iter()
                .filter(|race| self.mask & race.self_mask != 0)
                .map(|race| race.noun.unwrap_or_default().to_owned())
                .collect(),
            ASPECT_GENDER => GENDERS[..GENDERS.len() - 1]
                .iter()
                .filter(|gender| self.mask & gender.allow != 0)
                .map(|gender| gender.adjective.unwrap_or_default().to_owned())
                .collect(),
            _ => ALIGNS[..ALIGNS.len() - 1]
                .iter()
                .filter(|alignment| self.mask & alignment.allow != 0)
                .map(|alignment| alignment.adjective.unwrap_or_default().to_owned())
                .collect(),
        };
        let names: Vec<String> = names.iter().map(|name| format!("!{name}")).collect();
        names.join(" ")
    }
}

/// How a `pick_*` function chooses.
/// C: PICK_RANDOM, PICK_RIGID
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Pick {
    /// Any of the allowed choices.
    Random,
    /// Only the single allowed choice, if there is exactly one.
    Rigid,
}

/// The parts of the quest that `role_init()` decides, which has more
/// fields.
/// C: struct q_score
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QuestStatus {
    /// The leader's, the nemesis's and the deity's gender (0 male, 1
    /// female, 2 neuter).
    /// C: svq.quest_status.ldrgend
    pub leader_gender: u8,
    /// C: svq.quest_status.nemgend
    pub nemesis_gender: u8,
    /// C: svq.quest_status.godgend
    pub god_gender: u8,
    /// The quest leader's monster id.
    /// C: leader_m_id
    pub leader_id: u32,
    /// The hero killed the quest leader.
    /// C: killed_leader
    pub(crate) killed_leader: bool,
    /// The quest nemesis is dead.
    /// C: killed_nemesis
    pub(crate) killed_nemesis: bool,
    /// C: first_start
    pub(crate) first_start: bool,
    /// C: met_leader
    pub(crate) met_leader: bool,
    /// The leader sent the hero away for this many visits.
    /// C: not_ready
    pub(crate) not_ready: i32,
    /// The leader will have nothing more to do with the hero.
    /// C: pissed_off
    pub(crate) leader_angry: bool,
    /// C: got_quest
    pub(crate) got_quest: bool,
    /// C: first_locate
    pub(crate) first_locate: bool,
    /// How often the hero came to the goal, up to 7.
    /// C: made_goal
    pub(crate) goal_visits: i32,
    /// C: met_nemesis
    pub(crate) met_nemesis: bool,
    /// The hero had the quest artifact without meeting the nemesis.
    /// C: cheater
    pub(crate) cheater: bool,
    /// C: touched_artifact
    pub(crate) touched_artifact: bool,
    /// C: got_thanks
    pub(crate) got_thanks: bool,
    /// C: leader_is_dead
    pub(crate) leader_is_dead: bool,
    /// The quest nemesis is next to the hero, and able to fight.
    /// C: in_battle
    pub(crate) in_battle: bool,
}

/// `index` names an entry of `table` other than its terminator.
/// C macro: hack.h:IndexOkT()
fn index_ok_t<T>(index: i32, table: &[T]) -> bool {
    index >= 0 && (index as usize) < table.len() - 1
}

/// C macro: global.h:strcmpi()
fn equals_ignore_case(s1: &str, s2: &str) -> bool {
    compare_ignore_case_n(s1.as_bytes(), s2.as_bytes(), -1) == 0
}

/// Whether `input` abbreviates `name`: C `!strncmpi(input, name, len)`.
fn abbreviates(input: &str, name: &str) -> bool {
    compare_ignore_case_n(input.as_bytes(), name.as_bytes(), input.len() as i32) == 0
}

/// Whether `input` asks for a random choice: `*`, `@` or an abbreviation
/// of "random".
fn is_random(input: &str) -> bool {
    input == "*" || input == "@" || abbreviates(input, "random")
}

/// C: role.c:validrole()
pub(super) fn valid_role(role: i32) -> bool {
    index_ok_t(role, &ROLES)
}

/// A random role; with `for_display`, from the display stream.
/// C: role.c:randrole()
pub(crate) fn random_role(rng: &mut GameRng, for_display: bool) -> i32 {
    let count = ROLES.len() as i32 - 1;
    if for_display {
        rng.below_on_display_rng(count)
    } else {
        rng.below(count)
    }
}

/// A random role that the filter allows with some race, gender and
/// alignment, or any role if there is none.
/// C: role.c:randrole_filtered()
fn random_role_filtered(filter: &RoleFilter, rng: &mut GameRng) -> i32 {
    let set: Vec<i32> = (0..ROLES.len() as i32 - 1)
        .filter(|&i| {
            ok_role(filter, i, ROLE_NONE, ROLE_NONE, ROLE_NONE)
                && ok_race(filter, i, ROLE_RANDOM, ROLE_NONE, ROLE_NONE)
                && ok_gender(filter, i, ROLE_NONE, ROLE_RANDOM)
                && ok_align(filter, i, ROLE_NONE, ROLE_RANDOM)
        })
        .collect();
    if set.is_empty() {
        random_role(rng, false)
    } else {
        set[rng.below(set.len() as i32) as usize]
    }
}

/// The role that `input` abbreviates (by male or female name) or names
/// by file code, `ROLE_RANDOM`, or `ROLE_NONE`.
/// C: role.c:str2role()
pub fn role_from_name(input: &str) -> i32 {
    if input.is_empty() {
        return ROLE_NONE;
    }
    for (i, role) in ROLES.iter().enumerate() {
        let Some(male) = role.name.male else { break };
        if abbreviates(input, male)
            || role
                .name
                .female
                .is_some_and(|female| abbreviates(input, female))
            || role
                .file_code
                .is_some_and(|code| equals_ignore_case(input, code))
        {
            return i as i32;
        }
    }
    if is_random(input) {
        ROLE_RANDOM
    } else {
        ROLE_NONE
    }
}

/// Whether `role` (assumed valid) allows the race `race`.
/// C: role.c:validrace()
pub(super) fn valid_race(role: i32, race: i32) -> bool {
    index_ok_t(race, &RACES)
        && ROLES[role as usize].allow & RACES[race as usize].allow & ROLE_RACEMASK != 0
}

/// A random race that `role` allows.
/// C: role.c:randrace()
pub(super) fn random_race(role: i32, rng: &mut GameRng) -> i32 {
    let allowed = |race: &nethack_data::tables::Race| {
        ROLES[role as usize].allow & race.allow & ROLE_RACEMASK != 0
    };
    let races = || RACES.iter().take_while(|race| race.noun.is_some());
    let mut n = races().filter(|race| allowed(race)).count() as i32;
    // C uses a factor of 100 "in case of bad random number generators".
    if n != 0 {
        n = rng.below(n * 100) / 100;
    }
    for (i, race) in races().enumerate() {
        if allowed(race) {
            if n != 0 {
                n -= 1;
            } else {
                return i as i32;
            }
        }
    }
    rng.below(RACES.len() as i32 - 1)
}

/// The race that `input` abbreviates (by noun or adjective) or names by
/// file code, `ROLE_RANDOM`, or `ROLE_NONE`.
/// C: role.c:str2race()
pub fn race_from_name(input: &str) -> i32 {
    if input.is_empty() {
        return ROLE_NONE;
    }
    for (i, race) in RACES.iter().enumerate() {
        let Some(noun) = race.noun else { break };
        if abbreviates(input, noun)
            || race.adjective.is_some_and(|adj| abbreviates(input, adj))
            || race
                .file_code
                .is_some_and(|code| equals_ignore_case(input, code))
        {
            return i as i32;
        }
    }
    if is_random(input) {
        ROLE_RANDOM
    } else {
        ROLE_NONE
    }
}

/// Whether the (valid) role and race allow the gender `gender`.
/// C: role.c:validgend()
pub(super) fn valid_gender(role: i32, race: i32, gender: i32) -> bool {
    (0..ROLE_GENDERS).contains(&gender)
        && ROLES[role as usize].allow
            & RACES[race as usize].allow
            & GENDERS[gender as usize].allow
            & ROLE_GENDMASK
            != 0
}

/// A random gender that the role and race allow.
/// C: role.c:randgend()
pub(super) fn random_gender(role: i32, race: i32, rng: &mut GameRng) -> i32 {
    let allowed = |i: i32| valid_gender(role, race, i);
    pick_nth_allowed(ROLE_GENDERS, allowed, rng).unwrap_or_else(|| rng.below(ROLE_GENDERS))
}

/// The gender that `input` abbreviates or names by file code,
/// `ROLE_RANDOM`, or `ROLE_NONE`.
/// C: role.c:str2gend()
pub(crate) fn gender_from_name(input: &str) -> i32 {
    if input.is_empty() {
        return ROLE_NONE;
    }
    for (i, gender) in GENDERS[..ROLE_GENDERS as usize].iter().enumerate() {
        if gender.adjective.is_some_and(|adj| abbreviates(input, adj))
            || gender
                .file_code
                .is_some_and(|code| equals_ignore_case(input, code))
        {
            return i as i32;
        }
    }
    if is_random(input) {
        ROLE_RANDOM
    } else {
        ROLE_NONE
    }
}

/// Whether the (valid) role and race allow the alignment `alignment`.
/// C: role.c:validalign()
pub(super) fn valid_alignment(role: i32, race: i32, alignment: i32) -> bool {
    (0..ROLE_ALIGNS).contains(&alignment)
        && ROLES[role as usize].allow
            & RACES[race as usize].allow
            & ALIGNS[alignment as usize].allow
            & ROLE_ALIGNMASK
            != 0
}

/// A random alignment that the role and race allow.
/// C: role.c:randalign()
pub(super) fn random_alignment(role: i32, race: i32, rng: &mut GameRng) -> i32 {
    let allowed = |i: i32| valid_alignment(role, race, i);
    pick_nth_allowed(ROLE_ALIGNS, allowed, rng).unwrap_or_else(|| rng.below(ROLE_ALIGNS))
}

/// The alignment that `input` abbreviates or names by file code,
/// `ROLE_RANDOM`, or `ROLE_NONE`.
/// C: role.c:str2align()
pub fn alignment_from_name(input: &str) -> i32 {
    if input.is_empty() {
        return ROLE_NONE;
    }
    for (i, align) in ALIGNS[..ROLE_ALIGNS as usize].iter().enumerate() {
        if align.adjective.is_some_and(|adj| abbreviates(input, adj))
            || align
                .file_code
                .is_some_and(|code| equals_ignore_case(input, code))
        {
            return i as i32;
        }
    }
    if is_random(input) {
        ROLE_RANDOM
    } else {
        ROLE_NONE
    }
}

/// The shared shape of `random_gender()` and `random_alignment()`: one draw among the
/// `0..count` that are allowed, or `None` (and no draw) if none is.
fn pick_nth_allowed(count: i32, allowed: impl Fn(i32) -> bool, rng: &mut GameRng) -> Option<i32> {
    let n = (0..count).filter(|&i| allowed(i)).count() as i32;
    if n == 0 {
        return None;
    }
    let pick = rng.below(n);
    (0..count).filter(|&i| allowed(i)).nth(pick as usize)
}

/// Whether `allow` is compatible with the race, gender and alignment that
/// are given (in range); the shared test of the `ok_*` functions.
fn compatible(allow: i16, race: i32, gender: i32, alignment: i32) -> bool {
    !(index_ok_t(race, &RACES) && allow & RACES[race as usize].allow & ROLE_RACEMASK == 0)
        && !((0..ROLE_GENDERS).contains(&gender)
            && allow & GENDERS[gender as usize].allow & ROLE_GENDMASK == 0)
        && !((0..ROLE_ALIGNS).contains(&alignment)
            && allow & ALIGNS[alignment as usize].allow & ROLE_ALIGNMASK == 0)
}

/// Whether the role `role` (or, if it is not a valid role, any role)
/// passes the filter and is compatible with the other choices.
/// C: role.c:ok_role()
pub(super) fn ok_role(
    filter: &RoleFilter,
    role: i32,
    race: i32,
    gender: i32,
    alignment: i32,
) -> bool {
    let ok = |i: usize| !filter.roles[i] && compatible(ROLES[i].allow, race, gender, alignment);
    if valid_role(role) {
        ok(role as usize)
    } else {
        (0..ROLES.len() - 1).any(ok)
    }
}

/// A random role compatible with the other choices; with [`Pick::Rigid`],
/// only if it is the only one.
/// C: role.c:pick_role()
pub(super) fn pick_role(
    filter: &RoleFilter,
    race: i32,
    gender: i32,
    alignment: i32,
    how: Pick,
    rng: &mut GameRng,
) -> i32 {
    let or_random = |n: i32| if n >= 0 { n } else { ROLE_RANDOM };
    let set: Vec<i32> = (0..ROLES.len() as i32 - 1)
        .filter(|&i| {
            ok_role(filter, i, race, gender, alignment)
                && ok_race(filter, i, or_random(race), gender, alignment)
                && ok_gender(filter, i, race, or_random(gender))
                && ok_align(filter, i, race, or_random(alignment))
        })
        .collect();
    if set.is_empty() || (set.len() > 1 && how == Pick::Rigid) {
        return ROLE_NONE;
    }
    set[rng.below(set.len() as i32) as usize]
}

/// Whether the race `race_index` (or, if it is not a valid race, any race)
/// passes the filter and is compatible with the other choices.
/// C: role.c:ok_race()
pub(super) fn ok_race(
    filter: &RoleFilter,
    role: i32,
    race_index: i32,
    gender: i32,
    alignment: i32,
) -> bool {
    let ok = |i: usize| {
        let race = &RACES[i];
        filter.mask & race.self_mask == 0
            && !(valid_role(role) && race.allow & ROLES[role as usize].allow & ROLE_RACEMASK == 0)
            && compatible(race.allow, ROLE_NONE, gender, alignment)
    };
    if index_ok_t(race_index, &RACES) {
        ok(race_index as usize)
    } else {
        (0..RACES.len() - 1).any(ok)
    }
}

/// Draws one of the `count` choices that `ok` accepts, as the `pick_*`
/// functions other than `pick_role()` do.
fn pick_among(count: usize, ok: impl Fn(usize) -> bool, how: Pick, rng: &mut GameRng) -> i32 {
    let n = (0..count).filter(|&i| ok(i)).count();
    if n == 0 || (n > 1 && how == Pick::Rigid) {
        return ROLE_NONE;
    }
    let pick = rng.below(n as i32) as usize;
    (0..count)
        .filter(|&i| ok(i))
        .nth(pick)
        .map_or(ROLE_NONE, |i| i as i32)
}

/// A random race compatible with the other choices; with [`Pick::Rigid`],
/// only if it is the only one.
/// C: role.c:pick_race()
pub(super) fn pick_race(
    filter: &RoleFilter,
    role: i32,
    gender: i32,
    alignment: i32,
    how: Pick,
    rng: &mut GameRng,
) -> i32 {
    let ok = |i: usize| ok_race(filter, role, i as i32, gender, alignment);
    pick_among(RACES.len() - 1, ok, how, rng)
}

/// Whether the gender `gender` (or, if it is out of range, any gender)
/// passes the filter and suits the role and race. Alignment does not
/// constrain gender, so C's `alignnum` argument is left out.
/// C: role.c:ok_gend()
pub(super) fn ok_gender(filter: &RoleFilter, role: i32, race: i32, gender: i32) -> bool {
    let ok = |i: usize| {
        let allow = GENDERS[i].allow;
        filter.mask & allow == 0
            && !(valid_role(role) && allow & ROLES[role as usize].allow & ROLE_GENDMASK == 0)
            && !(index_ok_t(race, &RACES)
                && allow & RACES[race as usize].allow & ROLE_GENDMASK == 0)
    };
    if (0..ROLE_GENDERS).contains(&gender) {
        ok(gender as usize)
    } else {
        (0..ROLE_GENDERS as usize).any(ok)
    }
}

/// A random gender compatible with the role and race; with
/// [`Pick::Rigid`], only if it is the only one.
/// C: role.c:pick_gend()
pub(super) fn pick_gender(
    filter: &RoleFilter,
    role: i32,
    race: i32,
    how: Pick,
    rng: &mut GameRng,
) -> i32 {
    let ok = |i: usize| ok_gender(filter, role, race, i as i32);
    pick_among(ROLE_GENDERS as usize, ok, how, rng)
}

/// Whether the alignment `alignment` (or, if it is out of range, any
/// alignment) passes the filter and suits the role and race. Gender does
/// not constrain alignment, so C's `gendnum` argument is left out.
/// C: role.c:ok_align()
pub(super) fn ok_align(filter: &RoleFilter, role: i32, race: i32, alignment: i32) -> bool {
    let ok = |i: usize| {
        let allow = ALIGNS[i].allow;
        filter.mask & allow == 0
            && !(valid_role(role) && allow & ROLES[role as usize].allow & ROLE_ALIGNMASK == 0)
            && !(index_ok_t(race, &RACES)
                && allow & RACES[race as usize].allow & ROLE_ALIGNMASK == 0)
    };
    if (0..ROLE_ALIGNS).contains(&alignment) {
        ok(alignment as usize)
    } else {
        (0..ROLE_ALIGNS as usize).any(ok)
    }
}

/// A random alignment compatible with the role and race; with
/// [`Pick::Rigid`], only if it is the only one.
/// C: role.c:pick_align()
pub(super) fn pick_align(
    filter: &RoleFilter,
    role: i32,
    race: i32,
    how: Pick,
    rng: &mut GameRng,
) -> i32 {
    let ok = |i: usize| ok_align(filter, role, race, i as i32);
    pick_among(ROLE_ALIGNS as usize, ok, how, rng)
}

/// The god title for `alignment` (C `aligntyp`) in the hero's pantheon:
/// "goddess" if the god's name starts with `_`, else "god".
/// C: pray.c:align_gtitle()
pub(crate) fn alignment_god_title(role: &Role, alignment: i8) -> &'static str {
    let name = match alignment {
        1 => role.lawful_god,
        0 => role.neutral_god,
        -1 => role.chaotic_god,
        _ => None,
    };
    if name.is_some_and(|name| name.starts_with('_')) {
        "goddess"
    } else {
        "god"
    }
}

impl Game {
    /// Takes `-role-race-gender-alignment` suffixes off the player name and
    /// applies the ones that match, then turns commas into spaces.
    ///
    /// The names of `GENERICUSERS` in sysconf don't count, and the player is
    /// asked for a name if there is none. `user_name_length` is the length of a
    /// user's name that has a hyphen in it, or 0.
    /// C: role.c:plnamesuffix()
    pub(crate) fn player_name_suffix_after(&mut self, user_name_length: usize) {
        let mut length = user_name_length;
        if let Some(generic) = self.options.system.generic_users.clone() {
            let name = &self.hero_extras.player_name;
            let end = name[length..]
                .find('-')
                .map_or(name.len(), |at| at + length);
            if generic.starts_with('*')
                || generic
                    .split_ascii_whitespace()
                    .any(|it| it == &name[..end])
            {
                self.hero_extras.player_name.clear();
                length = 0;
            }
        }
        while self.hero_extras.player_name.is_empty() {
            // C's shim port asks nobody either, and C then asks for ever: a
            // save that names no hero does that to it.
            if !self.ask_hero_name() || self.options.instance_flags.defer_player_name {
                break;
            }
            length = 0;
        }
        let (kept, rest) = self.hero_extras.player_name.split_at(length);
        let mut tokens = rest.split('-');
        let name = format!("{kept}{}", tokens.next().unwrap_or_default());
        for token in tokens {
            let flags = &mut self.flags;
            let mut i = role_from_name(token);
            if i != ROLE_NONE {
                flags.initial_role = i;
                continue;
            }
            i = race_from_name(token);
            if i != ROLE_NONE {
                flags.initial_race = i;
                continue;
            }
            i = gender_from_name(token);
            if i != ROLE_NONE {
                flags.initial_gender = i;
                continue;
            }
            i = alignment_from_name(token);
            if i != ROLE_NONE {
                flags.initial_alignment = i;
            }
        }
        self.hero_extras.player_name = name.replace(',', " ");
    }

    /// As [`Game::player_name_suffix_after`], for a name that is not a user's.
    /// C: role.c:plnamesuffix()
    pub(super) fn player_name_suffix(&mut self) {
        self.player_name_suffix_after(0);
    }

    /// Settles the hero's role, race, gender and alignment for a new game,
    /// choosing at random what is missing, and sets up the quest leader,
    /// guardians and nemesis and the pantheon.
    /// C: role.c:role_init()
    pub fn role_init(&mut self) {
        self.player_name_suffix();

        let flags = &mut self.flags;
        if !valid_role(flags.initial_role) {
            flags.initial_role = role_from_name(&self.hero_extras.role_name);
            if flags.initial_role < 0 {
                flags.initial_role =
                    random_role_filtered(&self.hero_extras.role_filter, &mut self.rng);
            }
        }
        let role = &ROLES[flags.initial_role as usize];
        // C copies at most PL_CSIZ - 1 bytes; every role name is shorter.
        self.hero_extras.role_name = role.name.male.unwrap_or_default().to_owned();

        if !valid_race(flags.initial_role, flags.initial_race) {
            flags.initial_race = random_race(flags.initial_role, &mut self.rng);
        }
        // A new game checks both the gender option and `female`; a
        // restored game trusts `female`.
        if flags.pantheon == -1
            && !valid_gender(
                flags.initial_role,
                flags.initial_race,
                i32::from(flags.female),
            )
        {
            flags.female = !flags.female;
        }
        if !valid_gender(flags.initial_role, flags.initial_race, flags.initial_gender) {
            flags.initial_gender = i32::from(flags.female);
        }
        if !valid_alignment(
            flags.initial_role,
            flags.initial_race,
            flags.initial_alignment,
        ) {
            flags.initial_alignment =
                random_alignment(flags.initial_role, flags.initial_race, &mut self.rng);
        }
        let alignment = ALIGNS[flags.initial_alignment as usize].value;

        self.hero_extras.role = *role;
        self.hero_extras.race = RACES[flags.initial_race as usize];

        let leader_species = self.hero_extras.role.leader_species;
        if leader_species >= Species(0) {
            let leader = &mut self.catalog.monster_types[leader_species.index()];
            leader.sound = MS_LEADER;
            leader.flags2 |= M2_PEACEFUL;
            leader.flags3 |= M3_CLOSE;
            leader.alignment = alignment.wrapping_mul(3);
            self.hero_extras.quest_status.leader_gender =
                monster_gender(leader.flags2, &mut self.rng);
        }
        let guardian_species = self.hero_extras.role.guard_species;
        if guardian_species >= Species(0) {
            let guardian = &mut self.catalog.monster_types[guardian_species.index()];
            guardian.flags2 |= M2_PEACEFUL;
            guardian.alignment = alignment.wrapping_mul(3);
        }
        let nemesis_species = self.hero_extras.role.nemesis_species;
        if nemesis_species >= Species(0) {
            let nemesis = &mut self.catalog.monster_types[nemesis_species.index()];
            nemesis.sound = MS_NEMESIS;
            nemesis.flags2 &= !M2_PEACEFUL;
            nemesis.flags2 |= M2_NASTY | M2_STALK | M2_HOSTILE;
            nemesis.flags3 &= !M3_CLOSE;
            nemesis.flags3 |= M3_WANTSARTI | M3_WAITFORU;
            self.hero_extras.quest_status.nemesis_gender =
                monster_gender(nemesis.flags2, &mut self.rng);
        }

        let flags = &mut self.flags;
        if flags.pantheon == -1 {
            // A new game uses the role's own gods, unless it has none.
            let mut tries = 0;
            flags.pantheon = flags.initial_role;
            while ROLES[flags.pantheon as usize].lawful_god.is_none() && {
                tries += 1;
                tries < 100
            } {
                flags.pantheon = random_role(&mut self.rng, false);
            }
            if ROLES[flags.pantheon as usize].lawful_god.is_none()
                && let Some(i) = ROLES[..ROLES.len() - 1]
                    .iter()
                    .position(|r| r.lawful_god.is_some())
            {
                flags.pantheon = i as i32;
            }
        }
        if self.hero_extras.role.lawful_god.is_none() {
            let pantheon = &ROLES[flags.pantheon as usize];
            self.hero_extras.role.lawful_god = pantheon.lawful_god;
            self.hero_extras.role.neutral_god = pantheon.neutral_god;
            self.hero_extras.role.chaotic_god = pantheon.chaotic_god;
        }
        self.hero_extras.quest_status.god_gender =
            u8::from(alignment_god_title(&self.hero_extras.role, alignment) == "goddess");

        if self.hero_extras.role.species == PM_CLERIC {
            self.catalog.object_types.types[SPE_LIGHT.index()].subtype = P_CLERIC_SPELL.0;
        }
    }
}

impl HeroExtras {
    /// How one greets in the hero's role, or is greeted by `monster`.
    /// C: role.c:Hello()
    pub(crate) fn hello(
        &self,
        monsters: &MonsterStore,
        monster: Option<crate::game::MonsterId>,
    ) -> &'static str {
        match self.role.species {
            nethack_data::tables::ids::PM_KNIGHT => "Salutations",
            nethack_data::tables::ids::PM_SAMURAI => {
                if monster.is_some_and(|m| {
                    monsters.get(m).species == nethack_data::tables::ids::PM_SHOPKEEPER
                }) {
                    "Irasshaimase"
                } else {
                    "Konnichi wa"
                }
            }
            nethack_data::tables::ids::PM_TOURIST => "Aloha",
            nethack_data::tables::ids::PM_VALKYRIE => "Velkommen",
            _ => "Hello",
        }
    }
}

impl Flags {
    /// Resolves choices left random, and fills in those that the other
    /// choices force, such as a Valkyrie's gender.
    /// C: role.c:rigid_role_checks()
    pub fn rigid_role_checks(&mut self, hero_extras: &HeroExtras, rng: &mut GameRng) {
        let filter = hero_extras.role_filter;
        if self.initial_role == ROLE_RANDOM {
            self.initial_role = pick_role(
                &filter,
                self.initial_race,
                self.initial_gender,
                self.initial_alignment,
                Pick::Random,
                rng,
            );
            if self.initial_role < 0 {
                self.initial_role = random_role_filtered(&filter, rng);
            }
        }
        if self.initial_race == ROLE_RANDOM {
            let race = pick_race(
                &filter,
                self.initial_role,
                self.initial_gender,
                self.initial_alignment,
                Pick::Random,
                rng,
            );
            if race != ROLE_NONE {
                self.initial_race = race;
            }
        }
        if self.initial_alignment == ROLE_RANDOM {
            let align = pick_align(
                &filter,
                self.initial_role,
                self.initial_race,
                Pick::Random,
                rng,
            );
            if align != ROLE_NONE {
                self.initial_alignment = align;
            }
        }
        if self.initial_gender == ROLE_RANDOM {
            let gend = pick_gender(
                &filter,
                self.initial_role,
                self.initial_race,
                Pick::Random,
                rng,
            );
            if gend != ROLE_NONE {
                self.initial_gender = gend;
            }
        }
        if self.initial_role != ROLE_NONE {
            if self.initial_race == ROLE_NONE {
                self.initial_race = pick_race(
                    &filter,
                    self.initial_role,
                    self.initial_gender,
                    self.initial_alignment,
                    Pick::Rigid,
                    rng,
                );
            }
            if self.initial_alignment == ROLE_NONE {
                self.initial_alignment = pick_align(
                    &filter,
                    self.initial_role,
                    self.initial_race,
                    Pick::Rigid,
                    rng,
                );
            }
            if self.initial_gender == ROLE_NONE {
                self.initial_gender = pick_gender(
                    &filter,
                    self.initial_role,
                    self.initial_race,
                    Pick::Rigid,
                    rng,
                );
            }
        }
    }
}

/// The gender of a quest leader or nemesis with `flags2`: 2 neuter,
/// 1 female, 0 male, or random if the monster type has none.
fn monster_gender(flags2: MonsterFlags2, rng: &mut GameRng) -> u8 {
    if flags2.intersects(M2_NEUTER) {
        2
    } else if flags2.intersects(M2_FEMALE) {
        1
    } else if flags2.intersects(M2_MALE) {
        0
    } else {
        u8::from(rng.below(100) < 50)
    }
}

/// The name of an alignment.
/// C: insight.c:align_str()
pub(crate) fn alignment_text(alignment: i8) -> &'static str {
    match alignment {
        -1 => "chaotic",
        0 => "neutral",
        1 => "lawful",
        -128 => "unaligned",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save can leave the hero without a name, and a port without a screen
    /// (C's shim port, the headless one) asks nobody for one.
    #[test]
    fn a_port_that_asks_nobody_leaves_the_hero_unnamed() {
        let mut game = Game::new(1, 1);
        game.hero_extras.player_name.clear();
        game.player_name_suffix();
        assert!(game.hero_extras.player_name.is_empty());
    }

    #[test]
    fn names_match_roles_races_genders_and_alignments() {
        assert_eq!(role_from_name("Arc"), 0);
        assert_eq!(role_from_name("val"), role_from_name("Valkyrie"));
        assert_eq!(role_from_name("priestess"), role_from_name("Priest"));
        assert_eq!(role_from_name("@"), ROLE_RANDOM);
        // "ran" abbreviates Ranger before it can mean random.
        assert_eq!(role_from_name("ran"), role_from_name("Ranger"));
        assert_eq!(role_from_name("random"), ROLE_RANDOM);
        assert_eq!(role_from_name("xyzzy"), ROLE_NONE);
        assert_eq!(race_from_name("elven"), race_from_name("elf"));
        assert_eq!(gender_from_name("fem"), 1);
        assert_eq!(alignment_from_name("cha"), 2);
    }

    const ARCHEOLOGIST: i32 = 0;
    const CAVE_DWELLER: i32 = 2;
    const KNIGHT: i32 = 4;
    const PRIEST: i32 = 6;
    const SAMURAI: i32 = 9;
    const TOURIST: i32 = 10;
    const VALKYRIE: i32 = 11;
    const WIZARD: i32 = 12;
    const HUMAN: i32 = 0;
    const ELF: i32 = 1;
    const DWARF: i32 = 2;
    const GNOME: i32 = 3;
    const ORC: i32 = 4;
    const MALE: i32 = 0;
    const FEMALE: i32 = 1;
    const LAWFUL: i32 = 0;
    const NEUTRAL: i32 = 1;
    const CHAOTIC: i32 = 2;

    /// C's validrole(), validrace(), validgend() and validalign() in role.c,
    /// read against the `allow` masks of C's roles[] and races[].
    #[test]
    fn valid_choices_follow_the_allow_masks() {
        assert!(valid_role(ARCHEOLOGIST));
        assert!(valid_role(WIZARD));
        assert!(!valid_role(13), "the terminator is not a role");
        assert!(!valid_role(ROLE_NONE));
        assert!(!valid_role(ROLE_RANDOM));

        for (role, race, expected) in [
            (ARCHEOLOGIST, DWARF, true),
            (ARCHEOLOGIST, ELF, false),
            (WIZARD, ORC, true),
            (KNIGHT, GNOME, false),
            (KNIGHT, 5, false),
            (KNIGHT, ROLE_NONE, false),
        ] {
            assert_eq!(valid_race(role, race), expected, "{role} {race}");
        }

        for (role, race, gender, expected) in [
            (VALKYRIE, HUMAN, MALE, false),
            (VALKYRIE, HUMAN, FEMALE, true),
            (ARCHEOLOGIST, GNOME, FEMALE, true),
            // Neuter is in genders[] but no hero's choice.
            (ARCHEOLOGIST, HUMAN, 2, false),
            (ARCHEOLOGIST, HUMAN, ROLE_NONE, false),
        ] {
            assert_eq!(
                valid_gender(role, race, gender),
                expected,
                "{role} {race} {gender}"
            );
        }

        for (role, race, alignment, expected) in [
            (ARCHEOLOGIST, DWARF, LAWFUL, true),
            (ARCHEOLOGIST, DWARF, NEUTRAL, false),
            (WIZARD, ELF, CHAOTIC, true),
            (WIZARD, ELF, NEUTRAL, false),
            (PRIEST, HUMAN, CHAOTIC, true),
            (KNIGHT, HUMAN, 3, false),
        ] {
            assert_eq!(
                valid_alignment(role, race, alignment),
                expected,
                "{role} {race} {alignment}"
            );
        }
    }

    /// C's ok_role() in role.c: a given role must pass the filter and suit
    /// each choice made; any role means some role would.
    #[test]
    fn roles_suit_the_choices_made() {
        let none = RoleFilter::default();
        let n = ROLE_NONE;
        for (role, race, gender, alignment, expected) in [
            (KNIGHT, n, n, n, true),
            (KNIGHT, ELF, n, n, false),
            (KNIGHT, n, n, CHAOTIC, false),
            (VALKYRIE, n, MALE, n, false),
            // Only the role's mask is read: priests allow elves and law.
            (ROLE_RANDOM, ELF, n, LAWFUL, true),
            (ROLE_RANDOM, ORC, n, LAWFUL, false),
        ] {
            assert_eq!(
                ok_role(&none, role, race, gender, alignment),
                expected,
                "{role} {race} {gender} {alignment}"
            );
        }

        let mut no_knights = RoleFilter::default();
        no_knights.roles[KNIGHT as usize] = true;
        assert!(!ok_role(&no_knights, KNIGHT, n, n, n));
        assert!(ok_role(&no_knights, ROLE_RANDOM, n, n, n));
        let no_roles = RoleFilter {
            roles: [true; NUM_ROLES + 1],
            ..RoleFilter::default()
        };
        assert!(!ok_role(&no_roles, ROLE_RANDOM, n, n, n));
    }

    /// C's ok_race() in role.c.
    #[test]
    fn races_suit_the_choices_made() {
        let none = RoleFilter::default();
        let n = ROLE_NONE;
        for (role, race, gender, alignment, expected) in [
            (ARCHEOLOGIST, DWARF, n, n, true),
            (ARCHEOLOGIST, ELF, n, n, false),
            (n, ELF, n, LAWFUL, false),
            (VALKYRIE, ROLE_RANDOM, FEMALE, LAWFUL, true),
            // The role's alignments are not read here.
            (VALKYRIE, ROLE_RANDOM, n, CHAOTIC, true),
            (KNIGHT, ROLE_RANDOM, n, CHAOTIC, true),
            (SAMURAI, ROLE_RANDOM, n, NEUTRAL, true),
            (SAMURAI, ELF, n, n, false),
        ] {
            assert_eq!(
                ok_race(&none, role, race, gender, alignment),
                expected,
                "{role} {race} {gender} {alignment}"
            );
        }

        let no_humans_or_dwarves = RoleFilter {
            mask: RACES[HUMAN as usize].self_mask | RACES[DWARF as usize].self_mask,
            ..RoleFilter::default()
        };
        assert!(!ok_race(&no_humans_or_dwarves, VALKYRIE, ROLE_RANDOM, n, n));
        assert!(!ok_race(&no_humans_or_dwarves, VALKYRIE, HUMAN, n, n));
        assert!(ok_race(&no_humans_or_dwarves, WIZARD, ROLE_RANDOM, n, n));
    }

    /// C's ok_gend() and ok_align() in role.c: each reads the filter, the
    /// role and the race, but not the other.
    #[test]
    fn genders_and_alignments_suit_role_and_race() {
        let none = RoleFilter::default();
        let n = ROLE_NONE;
        for (role, race, gender, expected) in [
            (VALKYRIE, n, MALE, false),
            (VALKYRIE, n, FEMALE, true),
            (VALKYRIE, n, ROLE_RANDOM, true),
            (n, n, 2, true),
        ] {
            assert_eq!(
                ok_gender(&none, role, race, gender),
                expected,
                "{role} {race} {gender}"
            );
        }
        let no_women = RoleFilter {
            mask: GENDERS[FEMALE as usize].allow,
            ..RoleFilter::default()
        };
        assert!(!ok_gender(&no_women, VALKYRIE, n, ROLE_RANDOM));
        assert!(ok_gender(&no_women, KNIGHT, n, ROLE_RANDOM));

        for (role, race, alignment, expected) in [
            (KNIGHT, n, LAWFUL, true),
            (KNIGHT, n, NEUTRAL, false),
            (n, ELF, CHAOTIC, true),
            (n, ELF, LAWFUL, false),
            (KNIGHT, n, ROLE_RANDOM, true),
            // Samurai take no dwarves, but both are lawful.
            (SAMURAI, DWARF, ROLE_RANDOM, true),
            (KNIGHT, ORC, ROLE_RANDOM, false),
        ] {
            assert_eq!(
                ok_align(&none, role, race, alignment),
                expected,
                "{role} {race} {alignment}"
            );
        }
        let no_law = RoleFilter {
            mask: ALIGNS[LAWFUL as usize].allow,
            ..RoleFilter::default()
        };
        assert!(!ok_align(&no_law, KNIGHT, n, ROLE_RANDOM));
        assert!(ok_align(&no_law, WIZARD, n, ROLE_RANDOM));
    }

    /// C's setrolefilter(), rolefilterstring(), gotrolefilter() and
    /// clearrolefilter() in role.c: a name is tried as a role, a race, a
    /// gender and an alignment in turn, and written back as `!name`.
    #[test]
    fn the_role_filter_reads_and_writes_names() {
        let mut filter = RoleFilter::default();
        assert!(!filter.is_set());
        assert_eq!(filter.describe(ASPECT_ROLE), "");
        assert!(filter.exclude("kni"));
        assert!(filter.exclude("Barbarian"));
        assert!(filter.exclude("orc"));
        assert!(filter.exclude("dwarven"));
        assert!(filter.exclude("female"));
        assert!(filter.exclude("Cha"));
        assert!(!filter.exclude("random"), "random names nothing to exclude");
        assert!(!filter.exclude("xyzzy"));
        assert!(filter.is_set());
        assert_eq!(filter.describe(ASPECT_ROLE), "!Bar !Kni");
        assert_eq!(filter.describe(ASPECT_RACE), "!dwarf !orc");
        assert_eq!(filter.describe(ASPECT_GENDER), "!female");
        assert_eq!(filter.describe(ASPECT_ALIGNMENT), "!chaotic");

        filter.clear(ASPECT_RACE);
        assert_eq!(filter.describe(ASPECT_RACE), "");
        assert_eq!(filter.describe(ASPECT_GENDER), "!female");
        filter.clear(ASPECT_GENDER);
        filter.clear(ASPECT_ALIGNMENT);
        assert_eq!(filter.mask, 0);
        assert!(filter.is_set());
        filter.clear(ASPECT_ROLE);
        assert!(!filter.is_set());

        assert!(filter.exclude("Wiz"));
        assert!(filter.exclude("law"));
        filter.clear(ASPECT_ALIGNMENT + 1);
        assert!(!filter.is_set());
    }

    /// C's align_gtitle() in pray.c and align_str() in insight.c.
    #[test]
    fn gods_and_alignments_are_named_as_c_names_them() {
        let caveman = &ROLES[CAVE_DWELLER as usize];
        let tourist = &ROLES[TOURIST as usize];
        assert_eq!(alignment_god_title(caveman, 1), "god");
        assert_eq!(alignment_god_title(caveman, 0), "goddess");
        assert_eq!(alignment_god_title(caveman, -1), "god");
        assert_eq!(alignment_god_title(tourist, 0), "goddess");
        assert_eq!(alignment_god_title(tourist, -128), "god");

        for (alignment, expected) in [
            (-1, "chaotic"),
            (0, "neutral"),
            (1, "lawful"),
            (-128, "unaligned"),
            (2, "unknown"),
            (-2, "unknown"),
        ] {
            assert_eq!(alignment_text(alignment), expected);
        }
    }
}

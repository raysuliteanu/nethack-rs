// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from attrib.c, exper.c, weapon.c, do.c,
// eat.c, hack.c, potion.c, trap.c and insight.c. The Git history records each
// change and its date.
//
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2007.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2024.
// NetHack may be freely redistributed.  See license for details.

//! The hero's attributes and intrinsics (`attrib.c`), and the experience
//! level arithmetic of `exper.c`, as far as a new game needs them.
//!
//! C: attrib.c
//! C: exper.c
//! C: weapon.c
//! C: do.c
//! C: eat.c
//! C: hack.c
//! C: potion.c
//! C: trap.c

use crate::display::Display;
use crate::dungeon::DungeonTopology;
use crate::game::Catalog;
use crate::game::Context;
use crate::game::Options;
use crate::game::{Game, Hero, HeroExtras};
use crate::object::names::grammar::plural;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::SkillKind;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// The bounds of `u.uluck`.
/// C: LUCKMIN, LUCKMAX
const LUCKMIN: i8 = -10;
const LUCKMAX: i8 = 10;

/// The six attributes.
/// C: struct attribs
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Attributes {
    /// C: a
    pub values: [i8; A_MAX],
}

/// One property of the hero.
/// C: struct prop
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Property {
    /// The slots of the objects that give it.
    /// C: extrinsic
    pub extrinsic: WornSlots,
    /// The slots of the objects that block it.
    /// C: blocked
    pub blocked: WornSlots,
    /// A timeout and the `FROM*` sources.
    /// C: intrinsic
    pub intrinsic: i64,
}

/// By `prop_types` index.
/// C: u.uprops[]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Properties(pub [Property; LAST_PROP as usize + 1]);

impl Default for Properties {
    fn default() -> Self {
        Self([Property::default(); LAST_PROP as usize + 1])
    }
}

impl std::ops::Index<u8> for Properties {
    type Output = Property;
    fn index(&self, prop: u8) -> &Property {
        &self.0[prop as usize]
    }
}

impl std::ops::IndexMut<u8> for Properties {
    fn index_mut(&mut self, prop: u8) -> &mut Property {
        &mut self.0[prop as usize]
    }
}

/// Encoded strengths 18/xx and 19 and above.
/// C macro: attrib.h:STR18()
/// C macro: attrib.h:STR19()
pub(crate) const fn exceptional_strength(x: i32) -> i32 {
    18 + x
}
pub(crate) const fn str19(x: i32) -> i32 {
    100 + x
}

/// One intrinsic that a role or race gains at an experience level.
/// C: struct innate
struct InnateIntrinsic {
    /// C: ulevel
    level: i32,
    /// The property, whose intrinsic field C points at.
    ability: u8,
    /// C: gainstr
    gain_message: &'static str,
    /// C: losestr
    lose_message: &'static str,
}

const fn innate(
    hero_level: i32,
    ability: u8,
    gain_text: &'static str,
    loss_text: &'static str,
) -> InnateIntrinsic {
    InnateIntrinsic {
        level: hero_level,
        ability,
        gain_message: gain_text,
        lose_message: loss_text,
    }
}

static ARC_ABIL: [InnateIntrinsic; 3] = [
    innate(1, SEARCHING, "", ""),
    innate(5, STEALTH, "stealthy", ""),
    innate(10, FAST, "quick", "slow"),
];
static BAR_ABIL: [InnateIntrinsic; 3] = [
    innate(1, POISON_RES, "", ""),
    innate(7, FAST, "quick", "slow"),
    innate(15, STEALTH, "stealthy", ""),
];
static CAV_ABIL: [InnateIntrinsic; 2] = [
    innate(7, FAST, "quick", "slow"),
    innate(15, WARNING, "sensitive", ""),
];
static HEA_ABIL: [InnateIntrinsic; 2] = [
    innate(1, POISON_RES, "", ""),
    innate(15, WARNING, "sensitive", ""),
];
static KNI_ABIL: [InnateIntrinsic; 1] = [innate(7, FAST, "quick", "slow")];
static MON_ABIL: [InnateIntrinsic; 11] = [
    innate(1, FAST, "", ""),
    innate(1, SLEEP_RES, "", ""),
    innate(1, SEE_INVIS, "", ""),
    innate(3, POISON_RES, "healthy", ""),
    innate(5, STEALTH, "stealthy", ""),
    innate(7, WARNING, "sensitive", ""),
    innate(9, SEARCHING, "perceptive", "unaware"),
    innate(11, FIRE_RES, "cool", "warmer"),
    innate(13, COLD_RES, "warm", "cooler"),
    innate(15, SHOCK_RES, "insulated", "conductive"),
    innate(17, TELEPORT_CONTROL, "controlled", "uncontrolled"),
];
static PRI_ABIL: [InnateIntrinsic; 2] = [
    innate(15, WARNING, "sensitive", ""),
    innate(20, FIRE_RES, "cool", "warmer"),
];
static RAN_ABIL: [InnateIntrinsic; 3] = [
    innate(1, SEARCHING, "", ""),
    innate(7, STEALTH, "stealthy", ""),
    innate(15, SEE_INVIS, "", ""),
];
static ROG_ABIL: [InnateIntrinsic; 2] = [
    innate(1, STEALTH, "", ""),
    innate(10, SEARCHING, "perceptive", ""),
];
static SAM_ABIL: [InnateIntrinsic; 2] =
    [innate(1, FAST, "", ""), innate(15, STEALTH, "stealthy", "")];
static TOU_ABIL: [InnateIntrinsic; 2] = [
    innate(10, SEARCHING, "perceptive", ""),
    innate(20, POISON_RES, "hardy", ""),
];
static VAL_ABIL: [InnateIntrinsic; 3] = [
    innate(1, COLD_RES, "", ""),
    innate(3, STEALTH, "stealthy", ""),
    innate(7, FAST, "quick", "slow"),
];
static WIZ_ABIL: [InnateIntrinsic; 2] = [
    innate(15, WARNING, "sensitive", ""),
    innate(17, TELEPORT_CONTROL, "controlled", "uncontrolled"),
];
static ELF_ABIL: [InnateIntrinsic; 2] = [
    innate(1, INFRAVISION, "", ""),
    innate(4, SLEEP_RES, "awake", "tired"),
];
static ORC_ABIL: [InnateIntrinsic; 2] = [
    innate(1, INFRAVISION, "", ""),
    innate(1, POISON_RES, "", ""),
];

/// The innate abilities of role `r`.
/// C: attrib.c:role_abil()
fn role_abilities(r: Species) -> &'static [InnateIntrinsic] {
    match r {
        PM_ARCHEOLOGIST => &ARC_ABIL,
        PM_BARBARIAN => &BAR_ABIL,
        PM_CAVE_DWELLER => &CAV_ABIL,
        PM_HEALER => &HEA_ABIL,
        PM_KNIGHT => &KNI_ABIL,
        PM_MONK => &MON_ABIL,
        PM_CLERIC => &PRI_ABIL,
        PM_RANGER => &RAN_ABIL,
        PM_ROGUE => &ROG_ABIL,
        PM_SAMURAI => &SAM_ABIL,
        PM_TOURIST => &TOU_ABIL,
        PM_VALKYRIE => &VAL_ABIL,
        PM_WIZARD => &WIZ_ABIL,
        // C walks off its table to a null entry: no abilities.
        _ => &[],
    }
}

/// Where an intrinsic comes from.
/// C: FROM_NONE and friends
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InnateSource {
    Role,
    Race,
    Intrinsic,
    Experience,
    Lycanthropy,
    Form,
}

/// What drains the hero's levels when the player asks for it.
pub(crate) const LEVEL_CHANGE: &str = "#levelchange";

impl Game {
    /// What makes the hero have intrinsic property `p`.
    /// C: attrib.c:is_innate()
    /// C: attrib.c:innately()
    fn innate_source(&self, p: u8) -> Option<InnateSource> {
        // innately() would report FROM_FORM for this; caller wants specificity.
        if p == DRAIN_RES && self.hero.lycanthropy >= Species(0) {
            return Some(InnateSource::Lycanthropy);
        }
        if p == FAST && self.hero.very_fast() {
            return None; // Can't become very fast innately.
        }
        match self.hero.role_gives(&self.hero_extras, p) {
            Some(1) => return Some(InnateSource::Role),
            Some(_) => return Some(InnateSource::Experience),
            None => {}
        }
        let property = self.hero.properties[p];
        if self.hero.race_gives(&self.hero_extras, p) {
            Some(InnateSource::Race)
        } else if property.intrinsic & FROMOUTSIDE != 0 {
            Some(InnateSource::Intrinsic)
        } else if property.intrinsic & FROMFORM != 0 {
            Some(InnateSource::Form)
        } else if p == JUMPING
            && self.hero_extras.role.species == PM_KNIGHT
            && property.extrinsic.is_empty()
        {
            // Knights can jump, but not while wearing jumping boots.
            Some(InnateSource::Role)
        } else if p == BLINDED
            && !self
                .creature_type(crate::monster::traits::Creature::Hero)
                .has_eyes()
        {
            Some(InnateSource::Form)
        } else {
            None
        }
    }

    /// In wizard mode, why the hero has property `p`: " because of ..." or the
    /// like.
    /// C: attrib.c:from_what()
    pub(crate) fn source_of_property(&mut self, p: u8) -> String {
        if !self.options.wizard_mode {
            return String::new();
        }
        let property = self.hero.properties[p];
        if (p == BLINDED && self.hero.roleplay.blind) || (p == DEAF && self.hero.roleplay.deaf) {
            return " from birth".to_owned();
        }
        if let Some(source) = self.innate_source(p) {
            // Innately dominates, then learned, then from lycanthropy.
            return match source {
                InnateSource::Role | InnateSource::Race => " innately",
                InnateSource::Intrinsic => " intrinsically",
                InnateSource::Experience => " because of your experience",
                InnateSource::Lycanthropy => " due to your lycanthropy",
                InnateSource::Form => " from your creature form",
            }
            .to_owned();
        }
        let because = if p == FAST && self.hero.very_fast() {
            let boots = self.hero_extras.worn.boots.filter(|&boots| {
                let o = self.objects.get(boots);
                property.extrinsic.contains(W_ARMF)
                    && o.description_known
                    && self.catalog.object_types.types[o.kind.index()].name_known
            });
            if property.intrinsic & TIMEOUT != 0 {
                "a potion or spell".to_owned()
            } else if let Some(boots) = boots {
                self.your_simple_name(boots) // Speed boots.
            } else if !property.extrinsic.is_empty() {
                "worn equipment".to_owned()
            } else {
                "something".to_owned()
            }
        } else if let Some(object) = self.object_giving_property(p) {
            if self.objects.get(object).artifact != 0 {
                self.bare_artifact_name(object)
            } else {
                self.your_simple_name(object)
            }
        } else if let Some(blindfold) = self
            .hero_extras
            .worn
            .blindfold
            .filter(|&b| p == BLINDED && self.objects.get(b).kind != LENSES)
            .filter(|_| property.intrinsic == 0)
        {
            self.your_simple_name(blindfold)
        } else if p == BLINDED
            && self.hero.creamed != 0
            && property.intrinsic == i64::from(self.hero.creamed)
            && property.extrinsic.is_empty()
        {
            // C forgets the space before it (UB-056, bug-compatible with C).
            let face = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::FACE);
            return format!("due to goop covering your {face}");
        } else {
            return String::new();
        };
        // Remove some verbosity and/or redundancy.
        let mut text = format!(" because of {because}");
        if let Some(at) = text.find(" pair of ") {
            // C copies over itself, from the start of the string.
            text = text[at + " pair of ".len()..].to_owned();
            text = format!("{}{text}", &format!(" because of {because}")[..=at]);
        } else if p == STRANGLED
            && let Some(at) = text.find(" of strangulation")
        {
            text.truncate(at);
        }
        text
    }

    /// In wizard mode, what blocks property `p`.
    /// C: attrib.c:from_what(), for a negative index
    pub(crate) fn blocker_of_property(&mut self, p: u8) -> String {
        if !self.options.wizard_mode {
            return String::new();
        }
        let blocked = self.hero.properties[p].blocked;
        let because = match p {
            BLINDED => {
                // Wearing the Eyes of the Overworld overrides blindness.
                let eyes = self.hero_extras.worn.blindfold.filter(|&eyes| {
                    !blocked.is_empty()
                        && ArtifactNumber(i16::from(self.objects.get(eyes).artifact))
                            == ART_EYES_OF_THE_OVERWORLD
                });
                eyes.map(|eyes| self.bare_artifact_name(eyes))
            }
            // Mummy wrapping.
            INVIS if blocked.contains(W_ARMC) => self
                .hero_extras
                .worn
                .cloak
                .map(|cloak| self.your_simple_name(cloak)),
            // Cornuthaum.
            CLAIRVOYANT if blocked.contains(W_ARMH) => self
                .hero_extras
                .worn
                .helmet
                .map(|helmet| self.your_simple_name(helmet)),
            _ => None,
        };
        because.map_or(String::new(), |because| format!(" because of {because}"))
    }

    /// C macro: attrib.h:ATTRMAX()
    pub(crate) fn attribute_maximum(&self, attribute: usize) -> i32 {
        if attribute == A_STR && self.hero.is_polymorphed() {
            return self.form_maximum_strength();
        }
        i32::from(self.hero_extras.race.attribute_max[attribute])
    }

    /// The current value of attribute `attribute`, with bonuses, temporary
    /// changes and the items that override it.
    /// C: attrib.c:acurr()
    pub fn current_attribute(&self, attribute: usize) -> i8 {
        let h = &self.hero;
        let tmp = i32::from(h.attribute_bonus.values[attribute])
            + i32::from(h.attribute_temporary.values[attribute])
            + i32::from(h.attributes.values[attribute]);
        let worn_type =
            |slot: Option<crate::game::ObjectId>| slot.map(|o| self.objects.get(o).kind);
        let mut result = 0;
        if attribute == A_STR {
            result = if tmp >= str19(25)
                || worn_type(self.hero_extras.worn.gloves) == Some(GAUNTLETS_OF_POWER)
            {
                str19(25)
            } else {
                tmp.max(3)
            };
        } else if attribute == A_CHA {
            if tmp < 18
                && (self.catalog.monster_types[h.current_species.index()].symbol == S_NYMPH
                    || h.current_species == PM_AMOROUS_DEMON)
            {
                result = 18;
            }
        } else if attribute == A_CON {
            if self.hero_extras.worn.weapon.is_some_and(|o| {
                ArtifactNumber(i16::from(self.objects.get(o).artifact)) == ART_OGRESMASHER
            }) {
                result = 25;
            }
        } else if (attribute == A_INT || attribute == A_WIS)
            && worn_type(self.hero_extras.worn.helmet) == Some(DUNCE_CAP)
        {
            result = 6;
        }
        if result == 0 {
            result = tmp.clamp(3, 25);
        }
        result as i8
    }

    /// Strength on the 3..25 scale.
    /// C: attrib.c:acurrstr()
    pub fn condensed_strength(&self) -> i8 {
        let str = i32::from(self.current_attribute(A_STR));
        let result = if str <= exceptional_strength(0) {
            str.max(3)
        } else if str <= str19(21) {
            19 + str / 50
        } else {
            str.min(125) - 100
        };
        result as i8
    }

    /// Changes attribute `attribute` by `increase`, keeping it within the race's
    /// limits; true if its current value changed. `message_flag` positive means
    /// no message, zero a message, negative a message only on a change.
    /// C: attrib.c:adjattrib()
    pub fn adjust_attribute(&mut self, attribute: usize, increase: i32, message_flag: i32) -> bool {
        const PLUSATTR: [&str; A_MAX] =
            ["strong", "smart", "wise", "agile", "tough", "charismatic"];
        const MINUSATTR: [&str; A_MAX] = [
            "weak",
            "stupid",
            "foolish",
            "clumsy",
            "fragile",
            "repulsive",
        ];
        const ATTRNAME: [&str; A_MAX] = [
            "strength",
            "intelligence",
            "wisdom",
            "dexterity",
            "constitution",
            "charisma",
        ];
        if !self.hero.properties[FIXED_ABIL].extrinsic.is_empty() || increase == 0 {
            return false;
        }
        if (attribute == A_INT || attribute == A_WIS)
            && self
                .hero_extras
                .worn
                .helmet
                .is_some_and(|o| self.objects.get(o).kind == DUNCE_CAP)
        {
            if message_flag == 0 {
                self.your("cap constricts briefly, then relaxes again.");
            }
            return false;
        }
        let old_value = self.current_attribute(attribute);
        let old_base_value = self.hero.attributes.values[attribute];
        let old_max = self.hero.attribute_max.values[attribute];
        let base = i32::from(self.hero.attributes.values[attribute]) + increase;
        self.hero.attributes.values[attribute] = base as i8;
        let (attribute_text, currently) = if increase > 0 {
            (
                PLUSATTR[attribute],
                self.hero.attribute_bonus.values[attribute] < 0,
            )
        } else {
            (
                MINUSATTR[attribute],
                self.hero.attribute_bonus.values[attribute] > 0,
            )
        };
        if increase > 0 {
            if base > i32::from(self.hero.attribute_max.values[attribute]) {
                self.hero.attribute_max.values[attribute] = base as i8;
                if base > self.attribute_maximum(attribute) {
                    let max = self.attribute_maximum(attribute) as i8;
                    self.hero.attributes.values[attribute] = max;
                    self.hero.attribute_max.values[attribute] = max;
                }
            }
        } else if base < self.hero_extras.attribute_minimum(attribute) {
            let decrease = self
                .rng
                .below(self.hero_extras.attribute_minimum(attribute) - base + 1);
            self.hero.attributes.values[attribute] =
                self.hero_extras.attribute_minimum(attribute) as i8;
            let new_maximum = (i32::from(self.hero.attribute_max.values[attribute]) - decrease)
                .max(self.hero_extras.attribute_minimum(attribute));
            self.hero.attribute_max.values[attribute] = new_maximum as i8;
        }
        if self.current_attribute(attribute) == old_value {
            if message_flag == 0 && self.flags.verbose {
                if self.hero.attributes.values[attribute] == old_base_value
                    && self.hero.attribute_max.values[attribute] == old_max
                {
                    self.print_message(&format!(
                        "You're {} as {attribute_text} as you can get.",
                        if currently { "currently" } else { "already" }
                    ));
                } else {
                    // The base changed, or the base is at the minimum and
                    // the maximum dropped.
                    self.your(&format!(
                        "innate {} has {}.",
                        ATTRNAME[attribute],
                        if increase > 0 { "improved" } else { "declined" }
                    ));
                }
            }
            return false;
        }
        // A change also resets the exercise.
        self.hero.attribute_exercise.values[attribute] = 0;
        self.display.state.update_status = true;
        if message_flag <= 0 {
            self.you_feel(&format!(
                "{}{attribute_text}!",
                if !(-1..=1).contains(&increase) {
                    "very "
                } else {
                    ""
                }
            ));
        }
        if self.program.state.in_move_loop && (attribute == A_STR || attribute == A_CON) {
            self.encumbrance_message();
        }
        true
    }

    /// Adds (or with `addition` false, takes away) `points` points one at a
    /// time to attributes drawn from the role's distribution; returns what
    /// is left after 100 draws in a row found no room.
    /// C: attrib.c:init_attr_role_redist()
    fn redistribute_role_attributes(&mut self, mut points: i32, addition: bool) -> i32 {
        let mut tries = 0;
        let sign = if addition { 1 } else { -1 };
        while (if addition { points > 0 } else { points < 0 }) && tries < 100 {
            let i = self.hero_extras.random_attribute(&mut self.rng);
            if i >= A_MAX
                || (if addition {
                    i32::from(self.hero.attributes.values[i]) >= self.attribute_maximum(i)
                } else {
                    i32::from(self.hero.attributes.values[i])
                        <= self.hero_extras.attribute_minimum(i)
                })
            {
                tries += 1;
                continue;
            }
            tries = 0;
            self.hero.attributes.values[i] += sign as i8;
            self.hero.attribute_max.values[i] += sign as i8;
            points -= sign;
        }
        points
    }

    /// Sets the attributes to the role's base values, then spreads the
    /// rest of `points` points.
    /// C: attrib.c:init_attr()
    pub fn init_attributes(&mut self, mut points: i32) {
        for i in 0..A_MAX {
            let base = self.hero_extras.role.attribute_base[i];
            self.hero.attributes.values[i] = base as i8;
            self.hero.attribute_max.values[i] = base as i8;
            self.hero.attribute_temporary.values[i] = 0;
            self.hero.attribute_timeouts.values[i] = 0;
            points -= i32::from(base);
        }
        points = self.redistribute_role_attributes(points, true);
        self.redistribute_role_attributes(points, false);
    }

    /// Varies each attribute a little, one time in twenty.
    /// C: attrib.c:vary_init_attr()
    pub fn vary_initial_attributes(&mut self) {
        for i in 0..A_MAX {
            if self.rng.below(20) == 0 {
                let adjustment = self.rng.below(7) - 2;
                self.adjust_attribute(i, adjustment, 1);
                if self.hero.attributes.values[i] < self.hero.attribute_max.values[i] {
                    self.hero.attribute_max.values[i] = self.hero.attributes.values[i];
                }
            }
        }
    }

    /// Gives or takes away the role's and race's innate intrinsics for a
    /// change of experience level from `old_level` to `new_level`.
    /// C: attrib.c:adjabil()
    pub fn adjust_abilities(&mut self, old_level: i32, new_level: i32) {
        // C has no race list for dwarves and gnomes here (their infravision
        // comes from their monster form).
        let race_intrinsics: &[InnateIntrinsic] = match self.hero_extras.race.species {
            PM_ELF => &ELF_ABIL,
            PM_ORC => &ORC_ABIL,
            _ => &[],
        };
        let lists = [
            (role_abilities(self.hero_extras.role.species), FROMEXPER),
            (race_intrinsics, FROMRACE),
        ];
        for (list, mask) in lists {
            for intrinsic in list {
                let prop = &mut self.hero.properties[intrinsic.ability];
                let previous_ability = prop.intrinsic;
                if old_level < intrinsic.level && new_level >= intrinsic.level {
                    if intrinsic.level == 1 {
                        prop.intrinsic |= mask | FROMOUTSIDE;
                    } else {
                        prop.intrinsic |= mask;
                    }
                    if prop.intrinsic & INTRINSIC & !mask == 0 && !intrinsic.gain_message.is_empty()
                    {
                        self.you_feel(&format!("{}!", intrinsic.gain_message));
                    }
                } else if old_level >= intrinsic.level && new_level < intrinsic.level {
                    prop.intrinsic &= !mask;
                    if prop.intrinsic & INTRINSIC == 0 {
                        if !intrinsic.lose_message.is_empty() {
                            self.you_feel(&format!("{}!", intrinsic.lose_message));
                        } else if !intrinsic.gain_message.is_empty() {
                            self.you_feel(&format!("less {}!", intrinsic.gain_message));
                        }
                    }
                }
                if previous_ability != self.hero.properties[intrinsic.ability].intrinsic {
                    self.post_adjust_abilities(intrinsic.ability);
                }
            }
        }
        if old_level > 0 {
            if new_level > old_level {
                self.add_weapon_skill(new_level - old_level);
            } else {
                self.hero.lose_weapon_skill(old_level - new_level);
            }
        }
    }

    /// C: attrib.c:postadjabil()
    fn post_adjust_abilities(&mut self, ability: u8) {
        if self.hero.experience_level == 0 {
            return;
        }
        if ability == WARNING || ability == SEE_INVIS {
            self.see_monsters();
        }
    }

    /// The hit points the hero starts with (at level 0) or gains with a
    /// new level. A new hero also gets the starting alignment here.
    /// C: attrib.c:newhp()
    pub fn new_hit_points(&mut self) -> i32 {
        let (role, race) = (
            self.hero_extras.role.hit_point_advance,
            self.hero_extras.race.hit_point_advance,
        );
        let mut hit_points;
        if self.hero.experience_level == 0 {
            hit_points = i32::from(role.initial_fixed) + i32::from(race.initial_fixed);
            if role.initial_random > 0 {
                hit_points += self.rng.roll(role.initial_random.into());
            }
            if race.initial_random > 0 {
                hit_points += self.rng.roll(race.initial_random.into());
            }
            if self.clock.moves == 0 {
                self.hero.alignment.kind =
                    nethack_data::tables::ALIGNS[self.flags.initial_alignment as usize].value;
                self.hero.alignment.record = self.hero_extras.role.initial_alignment_record.into();
            }
        } else {
            if self.hero.experience_level < i32::from(self.hero_extras.role.cutoff_level) {
                hit_points = i32::from(role.low_fixed) + i32::from(race.low_fixed);
                if role.low_random > 0 {
                    hit_points += self.rng.roll(role.low_random.into());
                }
                if race.low_random > 0 {
                    hit_points += self.rng.roll(race.low_random.into());
                }
            } else {
                hit_points = i32::from(role.high_fixed) + i32::from(race.high_fixed);
                if role.high_random > 0 {
                    hit_points += self.rng.roll(role.high_random.into());
                }
                if race.high_random > 0 {
                    hit_points += self.rng.roll(race.high_random.into());
                }
            }
            hit_points += match self.current_attribute(A_CON) {
                ..=3 => -2,
                4..=6 => -1,
                7..=14 => 0,
                15..=16 => 1,
                17 => 2,
                18 => 3,
                _ => 4,
            };
        }
        if hit_points <= 0 {
            hit_points = 1;
        }
        let hero_level = self.hero.experience_level as usize;
        if hero_level < MAXULEV {
            self.hero.hit_point_increases[hero_level] = hit_points as i16;
        } else {
            let limit = (5 - self.hero.max_hit_points / 300).max(1);
            hit_points = hit_points.min(limit);
        }
        hit_points
    }

    /// The energy the hero starts with (at level 0) or gains with a new
    /// level.
    /// C: exper.c:newpw()
    pub fn new_energy(&mut self) -> i32 {
        let (role, race) = (
            self.hero_extras.role.energy_advance,
            self.hero_extras.race.energy_advance,
        );
        let mut energy;
        if self.hero.experience_level == 0 {
            energy = i32::from(role.initial_fixed) + i32::from(race.initial_fixed);
            if role.initial_random > 0 {
                energy += self.rng.roll(role.initial_random.into());
            }
            if race.initial_random > 0 {
                energy += self.rng.roll(race.initial_random.into());
            }
        } else {
            let (random_part, fix) =
                if self.hero.experience_level < i32::from(self.hero_extras.role.cutoff_level) {
                    (
                        role.low_random + race.low_random,
                        role.low_fixed + race.low_fixed,
                    )
                } else {
                    (
                        role.high_random + race.high_random,
                        role.high_fixed + race.high_fixed,
                    )
                };
            let random_energy =
                i32::from(self.current_attribute(A_WIS)) / 2 + i32::from(random_part);
            let rolled = self.rng.range(random_energy, fix.into());
            energy = self.hero_extras.energy_modifier(rolled);
        }
        if energy <= 0 {
            energy = 1;
        }
        let hero_level = self.hero.experience_level as usize;
        if hero_level < MAXULEV {
            self.hero.energy_increases[hero_level] = energy as i16;
        } else {
            // C computes the limit in a char.
            let limit = ((4 - self.hero.max_energy / 200) as i8).max(1);
            energy = energy.min(limit.into());
        }
        energy
    }
}

impl Hero {
    /// The innate ability for property `p` that the hero has from their role
    /// (its level).
    /// C: attrib.c:check_innate_abil()
    fn role_gives(&self, hero_extras: &HeroExtras, p: u8) -> Option<i32> {
        role_abilities(hero_extras.role.species)
            .iter()
            .find(|a| a.ability == p && self.experience_level >= a.level)
            .map(|a| a.level)
    }

    /// Whether the hero has property `p` from their race.
    /// C: attrib.c:check_innate_abil()
    fn race_gives(&self, hero_extras: &HeroExtras, p: u8) -> bool {
        let abilities: &[InnateIntrinsic] = match hero_extras.race.species {
            PM_ELF => &ELF_ABIL,
            PM_ORC => &ORC_ABIL,
            PM_DWARF | PM_GNOME => return p == INFRAVISION,
            _ => &[],
        };
        abilities
            .iter()
            .any(|a| a.ability == p && self.experience_level >= a.level)
    }
}

impl HeroExtras {
    /// C macro: attrib.h:ATTRMIN()
    pub(crate) fn attribute_minimum(&self, attribute: usize) -> i32 {
        i32::from(self.race.attribute_min[attribute])
    }

    /// Scales an energy gain by role.
    /// C: exper.c:enermod()
    fn energy_modifier(&self, energy: i32) -> i32 {
        match self.role.species {
            PM_CLERIC | PM_WIZARD => 2 * energy,
            PM_HEALER | PM_KNIGHT => (3 * energy) / 2,
            PM_BARBARIAN | PM_VALKYRIE => (3 * energy) / 4,
            _ => energy,
        }
    }

    /// An attribute index drawn from the role's attribute distribution, or
    /// `A_MAX` if the distribution's total is under 100.
    /// C: attrib.c:rnd_attr()
    fn random_attribute(&self, rng: &mut GameRng) -> usize {
        let mut x = rng.below(100);
        let mut i = 0;
        while i < A_MAX {
            x -= i32::from(self.role.attribute_distribution[i]);
            if x < 0 {
                break;
            }
            i += 1;
        }
        i
    }
}

/// The experience points needed for level `lev + 1`.
/// C: exper.c:newuexp()
pub(crate) fn experience_for_level(level: i32) -> i64 {
    if level < 1 {
        0
    } else if level < 10 {
        10 * (1 << level)
    } else if level < 20 {
        10_000 * (1 << (level - 10))
    } else {
        10_000_000 * i64::from(level - 19)
    }
}

/// The hero's properties (`youprop.h`), as far as the move loop reads them.
impl Game {
    /// C macro: youprop.h:Swimming
    pub(crate) fn swimming(&self) -> bool {
        self.hero.has_property(SWIMMING)
            || self.hero.steed.is_some_and(|s| {
                self.catalog.monster_types[self.monsters.get(s).species.index()].is_swimmer()
            })
    }
}

impl Hero {
    /// C macro: youprop.h:Amphibious
    pub(crate) fn amphibious(&self, catalog: &Catalog) -> bool {
        self.has_property(MAGICAL_BREATHING)
            || catalog.monster_types[self.current_species.index()].amphibious()
    }

    /// C macro: youprop.h:Breathless
    pub(crate) fn breathless(&self, catalog: &Catalog) -> bool {
        self.has_property(MAGICAL_BREATHING)
            || catalog.monster_types[self.current_species.index()].breathless()
    }

    /// C macro: youprop.h:Wwalking
    pub(crate) fn water_walking(&self, topology: &DungeonTopology) -> bool {
        self.has_property(WWALKING) && !topology.is_named(self.level, "water")
    }

    /// Speed from anything but an intrinsic.
    /// C macro: youprop.h:Very_fast
    pub(crate) fn very_fast(&self) -> bool {
        let prop = self.properties[FAST];
        prop.intrinsic & !INTRINSIC != 0 || !prop.extrinsic.is_empty()
    }

    /// C macro: youprop.h:Stealth
    pub(crate) fn stealth(&self) -> bool {
        self.has_property(STEALTH) && self.properties[STEALTH].blocked.is_empty()
    }

    /// C macro: youprop.h:Teleportation
    pub(crate) fn teleportation(&self) -> bool {
        self.has_property(TELEPORT)
    }

    /// C macro: youprop.h:Polymorph
    pub(crate) fn polymorph(&self) -> bool {
        self.has_property(POLYMORPH)
    }

    /// C macro: youprop.h:Unchanging
    pub(crate) fn unchanging(&self) -> bool {
        self.has_property(UNCHANGING)
    }

    /// C macro: youprop.h:Regeneration
    fn regeneration(&self) -> bool {
        self.has_property(REGENERATION)
    }

    /// C macro: youprop.h:Energy_regeneration
    pub(crate) fn energy_regeneration(&self) -> bool {
        self.has_property(ENERGY_REGENERATION)
    }

    /// C macro: allmain.c:U_CAN_REGEN()
    pub(crate) fn can_regenerate(&self) -> bool {
        self.regeneration() || (self.sleepy() && self.fell_asleep_at != 0)
    }

    /// C macro: youprop.h:Warning
    pub(crate) fn warning(&self) -> bool {
        self.has_property(WARNING)
    }

    /// C macro: youprop.h:Fumbling
    pub(crate) fn fumbling(&self) -> bool {
        self.has_property(FUMBLING)
    }

    /// C macro: youprop.h:Passes_walls
    pub(crate) fn passes_walls(&self) -> bool {
        self.has_property(PASSES_WALLS)
    }

    /// C macro: youprop.h:Hunger
    pub(crate) fn hunger(&self) -> bool {
        self.has_property(HUNGER)
    }

    /// C macro: youprop.h:Slow_digestion
    pub(crate) fn slow_digestion(&self) -> bool {
        self.has_property(SLOW_DIGESTION)
    }

    /// C macro: youprop.h:Cold_resistance
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn cold_resistance(&self) -> bool {
        self.has_property(COLD_RES)
    }

    /// Random experience points for the hero's level; `gaining` if from a
    /// potion.
    /// C: exper.c:rndexp()
    pub(crate) fn random_experience(&self, rng: &mut GameRng, gaining: bool) -> i64 {
        let hero_level = self.experience_level;
        let min_experience = if hero_level == 1 {
            0
        } else {
            experience_for_level(hero_level - 1)
        };
        let mut difference = experience_for_level(hero_level) - min_experience;
        let mut factor = 1;
        /// C: LARGEST_INT
        const LARGEST_INT: i64 = 32767;
        while difference >= LARGEST_INT {
            difference /= 2;
            factor *= 2;
        }
        let mut result = min_experience + factor * i64::from(rng.below(difference as i32));
        if hero_level as usize == MAXULEV && gaining {
            result = (result + self.experience - min_experience).max(self.experience);
        }
        result
    }
}

/// How much exercise or abuse adds up before it counts.
/// C: AVAL
const AVAL: i32 = 50;

/// The timeout bits of an intrinsic.
/// C: TIMEOUT
pub(crate) const TIMEOUT: i64 = 0x00ff_ffff;

/// What exercising and abusing each attribute is called.
/// C: exertext[][]
const EXERTEXT: [[&str; 2]; A_MAX] = [
    ["exercising diligently", "exercising properly"],
    ["", ""],
    ["very observant", "paying attention"],
    ["working on your reflexes", "working on reflexes lately"],
    ["leading a healthy life-style", "watching your health"],
    ["", ""],
];

impl Game {
    /// Exercises (`inc_or_dec` true) or abuses attribute `i`.
    /// C: attrib.c:exercise()
    pub(crate) fn exercise(&mut self, i: usize, inc_or_dec: bool) {
        if i == A_INT || i == A_CHA {
            return;
        }
        // No physical exercise while polymorphed; the body's temporary.
        if self.hero.is_polymorphed() && i != A_WIS {
            return;
        }
        if i32::from(self.hero.attribute_exercise.values[i]).abs() < AVAL {
            // Gain is harder at higher values; loss is even (50%).
            let delta = if inc_or_dec {
                i32::from(self.rng.below(19) > i32::from(self.current_attribute(i)))
            } else {
                -self.rng.below(2)
            };
            self.hero.attribute_exercise.values[i] =
                (i32::from(self.hero.attribute_exercise.values[i]) + delta) as i8;
        }
        if self.clock.moves > 0 && (i == A_STR || i == A_CON) {
            self.encumbrance_message();
        }
    }

    /// The exercise and abuse that hunger, the load and the hero's state
    /// add up over time.
    /// C: attrib.c:exerper()
    fn periodic_exercise(&mut self) {
        if self.clock.moves % 10 == 0 {
            // Hunger checks.
            let h = self.hero.nutrition;
            let hunger_state = if h > 1000 {
                SATIATED
            } else if h > 150 {
                NOT_HUNGRY
            } else if h > 50 {
                HUNGRY
            } else if h > 0 {
                WEAK
            } else {
                FAINTING
            };
            let monk = self.hero_extras.role.species == PM_MONK;
            match hunger_state {
                SATIATED => {
                    self.exercise(A_DEX, false);
                    if monk {
                        self.exercise(A_WIS, false);
                    }
                }
                NOT_HUNGRY => self.exercise(A_CON, true),
                WEAK => {
                    self.exercise(A_STR, false);
                    if monk {
                        // Fasting.
                        self.exercise(A_WIS, true);
                    }
                }
                FAINTING | FAINTED => self.exercise(A_CON, false),
                _ => {}
            }
            // Encumbrance checks.
            match self.near_capacity() {
                crate::hero::movement::MOD_ENCUMBER => self.exercise(A_STR, true),
                crate::hero::movement::HVY_ENCUMBER => {
                    self.exercise(A_STR, true);
                    self.exercise(A_DEX, false);
                }
                crate::hero::movement::EXT_ENCUMBER => {
                    self.exercise(A_DEX, false);
                    self.exercise(A_CON, false);
                }
                _ => {}
            }
        }
        // Status checks.
        if self.clock.moves % 5 == 0 {
            if self.hero.properties[CLAIRVOYANT].intrinsic & (INTRINSIC | TIMEOUT) != 0
                && !self.hero.clairvoyance_blocked()
            {
                self.exercise(A_WIS, true);
            }
            if self.hero.properties[REGENERATION].intrinsic != 0 {
                self.exercise(A_STR, true);
            }
            if self.hero.properties[SICK].intrinsic != 0
                || self.hero.properties[VOMITING].intrinsic != 0
            {
                self.exercise(A_CON, false);
            }
            if self.hero.confusion() || self.hero.hallucination() {
                self.exercise(A_WIS, false);
            }
            let wounded_legs = self.hero.has_property(WOUNDED_LEGS);
            if (wounded_legs && self.hero.steed.is_none())
                || self.hero.fumbling()
                || self.hero.stunned()
            {
                self.exercise(A_DEX, false);
            }
        }
    }

    /// Adds up exercise, and now and then turns it into a gain or loss.
    /// C: attrib.c:exerchk()
    pub(crate) fn check_exercise(&mut self) {
        self.periodic_exercise();
        if self.clock.moves >= self.context.action.next_attribute_check
            && self.context.multi_turn == 0
        {
            for i in 0..A_MAX {
                let mut exercised = i32::from(self.hero.attribute_exercise.values[i]);
                // Nothing to do without exercise or abuse.
                if exercised == 0 {
                    continue;
                }
                let change = exercised.signum();
                let low_limit = self.hero_extras.attribute_minimum(i);
                let high_limit = self.attribute_maximum(i).min(18);
                let base = i32::from(self.hero.attributes.values[i]);
                let skip = (if exercised < 0 { base <= low_limit } else { base >= high_limit })
                    // No exercise but Wisdom while polymorphed.
                    || (self.hero.is_polymorphed() && i != A_WIS)
                    // Not always a gain.
                    || self.rng.below(AVAL)
                        > if i != A_WIS {
                            exercised.abs() * 2 / 3
                        } else {
                            exercised.abs()
                        };
                if !skip && self.adjust_attribute(i, change, -1) {
                    // An attribute changed: zero the accumulation.
                    exercised = 0;
                    self.hero.attribute_exercise.values[i] = 0;
                    self.you(&format!(
                        "{} {}.",
                        if change > 0 {
                            "must have been"
                        } else {
                            "haven't been"
                        },
                        EXERTEXT[i][usize::from(change <= 0)]
                    ));
                }
                // Not AEXE(i) /= 2, which rounds by platform for
                // negative values.
                self.hero.attribute_exercise.values[i] = ((exercised.abs() / 2) * change) as i8;
            }
            self.context.action.next_attribute_check += i64::from(self.rng.range(200, 800));
        }
    }
}

impl Game {
    /// Adds `experience` experience points and `score` more score.
    /// C: exper.c:more_experienced()
    pub(crate) fn more_experienced(&mut self, experience: i32, score: i32) {
        let old_experience = self.hero.experience;
        let old_score = self.hero.score_experience;
        let score_increase = 4 * i64::from(experience) + i64::from(score);
        // Cap experience and score on wraparound.
        let new_experience = old_experience
            .checked_add(i64::from(experience))
            .unwrap_or(i64::MAX);
        let new_score = old_score.checked_add(score_increase).unwrap_or(i64::MAX);
        if new_experience != old_experience {
            self.hero.experience = new_experience;
            if self.flags.showexp {
                self.display.state.update_status = true;
            }
            // A percentage highlight rule may depend on the points.
            if !self.display.state.update_status && self.experience_percent_changing() {
                self.display.state.update_status = true;
            }
        }
        if new_score != old_score {
            self.hero.score_experience = new_score;
        }
        let threshold = if self.hero_extras.role.species == PM_WIZARD {
            1000
        } else {
            2000
        };
        if self.hero.score_experience >= threshold {
            self.flags.beginner = false;
        }
    }

    /// The hero gains a level; `increase` if by experience.
    /// C: exper.c:pluslvl()
    /// C: insight.c:achieve_rank()
    /// C: insight.c:count_achievements()
    pub fn gain_experience_level(&mut self, increase: bool) {
        if !increase {
            self.you_feel("more experienced.");
        }
        // Increase hit points (when polymorphed, do monster form first in
        // order to retain normal human/whatever increase for later).
        if self.hero.is_polymorphed() {
            let more = self.monster_level_hit_points(crate::monster::traits::Creature::Hero);
            self.hero.polymorph_hit_points += more;
            // Acts on the form's most hit points while polymorphed.
            self.hero
                .set_max_hit_points(&mut self.display, self.hero.polymorph_max_hit_points + more);
        }
        let hit_point_increase = self.new_hit_points();
        self.hero.hit_points += hit_point_increase;
        self.hero.set_own_max_hit_points(
            &mut self.display,
            self.hero.max_hit_points + hit_point_increase,
        );
        let energy_increase = self.new_energy();
        self.hero.max_energy += energy_increase;
        self.hero.peak_energy = self.hero.peak_energy.max(self.hero.max_energy);
        self.hero.energy += energy_increase;
        if (self.hero.experience_level as usize) < MAXULEV {
            let old_rank = crate::interface::status_line::level_to_rank(self.hero.experience_level);
            if increase {
                let tmp = experience_for_level(self.hero.experience_level + 1);
                self.hero.experience = self.hero.experience.min(tmp - 1);
            } else {
                self.hero.experience = experience_for_level(self.hero.experience_level);
            }
            self.hero.experience_level += 1;
            let hero_level = self.hero.experience_level;
            let back = if self.hero.max_experience_level < hero_level {
                ""
            } else {
                "back "
            };
            self.print_message(&format!("Welcome {back}to experience level {hero_level}."));
            self.hero.max_experience_level = self.hero.max_experience_level.max(hero_level);
            self.adjust_abilities(hero_level - 1, hero_level);
            let count = |g: &Self| g.hero.achievements.iter().filter(|&&a| a != 0).count();
            let achievements = count(self);
            let new_rank = crate::interface::status_line::level_to_rank(hero_level);
            if new_rank > old_rank {
                use crate::command::chronicle::FIRST_RANK;
                let achievement = new_rank as i8 - 1 + FIRST_RANK;
                self.record_achievement(if self.flags.female {
                    -achievement
                } else {
                    achievement
                });
            }
            // A new rank achievement logs its own message.
            if count(self) == achievements {
                let again = hero_level <= self.hero.peak_experience_level;
                let re = if again { "re" } else { "" };
                let text = format!("{re}gained experience level {hero_level}");
                self.live_log(crate::command::chronicle::LOG_MINOR_ACHIEVEMENT, &text);
            }
            self.hero.peak_experience_level = self.hero.peak_experience_level.max(hero_level);
        }
        self.display.state.update_status = true;
    }

    /// The hero loses a level; at level 1 that is death by `drainer`, or
    /// just no experience.
    /// C: exper.c:losexp()
    pub(crate) fn lose_experience_level(&mut self, drainer: Option<&str>) {
        // An explicit wizard mode request overrides resistance, and never kills.
        let drainer = if drainer == Some(LEVEL_CHANGE) {
            None
        } else if self.resists_level_drain(crate::monster::traits::Creature::Hero) {
            return;
        } else {
            drainer
        };
        if self.hero.experience_level > 1 || drainer.is_some() {
            let farewell = match self.hero_extras.role.species {
                PM_KNIGHT => "Fare thee well",
                PM_SAMURAI => "Sayonara",
                PM_TOURIST => "Aloha",
                PM_VALKYRIE => "Farvel",
                _ => "Goodbye",
            };
            self.print_message(&format!("{farewell} level {}.", self.hero.experience_level));
        }
        if self.hero.experience_level > 1 {
            self.hero.experience_level -= 1;
            self.adjust_abilities(self.hero.experience_level + 1, self.hero.experience_level);
            let lost = self.hero.experience_level + 1;
            let text = format!("lost experience level {lost}");
            self.live_log(crate::command::chronicle::LOG_MINOR_ACHIEVEMENT, &text);
        } else {
            if let Some(drainer) = drainer {
                self.hero_dies(
                    crate::end_of_game::Death::Died,
                    crate::end_of_game::Killer::By(drainer),
                );
            }
            self.hero.experience = 0;
            self.live_log(
                crate::command::chronicle::LOG_MINOR_ACHIEVEMENT,
                "lost all experience",
            );
        }
        let hero_level = self.hero.experience_level;
        let old_max_hit_points = self.hero.max_hit_points;
        let least_hit_points = self.hero.least_max_hit_points(10);
        let count = i32::from(self.hero.hit_point_increases[hero_level as usize]);
        self.hero.max_hit_points -= count;
        if self.hero.max_hit_points < least_hit_points {
            self.hero
                .set_own_max_hit_points(&mut self.display, least_hit_points);
        }
        if self.hero.max_hit_points > old_max_hit_points {
            self.hero
                .set_own_max_hit_points(&mut self.display, old_max_hit_points);
        }
        let h = &mut self.hero;
        h.hit_points = (h.hit_points - count).max(1).min(h.max_hit_points);
        let count = i32::from(h.energy_increases[hero_level as usize]);
        h.max_energy = (h.max_energy - count).max(0);
        h.energy = (h.energy - count).max(0).min(h.max_energy);
        if h.experience > 0 {
            h.experience = experience_for_level(hero_level) - 1;
        }
        if self.hero.is_polymorphed() {
            let count = self.monster_level_hit_points(crate::monster::traits::Creature::Hero);
            self.hero.polymorph_max_hit_points -= count;
            self.hero.polymorph_hit_points -= count;
            if self.hero.polymorph_hit_points <= 0 {
                self.return_to_own_form();
            }
        }
        self.display.state.update_status = true;
    }

    /// Says how poison affects attribute `attribute`.
    /// C: attrib.c:poisontell()
    pub(crate) fn poison_message(&mut self, attribute: usize, exclaim: bool) {
        let current = i32::from(self.current_attribute(attribute));
        let end = if exclaim { '!' } else { '.' };
        match attribute {
            // C STR19(25)
            A_STR if current == 125 => self.you_feel(&format!("innately weaker{end}")),
            A_STR => self.you_feel(&format!("weaker{end}")),
            A_INT => self.your(&format!("brain is on fire{end}")),
            A_WIS => self.your(&format!("judgement is impaired{end}")),
            A_DEX => self.your(&format!("muscles won't obey you{end}")),
            A_CON if current == 25 => self.you_feel(&format!("sick inside{end}")),
            A_CON => self.you_feel(&format!("very sick{end}")),
            _ => self.you(&format!("break out in hives{end}")),
        }
    }

    /// The hero can train skills in `n` more slots.
    /// C: weapon.c:add_weapon_skill()
    pub(super) fn add_weapon_skill(&mut self, n: i32) {
        let before = self.hero.skills_to_advance(&self.options);
        self.hero.skill_slots += n;
        if before < self.hero.skills_to_advance(&self.options) {
            self.give_may_advance_message(P_NONE);
        }
    }

    /// Says that the hero can advance skill `skill`.
    /// C: weapon.c:give_may_advance_msg()
    pub(super) fn give_may_advance_message(&mut self, skill: SkillKind) {
        let kind = if skill == P_NONE {
            ""
        } else if skill <= P_UNICORN_HORN {
            "weapon "
        } else if skill <= P_MATTER_SPELL {
            "spell casting "
        } else {
            "fighting "
        };
        self.you_feel(&format!("more confident in your {kind}skills."));
        self.handle_tip(crate::interface::pick_position::TIP_ENHANCE);
    }

    /// Gains a level if the experience is enough.
    /// C: exper.c:newexplevel()
    pub(crate) fn check_new_experience_level(&mut self) {
        if (self.hero.experience_level as usize) < MAXULEV
            && self.hero.experience >= experience_for_level(self.hero.experience_level)
        {
            self.gain_experience_level(true);
        }
    }

    /// Luck with a luckstone's bonus.
    /// C macro: you.h:Luck
    pub(crate) fn luck(&self) -> i32 {
        i32::from(self.hero.luck) + i32::from(self.hero.luck_bonus)
    }

    /// The hero loses `n` hit points to `killer`.
    /// C: hack.c:losehp()
    pub(crate) fn lose_hit_points<'a>(
        &mut self,
        n: i32,
        killer: impl Into<crate::end_of_game::Killer<'a>>,
    ) {
        self.display.state.update_status = true;
        self.end_running(true);
        if self.hero.is_polymorphed() {
            let hero = &mut self.hero;
            hero.polymorph_hit_points -= n;
            hero.polymorph_max_hit_points =
                hero.polymorph_max_hit_points.max(hero.polymorph_hit_points);
            self.show_damage(n);
            let hero = &mut self.hero;
            if hero.polymorph_hit_points < 1 {
                self.return_to_own_form();
            } else if n > 0
                && self.hero.polymorph_hit_points * 10 < self.hero.polymorph_max_hit_points
                && self.hero.unchanging()
            {
                self.maybe_wail();
            }
            return;
        }
        self.hero.hit_points -= n;
        self.show_damage(n);
        self.hero.max_hit_points = self.hero.max_hit_points.max(self.hero.hit_points);
        if self.hero.hit_points < 1 {
            self.urgent_message("You die...");
            self.hero_dies(crate::end_of_game::Death::Died, killer.into());
        } else if n > 0 && self.hero.hit_points * 10 < self.hero.max_hit_points {
            self.maybe_wail();
        }
    }

    /// By itself or on a flying steed.
    /// C macro: youprop.h:Flying
    pub(crate) fn flying(&self) -> bool {
        let p = self.hero.properties[FLYING];
        let steed_flies = self.hero.steed.is_some_and(|s| {
            self.catalog.monster_types[self.monsters.get(s).species.index()].is_flyer()
        });
        (p.intrinsic != 0 || !p.extrinsic.is_empty() || steed_flies) && p.blocked.is_empty()
    }

    /// C macro: youprop.h:Underwater
    pub(crate) fn underwater(&self) -> bool {
        self.hero.underwater
    }

    /// Heals the hero's wounded legs.
    /// C: do.c:heal_legs()
    pub(crate) fn heal_legs(&mut self, how: i32) {
        let legs = self.hero.properties[WOUNDED_LEGS];
        if legs.intrinsic == 0 && legs.extrinsic.is_empty() {
            return;
        }
        self.display.state.update_status = true;
        if self.hero.attribute_temporary.values[A_DEX] < 0 {
            self.hero.attribute_temporary.values[A_DEX] += 1;
        }
        if how != 2 && self.hero.steed.is_none() {
            let both = W_RINGL | W_RINGR;
            let mut name = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::LEG)
                .to_owned();
            if legs.extrinsic & both == both {
                name = plural(&name);
            }
            let feel = crate::object::names::grammar::verb_tense(Some(&name), "feel");
            self.your(&format!("{name} {feel} better."));
        }
        self.hero.properties[WOUNDED_LEGS].intrinsic = 0;
        self.hero.properties[WOUNDED_LEGS].extrinsic = WornSlots::empty();
        if how == 0 {
            self.encumbrance_message();
        }
    }

    /// Adds `n` to the hero's alignment record.
    /// C: attrib.c:adjalign()
    pub(crate) fn adjust_alignment(&mut self, n: i32) {
        let align = &mut self.hero.alignment;
        let new = align.record.wrapping_add(n);
        if n < 0 {
            align.record = align.record.min(new);
            let abuse = align.abuse.wrapping_sub(n as u32);
            if abuse > align.abuse {
                align.abuse = abuse;
                self.catalog.enrage_erinyes(abuse);
            }
        } else if new > align.record {
            // C ALIGNLIM
            let limit = (10 + self.clock.moves / 200) as i32;
            align.record = new.min(limit);
        }
    }

    /// The hero's `side` leg is hurt for `turns` turns.
    /// C: do.c:set_wounded_legs()
    pub(crate) fn set_wounded_legs(&mut self, side: WornSlots, turns: i32) {
        self.display.state.update_status = true;
        let legs = self.hero.properties[WOUNDED_LEGS];
        let wounded = legs.intrinsic != 0 || !legs.extrinsic.is_empty();
        if !wounded {
            self.hero.attribute_temporary.values[A_DEX] -= 1;
        }
        if !wounded || legs.intrinsic & crate::hero::attributes::TIMEOUT < i64::from(turns) {
            self.hero
                .set_intrinsic_timeout(WOUNDED_LEGS, i64::from(turns));
        }
        self.hero.properties[WOUNDED_LEGS].extrinsic |= side;
        self.encumbrance_message();
    }

    /// The hero's use of skill `skill` trains it by `degree`.
    /// C: weapon.c:use_skill()
    pub(crate) fn use_skill(&mut self, skill: SkillKind, degree: i32) {
        let s = &self.hero.weapon_skills[skill.index()];
        if skill == P_NONE || s.skill == i16::from(P_ISRESTRICTED) {
            return;
        }
        let before = self.hero.can_advance(&self.options, skill);
        // C's practice is an unsigned short, which wraps.
        let advance = &mut self.hero.weapon_skills[skill.index()].advance;
        *advance = advance.wrapping_add(degree as u16);
        if !before && self.hero.can_advance(&self.options, skill) {
            self.give_may_advance_message(skill);
        }
    }
}

impl Hero {
    /// Sets the hero's most hit points.
    /// C: attrib.c:setuhpmax()
    pub(crate) fn set_max_hit_points(&mut self, display: &mut Display, new_max: i32) {
        if !self.is_polymorphed() {
            self.set_own_max_hit_points(display, new_max);
            return;
        }
        if new_max != self.polymorph_max_hit_points || self.polymorph_hit_points > new_max {
            self.polymorph_max_hit_points = new_max;
            self.polymorph_hit_points = self.polymorph_hit_points.min(new_max);
            display.state.update_status = true;
        }
    }

    /// Sets the most hit points of the hero's own form, even when polymorphed.
    /// C: attrib.c:setuhpmax()
    pub(crate) fn set_own_max_hit_points(&mut self, display: &mut Display, new_max: i32) {
        if new_max != self.max_hit_points {
            self.max_hit_points = new_max;
            self.peak_hit_points = self.peak_hit_points.max(new_max);
            display.state.update_status = true;
        }
        if self.hit_points > self.max_hit_points {
            self.hit_points = self.max_hit_points;
            display.state.update_status = true;
        }
    }

    /// How many skills the hero can advance.
    fn skills_to_advance(&self, options: &Options) -> usize {
        (0..P_NUM_SKILLS)
            .map(SkillKind)
            .filter(|&s| self.can_advance(options, s))
            .count()
    }

    /// Whether the hero can advance skill `skill` now.
    /// C: weapon.c:can_advance()
    pub(crate) fn can_advance(&self, options: &Options, skill: SkillKind) -> bool {
        self.can_advance_skill(options, skill, false)
    }

    /// Whether the hero can advance skill `skill` now, which takes practice
    /// and slots unless `without_practice` in wizard mode.
    /// C: weapon.c:can_advance()
    pub(crate) fn can_advance_skill(
        &self,
        options: &Options,
        skill: SkillKind,
        without_practice: bool,
    ) -> bool {
        let s = &self.weapon_skills[skill.index()];
        s.skill != i16::from(P_ISRESTRICTED)
            && s.skill < s.max_skill
            && (self.skills_advanced as usize) < self.skill_record.0.len()
            && ((options.wizard_mode && without_practice)
                || (i32::from(s.advance) >= 20 * i32::from(s.skill) * i32::from(s.skill)
                    && self.skill_slots >= self.slots_required(skill)))
    }

    /// Asleep or fainted.
    /// C: eat.c:is_fainted()
    /// C macro: youprop.h:Unaware
    pub(crate) fn unaware(&self, context: &Context) -> bool {
        const FAINTED: u32 = 5;
        self.unconscious(context) || (context.multi_turn < 0 && self.hunger_state == FAINTED)
    }

    /// Whether the hero is helpless and not aware of it.
    /// C: trap.c:unconscious()
    pub(crate) fn unconscious(&self, context: &Context) -> bool {
        context.multi_turn < 0
            && (self.fell_asleep_at != 0
                || context
                    .loop_state
                    .can_move_message
                    .as_deref()
                    .is_some_and(|m| {
                        ["You awake", "You regain con", "You are consci"]
                            .iter()
                            .any(|p| m.starts_with(p))
                    }))
    }

    /// The fewest that the hero's own maximum of hit points may be cut to;
    /// `least` at a low level.
    /// C: attrib.c:minuhpmax()
    pub(crate) fn least_max_hit_points(&self, least: i32) -> i32 {
        self.experience_level.max(least).max(1)
    }

    /// The hero's fingers are slippery.
    /// C macro: youprop.h:Glib
    pub(crate) fn glib(&self) -> bool {
        self.properties[GLIB].intrinsic != 0
    }
}

impl Hero {
    /// C macro: youprop.h:Blind
    pub(crate) fn blind(&self) -> bool {
        let p = self.properties[BLINDED];
        (p.intrinsic != 0 || !p.extrinsic.is_empty()) && p.blocked.is_empty()
    }

    /// Changes the hero's luck by `n`, within its bounds.
    /// C: attrib.c:change_luck()
    pub(crate) fn change_luck(&mut self, n: i8) {
        let luck = self.luck.wrapping_add(n);
        self.luck = luck.clamp(LUCKMIN, LUCKMAX);
    }

    /// C macro: youprop.h:Clairvoyant
    pub(crate) fn clairvoyant(&self) -> bool {
        self.has_property(CLAIRVOYANT) && !self.clairvoyance_blocked()
    }

    /// C macro: youprop.h:Deaf
    pub(crate) fn deaf(&self) -> bool {
        let p = self.properties[DEAF];
        p.intrinsic != 0 || !p.extrinsic.is_empty() || self.roleplay.deaf
    }

    /// Whether the hero's eyes are blinded, not just covered.
    /// C macro: youprop.h:Blinded
    pub(crate) fn eyes_blinded(&self) -> bool {
        let p = self.properties[BLINDED];
        p.intrinsic != 0 && p.blocked.is_empty()
    }

    /// C macro: youprop.h:Fast
    pub(crate) fn fast(&self) -> bool {
        self.has_property(FAST)
    }

    /// C macro: youprop.h:Hallucination
    pub(crate) fn hallucination(&self) -> bool {
        let h = self.properties[HALLUC];
        let r = self.properties[HALLUC_RES];
        h.intrinsic != 0 && r.intrinsic == 0 && r.extrinsic.is_empty()
    }

    /// C macro: you.h:u_at()
    pub(crate) fn is_at(&self, x: i16, y: i16) -> bool {
        self.position == Coord { x, y }
    }

    /// Adds `increase` to the timeout of property `p`.
    /// C: potion.c:incr_itimeout()
    /// C: potion.c:itimeout_incr()
    pub(crate) fn increment_intrinsic_timeout(&mut self, p: u8, increase: i64) {
        let old = self.properties[p].intrinsic;
        self.set_intrinsic_timeout(p, (old & TIMEOUT) + increase);
    }

    /// The timeout of property `p`, as C's `HFoo & TIMEOUT`.
    pub(crate) fn intrinsic_timeout_of(&self, p: u8) -> i64 {
        self.properties[p].intrinsic & TIMEOUT
    }

    /// The hero is invisible.
    /// C macro: youprop.h:Invis
    pub(crate) fn invisible(&self) -> bool {
        let p = self.properties[INVIS];
        (p.intrinsic != 0 || !p.extrinsic.is_empty()) && p.blocked.is_empty()
    }

    /// C macro: youprop.h:Levitation
    pub(crate) fn levitation(&self) -> bool {
        let p = self.properties[LEVITATION];
        (p.intrinsic != 0 || !p.extrinsic.is_empty()) && p.blocked.is_empty()
    }

    /// The hero loses `n` skill slots, and skill if there is none unused.
    /// C: weapon.c:lose_weapon_skill()
    fn lose_weapon_skill(&mut self, n: i32) {
        for _ in 0..n {
            if self.skill_slots != 0 {
                self.skill_slots -= 1;
            } else if self.skills_advanced != 0 {
                self.skills_advanced -= 1;
                let skill = SkillKind(self.skill_record.0[self.skills_advanced as usize] as i8);
                let s = &mut self.weapon_skills[skill.index()].skill;
                if *s <= i16::from(P_UNSKILLED) {
                    crate::end_of_game::game_panic(format_args!("lose_weapon_skill ({})", skill.0));
                }
                *s -= 1;
                // What is left over of the slots it took.
                self.skill_slots = self.slots_required(skill) - 1;
            }
        }
    }

    /// C macro: youprop.h:Searching
    pub(crate) fn searching(&self) -> bool {
        self.has_property(SEARCHING)
    }

    /// C macro: youprop.h:Sleepy
    pub(crate) fn sleepy(&self) -> bool {
        self.has_property(SLEEPY)
    }

    /// C macro: youprop.h:Stunned
    pub(crate) fn stunned(&self) -> bool {
        self.properties[STUNNED].intrinsic != 0
    }

    /// Telepathy from a worn item.
    /// C macro: youprop.h:Unblind_telepat
    pub(crate) fn unblind_telepathy(&self) -> bool {
        !self.properties[TELEPAT].extrinsic.is_empty()
    }

    /// C macro: youprop.h:Warn_of_mon
    pub(crate) fn warn_of_monster(&self) -> bool {
        self.has_property(WARN_OF_MON)
    }

    /// The hero has property `p` from any source, as C's `HFoo || EFoo`.
    pub(crate) fn has_property(&self, p: u8) -> bool {
        let prop = self.properties[p];
        prop.intrinsic != 0 || !prop.extrinsic.is_empty()
    }

    /// C macro: youprop.h:Confusion
    pub(crate) fn confusion(&self) -> bool {
        self.properties[CONFUSION].intrinsic != 0
    }

    /// C macro: youprop.h:See_invisible
    pub(crate) fn see_invisible(&self) -> bool {
        let p = self.properties[SEE_INVIS];
        p.intrinsic != 0 || !p.extrinsic.is_empty()
    }

    /// C macro: youprop.h:BClairvoyant
    pub(crate) fn clairvoyance_blocked(&self) -> bool {
        !self.properties[CLAIRVOYANT].blocked.is_empty()
    }

    /// Sets the timeout of property `p`.
    /// C: potion.c:set_itimeout()
    /// C: potion.c:itimeout()
    pub(crate) fn set_intrinsic_timeout(&mut self, p: u8, value: i64) {
        let prop = &mut self.properties[p].intrinsic;
        *prop = (*prop & !TIMEOUT) | value.clamp(0, TIMEOUT);
    }

    /// The slots advancing skill `skill` takes.
    /// C: weapon.c:slots_required()
    pub(crate) fn slots_required(&self, skill: SkillKind) -> i32 {
        let tmp = i32::from(self.weapon_skills[skill.index()].skill);
        if skill <= P_UNICORN_HORN || skill == P_TWO_WEAPON_COMBAT {
            tmp
        } else {
            (tmp + 1) / 2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experience_needed_doubles_then_steps() {
        assert_eq!(experience_for_level(0), 0);
        assert_eq!(experience_for_level(1), 20);
        assert_eq!(experience_for_level(9), 5120);
        assert_eq!(experience_for_level(10), 10_000);
        assert_eq!(experience_for_level(19), 5_120_000);
        assert_eq!(experience_for_level(20), 10_000_000);
    }

    use crate::hero::new_hero::Skill;
    use nethack_data::tables::{RACES, ROLES};

    const BARBARIAN: usize = 1;
    const HEALER: usize = 3;
    const KNIGHT: usize = 4;
    const MONK: usize = 5;
    const PRIEST: usize = 6;
    const TOURIST: usize = 10;
    const VALKYRIE: usize = 11;
    const WIZARD: usize = 12;

    fn extras(role: usize, race: usize) -> HeroExtras {
        HeroExtras {
            role: ROLES[role],
            race: RACES[race],
            ..HeroExtras::default()
        }
    }

    fn hero_at_level(experience_level: i32) -> Hero {
        Hero {
            experience_level,
            ..Hero::default()
        }
    }

    fn hero_with_skill(skill: SkillKind, level: i8) -> Hero {
        let mut hero = Hero::default();
        hero.weapon_skills.0[skill.index()] = Skill {
            skill: i16::from(level),
            max_skill: i16::from(P_EXPERT),
            advance: 0,
        };
        hero
    }

    /// C's enermod() in exper.c: clerics and wizards double, healers and
    /// knights take half again, barbarians and valkyries three quarters,
    /// with C's division toward zero.
    #[test]
    fn energy_gain_is_scaled_by_role() {
        for (role, energy, expected) in [
            (PRIEST, 5, 10),
            (WIZARD, 5, 10),
            (HEALER, 5, 7),
            (KNIGHT, 5, 7),
            (HEALER, -5, -7),
            (BARBARIAN, 5, 3),
            (VALKYRIE, 5, 3),
            (VALKYRIE, -5, -3),
            (TOURIST, 5, 5),
            (MONK, 0, 0),
        ] {
            assert_eq!(
                extras(role, 0).energy_modifier(energy),
                expected,
                "{role} {energy}"
            );
        }
    }

    /// C's minuhpmax() in attrib.c: the hero's level, or the given least
    /// (at least 1) if more.
    #[test]
    fn the_least_maximum_is_level_or_given_floor() {
        for (level, least, expected) in [(5, 3, 5), (1, 10, 10), (0, -4, 1), (3, 0, 3), (0, 0, 1)] {
            assert_eq!(hero_at_level(level).least_max_hit_points(least), expected);
        }
    }

    /// C's change_luck() in attrib.c: luck is a schar, so the sum wraps
    /// before it is held within -10 to 10.
    #[test]
    fn luck_stays_within_its_bounds() {
        for (luck, change, expected) in [
            (0, 3, 3),
            (9, 5, 10),
            (-8, -5, -10),
            (10, -20, -10),
            (4, -4, 0),
            // 10 + 127 wraps to -119 as an schar.
            (10, 127, -10),
        ] {
            let mut hero = Hero {
                luck,
                ..Hero::default()
            };
            hero.change_luck(change);
            assert_eq!(hero.luck, expected, "{luck} {change}");
        }
    }

    /// C's set_itimeout(), incr_itimeout() and itimeout() in potion.c: the
    /// timeout bits are held within 0 and TIMEOUT, and the other bits of
    /// the intrinsic are kept.
    #[test]
    fn intrinsic_timeouts_keep_their_other_bits() {
        let mut hero = Hero::default();
        hero.properties[STUNNED].intrinsic = FROMOUTSIDE | 5;
        hero.increment_intrinsic_timeout(STUNNED, 10);
        assert_eq!(hero.properties[STUNNED].intrinsic, FROMOUTSIDE | 15);
        hero.increment_intrinsic_timeout(STUNNED, -20);
        assert_eq!(hero.properties[STUNNED].intrinsic, FROMOUTSIDE);
        hero.set_intrinsic_timeout(STUNNED, 0x00ff_ffff + 5);
        assert_eq!(
            hero.properties[STUNNED].intrinsic,
            FROMOUTSIDE | 0x00ff_ffff
        );
        hero.increment_intrinsic_timeout(STUNNED, 1);
        assert_eq!(
            hero.properties[STUNNED].intrinsic,
            FROMOUTSIDE | 0x00ff_ffff
        );
        hero.set_intrinsic_timeout(STUNNED, 7);
        assert_eq!(hero.intrinsic_timeout_of(STUNNED), 7);
    }

    /// C's slots_required() in weapon.c: a weapon skill (to the unicorn
    /// horn) or two-weapon combat takes its level in slots; the others half
    /// of one more.
    #[test]
    fn advancing_takes_slots_by_skill_kind() {
        for (skill, level, expected) in [
            (P_DAGGER, P_BASIC, 2),
            (P_DAGGER, P_UNSKILLED, 1),
            (P_UNICORN_HORN, P_SKILLED, 3),
            (P_TWO_WEAPON_COMBAT, P_BASIC, 2),
            (P_ATTACK_SPELL, P_BASIC, 1),
            (P_ATTACK_SPELL, P_SKILLED, 2),
            (P_BARE_HANDED_COMBAT, P_UNSKILLED, 1),
            (P_BARE_HANDED_COMBAT, P_EXPERT, 2),
            (P_RIDING, P_SKILLED, 2),
        ] {
            assert_eq!(
                hero_with_skill(skill, level).slots_required(skill),
                expected,
                "{skill:?} {level}"
            );
        }
    }

    /// C's can_advance() in weapon.c: not restricted, below its maximum,
    /// under 60 advancements, and with 20 * level squared practice and the
    /// slots, unless a wizard asks for speed.
    #[test]
    fn skills_advance_with_practice_and_slots() {
        let options = Options::default();
        let wizard = Options {
            wizard_mode: true,
            ..Options::default()
        };
        let advance = |level: i8, practice: u16, slots: i32, advanced: i32| {
            let mut hero = hero_with_skill(P_DAGGER, level);
            hero.weapon_skills.0[P_DAGGER.index()].advance = practice;
            hero.skill_slots = slots;
            hero.skills_advanced = advanced;
            hero
        };
        // Basic to skilled takes 80 practice and two slots.
        assert!(advance(P_BASIC, 80, 2, 0).can_advance(&options, P_DAGGER));
        assert!(!advance(P_BASIC, 79, 2, 0).can_advance(&options, P_DAGGER));
        assert!(!advance(P_BASIC, 80, 1, 0).can_advance(&options, P_DAGGER));
        assert!(advance(P_UNSKILLED, 20, 1, 59).can_advance(&options, P_DAGGER));
        assert!(!advance(P_UNSKILLED, 20, 1, 60).can_advance(&options, P_DAGGER));
        assert!(!advance(P_EXPERT, 1000, 9, 0).can_advance(&options, P_DAGGER));
        assert!(!advance(P_ISRESTRICTED, 1000, 9, 0).can_advance(&options, P_DAGGER));
        // Speed needs wizard mode, and still a skill below its maximum.
        assert!(!advance(P_BASIC, 0, 0, 0).can_advance_skill(&options, P_DAGGER, true));
        assert!(advance(P_BASIC, 0, 0, 0).can_advance_skill(&wizard, P_DAGGER, true));
        assert!(!advance(P_BASIC, 0, 0, 0).can_advance_skill(&wizard, P_DAGGER, false));
        assert!(!advance(P_EXPERT, 0, 0, 0).can_advance_skill(&wizard, P_DAGGER, true));
    }

    /// C's lose_weapon_skill() in weapon.c: unused slots go first, then the
    /// last advancement is undone and what it took beyond one slot is
    /// refunded.
    #[test]
    fn lost_slots_come_from_spare_slots_then_skills() {
        let mut hero = hero_with_skill(P_DAGGER, P_SKILLED);
        hero.skill_slots = 2;
        hero.lose_weapon_skill(1);
        assert_eq!(hero.skill_slots, 1);

        hero.skill_slots = 0;
        hero.skills_advanced = 1;
        hero.skill_record.0[0] = i16::from(P_DAGGER.0);
        hero.lose_weapon_skill(1);
        assert_eq!(hero.skills_advanced, 0);
        assert_eq!(
            hero.weapon_skills.0[P_DAGGER.index()].skill,
            i16::from(P_BASIC)
        );
        // Skilled took two slots: one comes back.
        assert_eq!(hero.skill_slots, 1);

        let mut hero = hero_with_skill(P_ATTACK_SPELL, P_SKILLED);
        hero.skill_slots = 1;
        hero.skills_advanced = 1;
        hero.skill_record.0[0] = i16::from(P_ATTACK_SPELL.0);
        hero.lose_weapon_skill(2);
        assert_eq!(
            hero.weapon_skills.0[P_ATTACK_SPELL.index()].skill,
            i16::from(P_BASIC)
        );
        assert_eq!(hero.skill_slots, 0);

        // Nothing left to lose.
        hero.lose_weapon_skill(3);
        assert_eq!((hero.skill_slots, hero.skills_advanced), (0, 0));
    }

    /// C's check_innate_abil() in attrib.c, through role_abil(): an ability
    /// counts from the level C's tables give it.
    #[test]
    fn innate_abilities_come_at_their_levels() {
        const HUMAN: usize = 0;
        const ELF: usize = 1;
        const DWARF: usize = 2;
        const ORC: usize = 4;
        for (role, level, property, expected) in [
            (VALKYRIE, 1, COLD_RES, Some(1)),
            (VALKYRIE, 2, STEALTH, None),
            (VALKYRIE, 3, STEALTH, Some(3)),
            (VALKYRIE, 6, FAST, None),
            (VALKYRIE, 7, FAST, Some(7)),
            (MONK, 17, TELEPORT_CONTROL, Some(17)),
            (MONK, 16, TELEPORT_CONTROL, None),
            (PRIEST, 30, FIRE_RES, Some(20)),
            (WIZARD, 30, FAST, None),
        ] {
            assert_eq!(
                hero_at_level(level).role_gives(&extras(role, HUMAN), property),
                expected,
                "{role} {level} {property}"
            );
        }
        for (race, level, property, expected) in [
            (ELF, 1, INFRAVISION, true),
            (ELF, 3, SLEEP_RES, false),
            (ELF, 4, SLEEP_RES, true),
            (ORC, 1, POISON_RES, true),
            (DWARF, 1, INFRAVISION, true),
            (DWARF, 30, POISON_RES, false),
            (HUMAN, 30, INFRAVISION, false),
        ] {
            assert_eq!(
                hero_at_level(level).race_gives(&extras(VALKYRIE, race), property),
                expected,
                "{race} {level} {property}"
            );
        }
    }
}

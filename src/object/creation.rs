// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mkobj.c, shk.c, mon.c, do.c, invent.c,
// light.c, do_name.c, objnam.c, eat.c, rnd.c and read.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 2004 by Robert Patrick Rankin
// NetHack may be freely redistributed.  See license for details.

//! Object creation and object lists (`mkobj.c`), with the helpers it calls
//! from other C files: corpse and egg types (`mon.c`), tins (`eat.c`),
//! novels (`do_name.c`), candy (`read.c`), `rnd_class()` (`objnam.c`) and
//! merging (`invent.c`).
//!
//! C: mkobj.c
//! C: shk.c

use crate::dungeon::level::Level;
use crate::end_of_game::game_panic;
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Catalog, Context, Game, Hero, HeroExtras, MonsterId, ObjectId};
use crate::object::ObjectStore;
use crate::object::*;
use crate::program::Program;
use crate::timer::{REVIVE_MON, ROT_CORPSE, SHRINK_GLOB, TIMER_OBJECT, TimerArg, ZOMBIFY_MON};
use nethack_data::rng::GameRng;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// C: ROT_AGE, TAINT_AGE, TROLL_REVIVE_CHANCE
const ROT_AGE: i64 = 250;
const TAINT_AGE: i64 = 100;
const TROLL_REVIVE_CHANCE: i32 = 37;
/// Kept at 16-bit `int`'s maximum, which caps a corpse stack's weight.
/// C: LARGEST_INT
const LARGEST_INT: i64 = 32767;
/// Corpses rot this many times slower on ice.
/// C: ROT_ICE_ADJUSTMENT
const ROT_ICE_ADJUSTMENT: i64 = 2;
/// C: MAX_OIL_IN_FLASK
const MAX_OIL_IN_FLASK: i64 = 400;
/// Tin varieties, and how many there are.
/// C: ROTTEN_TIN, HOMEMADE_TIN, TTSZ
const ROTTEN_TIN: i32 = 0;
const HOMEMADE_TIN: i32 = 1;
const SPINACH_TIN: i32 = -1;
const RANDOM_TIN: i32 = -2;
pub(crate) const HEALTHY_TIN: i32 = -3;
/// Which tin types health food shops stock.
/// C: tintxts[].fodder
const TIN_FODDER: [bool; 16] = [
    false, true, true, false, true, true, true, true, false, true, false, false, false, true, true,
    false,
];
const TTSZ: i32 = 16;
/// C macro: global.h:SIZE()
const CANDY_WRAPPERS: i32 = 13;
/// C: sir_Terry_novels[]
const NOVELS: [&str; 41] = [
    "The Colour of Magic",
    "The Light Fantastic",
    "Equal Rites",
    "Mort",
    "Sourcery",
    "Wyrd Sisters",
    "Pyramids",
    "Guards! Guards!",
    "Eric",
    "Moving Pictures",
    "Reaper Man",
    "Witches Abroad",
    "Small Gods",
    "Lords and Ladies",
    "Men at Arms",
    "Soul Music",
    "Interesting Times",
    "Maskerade",
    "Feet of Clay",
    "Hogfather",
    "Jingo",
    "The Last Continent",
    "Carpe Jugulum",
    "The Fifth Elephant",
    "The Truth",
    "Thief of Time",
    "The Last Hero",
    "The Amazing Maurice and His Educated Rodents",
    "Night Watch",
    "The Wee Free Men",
    "Monstrous Regiment",
    "A Hat Full of Sky",
    "Going Postal",
    "Thud!",
    "Wintersmith",
    "Making Money",
    "Unseen Academicals",
    "I Shall Wear Midnight",
    "Snuff",
    "Raising Steam",
    "The Shepherd's Crown",
];

/// A class's share of random objects, in percent.
/// C: struct icp
type ClassProbability = (i32, i8);

/// C: mkobjprobs[], boxiprobs[], rogueprobs[], hellprobs[]
const MKOBJ_PROBS: [ClassProbability; 11] = [
    (10, WEAPON_CLASS),
    (11, ARMOR_CLASS),
    (20, FOOD_CLASS),
    (8, TOOL_CLASS),
    (7, GEM_CLASS),
    (16, POTION_CLASS),
    (16, SCROLL_CLASS),
    (4, SPBOOK_CLASS),
    (4, WAND_CLASS),
    (3, RING_CLASS),
    (1, AMULET_CLASS),
];
const BOX_PROBS: [ClassProbability; 9] = [
    (18, GEM_CLASS),
    (15, FOOD_CLASS),
    (18, POTION_CLASS),
    (18, SCROLL_CLASS),
    (12, SPBOOK_CLASS),
    (7, COIN_CLASS),
    (6, WAND_CLASS),
    (5, RING_CLASS),
    (1, AMULET_CLASS),
];
const ROGUE_PROBS: [ClassProbability; 7] = [
    (12, WEAPON_CLASS),
    (12, ARMOR_CLASS),
    (22, FOOD_CLASS),
    (22, POTION_CLASS),
    (22, SCROLL_CLASS),
    (5, WAND_CLASS),
    (5, RING_CLASS),
];
const HELL_PROBS: [ClassProbability; 10] = [
    (20, WEAPON_CLASS),
    (20, ARMOR_CLASS),
    (16, FOOD_CLASS),
    (12, TOOL_CLASS),
    (10, GEM_CLASS),
    (1, POTION_CLASS),
    (1, SCROLL_CLASS),
    (8, WAND_CLASS),
    (8, RING_CLASS),
    (4, AMULET_CLASS),
];

/// A spellbook class request that excludes the novel.
/// C: SPBOOK_no_NOVEL
pub const SPBOOK_NO_NOVEL: i8 = -SPBOOK_CLASS;
/// C: RANDOM_CLASS
pub(crate) const RANDOM_CLASS: i8 = 0;

/// Classes whose description is unknown at first.
/// C: dknowns[]
const DKNOWNS: [i8; 9] = [
    WAND_CLASS,
    RING_CLASS,
    POTION_CLASS,
    SCROLL_CLASS,
    GEM_CLASS,
    SPBOOK_CLASS,
    WEAPON_CLASS,
    TOOL_CLASS,
    VENOM_CLASS,
];

/// Draws a class from a probability table (C's `rnd(100)` walk).
fn pick_class(rng: &mut nethack_data::rng::GameRng, probs: &[ClassProbability]) -> i8 {
    let mut probability = rng.roll(100);
    let mut i = 0;
    loop {
        probability -= probs[i].0;
        if probability <= 0 {
            return probs[i].1;
        }
        i += 1;
    }
}

/// The living counterpart of an undead monster type.
/// C: mon.c:undead_to_corpse()
pub(crate) fn undead_to_corpse(species: i32) -> i32 {
    let living = match Species(species as i16) {
        PM_KOBOLD_ZOMBIE | PM_KOBOLD_MUMMY => PM_KOBOLD,
        PM_DWARF_ZOMBIE | PM_DWARF_MUMMY => PM_DWARF,
        PM_GNOME_ZOMBIE | PM_GNOME_MUMMY => PM_GNOME,
        PM_ORC_ZOMBIE | PM_ORC_MUMMY => PM_ORC,
        PM_ELF_ZOMBIE | PM_ELF_MUMMY => PM_ELF,
        PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_HUMAN_ZOMBIE | PM_HUMAN_MUMMY => PM_HUMAN,
        PM_GIANT_ZOMBIE | PM_GIANT_MUMMY => PM_GIANT,
        PM_ETTIN_ZOMBIE | PM_ETTIN_MUMMY => PM_ETTIN,
        _ => return species,
    };
    i32::from(living.0)
}

/// The zombie a corpse of monster type `monster_type` rises as, or `NON_PM`.
/// C: mon.c:zombie_form()
pub(crate) fn zombie_form(monster_type: &nethack_data::tables::MonsterType) -> i32 {
    let zombie = match monster_type.symbol {
        S_KOBOLD => PM_KOBOLD_ZOMBIE,
        S_ORC => PM_ORC_ZOMBIE,
        S_GIANT if monster_type.index == i32::from(PM_ETTIN.0) => PM_ETTIN_ZOMBIE,
        S_GIANT => PM_GIANT_ZOMBIE,
        S_HUMAN | S_KOP if monster_type.is_elf() => PM_ELF_ZOMBIE,
        S_HUMAN | S_KOP => PM_HUMAN_ZOMBIE,
        S_HUMANOID if monster_type.is_dwarf() => PM_DWARF_ZOMBIE,
        S_GNOME => PM_GNOME_ZOMBIE,
        _ => NON_PM,
    };
    i32::from(zombie.0)
}

/// C macro: eat.c:nonrotting_corpse()
fn non_rotting_corpse_type(species: i32) -> bool {
    species == i32::from(PM_LIZARD.0)
        || species == i32::from(PM_LICHEN.0)
        || nethack_data::tables::MONSTERS[species as usize].is_rider()
        || species == i32::from(PM_ACID_BLOB.0)
}

impl Game {
    fn object_mut(&mut self, id: ObjectId) -> &mut Object {
        self.objects.get_mut(id)
    }

    /// Whether a new object may start eroded or erodeproof.
    /// C: mkobj.c:may_generate_eroded()
    fn may_generate_eroded(&self, object: ObjectId) -> bool {
        if self.clock.moves <= 1 && !self.level_generation.making_level {
            return false;
        }
        let o = self.object(object);
        if o.erosion_proof
            || !self.objects.erosion_matters(&self.catalog, object)
            || !self.objects.is_damageable(&self.catalog, object)
        {
            return false;
        }
        o.kind != WORM_TOOTH && o.kind != UNICORN_HORN && o.artifact == 0
    }

    /// Randomly makes a new object eroded, erodeproof or greased.
    /// C: mkobj.c:mkobj_erosions()
    fn add_random_erosion(&mut self, object: ObjectId) {
        if !self.may_generate_eroded(object) {
            return;
        }
        if self.rng.below(100) == 0 {
            self.object_mut(object).erosion_proof = true;
        } else {
            if self.rng.below(80) == 0
                && (self.objects.is_flammable(&self.catalog, object)
                    || self.objects.is_rust_prone(&self.catalog, object)
                    || self.objects.is_crackable(&self.catalog, object))
            {
                loop {
                    self.object_mut(object).erosion += 1;
                    if !(self.object(object).erosion < 3 && self.rng.below(9) == 0) {
                        break;
                    }
                }
            }
            if self.rng.below(80) == 0
                && (self.objects.is_rottable(&self.catalog, object)
                    || self.objects.is_corrodeable(&self.catalog, object))
            {
                loop {
                    self.object_mut(object).corrosion += 1;
                    if !(self.object(object).corrosion < 3 && self.rng.below(9) == 0) {
                        break;
                    }
                }
            }
        }
        if self.rng.below(1000) == 0 {
            self.object_mut(object).greased = true;
        }
    }

    /// A random object of class `class` (any class for `RANDOM_CLASS`,
    /// spellbooks other than the novel for [`SPBOOK_NO_NOVEL`]), possibly
    /// an artifact if `artifact`.
    /// C: mkobj.c:mkobj()
    pub fn make_random_object(&mut self, class: i8, artifact: bool) -> ObjectId {
        let object_type = self.random_object_type(class);
        self.make_object(object_type, true, artifact)
    }

    /// A random type of object of class `class` (any class for
    /// `RANDOM_CLASS`, spellbooks other than the novel for
    /// [`SPBOOK_NO_NOVEL`]).
    ///
    /// C reports a class whose probabilities lead outside it with
    /// impossible() and takes the class's first type.
    /// C: mkobj.c:mkobj_otyp_from_oclass()
    pub(crate) fn random_object_type(&mut self, class: i8) -> ObjectTypeId {
        let mut class = class;
        if class == RANDOM_CLASS {
            let hero_level = self.hero.level;
            let probs: &[ClassProbability] = if self.topology.is_named(hero_level, "rogue") {
                &ROGUE_PROBS
            } else if self.hero.is_in_gehennom(&self.topology) {
                &HELL_PROBS
            } else {
                &MKOBJ_PROBS
            };
            class = pick_class(&mut self.rng, probs);
        }
        let mut i;
        if class == SPBOOK_NO_NOVEL {
            i = self.catalog.random_type_in_range(
                &mut self.rng,
                ObjectTypeId(self.catalog.object_types.bases[SPBOOK_CLASS as usize] as i16),
                SPE_BLANK_PAPER,
            );
            class = SPBOOK_CLASS;
        } else {
            let mut prob = self.rng.roll(i32::from(
                self.catalog.object_types.class_probability_totals[class as usize],
            ));
            i = ObjectTypeId(self.catalog.object_types.bases[class as usize] as i16);
            loop {
                prob -= i32::from(self.catalog.class_of_type(i).probability);
                if prob <= 0 {
                    break;
                }
                i.0 += 1;
            }
        }
        if self.catalog.class_of_type(i).class != class
            || self.catalog.class_of_type(i).name.is_none()
        {
            i = ObjectTypeId(self.catalog.object_types.bases[class as usize] as i16);
        }
        i
    }

    /// C: mkobj.c:mkobj_at()
    pub(crate) fn make_random_object_at(
        &mut self,
        class: i8,
        x: i16,
        y: i16,
        artifact: bool,
    ) -> ObjectId {
        let object = self.make_random_object(class, artifact);
        self.place_object(object, x, y);
        object
    }

    /// C: mkobj.c:mksobj_at()
    pub fn make_object_at(
        &mut self,
        object_type: ObjectTypeId,
        x: i16,
        y: i16,
        init: bool,
        artifact: bool,
    ) -> ObjectId {
        let object = self.make_object(object_type, init, artifact);
        self.place_object(object, x, y);
        object
    }

    /// Fills a new container with random contents.
    /// C: mkobj.c:mkbox_cnts()
    fn fill_box_contents(&mut self, box_: ObjectId) {
        self.object_mut(box_).contents = None;
        let b = self.object(box_);
        let n = match b.kind {
            ICE_BOX => 20,
            CHEST => {
                if b.locked {
                    7
                } else {
                    5
                }
            }
            LARGE_BOX => {
                if b.locked {
                    5
                } else {
                    3
                }
            }
            SACK | OILSKIN_SACK if self.clock.moves <= 1 && !self.level_generation.making_level => {
                0
            }
            SACK | OILSKIN_SACK | BAG_OF_HOLDING => 1,
            _ => 0,
        };
        let box_type = b.kind;
        let mut n = self.rng.below(n + 1);
        while n > 0 {
            let object;
            if box_type == ICE_BOX {
                object = self.make_object(CORPSE, true, false);
                self.object_mut(object).age = 0;
                if self.object(object).timer_count != 0 {
                    let arg = TimerArg::Object(object);
                    self.stop_timer(ROT_CORPSE, arg);
                    self.stop_timer(REVIVE_MON, arg);
                    self.stop_timer(SHRINK_GLOB, arg);
                }
            } else {
                let class = pick_class(&mut self.rng, &BOX_PROBS);
                object = self.make_random_object(class, false);
                if self.object(object).class == COIN_CLASS {
                    let difficulty = self.hero.level_difficulty(&self.topology);
                    let quantity = i64::from(self.rng.roll(difficulty + 2) * self.rng.roll(75));
                    self.object_mut(object).quantity = quantity;
                    self.object_mut(object).weight =
                        self.objects.weight(&self.catalog, object) as u32;
                } else {
                    while self.object(object).kind == ROCK {
                        let object_type = self.catalog.random_type_in_range(
                            &mut self.rng,
                            DILITHIUM_CRYSTAL,
                            LOADSTONE,
                        );
                        let o = self.object_mut(object);
                        o.kind = object_type;
                        if o.quantity > 2 {
                            o.quantity = 1;
                        }
                        self.object_mut(object).weight =
                            self.objects.weight(&self.catalog, object) as u32;
                    }
                }
                if box_type == BAG_OF_HOLDING {
                    if is_magic_bag(self.object(object).kind) {
                        let o = self.object_mut(object);
                        o.kind = SACK;
                        o.special = 0;
                        self.object_mut(object).weight =
                            self.objects.weight(&self.catalog, object) as u32;
                    } else {
                        while self.object(object).kind == WAN_CANCELLATION {
                            let object_type = self.catalog.random_type_in_range(
                                &mut self.rng,
                                WAN_LIGHT,
                                WAN_LIGHTNING,
                            );
                            self.object_mut(object).kind = object_type;
                        }
                    }
                }
            }
            self.add_to_container(box_, object);
            n -= 1;
        }
    }

    /// A random common monster type, preferably one that suits the level.
    /// C: mkobj.c:rndmonnum()
    pub(crate) fn random_monster_species(&mut self) -> i32 {
        self.random_monster_species_adjusted(0, 0)
    }

    /// [`Game::random_monster_species`] with the difficulty range shifted.
    /// C: mkobj.c:rndmonnum_adj()
    pub(crate) fn random_monster_species_adjusted(
        &mut self,
        min_adjustment: i32,
        max_adjustment: i32,
    ) -> i32 {
        if let Some(monster_type) = self.random_species_adjusted(min_adjustment, max_adjustment) {
            return i32::from(monster_type.0);
        }
        let excluded_flags = G_UNIQ
            | G_NOGEN
            | if self.hero.is_in_gehennom(&self.topology) {
                G_NOHELL
            } else {
                G_HELL
            };
        loop {
            let i = self
                .rng
                .range(i32::from(SPECIAL_PM.0 - LOW_PM.0), i32::from(LOW_PM.0));
            if self.catalog.monster_types[i as usize].generation_flags & excluded_flags
                == GenerationFlags::empty()
            {
                return i;
            }
        }
    }

    /// Initializes a new object of its type: quantity, enchantment,
    /// blessing, contents and so on. An artifact may replace it.
    /// C: mkobj.c:mksobj_init()
    fn make_object_init(&mut self, object: ObjectId, allow_artifact: bool) -> ObjectId {
        let mut object = object;
        let object_type = self.object(object).kind;
        let let_ = self.catalog.class_of_type(object_type).class;
        match let_ {
            WEAPON_CLASS => {
                let quantity = if self.objects.is_multi_generated(&self.catalog, object) {
                    i64::from(self.rng.range(6, 6))
                } else {
                    1
                };
                self.object_mut(object).quantity = quantity;
                if self.rng.below(11) == 0 {
                    let special = self.hero.random_exponential(&mut self.rng, 3);
                    let blessed = self.rng.below(2) != 0;
                    let o = self.object_mut(object);
                    o.special = special as i8;
                    o.blessed = blessed;
                } else if self.rng.below(10) == 0 {
                    self.curse(object);
                    let special = -self.hero.random_exponential(&mut self.rng, 3);
                    self.object_mut(object).special = special as i8;
                } else {
                    self.bless_or_curse(object, 10);
                }
                if self.objects.is_poisonable(&self.catalog, object) && self.rng.below(100) == 0 {
                    self.object_mut(object).trapped = true;
                }
                if allow_artifact && self.rng.below(20 + 10 * self.catalog.artifact_count()) == 0 {
                    object = self.make_artifact(object, 99, true);
                }
            }
            FOOD_CLASS => {
                self.object_mut(object).nutrition_left = 0;
                match object_type {
                    CORPSE => {
                        let mut tries = 50;
                        loop {
                            let species = undead_to_corpse(self.random_monster_species());
                            self.object_mut(object).corpse_species = species;
                            tries -= 1;
                            if !(self.catalog.monster_vitals[species as usize]
                                .flags
                                .intersects(STATUS_NO_CORPSE)
                                && tries > 0)
                            {
                                break;
                            }
                        }
                        if tries == 0 {
                            self.object_mut(object).corpse_species = i32::from(PM_HUMAN.0);
                        }
                    }
                    EGG => {
                        self.object_mut(object).corpse_species = i32::from(NON_PM.0);
                        if self.rng.below(3) == 0 {
                            for _ in 0..200 {
                                let species = self.random_monster_species();
                                let species = self.catalog.can_be_hatched(&mut self.rng, species);
                                if species != i32::from(NON_PM.0)
                                    && !self.catalog.dead_species(species, true)
                                {
                                    self.object_mut(object).corpse_species = species;
                                    break;
                                }
                            }
                        }
                    }
                    TIN => {
                        self.object_mut(object).corpse_species = i32::from(NON_PM.0);
                        if self.rng.below(6) == 0 {
                            self.objects.set_tin_variety(
                                &self.catalog,
                                &mut self.rng,
                                object,
                                SPINACH_TIN,
                            );
                        } else {
                            for _ in 0..200 {
                                let species = undead_to_corpse(self.random_monster_species());
                                if self.catalog.monster_types[species as usize].corpse_nutrition
                                    != 0
                                    && !self.catalog.monster_vitals[species as usize]
                                        .flags
                                        .intersects(STATUS_NO_CORPSE)
                                {
                                    self.object_mut(object).corpse_species = species;
                                    self.objects.set_tin_variety(
                                        &self.catalog,
                                        &mut self.rng,
                                        object,
                                        RANDOM_TIN,
                                    );
                                    break;
                                }
                            }
                        }
                        self.bless_or_curse(object, 10);
                    }
                    SLIME_MOLD => {
                        let fruit = self.context.action.current_fruit;
                        self.object_mut(object).special = fruit as i8;
                        self.flags.made_fruit = true;
                    }
                    KELP_FROND => {
                        let quantity = i64::from(self.rng.roll(2));
                        self.object_mut(object).quantity = quantity;
                    }
                    CANDY_BAR => self.objects.assign_candy_wrapper(&mut self.rng, object),
                    _ => {}
                }
                if is_pudding(object_type) {
                    let weight = self.catalog.class_of_type(object_type).weight;
                    let o = self.object_mut(object);
                    o.globby = true;
                    o.quantity = 1;
                    o.weight = weight;
                    o.known = true;
                    o.description_known = true;
                    o.corpse_species =
                        i32::from(PM_GRAY_OOZE.0 + (object_type.0 - GLOB_OF_GRAY_OOZE.0));
                    self.start_glob_timeout(object, 0);
                } else if object_type != CORPSE
                    && object_type != MEAT_RING
                    && object_type != KELP_FROND
                    && self.rng.below(6) == 0
                {
                    self.object_mut(object).quantity = 2;
                }
            }
            GEM_CLASS => {
                self.object_mut(object).corpse_species = 0;
                if object_type == LOADSTONE {
                    self.curse(object);
                } else if object_type == ROCK {
                    let quantity = i64::from(self.rng.range(6, 6));
                    self.object_mut(object).quantity = quantity;
                } else if object_type != LUCKSTONE && self.rng.below(6) == 0 {
                    self.object_mut(object).quantity = 2;
                } else {
                    self.object_mut(object).quantity = 1;
                }
            }
            TOOL_CLASS => self.make_object_init_tool(object, object_type),
            AMULET_CLASS => {
                if object_type == AMULET_OF_YENDOR {
                    self.context.action.made_amulet = true;
                }
                if self.rng.below(10) != 0
                    && (object_type == AMULET_OF_STRANGULATION
                        || object_type == AMULET_OF_CHANGE
                        || object_type == AMULET_OF_RESTFUL_SLEEP)
                {
                    self.curse(object);
                } else {
                    self.bless_or_curse(object, 10);
                }
            }
            VENOM_CLASS | CHAIN_CLASS | BALL_CLASS => {}
            POTION_CLASS | SCROLL_CLASS => {
                if object_type != SCR_MAIL {
                    self.bless_or_curse(object, 4);
                }
            }
            SPBOOK_CLASS => {
                self.object_mut(object).use_count = 0;
                self.bless_or_curse(object, 17);
            }
            ARMOR_CLASS => {
                if self.rng.below(10) != 0
                    && (object_type == FUMBLE_BOOTS
                        || object_type == LEVITATION_BOOTS
                        || object_type == HELM_OF_OPPOSITE_ALIGNMENT
                        || object_type == GAUNTLETS_OF_FUMBLING
                        || self.rng.below(11) == 0)
                {
                    self.curse(object);
                    let special = -self.hero.random_exponential(&mut self.rng, 3);
                    self.object_mut(object).special = special as i8;
                } else if self.rng.below(10) == 0 {
                    let blessed = self.rng.below(2) != 0;
                    let special = self.hero.random_exponential(&mut self.rng, 3);
                    let o = self.object_mut(object);
                    o.blessed = blessed;
                    o.special = special as i8;
                } else {
                    self.bless_or_curse(object, 10);
                }
                if allow_artifact && self.rng.below(40 + 10 * self.catalog.artifact_count()) == 0 {
                    object = self.make_artifact(object, 99, true);
                }
                let hero_level = self.hero.level;
                if self.hero_extras.role_is(PM_SAMURAI)
                    && self.object(object).kind == SPLINT_MAIL
                    && (self.clock.moves <= 1 || self.topology.in_quest(hero_level))
                {
                    let o = self.object_mut(object);
                    o.erosion_proof = true;
                    o.erosion_proof_known = true;
                }
            }
            WAND_CLASS => {
                let special = if object_type == WAN_WISHING {
                    1
                } else if object_type == WAN_STASIS {
                    self.rng.range(4, 3)
                } else {
                    let base = if self.catalog.class_of_type(object_type).direction
                        == crate::object::types::NODIR
                    {
                        11
                    } else {
                        4
                    };
                    self.rng.range(5, base)
                };
                self.object_mut(object).special = special as i8;
                self.bless_or_curse(object, 17);
                self.object_mut(object).recharge_count = 0;
            }
            RING_CLASS => {
                if self.catalog.class_of_type(object_type).charged {
                    self.bless_or_curse(object, 3);
                    if self.rng.below(10) != 0 {
                        let sign = self.objects.blessing_sign(object);
                        let special = if self.rng.below(10) != 0 && sign != 0 {
                            sign * self.hero.random_exponential(&mut self.rng, 3)
                        } else if self.rng.below(2) != 0 {
                            self.hero.random_exponential(&mut self.rng, 3)
                        } else {
                            -self.hero.random_exponential(&mut self.rng, 3)
                        };
                        self.object_mut(object).special = special as i8;
                    }
                    if self.object(object).special == 0 {
                        let special = self.rng.below(4) - self.rng.below(3);
                        self.object_mut(object).special = special as i8;
                    }
                    if self.object(object).special < 0 && self.rng.below(5) != 0 {
                        self.curse(object);
                    }
                } else if self.rng.below(10) != 0
                    && (object_type == RIN_TELEPORTATION
                        || object_type == RIN_POLYMORPH
                        || object_type == RIN_AGGRAVATE_MONSTER
                        || object_type == RIN_HUNGER
                        || self.rng.below(9) == 0)
                {
                    self.curse(object);
                }
            }
            ROCK_CLASS => {
                if object_type == STATUE {
                    let species = self.random_monster_species();
                    self.object_mut(object).corpse_species = species;
                    let difficulty = self.hero.level_difficulty(&self.topology);
                    if !self.catalog.monster_types[species as usize].is_very_small()
                        && self.rng.below(difficulty / 2 + 10) > 10
                    {
                        let book = self.make_random_object(SPBOOK_NO_NOVEL, false);
                        self.add_to_container(object, book);
                    }
                }
            }
            COIN_CLASS => {}
            _ => game_panic(format_args!(
                "mksobj tried to make type {}, class {let_}.",
                object_type.0
            )),
        }
        self.add_random_erosion(object);
        if self.objects.is_permanently_poisoned(object) {
            self.object_mut(object).trapped = true;
        }
        object
    }

    /// The tool part of [`Game::make_object_init`].
    fn make_object_init_tool(&mut self, object: ObjectId, object_type: ObjectTypeId) {
        match object_type {
            TALLOW_CANDLE | WAX_CANDLE => {
                let cost = i64::from(self.catalog.class_of_type(object_type).cost);
                let quantity = 1 + if self.rng.below(2) != 0 {
                    i64::from(self.rng.below(7))
                } else {
                    0
                };
                let o = self.object_mut(object);
                o.special = 1;
                o.age = 20 * cost;
                o.lit = false;
                o.quantity = quantity;
                self.bless_or_curse(object, 5);
            }
            BRASS_LANTERN | OIL_LAMP => {
                let age = i64::from(self.rng.range(500, 1000));
                let o = self.object_mut(object);
                o.special = 1;
                o.age = age;
                o.lit = false;
                self.bless_or_curse(object, 5);
            }
            MAGIC_LAMP => {
                let o = self.object_mut(object);
                o.special = 1;
                o.lit = false;
                self.bless_or_curse(object, 2);
            }
            CHEST | LARGE_BOX | ICE_BOX | SACK | OILSKIN_SACK | BAG_OF_HOLDING => {
                if object_type == CHEST || object_type == LARGE_BOX {
                    let was_locked = self.rng.below(5) != 0;
                    let was_trapped = self.rng.below(10) == 0;
                    let trap_known = was_trapped && self.rng.below(100) == 0;
                    let o = self.object_mut(object);
                    o.locked = was_locked;
                    o.trapped = was_trapped;
                    o.trap_known = trap_known;
                }
                self.fill_box_contents(object);
            }
            EXPENSIVE_CAMERA | TINNING_KIT | MAGIC_MARKER => {
                let special = self.rng.range(70, 30);
                self.object_mut(object).special = special as i8;
            }
            CAN_OF_GREASE => {
                let special = self.rng.range(21, 5);
                self.object_mut(object).special = special as i8;
                self.bless_or_curse(object, 10);
            }
            CRYSTAL_BALL => {
                let special = self.rng.range(5, 3);
                self.object_mut(object).special = special as i8;
                self.bless_or_curse(object, 2);
            }
            HORN_OF_PLENTY | BAG_OF_TRICKS => {
                let special = self.rng.range(18, 3);
                self.object_mut(object).special = special as i8;
            }
            FIGURINE => {
                let mut tries = 0;
                loop {
                    let species = self.random_monster_species_adjusted(5, 10);
                    self.object_mut(object).corpse_species = species;
                    let human = self.catalog.monster_types[species as usize].is_human();
                    let again = tries < 30;
                    tries += 1;
                    if !(human && again) {
                        break;
                    }
                }
                self.bless_or_curse(object, 4);
            }
            BELL_OF_OPENING => self.object_mut(object).special = 3,
            MAGIC_FLUTE | MAGIC_HARP | FROST_HORN | FIRE_HORN | DRUM_OF_EARTHQUAKE => {
                let special = self.rng.range(5, 4);
                self.object_mut(object).special = special as i8;
            }
            _ => {}
        }
    }

    /// Makes an object of type `object_type`, initialized by its type with
    /// `init`, possibly an artifact with `allow_artifact`; it is free (on no list).
    /// C: mkobj.c:mksobj()
    pub fn make_object(
        &mut self,
        object_type: ObjectTypeId,
        init: bool,
        allow_artifact: bool,
    ) -> ObjectId {
        let let_ = self.catalog.class_of_type(object_type).class;
        let o_id = self.context.next_id(&mut self.rng);
        let object = self.objects.insert(Object {
            age: self.clock.moves.max(1),
            id: o_id,
            quantity: 1,
            class: let_,
            kind: object_type,
            location: OBJ_FREE,
            ..Object::default()
        });
        self.objects.unknow_object(&self.catalog, object);
        let o = self.object_mut(object);
        o.corpse_species = i32::from(NON_PM.0);
        o.lua_reference_count = 0;
        o.previously_picked_up = false;

        let mut object = object;
        if init {
            object = self.make_object_init(object, allow_artifact);
        }
        self.mandatory_initializations(object)
    }

    /// What every new object needs, initialized by its type or not: a
    /// monster type for corpses, statues and figurines, timers, a novel's
    /// title, a unique object's artifact, and its weight.
    /// C: mkobj.c:mandatory_initializations()
    fn mandatory_initializations(&mut self, object: ObjectId) -> ObjectId {
        let mut object = object;
        let o = self.object(object);
        let kind = if o.class == POTION_CLASS && o.kind != POT_OIL {
            POT_WATER
        } else {
            o.kind
        };
        if kind == CORPSE && self.object(object).corpse_species == i32::from(NON_PM.0) {
            let mut species = undead_to_corpse(self.random_monster_species());
            if self.catalog.monster_vitals[species as usize]
                .flags
                .intersects(STATUS_NO_CORPSE | G_GONE)
            {
                species = i32::from(self.hero_extras.role.species.0);
            }
            self.object_mut(object).corpse_species = species;
        }
        if matches!(kind, CORPSE | STATUE | FIGURINE) {
            if self.object(object).corpse_species == i32::from(NON_PM.0) {
                let species = self.random_monster_species();
                self.object_mut(object).corpse_species = species;
            }
            let species = self.object(object).corpse_species;
            if species != i32::from(NON_PM.0) {
                let monster_type = self.catalog.monster_types[species as usize];
                let special = if monster_type.is_neuter() {
                    CORPSTAT_NEUTER
                } else if monster_type.is_female() {
                    CORPSTAT_FEMALE
                } else if monster_type.is_male() {
                    CORPSTAT_MALE
                } else if self.rng.below(2) != 0 {
                    CORPSTAT_FEMALE
                } else {
                    CORPSTAT_MALE
                };
                self.object_mut(object).special = special;
            }
        }
        match kind {
            CORPSE | STATUE | FIGURINE | EGG => {
                let id = self.object(object).corpse_species;
                self.set_corpse_species(object, id);
            }
            BOULDER => self.object_mut(object).corpse_species = 0,
            POT_OIL => {
                let o = self.object_mut(object);
                o.age = MAX_OIL_IN_FLASK;
                o.corpse_species = 0;
            }
            POT_WATER | LEASH => self.object_mut(object).corpse_species = 0,
            SPE_NOVEL => {
                let mut novel_index = -1;
                let title = novel_title(&mut self.rng, &mut novel_index);
                self.object_mut(object).corpse_species = novel_index;
                object = self.name_object(object, title, ONAME_NO_FLAGS);
            }
            _ => {}
        }

        if self.catalog.class_of_type(self.object(object).kind).unique
            && self.object(object).artifact == 0
        {
            object = self.make_artifact(object, 99, false);
        }
        self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        object
    }

    /// Sets the monster type of corpse, figurine, egg or tin `object`, and
    /// restarts its timers.
    /// C: mkobj.c:set_corpsenm()
    pub(crate) fn set_corpse_species(&mut self, object: ObjectId, id: i32) {
        let o = self.object(object);
        let old_id = o.corpse_species;
        let mut when = 0;
        if o.timer_count != 0 {
            if o.kind == EGG {
                when = self.stop_timer(crate::timer::HATCH_EGG, TimerArg::Object(object));
            } else {
                self.object_stop_timers(object);
            }
        }
        let o = self.object(object);
        if o.kind == CORPSE
            && o.nutrition_left != 0
            && self.catalog.monster_types[old_id as usize].corpse_nutrition
                != self.catalog.monster_types[id as usize].corpse_nutrition
        {
            let nutrition_left = i64::from(o.nutrition_left)
                * i64::from(self.catalog.monster_types[id as usize].corpse_nutrition)
                / i64::from(self.catalog.monster_types[old_id as usize].corpse_nutrition);
            self.object_mut(object).nutrition_left = nutrition_left as u32;
        }
        self.object_mut(object).corpse_species = id;
        match self.object(object).kind {
            CORPSE => {
                self.start_corpse_timeout(object);
                self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
            }
            FIGURINE => {
                let carried = matches!(self.object(object).location, OBJ_INVENT | OBJ_MINVENT);
                if id != i32::from(NON_PM.0) && !self.catalog.dead_species(id, true) && carried {
                    self.attach_figurine_transform_timeout(object);
                }
                self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
            }
            EGG => {
                if id != i32::from(NON_PM.0) && !self.catalog.dead_species(id, true) {
                    self.attach_egg_hatch_timeout(object, when);
                }
            }
            _ => self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32,
        }
    }

    /// Starts the timer that makes corpse `body` rot away, revive or rise
    /// as a zombie.
    /// C: mkobj.c:start_corpse_timeout()
    pub(crate) fn start_corpse_timeout(&mut self, body: ObjectId) {
        let corpse_species = self.object(body).corpse_species;
        if corpse_species == i32::from(PM_LIZARD.0) || corpse_species == i32::from(PM_LICHEN.0) {
            return;
        }
        let mut action = ROT_CORPSE;
        let rot_adjust = if self.level_generation.making_level {
            25
        } else {
            10
        };
        let age = self.clock.moves.max(1) - self.object(body).age;
        let mut when = if age > ROT_AGE {
            i64::from(rot_adjust)
        } else {
            ROT_AGE - age
        };
        let hero_level = self.hero.experience_level;
        when += i64::from(self.rng.rnz_distribution(rot_adjust, hero_level) - rot_adjust);

        let monster_type = self.catalog.monster_types[corpse_species as usize];
        if monster_type.is_rider() {
            action = REVIVE_MON;
            when = self.objects.rider_revival_time(&mut self.rng, body, false);
        } else if monster_type.symbol == S_TROLL {
            for age in 2..=TAINT_AGE {
                if self.rng.below(TROLL_REVIVE_CHANCE) == 0 {
                    action = REVIVE_MON;
                    when = age;
                    break;
                }
            }
        } else if self.context.zombify
            && zombie_form(&monster_type) != i32::from(NON_PM.0)
            && self.object(body).corrosion == 0
        {
            action = ZOMBIFY_MON;
            when = i64::from(self.rng.range(15, 5));
        }
        self.start_timer(when, TIMER_OBJECT, action, TimerArg::Object(body));
    }

    /// Starts the timer that shrinks glob `object`, after `when` turns or a
    /// random 23 to 27.
    ///
    /// C reports a non-glob with impossible() and makes no timer.
    /// C: mkobj.c:start_glob_timeout()
    pub(crate) fn start_glob_timeout(&mut self, object: ObjectId, when: i64) {
        if !self.object(object).globby {
            return;
        }
        if self.object(object).timer_count != 0 {
            self.stop_timer(SHRINK_GLOB, TimerArg::Object(object));
        }
        let mut when = when;
        if when < 1 {
            when = 25 + i64::from(self.rng.below(5)) - 2;
        }
        self.start_timer(when, TIMER_OBJECT, SHRINK_GLOB, TimerArg::Object(object));
    }

    /// What follows a change to whether `object`, which shone as far as
    /// `old_light`, is blessed or cursed.
    /// C: mkobj.c:bless()
    fn blessing_changed(&mut self, object: ObjectId, old_light: i16) {
        let o = self.object(object);
        if o.location == OBJ_INVENT && self.objects.confers_luck(&self.catalog, object) {
            self.set_luck_bonus();
        } else if o.kind == BAG_OF_HOLDING {
            self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        }
        if self.object(object).lit {
            self.adjust_artifact_light(object, old_light);
        }
        self.maybe_reset_magic_key(object);
    }

    /// C: mkobj.c:bless()
    pub(crate) fn bless(&mut self, object: ObjectId) {
        if self.object(object).class == COIN_CLASS {
            return;
        }
        let old_light = self
            .objects
            .light_before_blessing(&self.hero_extras, object);
        let o = self.object_mut(object);
        o.cursed = false;
        o.blessed = true;
        if o.kind == FIGURINE && o.timer_count != 0 {
            self.stop_timer(crate::timer::FIG_TRANSFORM, TimerArg::Object(object));
        }
        self.blessing_changed(object, old_light);
    }

    /// C: mkobj.c:curse()
    pub(crate) fn curse(&mut self, object: ObjectId) {
        if self.object(object).class == COIN_CLASS {
            return;
        }
        let old_light = self
            .objects
            .light_before_blessing(&self.hero_extras, object);
        let o = self.object_mut(object);
        let already_cursed = o.cursed;
        o.blessed = false;
        o.cursed = true;
        if self.hero_extras.worn.weapon == Some(object)
            && self.objects.bimanual(&self.catalog, object)
        {
            self.context.reset_take_off();
        }
        if self.hero_extras.worn.swap_weapon == Some(object) && self.hero.two_weapon {
            self.drop_swap_weapon();
        }
        self.blessing_changed(object, old_light);
        let o = self.object(object);
        if o.kind == FIGURINE
            && o.corpse_species != i32::from(NON_PM.0)
            && !self.catalog.dead_species(o.corpse_species, true)
            && matches!(self.object(object).location, OBJ_INVENT | OBJ_MINVENT)
        {
            self.attach_figurine_transform_timeout(object);
        }
        if !already_cursed && self.object(object).class == SPBOOK_CLASS {
            self.book_cursed(object);
        }
    }

    /// C: mkobj.c:unbless()
    pub(crate) fn unbless(&mut self, object: ObjectId) {
        let old_light = self
            .objects
            .light_before_blessing(&self.hero_extras, object);
        self.object_mut(object).blessed = false;
        self.blessing_changed(object, old_light);
    }

    /// C: mkobj.c:uncurse()
    pub(crate) fn uncurse(&mut self, object: ObjectId) {
        let old_light = self
            .objects
            .light_before_blessing(&self.hero_extras, object);
        self.object_mut(object).cursed = false;
        self.blessing_changed(object, old_light);
        let o = self.object(object);
        if o.kind == FIGURINE && o.timer_count != 0 {
            self.stop_timer(crate::timer::FIG_TRANSFORM, TimerArg::Object(object));
        }
    }

    /// Randomly blesses or curses an uncursed object, with chance
    /// 1/`chance`.
    /// C: mkobj.c:blessorcurse()
    pub(crate) fn bless_or_curse(&mut self, object: ObjectId, chance: i32) {
        let o = self.object(object);
        if o.blessed || o.cursed {
            return;
        }
        if self.rng.below(chance) == 0 {
            if self.rng.below(2) == 0 {
                self.curse(object);
            } else {
                self.bless(object);
            }
        }
    }

    /// Puts free object `object` on the floor at (`x`, `y`): on top of the
    /// pile, or under any boulders there.
    /// C: mkobj.c:place_object()
    pub(crate) fn place_object(&mut self, object: ObjectId, x: i16, y: i16) {
        if self.object(object).location != OBJ_FREE {
            game_panic("place_object: obj not free");
        }
        let index = x as usize * crate::dungeon::level::ROWNO + y as usize;
        let mut top = self.level.objects_at[index];
        self.object_no_longer_held(object);
        let object_type = self.object(object).kind;
        if object_type == BOULDER && top.is_none_or(|t| self.object(t).kind != BOULDER) {
            self.display.block_point(x, y);
        }
        if let Some(t) = top
            && self.object(t).kind == BOULDER
            && object_type != BOULDER
        {
            let t = self
                .objects
                .next_here_chain(Some(t))
                .into_iter()
                .take_while(|&o| self.object(o).kind == BOULDER)
                .last()
                .expect("the top of the pile is a boulder, checked above");
            let below = self.object(t).next_here;
            self.object_mut(object).next_here = below;
            self.object_mut(t).next_here = Some(object);
        } else {
            self.object_mut(object).next_here = top.take();
            self.level.objects_at[index] = Some(object);
        }
        let floor_object = self.level.floor_objects;
        let o = self.object_mut(object);
        o.position.x = x;
        o.position.y = y;
        o.location = OBJ_FLOOR;
        o.next = floor_object;
        self.level.floor_objects = Some(object);
        // If placed outside of shop, no_charge is no longer applicable.
        if self.level_generation.shops_ready
            && self.object(object).no_charge
            && !self.is_costly_spot(x, y)
            && !self
                .owner_of(object, x, y)
                .is_some_and(|owner| self.is_costly_adjacent(owner, x, y))
        {
            self.object_mut(object).no_charge = false;
        }
        if self.object(object).timer_count != 0 {
            self.object_timer_checks(object, x, y, 0);
        }
    }

    /// Places a corridor boulder in `level` while the active `Game::level`
    /// is temporarily moved out to drive corridor generation.
    pub(crate) fn place_corridor_boulder(
        &mut self,
        level: &mut crate::dungeon::level::Level,
        object: ObjectId,
        at: Coord,
    ) {
        let Coord { x, y } = at;
        if self.object(object).location != OBJ_FREE {
            game_panic("place_object: obj not free");
        }
        assert_eq!(
            self.object(object).kind,
            BOULDER,
            "corridor generation places only the boulder it has just made"
        );
        assert_eq!(
            self.object(object).timer_count,
            0,
            "a boulder just made has no timers"
        );
        let index = x as usize * crate::dungeon::level::ROWNO + y as usize;
        let top = level.objects_at[index];
        self.object_no_longer_held(object);
        self.object_mut(object).next_here = top;
        level.objects_at[index] = Some(object);
        let floor_object = level.floor_objects;
        let o = self.object_mut(object);
        o.position.x = x;
        o.position.y = y;
        o.location = OBJ_FLOOR;
        o.next = floor_object;
        level.floor_objects = Some(object);
        level.objects.push(crate::dungeon::level::LevelObject {
            kind: nethack_data::tables::ids::BOULDER,
            position: nethack_data::support::coord::Coord { x, y },
        });
    }

    /// Adjusts the rot timers of the objects at (`x`, `y`), and of those
    /// buried there with `do_buried`, for the ice there coming or going.
    /// C: mkobj.c:obj_ice_effects()
    pub(crate) fn object_ice_effects(&mut self, x: i16, y: i16, do_buried: bool) {
        let here = self.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
        for object in self.objects.next_here_chain(here) {
            if self.objects.get(object).timer_count != 0 {
                self.object_timer_checks(object, x, y, 0);
            }
        }
        if do_buried {
            for object in self.objects.object_chain(self.level.buried_objects) {
                let o = self.objects.get(object);
                if o.position == (Coord { x, y }) && o.timer_count != 0 {
                    self.object_timer_checks(object, x, y, 0);
                }
            }
        }
    }

    /// Slows a corpse's rot or revival while it lies on ice, and undoes
    /// that when it leaves (or when `force` is negative).
    /// C: mkobj.c:obj_timer_checks()
    fn object_timer_checks(&mut self, object: ObjectId, x: i16, y: i16, force: i32) {
        let o = self.object(object);
        let on_floor = o.location == OBJ_FLOOR;
        let buried = o.location == OBJ_BURIED;
        let arg = TimerArg::Object(object);
        let mut action = ROT_CORPSE;
        let mut turns_left = 0;
        let mut restart_timer = false;
        let on_ice_here = (on_floor || buried) && self.level.is_ice(x, y);
        if o.kind == CORPSE && on_ice_here {
            turns_left = self.stop_timer(action, arg);
            if turns_left == 0 {
                action = REVIVE_MON;
                turns_left = self.stop_timer(action, arg);
            }
            if turns_left != 0 {
                let moves = self.clock.moves;
                let o = self.object_mut(object);
                o.recharge_count = 1; // C `on_ice`
                turns_left *= ROT_ICE_ADJUSTMENT;
                restart_timer = true;
                let age = moves - o.age;
                o.age = moves - age * ROT_ICE_ADJUSTMENT;
            }
        } else if force < 0 || (o.kind == CORPSE && o.recharge_count != 0 && !on_ice_here) {
            turns_left = self.stop_timer(action, arg);
            if turns_left == 0 {
                action = REVIVE_MON;
                turns_left = self.stop_timer(action, arg);
            }
            if turns_left != 0 {
                let moves = self.clock.moves;
                let o = self.object_mut(object);
                o.recharge_count = 0;
                turns_left /= ROT_ICE_ADJUSTMENT;
                restart_timer = true;
                let age = moves - o.age;
                o.age += age * (ROT_ICE_ADJUSTMENT - 1) / ROT_ICE_ADJUSTMENT;
            }
        }
        if restart_timer {
            self.start_timer(turns_left, TIMER_OBJECT, action, arg);
        }
    }

    /// Reverts a crysknife that nobody holds to a worm tooth, usually.
    /// C: do.c:obj_no_longer_held()
    pub(crate) fn object_no_longer_held(&mut self, object: ObjectId) {
        for content in self.objects.object_chain(self.object(object).contents) {
            self.object_no_longer_held(content);
        }
        if self.object(object).kind == CRYSKNIFE
            && (!self.object(object).erosion_proof || self.rng.below(10) == 0)
        {
            // If monsters aren't moving, assume player is responsible.
            if !self.context.action.monster_moving {
                self.pay_for_alteration(object, crate::shop::goods::Alteration::Degrade);
            }
            let o = self.object_mut(object);
            o.kind = WORM_TOOTH;
            o.erosion_proof = false;
        }
    }

    /// Takes floor object `object` off the floor.
    /// C: mkobj.c:remove_object()
    pub(crate) fn remove_object(&mut self, object: ObjectId) {
        let o = self.object(object);
        if o.location != OBJ_FLOOR {
            game_panic("remove_object: not on floor");
        }
        let index = o.position.x as usize * crate::dungeon::level::ROWNO + o.position.y as usize;
        let mut head = self.level.objects_at[index];
        self.objects.extract_next_here(object, &mut head);
        self.level.objects_at[index] = head;
        let mut floor_object = self.level.floor_objects;
        self.objects.extract_from_chain(object, &mut floor_object);
        self.level.floor_objects = floor_object;
        if self.object(object).kind == BOULDER {
            let (x, y) = (
                self.object(object).position.x,
                self.object(object).position.y,
            );
            self.recalculate_block_point(x, y);
        }
        if self.object(object).timer_count != 0 {
            let (x, y) = (
                self.object(object).position.x,
                self.object(object).position.y,
            );
            self.object_timer_checks(object, x, y, 0);
        }
    }

    /// Takes `object` off whatever list it is on.
    /// C: mkobj.c:obj_extract_self()
    pub(crate) fn extract_object(&mut self, object: ObjectId) {
        let o = self.object(object);
        match o.location {
            OBJ_FREE | OBJ_LUAFREE | OBJ_DELETED => {}
            OBJ_FLOOR => self.remove_object(object),
            OBJ_CONTAINED => {
                let container = o
                    .container
                    .expect("an object whose location is OBJ_CONTAINED has a container");
                let mut head = self.object(container).contents;
                self.objects.extract_from_chain(object, &mut head);
                self.object_mut(container).contents = head;
                self.objects.container_weight(&self.catalog, container);
                self.object_mut(object).container = None;
            }
            OBJ_MINVENT => {
                let monster = o
                    .carrier
                    .expect("an object whose location is OBJ_MINVENT has a carrier");
                let mut head = self.monsters.get(monster).inventory;
                self.objects.extract_from_chain(object, &mut head);
                self.monsters.get_mut(monster).inventory = head;
                self.object_mut(object).carrier = None;
            }
            OBJ_MIGRATING => {
                let mut head = self.off_level_lists.migrating_objects;
                self.objects.extract_from_chain(object, &mut head);
                self.off_level_lists.migrating_objects = head;
            }
            OBJ_BURIED => {
                let mut head = self.level.buried_objects;
                self.objects.extract_from_chain(object, &mut head);
                self.level.buried_objects = head;
            }
            OBJ_ONBILL => {
                let mut head = self.off_level_lists.bill_objects;
                self.objects.extract_from_chain(object, &mut head);
                self.off_level_lists.bill_objects = head;
            }
            OBJ_INVENT => self.remove_from_inventory(object),
            where_ => game_panic(format_args!("obj_extract_self, where={where_}")),
        }
    }

    /// Gives free object `object` to monster `monster`, merging it into a stack
    /// it has if possible; true if it merged (and `object` is gone).
    /// C: mkobj.c:add_to_minv()
    pub(crate) fn add_to_monster_inventory(&mut self, monster: MonsterId, item: ObjectId) -> bool {
        if self.object(item).location != OBJ_FREE {
            game_panic("add_to_minv: obj not free");
        }
        for object in self
            .objects
            .object_chain(self.monsters.get(monster).inventory)
        {
            if self.merged(object, item).is_some() {
                return true;
            }
        }
        let head = self.monsters.get(monster).inventory;
        let o = self.object_mut(item);
        o.location = OBJ_MINVENT;
        o.carrier = Some(monster);
        o.next = head;
        self.monsters.get_mut(monster).inventory = Some(item);
        false
    }

    /// Puts free object `object` into `container`, merging it into a stack
    /// there if possible, and returns the object it ended up as. The
    /// container's weight is not updated.
    /// C: mkobj.c:add_to_container()
    pub(crate) fn add_to_container(&mut self, container: ObjectId, item: ObjectId) -> ObjectId {
        if self.object(item).location != OBJ_FREE {
            game_panic("add_to_container: obj not free");
        }
        let container_location = self.object(container).location;
        if container_location != OBJ_INVENT && container_location != OBJ_MINVENT {
            self.object_no_longer_held(item);
        }
        for object in self.objects.object_chain(self.object(container).contents) {
            if let Some(merged) = self.merged(object, item) {
                return merged;
            }
        }
        let head = self.object(container).contents;
        let o = self.object_mut(item);
        o.location = OBJ_CONTAINED;
        o.container = Some(container);
        o.next = head;
        self.object_mut(container).contents = Some(item);
        item
    }

    /// Makes an object that migrates to the next monster made with the
    /// `M2_*` flags `flags2`.
    /// C: mkobj.c:mksobj_migr_to_species()
    pub(crate) fn make_object_migrating_to_species(
        &mut self,
        object_type: ObjectTypeId,
        flags2: MonsterFlags2,
        init: bool,
        artifact: bool,
    ) -> ObjectId {
        use crate::action::drop::MIGR_TO_SPECIES;
        let object = self.make_object(object_type, init, artifact);
        self.add_to_migration(object);
        let o = self.objects.get_mut(object);
        // C keeps a migrating object's destination in its worn mask.
        o.worn_mask = WornSlots::from_bits_retain(MIGR_TO_SPECIES);
        // C `migr_species`, an alias of `corpse_species`.
        o.corpse_species = flags2.bits() as i32;
        object
    }

    /// Sends free object `object` to the migrating list, from the hero's level.
    /// C: mkobj.c:add_to_migration()
    pub(crate) fn add_to_migration(&mut self, object: ObjectId) {
        let o = self.object(object);
        if o.location != OBJ_FREE {
            game_panic("add_to_migration: obj not free");
        }
        // C also stops the hero unlocking a container that leaves (Phase
        // 7.4.5).
        let (head, hero_level) = (self.off_level_lists.migrating_objects, self.hero.level);
        let o = self.object_mut(object);
        o.no_charge = false;
        o.location = OBJ_MIGRATING;
        o.next = head;
        o.migrating_from_dungeon = hero_level.dungeon;
        o.migrating_from_level = hero_level.level;
        self.off_level_lists.migrating_objects = Some(object);
    }

    /// Whether free object `object` can join stack `otmp`.
    /// C: invent.c:mergable()
    pub(crate) fn mergeable(&self, object: ObjectId, item: ObjectId) -> bool {
        let (a, b) = (self.object(object), self.object(item));
        if object == item
            || b.kind != a.kind
            || b.no_merge
            || a.no_merge
            || !self.catalog.class_of_type(b.kind).merge
        {
            return false;
        }
        if b.class == COIN_CLASS {
            return true;
        }
        if b.cursed != a.cursed || b.blessed != a.blessed {
            return false;
        }
        if b.how_lost == LOST_EXPLODING || a.how_lost == LOST_EXPLODING {
            return false;
        }
        if a.how_lost != LOST_NONE && b.how_lost != a.how_lost {
            return false;
        }
        if b.globby {
            return true;
        }
        let blind = self.hero.blind_or_hallucinating();
        if b.unpaid != a.unpaid
            || b.special != a.special
            || b.no_charge != a.no_charge
            || b.lock_broken != a.lock_broken
            || b.trapped != a.trapped
            || b.lit != a.lit
        {
            return false;
        }
        if b.class == FOOD_CLASS && (b.nutrition_left != a.nutrition_left || b.erosion != a.erosion)
        {
            return false;
        }
        if b.description_known != a.description_known
            || (b.buc_known != a.buc_known && !self.hero_extras.role_is(PM_CLERIC) && blind)
            || b.erosion != a.erosion
            || b.corrosion != a.corrosion
            || b.greased != a.greased
        {
            return false;
        }
        if self.objects.erosion_matters(&self.catalog, item)
            && (b.erosion_proof != a.erosion_proof
                || (b.erosion_proof_known != a.erosion_proof_known && blind))
        {
            return false;
        }
        if matches!(b.kind, CORPSE | EGG | TIN) && b.corpse_species != a.corpse_species {
            return false;
        }
        if (b.kind == EGG
            && (b.timer_count != 0 || a.timer_count != 0)
            && !self.context.rejoining_split_eggs(b, a))
            || (b.kind == CORPSE
                && a.corpse_species >= i32::from(LOW_PM.0)
                && self.catalog.monster_types[a.corpse_species as usize].is_reviver())
        {
            return false;
        }
        if is_candle(b.kind) && b.age / 25 != a.age / 25 {
            return false;
        }
        if b.kind == POT_OIL && b.lit {
            return false;
        }
        if b.unpaid && !self.monsters.has_same_price(&self.level, object, item) {
            return false;
        }
        fn extra(o: &Object) -> Option<&ObjectExtensions> {
            o.extensions.as_deref()
        }
        let has_monster = |o: &Object| extra(o).is_some_and(|x| x.monster.is_some());
        let has_monster_id = |o: &Object| extra(o).is_some_and(|x| x.monster_id != 0);
        if has_monster(b) || has_monster_id(b) || has_monster(a) || has_monster_id(a) {
            return false;
        }
        fn name(o: &Object) -> &str {
            extra(o).and_then(|x| x.name.as_deref()).unwrap_or("")
        }
        let (object_name, artifact_name) = (name(b), name(a));
        if (object_name.len() != artifact_name.len()
            && ((!object_name.is_empty() && !artifact_name.is_empty()) || b.kind == CORPSE))
            || (!object_name.is_empty()
                && !artifact_name.is_empty()
                && artifact_name.as_bytes()[..object_name.len().min(artifact_name.len())]
                    != object_name.as_bytes()[..object_name.len().min(artifact_name.len())])
        {
            return false;
        }
        fn mail_command(o: &Object) -> Option<&str> {
            extra(o).and_then(|x| x.mail_command.as_deref())
        }
        if mail_command(b) != mail_command(a) {
            return false;
        }
        if b.kind == SCR_MAIL && b.special > 0 && (b.id % 2) != (a.id % 2) {
            return false;
        }
        if b.artifact != a.artifact {
            return false;
        }
        if b.known != a.known && blind {
            return false;
        }
        true
    }

    /// Merges stack `item` into object `object` if they are mergeable,
    /// freeing `item`, and returns the stack it became.
    /// C: invent.c:merged()
    pub(crate) fn merged(&mut self, object: ObjectId, item: ObjectId) -> Option<ObjectId> {
        if !self.mergeable(object, item) {
            return None;
        }
        let b = self.object(item).clone();
        let globs = b.globby;
        let a = self.object_mut(object);
        if !b.lit && !globs {
            a.age = (a.age * a.quantity + b.age * b.quantity) / (a.quantity + b.quantity);
        }
        if !globs {
            a.quantity += b.quantity;
        }
        if a.class == COIN_CLASS {
            a.buc_known = false;
        }
        if !globs {
            self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        }
        let artifact_name = self
            .object(object)
            .extensions
            .as_ref()
            .and_then(|x| x.name.as_ref());
        if artifact_name.is_none()
            && let Some(name) = b.extensions.as_ref().and_then(|x| x.name.clone())
        {
            self.name_object(object, &name, ONAME_SKIP_INVUPD);
        }
        self.extract_object(item);
        if b.previously_picked_up && self.object(object).location == OBJ_INVENT {
            self.object_mut(object).previously_picked_up = true;
        }
        if b.lit {
            self.object_merge_light_sources(item, object);
        }
        if b.timer_count != 0 {
            self.object_stop_timers(item);
        }
        let cleric = self.hero_extras.role_is(PM_CLERIC);
        let a = self.object_mut(object);
        let mut discovered = false;
        if b.known != a.known {
            a.known = true;
            discovered = true;
        }
        if b.erosion_proof_known != a.erosion_proof_known {
            a.erosion_proof_known = true;
            if a.erosion_proof {
                discovered = true;
            }
        }
        if b.buc_known != a.buc_known {
            a.buc_known = true;
            if !cleric {
                discovered = true;
            }
        }
        if b.bypass {
            a.bypass = true;
        }
        if globs {
            self.report_globs_merging(object, item);
            self.absorb_glob(object, item);
            return Some(object);
        }
        let a = self.object_mut(object);
        let carried = a.location == OBJ_INVENT;
        let tell = discovered
            && a.location == OBJ_INVENT
            && b.how_lost != LOST_THROWN
            && a.how_lost != LOST_THROWN;
        if !b.worn_mask.is_empty() && carried {
            // #adjust merging wielded stacks: the better slot wins.
            let both = self.object(object).worn_mask | b.worn_mask;
            let weapon_slot = [W_WEP, W_SWAPWEP, W_QUIVER]
                .into_iter()
                .find(|&w| both.contains(w));
            // Only a damaged file has the hero wear a stack that merges
            // elsewhere.
            let worn_mask = weapon_slot.unwrap_or_else(|| {
                self.impossible(&format!("merging strangely worn items ({:x})", both.bits()));
                self.object(object).worn_mask
            });
            if self.object(object).worn_mask.intersects(!worn_mask) {
                self.set_not_worn(Some(object));
            }
            self.set_worn(Some(object), worn_mask);
            self.set_not_worn(Some(item));
        }
        if tell {
            self.print_message("You learn more about your items by comparing them.");
        }
        let object = self
            .delete_object(item, Some(object))
            .expect("delete_object() keeps an object for a bill only when it merges into none");
        Some(object)
    }

    /// Merges a floor object into a compatible stack at the same location,
    /// and returns the object it is then (its id can change in a merge).
    /// C: invent.c:stackobj()
    pub(crate) fn stack_object(&mut self, object: ObjectId) -> ObjectId {
        let position = self.object(object);
        let index = position.position.x as usize * crate::dungeon::level::ROWNO
            + position.position.y as usize;
        for other in self.objects.next_here_chain(self.level.objects_at[index]) {
            if other != object
                && let Some(stack) = self.merged(object, other)
            {
                return stack;
            }
        }
        object
    }

    /// Frees object `object`, which is on no list. When it was merged into
    /// stack `merge` and its id gives a higher shop price, the stack takes
    /// its id; returns `merge`'s id after that.
    ///
    /// What the hero still owes for stays on the bill.
    /// C: shk.c:obfree()
    pub(crate) fn delete_object(
        &mut self,
        object: ObjectId,
        merge: Option<ObjectId>,
    ) -> Option<ObjectId> {
        let o = self.object(object);
        let (kind, class, species) = (o.kind, o.class, o.corpse_species);
        if kind == LEASH && species != 0 {
            self.release_leash(object);
        }
        if class == FOOD_CLASS {
            self.food_disappears(object);
        }
        if class == SPBOOK_CLASS {
            self.book_disappears(object);
        }
        if self.object(object).contents.is_some() {
            self.delete_contents(object);
        }
        // Only on a level with a shop can it be on a bill.
        let mut on_bill = false;
        if self.level.has_shop {
            match self.keep_for_bill(object, merge) {
                crate::shop::goods::BillOutcome::Kept => return None,
                crate::shop::goods::BillOutcome::Merged => on_bill = true,
                crate::shop::goods::BillOutcome::NotOnBill => {}
            }
        }
        let o = self.free_object(object);
        let merge = merge?;
        if on_bill {
            return Some(merge);
        }
        if self.catalog.object_id_price_adjustment(&o, o.id)
            > self
                .catalog
                .object_id_price_adjustment(self.object(merge), self.object(merge).id)
        {
            self.change_object_id(merge, object);
            return Some(object);
        }
        Some(merge)
    }

    /// Frees object `object`, which is on no list, removes it from the store
    /// and returns it. A Lua script that still refers to it then sees no
    /// object, as C's `OBJ_LUAFREE` makes it.
    ///
    /// C stages the memory on a deletion list, which has no visible effect.
    /// C: mkobj.c:dealloc_obj()
    /// C: light.c:obj_sheds_light()
    pub(crate) fn free_object(&mut self, object: ObjectId) -> Object {
        let o = self.object(object);
        if !((o.location == OBJ_FREE || o.location == OBJ_LUAFREE)
            && o.next.is_none()
            && o.contents.is_none())
        {
            game_panic("dealloc_obj: obj not free");
        }
        if o.timer_count != 0 {
            self.object_stop_timers(object);
        }
        if self.object(object).lit {
            self.delete_light_source(
                crate::display::light::LS_OBJECT,
                crate::display::light::LightId::Object(object),
            );
            self.object_mut(object).lit = false;
        }
        self.context.abandon_lock_of(&self.objects, Some(object));
        for held in [
            &mut self.context.loop_state.thrown_object,
            &mut self.context.loop_state.kicked_object,
            &mut self.context.loop_state.current_wand,
        ] {
            held.take_if(|o| *o == object);
        }
        let tin = &mut self.context.action.tin;
        if tin.tin == Some(object) {
            tin.tin = None;
            tin.tin_id = 0;
        }
        let o = self.object_mut(object);
        if o.kind == BOULDER {
            o.corpse_species = 0; // C `next_boulder`
        }
        let object_id = o.id;
        let split = &mut self.context.action.object_split;
        if object_id == split.parent_id || object_id == split.child_id {
            split.parent_id = 0;
            split.child_id = 0;
        }
        if self.object(object).lua_reference_count != 0 {
            // C keeps it as OBJ_LUAFREE for the script's references, which
            // then see no object; the port marks those references instead.
            for slot in self.level_generation.lua_object_slots.iter_mut().flatten() {
                if *slot == Some(object) {
                    *slot = None;
                }
            }
            self.object_mut(object).location = OBJ_LUAFREE;
        }
        self.objects.remove(object)
    }

    /// Gives object `old` the id `new`, as C does by assigning `o_id`,
    /// and repoints every link to it: its list, its contents' back-links,
    /// its carrier's weapon and its timers.
    fn change_object_id(&mut self, old: ObjectId, new: ObjectId) {
        let repoint = |link: &mut Option<ObjectId>| {
            if *link == Some(old) {
                *link = Some(new);
            }
        };
        let o = self.object(old).clone();
        // The list head or predecessor that points at the object.
        let head: Option<ObjectId> = match o.location {
            OBJ_FLOOR => self.level.floor_objects,
            OBJ_CONTAINED => {
                let container = o
                    .container
                    .expect("an object whose location is OBJ_CONTAINED has a container");
                self.object(container).contents
            }
            OBJ_MINVENT => {
                let carrier = o
                    .carrier
                    .expect("an object whose location is OBJ_MINVENT has a carrier");
                self.monsters.get(carrier).inventory
            }
            OBJ_MIGRATING => self.off_level_lists.migrating_objects,
            OBJ_BURIED => self.level.buried_objects,
            OBJ_ONBILL => self.off_level_lists.bill_objects,
            OBJ_INVENT => self.hero_extras.inventory,
            _ => None,
        };
        if let Some(previous) = self
            .objects
            .object_chain(head)
            .into_iter()
            .find(|&p| self.object(p).next == Some(old))
        {
            repoint(&mut self.object_mut(previous).next);
        }
        match o.location {
            OBJ_FLOOR => {
                repoint(&mut self.level.floor_objects);
                let index =
                    o.position.x as usize * crate::dungeon::level::ROWNO + o.position.y as usize;
                let pile = self.level.objects_at[index];
                if let Some(previous) = self
                    .objects
                    .next_here_chain(pile)
                    .into_iter()
                    .find(|&p| self.object(p).next_here == Some(old))
                {
                    repoint(&mut self.object_mut(previous).next_here);
                }
                repoint(&mut self.level.objects_at[index]);
            }
            OBJ_CONTAINED => {
                let container = o
                    .container
                    .expect("an object whose location is OBJ_CONTAINED has a container");
                repoint(&mut self.object_mut(container).contents);
            }
            OBJ_MINVENT => {
                let carrier = o
                    .carrier
                    .expect("an object whose location is OBJ_MINVENT has a carrier");
                let monster = self.monsters.get_mut(carrier);
                repoint(&mut monster.inventory);
                repoint(&mut monster.weapon);
            }
            OBJ_MIGRATING => repoint(&mut self.off_level_lists.migrating_objects),
            OBJ_BURIED => repoint(&mut self.level.buried_objects),
            OBJ_ONBILL => repoint(&mut self.off_level_lists.bill_objects),
            OBJ_INVENT => repoint(&mut self.hero_extras.inventory),
            _ => {}
        }
        for content in self.objects.object_chain(o.contents) {
            self.object_mut(content).container = Some(new);
        }
        for timer in &mut self.level_extras.timers {
            if timer.argument == TimerArg::Object(old) {
                timer.argument = TimerArg::Object(new);
            }
        }
        for slot in self.level_generation.lua_object_slots.iter_mut().flatten() {
            if *slot == Some(old) {
                *slot = Some(new);
            }
        }
        self.objects.rekey(old, new);
    }

    /// Copies `first`'s name, monster, mail command and monster id to
    /// `second`.
    /// C: mkobj.c:copy_oextra()
    fn copy_extensions(&mut self, second: ObjectId, first: ObjectId) {
        let Some(x1) = self.object(first).extensions.as_deref().cloned() else {
            return;
        };
        self.object_mut(second)
            .extensions
            .get_or_insert_with(Default::default);
        if let Some(name) = &x1.name {
            self.name_object(second, name, ONAME_SKIP_INVUPD);
        }
        let x2 = self
            .object_mut(second)
            .extensions
            .as_mut()
            .expect("the extensions were made above");
        if let Some(monster) = x1.monster {
            let mut copy = monster.clone();
            copy.next = None;
            // C copies the mextra through copy_mextra().
            x2.monster = Some(copy);
        }
        if x1.mail_command.is_some() {
            x2.mail_command = x1.mail_command;
        }
        if x1.monster_id != 0 {
            x2.monster_id = x1.monster_id;
        }
    }

    /// A free copy of `object`, to keep on a bill: without its own monster,
    /// timers or place, and with an id that gives the same price.
    /// C: mkobj.c:bill_dummy_object()
    pub(crate) fn copy_object(&mut self, object: ObjectId) -> ObjectId {
        let mut new = self.object(object).clone();
        new.extensions = None;
        new.contents = None;
        new.id = self.next_object_id(object, &new);
        new.timer_count = 0;
        new.lit = false;
        new.worn_mask = WornSlots::empty();
        new.lua_reference_count = 0;
        new.location = OBJ_FREE;
        new.next = None;
        new.next_here = None;
        new.container = None;
        new.carrier = None;
        let copy = self.objects.insert(new);
        self.copy_extensions(copy, object);
        if let Some(x) = self.object_mut(copy).extensions.as_mut() {
            x.monster_id = 0;
        }
        copy
    }

    /// Splits `count` objects off stack `object` into a new stack right after it
    /// on its list, which is returned.
    /// C: mkobj.c:splitobj()
    pub fn split_object(&mut self, item: ObjectId, count: i64) -> ObjectId {
        let o = self.object(item).clone();
        if !(o.contents.is_none() && count > 0 && o.quantity > count) {
            game_panic(format_args!("splitobj [num={count} quan={}]", o.quantity));
        }
        let mut new = o.clone();
        new.extensions = None;
        let object_id = self.next_object_id(item, &new);
        new.id = object_id;
        new.timer_count = 0;
        new.lit = false;
        new.worn_mask = WornSlots::empty();
        new.quantity = count;
        new.lua_reference_count = 0;
        new.previously_picked_up = false;
        if new.location == OBJ_LUAFREE {
            new.location = OBJ_FREE;
        }
        let object = self.objects.insert(new);
        self.object_mut(item).quantity -= count;
        self.object_mut(item).weight = self.objects.weight(&self.catalog, item) as u32;
        self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        self.context.action.object_split.parent_id = o.id;
        self.context.action.object_split.child_id = object_id;
        self.object_mut(item).next = Some(object);
        if o.location == OBJ_FLOOR {
            self.object_mut(item).next_here = Some(object);
        }
        if o.unpaid {
            self.split_bill(item, object);
        }
        self.copy_extensions(object, item);
        if let Some(x) = self.object_mut(object).extensions.as_mut() {
            x.monster_id = 0;
        }
        if o.timer_count != 0 {
            self.object_split_timers(item, object);
        }
        if o.lit {
            self.object_split_light_source(item, object);
        }
        object
    }

    /// Merges carried or contained `object` with the stack it was last split
    /// from, or that was split from it: the whole stack, if so.
    /// C: mkobj.c:unsplitobj()
    pub(crate) fn unsplit_object(&mut self, object: ObjectId) -> Option<ObjectId> {
        let o = self.object(object);
        let list = match o.location {
            OBJ_INVENT => self.hero_extras.inventory,
            OBJ_CONTAINED => {
                let container = o
                    .container
                    .expect("an object whose location is OBJ_CONTAINED has a container");
                self.object(container).contents
            }
            _ => return None,
        };
        let split = &self.context.action.object_split;
        let (parent_id, child_id) = (split.parent_id, split.child_id);
        if o.id != child_id && o.id != parent_id {
            return None;
        }
        let list = self.objects.object_chain(list);
        let find = |object_id| {
            list.iter()
                .copied()
                .find(|&o| self.object(o).id == object_id)
        };
        let (parent, child) = (find(parent_id)?, find(child_id)?);
        self.merged(parent, child)
    }

    /// The id for a stack split off `old_object` that keeps its shop price,
    /// advancing the id counter past it.
    /// C: mkobj.c:nextoid()
    fn next_object_id(&mut self, old_object: ObjectId, new_object: &Object) -> u32 {
        let mut tries_left = 256;
        let mut object_id = self.context.action.next_id.wrapping_sub(1);
        let old = self.object(old_object);
        let old_adjustment = self.catalog.object_id_price_adjustment(old, old.id);
        loop {
            object_id = object_id.wrapping_add(1);
            if object_id == 0 {
                object_id += 1;
            }
            let new_adjustment = self
                .catalog
                .object_id_price_adjustment(new_object, object_id);
            tries_left -= 1;
            if new_adjustment == old_adjustment || tries_left < 0 {
                break;
            }
        }
        self.context.action.next_id = object_id;
        self.context.next_id(&mut self.rng);
        object_id
    }

    /// Makes a corpse or statue (`object_type`) at (`x`, `y`), of monster type
    /// `monster_type` if given, with the gender and historic bits of
    /// `corpse_flags` (C `CORPSTAT_*`).
    ///
    /// At (0, 0) it goes to a random place.
    /// C: mkobj.c:mkcorpstat()
    pub fn make_corpse_or_statue(
        &mut self,
        object_type: ObjectTypeId,
        monster_type: Option<Species>,
        x: i16,
        y: i16,
        corpse_flags: i8,
    ) -> ObjectId {
        let init = corpse_flags & CORPSTAT_INIT != 0;
        let object = if (x, y) == (0, 0) {
            let object = self.make_object(object_type, init, false);
            self.relocate_object(object);
            object
        } else {
            self.make_object_at(object_type, x, y, init, false)
        };
        let never_revives = self.context.corpses_never_revive;
        let o = self.object_mut(object);
        o.special = corpse_flags & CORPSTAT_SPE_VAL;
        o.corrosion = u8::from(never_revives);
        if let Some(monster_type) = monster_type {
            let old_species = self.object(object).corpse_species;
            self.object_mut(object).corpse_species = i32::from(monster_type.0);
            self.object_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
            let special = |game: &Self, count: i32| {
                count >= 0
                    && (count == i32::from(PM_LIZARD.0)
                        || count == i32::from(PM_LICHEN.0)
                        || game.catalog.monster_types[count as usize].symbol == S_TROLL
                        || game.catalog.monster_types[count as usize].is_rider())
            };
            if self.object(object).kind == CORPSE
                && (self.context.zombify
                    || special(self, old_species)
                    || special(self, i32::from(monster_type.0)))
            {
                self.object_stop_timers(object);
                self.start_corpse_timeout(object);
            }
        }
        object
    }

    /// `object`, a corpse or statue, remembers the monster it was.
    /// C: mkobj.c:save_mtraits()
    fn save_monster_traits(&mut self, object: ObjectId, monster: crate::game::MonsterId) {
        if self.monsters.get(monster).is_priest {
            self.monsters.forget_temple_entry(monster);
        }
        let mut traits = self.monsters.get(monster).clone();
        // The id is needed to know if this is a revived quest leader.
        traits.next = None;
        traits.inventory = None;
        traits.weapon = None;
        // If it is a long worm, its saved traits will be without any segments.
        traits.worm_number = 0;
        // It might have been killed by repeated life draining; make sure it can
        // survive if revived.
        let base = i32::from(self.catalog.monster_types[traits.species.index()].level);
        if traits.max_hit_points <= base {
            traits.max_hit_points = base + 1;
        }
        traits.hit_points = traits.hit_points.clamp(0, traits.max_hit_points);
        traits.state &= !crate::monster::MON_DETACH;
        self.object_mut(object)
            .extensions
            .get_or_insert_default()
            .monster = Some(Box::new(traits));
    }

    /// Makes a corpse of `species` at (`x`, `y`) for dead `monster`, which it
    /// remembers if `keeps_traits`.
    /// C: mkobj.c:mkcorpstat(), for a corpse
    pub(crate) fn make_corpse_of(
        &mut self,
        monster: crate::game::MonsterId,
        keeps_traits: bool,
        species: Species,
        x: i16,
        y: i16,
        flags: i8,
    ) -> ObjectId {
        if keeps_traits {
            self.make_remembering_remains(CORPSE, monster, species, x, y, flags)
        } else {
            self.make_corpse_or_statue(CORPSE, Some(species), x, y, flags)
        }
    }

    /// Makes a statue of `species` at (`x`, `y`) for petrified `monster`.
    /// C: mkobj.c:mkcorpstat(), for a statue
    pub(crate) fn make_statue_of(
        &mut self,
        monster: crate::game::MonsterId,
        species: Species,
        x: i16,
        y: i16,
        flags: i8,
    ) -> ObjectId {
        self.make_remembering_remains(STATUE, monster, species, x, y, flags)
    }

    /// Makes a corpse or statue that remembers `monster`.
    /// C: mkobj.c:mkcorpstat()
    fn make_remembering_remains(
        &mut self,
        kind: ObjectTypeId,
        monster: crate::game::MonsterId,
        species: Species,
        x: i16,
        y: i16,
        flags: i8,
    ) -> ObjectId {
        // Don't give a revive timer to a cancelled troll's corpse.
        let never = self.context.corpses_never_revive;
        if self.monsters.get(monster).cancelled
            && !self.catalog.monster_types[species.index()].is_rider()
        {
            self.context.corpses_never_revive = true;
        }
        let remains = self.make_corpse_or_statue(kind, Some(species), x, y, flags);
        self.context.corpses_never_revive = never;
        self.save_monster_traits(remains, monster);
        remains
    }

    /// Gold at (`x`, `y`): `amount` pieces, or a random amount for the
    /// level, added to any gold already there.
    /// C: mkobj.c:mkgold()
    pub(crate) fn make_gold(&mut self, amount: i64, x: i16, y: i16) -> ObjectId {
        let gold = self.level.gold_at(&self.objects, x, y);
        let mut amount = amount;
        if amount <= 0 {
            let depth = self.topology.depth(self.hero.level);
            let multiplier = i64::from(self.rng.roll(30 / (12 - depth).max(2)));
            let difficulty = self.hero.level_difficulty(&self.topology);
            amount = 1 + i64::from(self.rng.roll(difficulty + 2)) * multiplier;
        }
        let gold = match gold {
            Some(gold) => {
                self.object_mut(gold).quantity += amount;
                gold
            }
            None => {
                let gold = self.make_object_at(GOLD_PIECE, x, y, true, false);
                self.object_mut(gold).quantity = amount;
                gold
            }
        };
        self.object_mut(gold).weight = self.objects.weight(&self.catalog, gold) as u32;
        gold
    }

    /// Frees free object `object` and everything in it.
    /// C: shk.c:obfree()
    /// C: shk.c:delete_contents()
    pub(crate) fn free_object_tree(&mut self, object: crate::game::ObjectId) {
        self.delete_object(object, None);
    }

    /// Frees everything in container `object`.
    /// C: shk.c:delete_contents()
    pub(crate) fn delete_contents(&mut self, object: crate::game::ObjectId) {
        while let Some(content) = self.objects.get(object).contents {
            self.extract_object(content);
            self.free_object_tree(content);
        }
    }
}

/// C macro: obj.h:Is_pudding()
fn is_pudding(object_type: ObjectTypeId) -> bool {
    matches!(
        object_type,
        GLOB_OF_GRAY_OOZE | GLOB_OF_BROWN_PUDDING | GLOB_OF_GREEN_SLIME | GLOB_OF_BLACK_PUDDING
    )
}

/// C macro: obj.h:Is_candle()
pub(crate) fn is_candle(object_type: ObjectTypeId) -> bool {
    object_type == TALLOW_CANDLE || object_type == WAX_CANDLE
}

/// C macro: obj.h:Is_container()
pub(crate) fn is_container(object_type: ObjectTypeId) -> bool {
    (LARGE_BOX..=BAG_OF_TRICKS).contains(&object_type)
}

/// C macro: obj.h:Is_mbag()
pub(crate) fn is_magic_bag(object_type: ObjectTypeId) -> bool {
    object_type == BAG_OF_HOLDING || object_type == BAG_OF_TRICKS
}

impl Catalog {
    /// The index and title of the novel called `name`, perhaps with another
    /// spelling; else of novel `index`, if that is one.
    /// C: do_name.c:lookup_novel()
    pub(crate) fn find_novel(
        &mut self,
        program: &mut Program,
        name: &str,
        index: i32,
    ) -> Option<(i32, &'static str)> {
        const SPELLINGS: [(&str, usize); 5] = [
            ("The Color of Magic", 0),
            ("Sorcery", 4),
            ("Masquerade", 17),
            ("The Amazing Maurice", 27),
            ("Thud", 33),
        ];
        let the_name = self.the_upper(program, name);
        let spelled = SPELLINGS.iter().find(|(other, _)| {
            let name = if other.starts_with("The ") {
                &the_name
            } else {
                name
            };
            name.eq_ignore_ascii_case(other)
        });
        let found = spelled.map(|&(_, i)| i).or_else(|| {
            NOVELS.iter().position(|title| {
                name.eq_ignore_ascii_case(title) || the_name.eq_ignore_ascii_case(title)
            })
        });
        let index = found.or_else(|| usize::try_from(index).ok())?;
        Some((index as i32, NOVELS.get(index)?))
    }
}

impl ObjectStore {
    /// Buries free object `object`.
    /// C: mkobj.c:add_to_buried()
    pub(crate) fn add_to_buried(&mut self, level: &mut Level, object: ObjectId) {
        if self.get(object).location != OBJ_FREE {
            game_panic("add_to_buried: obj not free");
        }
        let head = level.buried_objects;
        let o = self.get_mut(object);
        o.location = OBJ_BURIED;
        o.next = head;
        level.buried_objects = Some(object);
    }
}

impl Level {
    /// The gold on the floor at (`x`, `y`), if any.
    /// C: invent.c:g_at()
    pub(crate) fn gold_at(&self, objects: &ObjectStore, x: i16, y: i16) -> Option<ObjectId> {
        let index = x as usize * crate::dungeon::level::ROWNO + y as usize;
        objects
            .next_here_chain(self.objects_at[index])
            .into_iter()
            .find(|&o| objects.get(o).class == COIN_CLASS)
    }
}

impl ObjectStore {
    /// How far `object` shines, which depends on its blessing if it is a lit
    /// artifact.
    fn light_before_blessing(&self, hero_extras: &HeroExtras, object: ObjectId) -> i16 {
        if self.get(object).lit {
            self.artifact_light_radius(hero_extras, object)
        } else {
            0
        }
    }

    /// C macro: obj.h:is_multigen()
    fn is_multi_generated(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        let skill = catalog.class_of_type(o.kind).subtype;
        o.class == WEAPON_CLASS && (-P_SHURIKEN.0..=-P_BOW.0).contains(&skill)
    }

    /// C macro: obj.h:is_poisonable()
    pub(crate) fn is_poisonable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.is_multi_generated(catalog, object) || self.is_permanently_poisoned(object)
    }

    pub(crate) fn material(&self, catalog: &Catalog, object: ObjectId) -> u8 {
        catalog.class_of_type(self.get(object).kind).material
    }

    /// C: mkobj.c:is_flammable()
    pub(crate) fn is_flammable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let object_type = self.get(object).kind;
        if is_candle(object_type) {
            return false;
        }
        if catalog.class_of_type(object_type).property == FIRE_RES || object_type == WAN_FIRE {
            return false;
        }
        let old_material = self.material(catalog, object);
        (old_material <= WOOD && old_material != LIQUID) || old_material == PLASTIC
    }

    /// C: mkobj.c:is_rottable()
    pub(crate) fn is_rottable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let old_material = self.material(catalog, object);
        (old_material <= WOOD && old_material != LIQUID) || old_material == DRAGON_HIDE
    }

    /// C macro: objclass.h:is_rustprone()
    pub(crate) fn is_rust_prone(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.material(catalog, object) == IRON
    }

    /// C macro: objclass.h:is_crackable()
    pub(crate) fn is_crackable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.material(catalog, object) == GLASS && self.get(object).class == ARMOR_CLASS
    }

    /// C macro: objclass.h:is_corrodeable()
    pub(crate) fn is_corrodeable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let old_material = self.material(catalog, object);
        old_material == COPPER || old_material == IRON
    }

    /// C macro: objclass.h:is_damageable()
    pub(crate) fn is_damageable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.is_rust_prone(catalog, object)
            || self.is_flammable(catalog, object)
            || self.is_rottable(catalog, object)
            || self.is_corrodeable(catalog, object)
            || self.is_crackable(catalog, object)
    }

    /// Whether erosion shows in the object's name.
    /// C: objnam.c:erosion_matters()
    pub(crate) fn erosion_matters(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        match o.class {
            TOOL_CLASS => catalog.class_of_type(o.kind).subtype != P_NONE.0,
            WEAPON_CLASS | ARMOR_CLASS | BALL_CLASS | CHAIN_CLASS => true,
            _ => false,
        }
    }

    /// Forgets what the hero knows about object `object`'s description.
    /// C: mkobj.c:clear_dknown()
    pub(crate) fn clear_description_known(&mut self, catalog: &Catalog, object: ObjectId) {
        let o = self.get(object);
        let object_type = o.kind;
        let mut description_known = !DKNOWNS.contains(&o.class);
        if (ELVEN_SHIELD..=ORCISH_SHIELD).contains(&object_type)
            || object_type == SHIELD_OF_REFLECTION
            || catalog.class_of_type(object_type).merge
        {
            description_known = false;
        }
        if is_pudding(object_type) {
            description_known = true;
        }
        self.get_mut(object).description_known = description_known;
    }

    /// Forgets what the hero knows about object `object`.
    /// C: mkobj.c:unknow_object()
    pub(crate) fn unknow_object(&mut self, catalog: &Catalog, object: ObjectId) {
        self.clear_description_known(catalog, object);
        let uses_known = catalog.class_of_type(self.get(object).kind).uses_known;
        let o = self.get_mut(object);
        o.buc_known = false;
        o.erosion_proof_known = false;
        o.contents_known = false;
        o.lock_known = false;
        o.trap_known = false;
        o.known = !uses_known;
    }

    /// Sets how tin `object` was prepared (C `spe`), or makes it spinach.
    /// C: eat.c:set_tin_variety()
    pub(crate) fn set_tin_variety(
        &mut self,
        catalog: &Catalog,
        rng: &mut GameRng,
        object: ObjectId,
        forced_type: i32,
    ) {
        let species = self.get(object).corpse_species;
        let is_species = (0..i32::from(NUMMONS)).contains(&species);
        let r = if forced_type == SPINACH_TIN
            || (forced_type == HEALTHY_TIN
                // Empty or already spinach, or replace meat.
                && (species == i32::from(NON_PM.0)
                    || !catalog.monster_types[species as usize].vegetarian()))
        {
            let o = self.get_mut(object);
            o.corpse_species = i32::from(NON_PM.0);
            o.special = 1;
            return;
        } else if forced_type == HEALTHY_TIN {
            let mut r = self.tin_variety(rng, object, false);
            if !(0..TTSZ).contains(&r) {
                r = ROTTEN_TIN; // shouldn't happen
            }
            while (r == ROTTEN_TIN && !self.get(object).cursed) || !TIN_FODDER[r as usize] {
                r = rng.below(TTSZ - 1);
            }
            r
        } else if (0..TTSZ - 1).contains(&forced_type) {
            forced_type
        } else {
            let mut r = rng.below(TTSZ - 1);
            if r == ROTTEN_TIN && is_species && non_rotting_corpse_type(species) {
                r = HOMEMADE_TIN;
            }
            r
        };
        self.get_mut(object).special = -(r + 1) as i8;
    }

    /// The object's weight, contents included.
    ///
    /// C reports a quantity below 1 with impossible() and returns 0. Its int
    /// arithmetic wraps here, where a damaged file's quantity overflows it.
    /// C: mkobj.c:weight()
    pub fn weight(&self, catalog: &Catalog, object: ObjectId) -> i32 {
        let o = self.get(object);
        let mut total_weight = catalog.class_of_type(o.kind).weight as i32;
        if o.quantity < 1 {
            return 0;
        }
        if o.globby {
            return o.weight as i32;
        }
        let is_species = (0..i32::from(NUMMONS)).contains(&o.corpse_species);
        if is_container(o.kind) || o.kind == STATUE {
            if o.kind == STATUE && is_species {
                let m = &catalog.monster_types[o.corpse_species as usize];
                let monster_size = i32::from(m.size);
                let min_weight = (monster_size + monster_size + 1) * 100;
                total_weight = (3 * m.corpse_weight as i32 / 2).max(min_weight);
                total_weight = total_weight.wrapping_mul(o.quantity as i32);
            }
            let mut container_weight: i32 = self
                .object_chain(o.contents)
                .into_iter()
                .map(|c| self.weight(catalog, c))
                .fold(0, i32::wrapping_add);
            if o.kind == BAG_OF_HOLDING {
                container_weight = if o.cursed {
                    container_weight.wrapping_mul(2)
                } else if o.blessed {
                    container_weight.wrapping_add(3) / 4
                } else {
                    container_weight.wrapping_add(1) / 2
                };
            }
            return total_weight.wrapping_add(container_weight);
        }
        if o.kind == CORPSE && is_species {
            let long_weight = o.quantity.wrapping_mul(i64::from(
                catalog.monster_types[o.corpse_species as usize].corpse_weight,
            ));
            let total_weight = long_weight.min(LARGEST_INT) as i32;
            return if o.nutrition_left != 0 {
                self.eaten_portion(catalog, total_weight, object)
            } else {
                total_weight
            };
        } else if o.class == FOOD_CLASS && o.nutrition_left != 0 {
            let total_weight = (o.quantity as i32).wrapping_mul(total_weight);
            return self.eaten_portion(catalog, total_weight, object);
        } else if o.class == COIN_CLASS {
            return ((o.quantity.wrapping_add(50) / 100) as i32).max(1);
        } else if o.kind == HEAVY_IRON_BALL && o.weight != 0 {
            return o.weight as i32;
        } else if o.kind == CANDELABRUM_OF_INVOCATION && o.special != 0 {
            return total_weight
                + i32::from(o.special) * catalog.class_of_type(TALLOW_CANDLE).weight as i32;
        }
        if total_weight != 0 {
            total_weight.wrapping_mul(o.quantity as i32)
        } else {
            (o.quantity as i32).wrapping_add(1) >> 1
        }
    }

    /// Recomputes `object`'s weight and that of the containers it is in.
    /// C: mkobj.c:container_weight()
    pub(crate) fn container_weight(&mut self, catalog: &Catalog, object: ObjectId) {
        let total_weight = self.weight(catalog, object) as u32;
        self.get_mut(object).weight = total_weight;
        if self.get(object).location == OBJ_CONTAINED {
            let container = self
                .get(object)
                .container
                .expect("an object whose location is OBJ_CONTAINED has a container");
            self.container_weight(catalog, container);
        }
    }
}

/// A random novel's title; `novel_index` -1 receives the choice, and a
/// valid index chooses the title instead.
/// C: do_name.c:noveltitle()
pub(crate) fn novel_title(rng: &mut GameRng, novel_index: &mut i32) -> &'static str {
    let k = NOVELS.len() as i32;
    let mut j = rng.below(k);
    if *novel_index == -1 {
        *novel_index = j;
    } else if (0..k).contains(novel_index) {
        j = *novel_index;
    }
    NOVELS[j as usize]
}

impl Hero {
    /// Whether the hero cannot see what things look like.
    fn blind_or_hallucinating(&self) -> bool {
        self.blind() || self.hallucination()
    }

    /// `rne()` with the hero's level.
    /// C: rnd.c:rne()
    fn random_exponential(&self, rng: &mut GameRng, x: i32) -> i32 {
        let hero_level = self.experience_level;
        rng.exponential(x, hero_level)
    }
}

impl ObjectStore {
    /// C: mkobj.c:bcsign()
    pub(crate) fn blessing_sign(&self, object: ObjectId) -> i32 {
        let o = self.get(object);
        i32::from(o.blessed) - i32::from(o.cursed)
    }

    /// Unlinks `object` from the `next` list at `head`, freeing it.
    /// C: mkobj.c:extract_nobj()
    pub(crate) fn extract_from_chain(&mut self, object: ObjectId, head: &mut Option<ObjectId>) {
        let mut previous: Option<ObjectId> = None;
        let mut current = *head;
        while let Some(c) = current {
            if c == object {
                let next = self.get(c).next;
                match previous {
                    Some(p) => self.get_mut(p).next = next,
                    None => *head = next,
                }
                break;
            }
            previous = current;
            current = self.get(c).next;
        }
        if current.is_none() {
            game_panic("extract_nobj: object lost");
        }
        let o = self.get_mut(object);
        o.location = OBJ_FREE;
        o.next = None;
    }

    /// Unlinks `object` from the `next_here` list at `head`.
    /// C: mkobj.c:extract_nexthere()
    pub(crate) fn extract_next_here(&mut self, object: ObjectId, head: &mut Option<ObjectId>) {
        let mut previous: Option<ObjectId> = None;
        let mut current = *head;
        while let Some(c) = current {
            if c == object {
                let next = self.get(c).next_here;
                match previous {
                    Some(p) => self.get_mut(p).next_here = next,
                    None => *head = next,
                }
                break;
            }
            previous = current;
            current = self.get(c).next_here;
        }
        if current.is_none() {
            game_panic("extract_nexthere: object lost");
        }
        self.get_mut(object).next_here = None;
    }

    /// The turns after which a Rider's corpse revives.
    /// C: mkobj.c:rider_revival_time()
    pub(crate) fn rider_revival_time(
        &self,
        rng: &mut GameRng,
        object: ObjectId,
        retry: bool,
    ) -> i64 {
        let min_turn = if retry {
            3
        } else if self.get(object).corpse_species == i32::from(PM_DEATH.0) {
            12
        } else {
            18
        };
        let mut when = min_turn;
        while when < 67 {
            if rng.below(4) == 0 {
                break;
            }
            when += 1;
        }
        when
    }

    /// How tin `object` was prepared, perhaps rolling one; `display` only looks.
    /// C: eat.c:tin_variety()
    pub(crate) fn tin_variety(&self, rng: &mut GameRng, object: ObjectId, display: bool) -> i32 {
        let o = self.get(object);
        let (species, special, cursed, blessed) =
            (o.corpse_species, o.special, o.cursed, o.blessed);
        let mut r = if special == 1 {
            SPINACH_TIN
        } else if cursed {
            ROTTEN_TIN // always rotten if cursed
        } else if special < 0 {
            -i32::from(special) - 1 // remove the offset
        } else {
            rng.below(TTSZ - 1)
        };
        if !display && r == HOMEMADE_TIN && !blessed && rng.below(7) == 0 {
            r = ROTTEN_TIN; // some homemade tins go bad
        }
        if r == ROTTEN_TIN
            && (0..i32::from(NUMMONS)).contains(&species)
            && non_rotting_corpse_type(species)
        {
            r = HOMEMADE_TIN; // lizards don't rot
        }
        r
    }

    /// Picks candy bar `object`'s wrapper.
    /// C: read.c:assign_candy_wrapper()
    fn assign_candy_wrapper(&mut self, rng: &mut GameRng, object: ObjectId) {
        if self.get(object).kind == CANDY_BAR {
            let special = 1 + rng.below(CANDY_WRAPPERS - 1);
            self.get_mut(object).special = special as i8;
        }
    }
}

impl Catalog {
    fn class_of_type(&self, object_type: ObjectTypeId) -> &nethack_data::tables::ObjectType {
        &self.object_types.types[object_type.index()]
    }

    /// Whether monster type `species` (or, for an `egg`, its young form) has
    /// been genocided.
    /// C: mon.c:dead_species()
    pub(crate) fn dead_species(&self, species: i32, egg: bool) -> bool {
        if species < i32::from(LOW_PM.0) {
            return true;
        }
        let alternative_species = if egg {
            crate::monster::monster_type::big_to_little(species)
        } else {
            species
        };
        let is_genocided = |m: i32| self.monster_vitals[m as usize].flags.intersects(G_GENOD);
        is_genocided(species) || is_genocided(alternative_species)
    }

    /// 1 if a shop charges more for unidentified `object` given id `object_id`.
    /// C: shk.c:oid_price_adjustment()
    pub(crate) fn object_id_price_adjustment(&self, object: &Object, object_id: u32) -> i32 {
        let class = self.class_of_type(object.kind);
        if !(object.description_known && class.name_known)
            && (object.class != GEM_CLASS || class.material != GLASS)
        {
            i32::from(object_id.is_multiple_of(4))
        } else {
            0
        }
    }

    /// A random object type between `first` and `last` by probability, or
    /// any of them with equal chance if none has a probability.
    /// C: objnam.c:rnd_class()
    pub(crate) fn random_type_in_range(
        &self,
        rng: &mut GameRng,
        first: ObjectTypeId,
        last: ObjectTypeId,
    ) -> ObjectTypeId {
        if last > first {
            let sum: i32 = (first.0..=last.0)
                .map(ObjectTypeId)
                .map(|i| i32::from(self.class_of_type(i).probability))
                .sum();
            if sum == 0 {
                return ObjectTypeId(
                    rng.range(i32::from(last.0 - first.0) + 1, i32::from(first.0)) as i16,
                );
            }
            let mut x = rng.roll(sum);
            for i in (first.0..=last.0).map(ObjectTypeId) {
                x -= i32::from(self.class_of_type(i).probability);
                if x <= 0 {
                    return i;
                }
            }
        }
        if first == last { first } else { STRANGE_OBJECT }
    }

    /// The egg type monster type `species` hatches from, or `NON_PM`.
    /// C: mon.c:can_be_hatched()
    pub(crate) fn can_be_hatched(&self, rng: &mut GameRng, species: i32) -> i32 {
        let mut species = species;
        if species == i32::from(PM_SCORPIUS.0) {
            species = i32::from(PM_SCORPION.0);
        }
        species = crate::monster::monster_type::little_to_big(species);
        if species == i32::from(PM_KILLER_BEE.0)
            || species == i32::from(PM_GARGOYLE.0)
            || (self.monster_types[species as usize].lays_eggs()
                && (rng.below(77) == 0
                    || (species != i32::from(PM_QUEEN_BEE.0)
                        && species != i32::from(PM_WINGED_GARGOYLE.0))))
        {
            species
        } else {
            i32::from(NON_PM.0)
        }
    }
}

impl Context {
    /// Whether hatching eggs `a` and `b` are the two halves of the stack
    /// just split, which may join again although timed eggs never merge.
    /// C: invent.c:splitting_obj_exception()
    fn rejoining_split_eggs(&self, a: &Object, b: &Object) -> bool {
        let split = &self.action.object_split;
        if split.parent_id != 0
            && split.child_id != 0
            && a.kind == EGG
            && (a.timer_count != 0 || b.timer_count != 0)
        {
            let (parent, child) = (split.parent_id, split.child_id);
            return (a.id == parent && b.id == child) || (a.id == child && b.id == parent);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::tables::{MONSTERS, OBJECTS};

    fn put(
        objects: &mut ObjectStore,
        kind: ObjectTypeId,
        change: impl FnOnce(&mut Object),
    ) -> ObjectId {
        let mut object = Object {
            id: objects.len() as u32 + 1,
            kind,
            class: OBJECTS[kind.index()].class,
            quantity: 1,
            corpse_species: i32::from(NON_PM.0),
            ..Object::default()
        };
        change(&mut object);
        objects.insert(object)
    }

    /// Puts `object` first in `container`.
    fn contain(objects: &mut ObjectStore, container: ObjectId, object: ObjectId) {
        let first = objects.get(container).contents;
        let o = objects.get_mut(object);
        o.location = OBJ_CONTAINED;
        o.container = Some(container);
        o.next = first;
        objects.get_mut(container).contents = Some(object);
    }

    fn species(monster: Species) -> i32 {
        i32::from(monster.0)
    }

    /// C's undead_to_corpse() in mon.c: zombies, mummies and vampires leave
    /// their living race's corpse; any other type is its own.
    #[test]
    fn undead_leave_their_living_race_s_corpse() {
        for (undead, living) in [
            (PM_KOBOLD_ZOMBIE, PM_KOBOLD),
            (PM_KOBOLD_MUMMY, PM_KOBOLD),
            (PM_DWARF_ZOMBIE, PM_DWARF),
            (PM_GNOME_MUMMY, PM_GNOME),
            (PM_ORC_ZOMBIE, PM_ORC),
            (PM_ELF_MUMMY, PM_ELF),
            (PM_VAMPIRE, PM_HUMAN),
            (PM_VAMPIRE_LEADER, PM_HUMAN),
            (PM_HUMAN_ZOMBIE, PM_HUMAN),
            (PM_HUMAN_MUMMY, PM_HUMAN),
            (PM_GIANT_ZOMBIE, PM_GIANT),
            (PM_ETTIN_MUMMY, PM_ETTIN),
            (PM_GHOUL, PM_GHOUL),
            (PM_SKELETON, PM_SKELETON),
            (PM_NEWT, PM_NEWT),
        ] {
            assert_eq!(
                undead_to_corpse(species(undead)),
                species(living),
                "{undead:?}"
            );
        }
        assert_eq!(undead_to_corpse(species(NON_PM)), species(NON_PM));
    }

    /// C's zombie_form() in mon.c: by the monster's class, with ettins,
    /// elves and dwarves picked out; zombies and the rest have none.
    #[test]
    fn a_corpse_rises_as_its_class_s_zombie() {
        for (monster, zombie) in [
            (PM_KOBOLD, PM_KOBOLD_ZOMBIE),
            (PM_LARGE_KOBOLD, PM_KOBOLD_ZOMBIE),
            (PM_HILL_ORC, PM_ORC_ZOMBIE),
            (PM_ETTIN, PM_ETTIN_ZOMBIE),
            (PM_HILL_GIANT, PM_GIANT_ZOMBIE),
            (PM_WOODLAND_ELF, PM_ELF_ZOMBIE),
            (PM_HUMAN, PM_HUMAN_ZOMBIE),
            (PM_KEYSTONE_KOP, PM_HUMAN_ZOMBIE),
            (PM_DWARF, PM_DWARF_ZOMBIE),
            (PM_DWARF_LEADER, PM_DWARF_ZOMBIE),
            (PM_HOBBIT, NON_PM),
            (PM_MIND_FLAYER, NON_PM),
            (PM_GNOME_LEADER, PM_GNOME_ZOMBIE),
            (PM_KOBOLD_ZOMBIE, NON_PM),
            (PM_NEWT, NON_PM),
        ] {
            assert_eq!(
                zombie_form(&MONSTERS[monster.index()]),
                species(zombie),
                "{monster:?}"
            );
        }
    }

    /// C's nonrotting_corpse() in eat.c: lizards, lichens, the Riders and
    /// acid blobs never rot.
    #[test]
    fn only_some_corpses_never_rot() {
        for (monster, keeps) in [
            (PM_LIZARD, true),
            (PM_LICHEN, true),
            (PM_DEATH, true),
            (PM_PESTILENCE, true),
            (PM_FAMINE, true),
            (PM_ACID_BLOB, true),
            (PM_NEWT, false),
            (PM_BROWN_MOLD, false),
        ] {
            assert_eq!(
                non_rotting_corpse_type(species(monster)),
                keeps,
                "{monster:?}"
            );
        }
    }

    /// C's weight() in mkobj.c for ordinary objects, coins, the heavy iron
    /// ball, the Candelabrum, globs and impossible quantities.
    #[test]
    fn an_object_weighs_its_type_s_weight_per_item() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let mut weigh = |kind, change: &dyn Fn(&mut Object)| {
            let object = put(&mut objects, kind, |o| change(o));
            objects.weight(&catalog, object)
        };
        assert_eq!(weigh(LONG_SWORD, &|_| {}), 40);
        assert_eq!(weigh(LONG_SWORD, &|o| o.quantity = 3), 120);
        assert_eq!(weigh(ARROW, &|o| o.quantity = 55), 55);
        assert_eq!(weigh(LONG_SWORD, &|o| o.quantity = 0), 0);
        assert_eq!(weigh(LONG_SWORD, &|o| o.quantity = -1), 0);
        // Coins weigh a hundredth each, rounded, but at least 1.
        for (quantity, weight) in [(1, 1), (49, 1), (50, 1), (149, 1), (150, 2), (1000, 10)] {
            assert_eq!(
                weigh(GOLD_PIECE, &|o| o.quantity = quantity),
                weight,
                "{quantity} gold"
            );
        }
        assert_eq!(weigh(HEAVY_IRON_BALL, &|_| {}), 480);
        assert_eq!(weigh(HEAVY_IRON_BALL, &|o| o.weight = 960), 960);
        assert_eq!(weigh(CANDELABRUM_OF_INVOCATION, &|_| {}), 10);
        assert_eq!(weigh(CANDELABRUM_OF_INVOCATION, &|o| o.special = 7), 24);
        // A glob weighs what it holds, whatever its type's weight.
        assert_eq!(
            weigh(GLOB_OF_GRAY_OOZE, &|o| {
                o.globby = true;
                o.weight = 37;
            }),
            37
        );
        // A corpse of no species weighs as a type of weight 0: half the
        // count, rounded up.
        assert_eq!(weigh(CORPSE, &|_| {}), 1);
        assert_eq!(weigh(CORPSE, &|o| o.quantity = 3), 2);
    }

    /// C's weight() in mkobj.c for corpses and partly eaten food, which
    /// eaten_stat() in eat.c scales by what is left, to at least 1.
    #[test]
    fn corpses_weigh_their_monster_and_eaten_food_less() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let mut weigh = |kind, change: &dyn Fn(&mut Object)| {
            let object = put(&mut objects, kind, |o| change(o));
            objects.weight(&catalog, object)
        };
        let human = species(PM_HUMAN);
        assert_eq!(weigh(CORPSE, &|o| o.corpse_species = human), 1450);
        assert_eq!(
            weigh(CORPSE, &|o| {
                o.corpse_species = human;
                o.quantity = 2;
            }),
            2900
        );
        // Capped at C's LARGEST_INT.
        assert_eq!(
            weigh(CORPSE, &|o| {
                o.corpse_species = species(PM_ETTIN);
                o.quantity = 100;
            }),
            32767
        );
        // A human corpse gives 400 nutrition.
        for (left, weight) in [(400, 1450), (200, 725), (1, 3), (1000, 1450)] {
            assert_eq!(
                weigh(CORPSE, &|o| {
                    o.corpse_species = human;
                    o.nutrition_left = left;
                }),
                weight,
                "{left} left"
            );
        }
        // A food ration weighs 20 and gives 800; an apple weighs 2 and gives 50.
        for (kind, left, weight) in [
            (FOOD_RATION, 400, 10),
            (FOOD_RATION, 799, 19),
            (FOOD_RATION, 1, 1),
            (APPLE, 25, 1),
            (APPLE, 50, 2),
        ] {
            assert_eq!(
                weigh(kind, &|o| o.nutrition_left = left),
                weight,
                "{kind:?} {left}"
            );
        }
        assert_eq!(
            weigh(APPLE, &|o| {
                o.quantity = 10;
                o.nutrition_left = 25;
            }),
            10
        );
    }

    /// C's weight() in mkobj.c for statues: one of a monster weighs 1.5
    /// times its corpse, but at least (2 * size + 1) * 100.
    #[test]
    fn a_statue_weighs_by_its_monster() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        for (monster, weight) in [
            (NON_PM, 2500),
            (PM_HUMAN, 2175),
            (PM_KILLER_BEE, 100),
            (PM_NEWT, 100),
            (PM_WRAITH, 500),
            (PM_ETTIN, 2550),
        ] {
            let statue = put(&mut objects, STATUE, |o| {
                o.corpse_species = species(monster)
            });
            assert_eq!(objects.weight(&catalog, statue), weight, "{monster:?}");
        }
        let statue = put(&mut objects, STATUE, |o| {
            o.corpse_species = species(PM_HUMAN)
        });
        let sword = put(&mut objects, LONG_SWORD, |_| {});
        contain(&mut objects, statue, sword);
        assert_eq!(objects.weight(&catalog, statue), 2215);
    }

    /// C's weight() in mkobj.c for containers: the box plus its contents,
    /// a bag of holding's contents doubled when cursed, a quarter when
    /// blessed and half otherwise, rounded up.
    #[test]
    fn a_bag_of_holding_lightens_its_contents_by_its_blessing() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let large_box = put(&mut objects, LARGE_BOX, |_| {});
        assert_eq!(objects.weight(&catalog, large_box), 350);
        let sword = put(&mut objects, LONG_SWORD, |_| {});
        let arrows = put(&mut objects, ARROW, |o| o.quantity = 10);
        contain(&mut objects, large_box, sword);
        contain(&mut objects, large_box, arrows);
        assert_eq!(objects.weight(&catalog, large_box), 400);

        for (blessed, cursed, weight) in [(false, false, 36), (true, false, 26), (false, true, 97)]
        {
            let bag = put(&mut objects, BAG_OF_HOLDING, |o| {
                o.blessed = blessed;
                o.cursed = cursed;
            });
            let sword = put(&mut objects, LONG_SWORD, |_| {});
            let arrow = put(&mut objects, ARROW, |_| {});
            contain(&mut objects, bag, sword);
            contain(&mut objects, bag, arrow);
            assert_eq!(
                objects.weight(&catalog, bag),
                weight,
                "blessed {blessed} cursed {cursed}"
            );
        }

        let bag = put(&mut objects, BAG_OF_HOLDING, |_| {});
        let sack = put(&mut objects, SACK, |_| {});
        let sword = put(&mut objects, LONG_SWORD, |_| {});
        contain(&mut objects, sack, sword);
        contain(&mut objects, bag, sack);
        assert_eq!(objects.weight(&catalog, sack), 55);
        assert_eq!(objects.weight(&catalog, bag), 43);
    }

    /// C's container_weight() in mkobj.c: sets the weight of the object and
    /// of every container it is in.
    #[test]
    fn recomputing_a_weight_updates_every_container_around_it() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let large_box = put(&mut objects, LARGE_BOX, |_| {});
        let sack = put(&mut objects, SACK, |_| {});
        let sword = put(&mut objects, LONG_SWORD, |_| {});
        contain(&mut objects, sack, sword);
        contain(&mut objects, large_box, sack);
        objects.container_weight(&catalog, sword);
        assert_eq!(objects.get(sword).weight, 40);
        assert_eq!(objects.get(sack).weight, 55);
        assert_eq!(objects.get(large_box).weight, 405);
    }

    /// C's is_flammable() and is_rottable() in mkobj.c: by material, with
    /// candles and fire resistance never burning, plastic burning but not
    /// rotting, and dragon hide rotting but not burning.
    #[test]
    fn what_burns_and_what_rots_follows_the_material() {
        let mut catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        for (kind, flammable, rottable) in [
            (CLUB, true, true),
            (LEATHER_ARMOR, true, true),
            (SCR_BLANK_PAPER, true, true),
            (APPLE, true, true),
            (CREDIT_CARD, true, false),
            (TALLOW_CANDLE, false, true),
            (WAX_CANDLE, false, true),
            (ACID_VENOM, false, false),
            (RED_DRAGON_SCALES, false, true),
            (LONG_SWORD, false, false),
            (WAN_FIRE, false, false),
            (WORTHLESS_WHITE_GLASS, false, false),
        ] {
            let object = put(&mut objects, kind, |_| {});
            assert_eq!(
                objects.is_flammable(&catalog, object),
                flammable,
                "{kind:?} burns"
            );
            assert_eq!(
                objects.is_rottable(&catalog, object),
                rottable,
                "{kind:?} rots"
            );
        }
        // No cloth item gives fire resistance; if one did, it would not burn.
        catalog.object_types.types[TOWEL.index()].property = FIRE_RES;
        let towel = put(&mut objects, TOWEL, |_| {});
        assert!(!objects.is_flammable(&catalog, towel));
        assert!(objects.is_rottable(&catalog, towel));
    }

    /// C's erosion_matters() in objnam.c: weapons, armor, balls and chains,
    /// and tools only when they are weapon-tools.
    #[test]
    fn erosion_matters_for_weapons_armor_and_weapon_tools() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        for (kind, matters) in [
            (LONG_SWORD, true),
            (PLATE_MAIL, true),
            (HEAVY_IRON_BALL, true),
            (IRON_CHAIN, true),
            (PICK_AXE, true),
            (UNICORN_HORN, true),
            (GRAPPLING_HOOK, true),
            (TOWEL, false),
            (LARGE_BOX, false),
            (RIN_ADORNMENT, false),
            (WAN_STRIKING, false),
            (APPLE, false),
            (BOULDER, false),
        ] {
            let object = put(&mut objects, kind, |_| {});
            assert_eq!(
                objects.erosion_matters(&catalog, object),
                matters,
                "{kind:?}"
            );
        }
    }

    /// C's clear_dknown() and unknow_object() in mkobj.c: which objects show
    /// their description unseen, and what else the hero forgets.
    #[test]
    fn forgetting_an_object_keeps_only_plain_descriptions() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        for (kind, description_known) in [
            (WAN_STRIKING, false),
            (RIN_ADORNMENT, false),
            (POT_WATER, false),
            (SCR_BLANK_PAPER, false),
            (RUBY, false),
            (SPE_BLANK_PAPER, false),
            (LONG_SWORD, false),
            (ARROW, false),
            (PICK_AXE, false),
            (ACID_VENOM, false),
            (PLATE_MAIL, true),
            (SMALL_SHIELD, true),
            (ELVEN_SHIELD, false),
            (ORCISH_SHIELD, false),
            (LARGE_SHIELD, true),
            (SHIELD_OF_REFLECTION, false),
            (AMULET_OF_ESP, true),
            (APPLE, false),
            (CORPSE, false),
            (GOLD_PIECE, false),
            (BOULDER, true),
            (HEAVY_IRON_BALL, true),
            (GLOB_OF_GRAY_OOZE, true),
        ] {
            let object = put(&mut objects, kind, |o| {
                o.description_known = !description_known
            });
            objects.clear_description_known(&catalog, object);
            assert_eq!(
                objects.get(object).description_known,
                description_known,
                "{kind:?}"
            );
        }
        for (kind, known) in [(LONG_SWORD, false), (WAN_STRIKING, false), (APPLE, true)] {
            let object = put(&mut objects, kind, |o| {
                o.known = !known;
                o.buc_known = true;
                o.erosion_proof_known = true;
                o.contents_known = true;
                o.lock_known = true;
                o.trap_known = true;
            });
            objects.unknow_object(&catalog, object);
            let o = objects.get(object);
            assert_eq!(o.known, known, "{kind:?}");
            assert!(
                !(o.buc_known
                    || o.erosion_proof_known
                    || o.contents_known
                    || o.lock_known
                    || o.trap_known),
                "{kind:?}"
            );
        }
    }

    /// C's dead_species() in mon.c: no species is dead; otherwise the type,
    /// or for an egg also its young form, must be genocided. Genociding
    /// the grown form does not kill the eggs of the young one.
    #[test]
    fn an_egg_is_dead_when_its_type_or_young_form_is_genocided() {
        let mut catalog = Catalog::default();
        assert!(catalog.dead_species(species(NON_PM), false));
        assert!(catalog.dead_species(species(NON_PM), true));
        assert!(!catalog.dead_species(species(PM_CROCODILE), true));
        catalog.monster_vitals[PM_BABY_CROCODILE.index()].flags |= G_GENOD;
        assert!(catalog.dead_species(species(PM_CROCODILE), true));
        assert!(!catalog.dead_species(species(PM_CROCODILE), false));
        assert!(catalog.dead_species(species(PM_BABY_CROCODILE), false));

        let mut catalog = Catalog::default();
        catalog.monster_vitals[PM_CROCODILE.index()].flags |= G_GENOD;
        assert!(catalog.dead_species(species(PM_CROCODILE), false));
        assert!(!catalog.dead_species(species(PM_BABY_CROCODILE), true));
    }

    /// C's oid_price_adjustment() in shk.c: an object whose type the hero
    /// does not know (glass gems aside) costs more when its id is a
    /// multiple of 4.
    #[test]
    fn unidentified_objects_cost_more_for_one_id_in_four() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let seen_sword = put(&mut objects, LONG_SWORD, |o| o.description_known = true);
        let unseen_sword = put(&mut objects, LONG_SWORD, |_| {});
        let seen_potion = put(&mut objects, POT_WATER, |o| o.description_known = true);
        let glass = put(&mut objects, WORTHLESS_WHITE_GLASS, |_| {});
        let ruby = put(&mut objects, RUBY, |_| {});
        for (object, id, adjustment) in [
            (seen_sword, 4, 0),
            (seen_sword, 8, 0),
            (unseen_sword, 0, 1),
            (unseen_sword, 4, 1),
            (unseen_sword, 5, 0),
            (unseen_sword, 7, 0),
            (seen_potion, 12, 1),
            (seen_potion, 13, 0),
            (glass, 8, 0),
            (ruby, 8, 1),
            (ruby, 9, 0),
        ] {
            let o = objects.get(object);
            assert_eq!(
                catalog.object_id_price_adjustment(o, id),
                adjustment,
                "{:?} id {id}",
                o.kind
            );
        }
    }

    /// C's dealloc_obj() in mkobj.c: freeing the tin being opened forgets
    /// both the tin and its id. It reads the game's context, timers and
    /// light sources, so it needs a whole `Game`.
    #[test]
    fn freeing_the_tin_being_opened_forgets_its_id() {
        let mut game = Game::new(1, 1);
        let tin = put(&mut game.objects, TIN, |o| o.id = 7);
        game.context.action.tin.tin = Some(tin);
        game.context.action.tin.tin_id = 7;
        game.free_object(tin);
        assert_eq!(game.context.action.tin.tin, None);
        assert_eq!(game.context.action.tin.tin_id, 0);
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from polyself.c. The Git history records
// each change and its date.
//
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! The names of body parts for each kind of monster, and the hero's.
//! C: polyself.c

use crate::game::Catalog;
use crate::game::Hero;
use crate::monster::MonsterStore;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Hero {
    /// The hero's name for body part `part` (C `HAND` and the like) in the
    /// hero's form.
    /// C: polyself.c:body_part()
    pub(crate) fn body_part(&self, catalog: &Catalog, part: usize) -> &'static str {
        body_part_of(&catalog.monster_types[self.current_species.index()], part)
    }
}

impl MonsterStore {
    /// The name of monster `monster`'s body part `part`.
    /// C: polyself.c:mbodypart()
    pub(crate) fn monster_body_part(
        &self,
        catalog: &Catalog,
        monster: crate::game::MonsterId,
        part: usize,
    ) -> &'static str {
        body_part_of(&self.monster_type_of(catalog, monster), part)
    }
}

/// C: HAND
pub(crate) const ARM: usize = 0;
pub(crate) const EYE: usize = 1;
pub(crate) const FACE: usize = 2;
pub(crate) const HANDED: usize = 7;
pub(crate) const HAIR: usize = 14;
pub(crate) const FINGER: usize = 3;
pub(crate) const FINGERTIP: usize = 4;
pub(crate) const HEAD: usize = 8;
pub(crate) const LEG: usize = 9;
pub(crate) const FOOT: usize = 5;
pub(crate) const HAND: usize = 6;
pub(crate) const LIGHT_HEADED: usize = 10;
pub(crate) const NECK: usize = 11;
pub(crate) const SPINE: usize = 12;
pub(crate) const BLOOD: usize = 15;
pub(crate) const LUNG: usize = 16;
/// C: TOE
pub(crate) const TOE: usize = 13;
pub(crate) const NOSE: usize = 17;
pub(crate) const STOMACH: usize = 18;

/// The names of the body parts of humanoids, by part.
/// C: humanoid_parts
const HUMANOID: [&str; 19] = [
    "arm",
    "eye",
    "face",
    "finger",
    "fingertip",
    "foot",
    "hand",
    "handed",
    "head",
    "leg",
    "light headed",
    "neck",
    "spine",
    "toe",
    "hair",
    "blood",
    "lung",
    "nose",
    "stomach",
];

/// The names of the body parts of jellies, puddings, blobs and jellyfish, by part.
/// C: jelly_parts
const JELLY: [&str; 19] = [
    "pseudopod",
    "dark spot",
    "front",
    "pseudopod extension",
    "pseudopod extremity",
    "pseudopod root",
    "grasp",
    "grasped",
    "cerebral area",
    "lower pseudopod",
    "viscous",
    "middle",
    "surface",
    "pseudopod extremity",
    "ripples",
    "juices",
    "surface",
    "sensor",
    "stomach",
];

/// The names of the body parts of other animals, by part.
/// C: animal_parts
const ANIMAL: [&str; 19] = [
    "forelimb",
    "eye",
    "face",
    "foreclaw",
    "claw tip",
    "rear claw",
    "foreclaw",
    "clawed",
    "head",
    "rear limb",
    "light headed",
    "neck",
    "spine",
    "rear claw tip",
    "fur",
    "blood",
    "lung",
    "nose",
    "stomach",
];

/// The names of the body parts of cockatrices and ravens, by part.
/// C: bird_parts
const BIRD: [&str; 19] = [
    "wing",
    "eye",
    "face",
    "wing",
    "wing tip",
    "foot",
    "wing",
    "winged",
    "head",
    "leg",
    "light headed",
    "neck",
    "spine",
    "toe",
    "feathers",
    "blood",
    "lung",
    "bill",
    "stomach",
];

/// The names of the body parts of centaurs, unicorns, ki-rin and rothes, by part.
/// C: horse_parts
const HORSE: [&str; 19] = [
    "foreleg",
    "eye",
    "face",
    "forehoof",
    "hoof tip",
    "rear hoof",
    "forehoof",
    "hooved",
    "head",
    "rear leg",
    "light headed",
    "neck",
    "backbone",
    "rear hoof tip",
    "mane",
    "blood",
    "lung",
    "nose",
    "stomach",
];

/// The names of the body parts of floating eyes and other spheres, by part.
/// C: sphere_parts
const SPHERE: [&str; 19] = [
    "appendage",
    "optic nerve",
    "body",
    "tentacle",
    "tentacle tip",
    "lower appendage",
    "tentacle",
    "tentacled",
    "body",
    "lower tentacle",
    "rotational",
    "equator",
    "body",
    "lower tentacle tip",
    "cilia",
    "life force",
    "retina",
    "olfactory nerve",
    "interior",
];

/// The names of the body parts of fungi, by part.
/// C: fungus_parts
const FUNGUS: [&str; 19] = [
    "mycelium",
    "visual area",
    "front",
    "hypha",
    "hypha",
    "root",
    "strand",
    "stranded",
    "cap area",
    "rhizome",
    "sporulated",
    "stalk",
    "root",
    "rhizome tip",
    "spores",
    "juices",
    "gill",
    "gill",
    "interior",
];

/// The names of the body parts of vortices and elementals, by part.
/// C: vortex_parts
const VORTEX: [&str; 19] = [
    "region",
    "eye",
    "front",
    "minor current",
    "minor current",
    "lower current",
    "swirl",
    "swirled",
    "central core",
    "lower current",
    "addled",
    "center",
    "currents",
    "edge",
    "currents",
    "life force",
    "center",
    "leading edge",
    "interior",
];

/// The names of the body parts of snakes and other slithy monsters, by part.
/// C: snake_parts
const SNAKE: [&str; 19] = [
    "vestigial limb",
    "eye",
    "face",
    "large scale",
    "large scale tip",
    "rear region",
    "scale gap",
    "scale gapped",
    "head",
    "rear region",
    "light headed",
    "neck",
    "length",
    "rear scale",
    "scales",
    "blood",
    "lung",
    "forked tongue",
    "stomach",
];

/// The names of the body parts of worms, by part.
/// C: worm_parts
const WORM: [&str; 19] = [
    "anterior segment",
    "light sensitive cell",
    "clitellum",
    "setae",
    "setae",
    "posterior segment",
    "segment",
    "segmented",
    "anterior segment",
    "posterior",
    "over stretched",
    "clitellum",
    "length",
    "posterior setae",
    "setae",
    "blood",
    "skin",
    "prostomium",
    "stomach",
];

/// The names of the body parts of spiders, by part.
/// C: spider_parts
const SPIDER: [&str; 19] = [
    "pedipalp",
    "eye",
    "face",
    "pedipalp",
    "tarsus",
    "claw",
    "pedipalp",
    "palped",
    "cephalothorax",
    "leg",
    "spun out",
    "cephalothorax",
    "abdomen",
    "claw",
    "hair",
    "hemolymph",
    "book lung",
    "labrum",
    "digestive tract",
];

/// The names of the body parts of eels and other sea monsters, by part.
/// C: fish_parts
const FISH: [&str; 19] = [
    "fin",
    "eye",
    "premaxillary",
    "pelvic axillary",
    "pelvic fin",
    "anal fin",
    "pectoral fin",
    "finned",
    "head",
    "peduncle",
    "played out",
    "gills",
    "dorsal fin",
    "caudal fin",
    "scales",
    "blood",
    "gill",
    "nostril",
    "stomach",
];

/// The name of body part `part` of a monster of type `t`.
/// C: polyself.c:mbodypart()
fn body_part_of(t: &nethack_data::tables::MonsterType, part: usize) -> &'static str {
    /// Humanoids with claw attacks whose hands are no claws.
    const NOT_CLAWS: [i8; 10] = [
        S_HUMAN,
        S_MUMMY,
        S_ZOMBIE,
        S_ANGEL,
        S_NYMPH,
        S_LEPRECHAUN,
        S_QUANTMECH,
        S_VAMPIRE,
        S_ORC,
        S_GIANT,
    ];
    const FINGER: usize = 3;
    const FINGERTIP: usize = 4;
    const TOE: usize = 13;
    const NOSE: usize = 17;
    let species = Species(t.index as i16);
    // Paw-ed monsters.
    if matches!(t.symbol, S_DOG | S_FELINE | S_RODENT) || species == PM_OWLBEAR {
        match part {
            HAND => return "paw",
            HANDED => return "pawed",
            FOOT => return "rear paw",
            ARM | LEG => return HORSE[part], // "foreleg", "rear leg"
            _ => {}                          // For other parts, use animal_parts[] below.
        }
    } else if t.symbol == S_YETI {
        // Excl. owlbear due to 'if' above.
        return HUMANOID[part];
    }
    if matches!(part, HAND | HANDED)
        && t.humanoid()
        && t.has_attack_type(AT_CLAW)
        && !NOT_CLAWS.contains(&t.symbol)
        && species != PM_STONE_GOLEM
        && species != PM_AMOROUS_DEMON
    {
        return if part == HAND { "claw" } else { "clawed" };
    }
    let arm_like = matches!(part, ARM | FINGER | FINGERTIP | HAND);
    match species {
        PM_MUMAK | PM_MASTODON if part == NOSE => return "trunk",
        PM_SHARK if part == HAIR => return "skin", // Sharks don't have scales.
        PM_JELLYFISH | PM_KRAKEN if matches!(part, ARM | FINGER | HAND | FOOT | TOE) => {
            return "tentacle";
        }
        PM_FLOATING_EYE if part == EYE => return "cornea",
        _ => {}
    }
    if t.humanoid() && (arm_like || part == HANDED) {
        return HUMANOID[part];
    }
    let parts = if t.symbol == S_COCKATRICE {
        if part == HAIR { &SNAKE } else { &BIRD }
    } else if species == PM_RAVEN {
        &BIRD
    } else if matches!(t.symbol, S_CENTAUR | S_UNICORN)
        || species == PM_KI_RIN
        || (species == PM_ROTHE && part != HAIR)
    {
        &HORSE
    } else if t.symbol == S_LIGHT {
        return if part == HANDED {
            "rayed"
        } else if arm_like {
            "ray"
        } else {
            "beam"
        };
    } else if species == PM_STALKER && part == HEAD {
        return "head";
    } else if t.symbol == S_EEL && species != PM_JELLYFISH {
        &FISH
    } else if t.symbol == S_WORM {
        &WORM
    } else if t.symbol == S_SPIDER {
        &SPIDER
    } else if t.slithy() || (t.symbol == S_DRAGON && part == HAIR) {
        &SNAKE
    } else if t.symbol == S_EYE {
        &SPHERE
    } else if matches!(t.symbol, S_JELLY | S_PUDDING | S_BLOB) || species == PM_JELLYFISH {
        &JELLY
    } else if matches!(t.symbol, S_VORTEX | S_ELEMENTAL) {
        &VORTEX
    } else if t.symbol == S_FUNGUS {
        &FUNGUS
    } else if t.humanoid() {
        &HUMANOID
    } else {
        &ANIMAL
    };
    parts[part]
}

impl Hero {
    /// The hero is right-handed.
    /// C macro: you.h:URIGHTY
    pub(crate) fn is_right_handed(&self) -> bool {
        self.handedness == crate::hero::new_hero::RIGHT_HANDED
    }
}

#[cfg(test)]
mod body_part_tests {
    use super::*;
    use nethack_data::tables::MONSTERS;

    #[test]
    fn parts_match_c() {
        let part = |species: Species, part| body_part_of(&MONSTERS[species.index()], part);
        assert_eq!(part(PM_HUMAN, HAND), "hand");
        assert_eq!(part(PM_LITTLE_DOG, HAND), "paw");
        assert_eq!(part(PM_LITTLE_DOG, LEG), "rear leg");
        assert_eq!(part(PM_PONY, FOOT), "rear hoof");
        assert_eq!(part(PM_FLOATING_EYE, EYE), "cornea");
        assert_eq!(part(PM_COCKATRICE, HAIR), "scales");
    }

    /// C's mbodypart() in polyself.c, through each of its special cases
    /// and each table of parts.
    #[test]
    fn every_kind_of_body_names_its_parts() {
        for (species, which, expected) in [
            (PM_JACKAL, HANDED, "pawed"),
            (PM_KITTEN, FOOT, "rear paw"),
            (PM_OWLBEAR, ARM, "foreleg"),
            (PM_JACKAL, HAIR, "fur"),
            (PM_SEWER_RAT, NOSE, "nose"),
            (PM_APE, HAND, "hand"),
            (PM_YETI, HAIR, "hair"),
            (PM_GARGOYLE, HAND, "claw"),
            (PM_TROLL, HANDED, "clawed"),
            (PM_GARGOYLE, ARM, "arm"),
            (PM_HUMAN_MUMMY, HAND, "hand"),
            (PM_STONE_GOLEM, HAND, "hand"),
            (PM_AMOROUS_DEMON, HANDED, "handed"),
            (PM_MUMAK, NOSE, "trunk"),
            (PM_MUMAK, HAND, "foreclaw"),
            (PM_SHARK, HAIR, "skin"),
            (PM_SHARK, ARM, "fin"),
            (PM_JELLYFISH, TOE, "tentacle"),
            (PM_KRAKEN, HAND, "tentacle"),
            (PM_COCKATRICE, ARM, "wing"),
            (PM_RAVEN, NOSE, "bill"),
            (PM_PLAINS_CENTAUR, HAND, "hand"),
            (PM_PLAINS_CENTAUR, FOOT, "rear hoof"),
            (PM_KI_RIN, HAIR, "mane"),
            (PM_ROTHE, HAIR, "fur"),
            (PM_ROTHE, SPINE, "backbone"),
            (PM_YELLOW_LIGHT, HANDED, "rayed"),
            (PM_YELLOW_LIGHT, FINGER, "ray"),
            (PM_YELLOW_LIGHT, EYE, "beam"),
            (PM_STALKER, HEAD, "head"),
            (PM_STALKER, FACE, "front"),
            (PM_LONG_WORM, HEAD, "anterior segment"),
            (PM_GIANT_SPIDER, BLOOD, "hemolymph"),
            (PM_SNAKE, HAND, "scale gap"),
            (PM_RED_DRAGON, HAIR, "scales"),
            (PM_RED_DRAGON, HEAD, "head"),
            (PM_FLOATING_EYE, ARM, "appendage"),
            (PM_BLUE_JELLY, HAND, "grasp"),
            (PM_AIR_ELEMENTAL, HEAD, "central core"),
            (PM_LICHEN, STOMACH, "interior"),
            (PM_NEWT, HAND, "foreclaw"),
        ] {
            assert_eq!(
                body_part_of(&MONSTERS[species.index()], which),
                expected,
                "{species:?} {which}"
            );
        }
    }
}

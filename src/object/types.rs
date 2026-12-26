// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from o_init.c and objects.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Mike Threepoint, 1989.
// NetHack may be freely redistributed.  See license for details.

//! The object types of one game: C `objects[]` after `init_objects()` has
//! shuffled the descriptions, with the class ranges and probabilities that
//! object creation reads.
//! C: o_init.c
//! C: objects.c

use nethack_data::rng::GameRng;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids;
use nethack_data::tables::{OBJECTS, ObjectType};

/// The object classes this file names, as indexes.
const ILLOBJ_CLASS: usize = ids::ILLOBJ_CLASS as usize;
const ARMOR_CLASS: usize = ids::ARMOR_CLASS as usize;
const RING_CLASS: usize = ids::RING_CLASS as usize;
const AMULET_CLASS: usize = ids::AMULET_CLASS as usize;
const POTION_CLASS: usize = ids::POTION_CLASS as usize;
const SCROLL_CLASS: usize = ids::SCROLL_CLASS as usize;
const SPBOOK_CLASS: usize = ids::SPBOOK_CLASS as usize;
const WAND_CLASS: usize = ids::WAND_CLASS as usize;
const GEM_CLASS: usize = ids::GEM_CLASS as usize;
const VENOM_CLASS: usize = ids::VENOM_CLASS as usize;
/// The number of object classes.
const MAXOCLASSES: usize = ids::MAXOCLASSES as usize;

/// The object types this file names, as indexes into `objects[]`.
const NUM_OBJECTS: usize = ids::NUM_OBJECTS as usize;
const AQUAMARINE: usize = ids::AQUAMARINE.index();
const CLOAK_OF_DISPLACEMENT: usize = ids::CLOAK_OF_DISPLACEMENT.index();
const CLOAK_OF_PROTECTION: usize = ids::CLOAK_OF_PROTECTION.index();
const DIAMOND: usize = ids::DIAMOND.index();
const EMERALD: usize = ids::EMERALD.index();
const FLUORITE: usize = ids::FLUORITE.index();
const GAUNTLETS_OF_DEXTERITY: usize = ids::GAUNTLETS_OF_DEXTERITY.index();
const HELM_OF_TELEPATHY: usize = ids::HELM_OF_TELEPATHY.index();
const HELMET: usize = ids::HELMET.index();
const LAST_REAL_GEM: usize = ids::LAST_REAL_GEM.index();
const LEATHER_GLOVES: usize = ids::LEATHER_GLOVES.index();
const LEVITATION_BOOTS: usize = ids::LEVITATION_BOOTS.index();
const POT_WATER: usize = ids::POT_WATER.index();
const SAPPHIRE: usize = ids::SAPPHIRE.index();
const SPEED_BOOTS: usize = ids::SPEED_BOOTS.index();
const TURQUOISE: usize = ids::TURQUOISE.index();
const WAN_NOTHING: usize = ids::WAN_NOTHING.index();

/// How a wand or spell is aimed.
/// C: NODIR, IMMEDIATE, RAY
pub const NODIR: u8 = 1;
pub const IMMEDIATE: u8 = 2;

/// The object types as one game sees them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectTypes {
    /// The `name` and `description` of each entry stay the
    /// strings of its own `obj_descr[]` entry; [`ObjectTypes::description`]
    /// gives the shuffled description.
    /// C: objects[]
    pub types: Vec<ObjectType>,
    /// For each entry, the one whose description it shows. C's
    /// `oc_name_idx` is always the entry's own index once `init_objects()`
    /// has run, so it is not kept.
    /// C: oc_descr_idx
    pub description_index: Vec<i16>,
    /// The first entry of each class; `[MAXOCLASSES]` and `[MAXOCLASSES +
    /// 1]` are `NUM_OBJECTS`.
    /// C: svb.bases
    pub bases: [i32; MAXOCLASSES + 2],
    /// Each class's total probability.
    /// C: go.oclass_prob_totals
    pub class_probability_totals: [i16; MAXOCLASSES],
    /// For each entry, whether the hero has seen or felt one.
    /// C: oc_encountered
    pub encountered: Vec<bool>,
    /// The object types discovered, grouped by class from
    /// `bases[]`, in discovery order within a class.
    /// C: svd.disco[]
    pub discoveries: Vec<ObjectTypeId>,
    /// For each entry, what the player calls it.
    /// C: uname
    pub(crate) called_names: Vec<Option<String>>,
    /// The prices shopkeepers have quoted for each entry.
    pub(crate) quoted_prices: Vec<QuotedPrices>,
}

/// The lowest and highest prices the hero was quoted for a kind of object.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct QuotedPrices {
    /// C: oc_buy_minseen, oc_buy_maxseen
    pub(crate) to_buy: Option<(i64, i64)>,
    /// C: oc_sell_minseen, oc_sell_maxseen
    pub(crate) to_sell: Option<(i64, i64)>,
}

impl Default for ObjectTypes {
    /// The table as C `objects_globals_init()` leaves it.
    fn default() -> Self {
        Self {
            types: OBJECTS.to_vec(),
            description_index: vec![0; OBJECTS.len()],
            bases: [0; MAXOCLASSES + 2],
            class_probability_totals: [0; MAXOCLASSES],
            encountered: vec![false; OBJECTS.len()],
            discoveries: vec![ObjectTypeId(0); NUM_OBJECTS],
            called_names: vec![None; OBJECTS.len()],
            quoted_prices: vec![QuotedPrices::default(); OBJECTS.len()],
        }
    }
}

impl ObjectTypes {
    /// The description `object_type` shows while its name is unknown.
    /// C macro: objclass.h:OBJ_DESCR()
    pub(crate) fn description(&self, object_type: usize) -> Option<&'static str> {
        OBJECTS[self.description_index[object_type] as usize].description
    }

    /// Sets up the class ranges and probabilities, randomizes the gem
    /// colors and shuffles the descriptions, as at the start of a game.
    /// Like C, it must run on a table fresh from [`ObjectTypes::default`]:
    /// it does not undo an earlier shuffle of colors and materials.
    /// C: o_init.c:init_objects()
    pub fn init_objects(&mut self, rng: &mut GameRng) {
        for (class, base) in self.bases.iter_mut().enumerate() {
            *base = 0;
            if class > 0 && class < MAXOCLASSES && self.types[class].class as usize != class {
                crate::end_of_game::game_panic(format_args!(
                    "init_objects: class for generic object #{class} doesn't match"
                ));
            }
        }
        // Not the terminating entry past NUM_OBJECTS.
        for (index, description_index) in
            self.description_index[..NUM_OBJECTS].iter_mut().enumerate()
        {
            *description_index = index as i16;
        }
        let mut first = MAXOCLASSES;
        let mut previous_class = -1;
        while first < NUM_OBJECTS {
            let object_class = self.types[first].class;
            if i32::from(object_class) < previous_class {
                crate::end_of_game::game_panic(format_args!(
                    "objects[{first}] class #{object_class} not in order!"
                ));
            }
            let mut last = first + 1;
            while last < NUM_OBJECTS && self.types[last].class == object_class {
                last += 1;
            }
            self.bases[object_class as usize] = first as i32;
            if object_class as usize == GEM_CLASS {
                self.set_gem_probabilities(0);
                self.randomize_gem_colors(rng);
            }
            first = last;
            previous_class = i32::from(object_class);
        }
        self.bases[MAXOCLASSES] = NUM_OBJECTS as i32;
        self.bases[MAXOCLASSES + 1] = NUM_OBJECTS as i32;
        for last in (0..MAXOCLASSES).rev() {
            if self.bases[last] == 0 {
                self.bases[last] = self.bases[last + 1];
            }
        }

        // An entry without a description must have its name known, and
        // one with a description must not; C repairs a mismatch.
        for object_type in MAXOCLASSES..NUM_OBJECTS {
            let known = self.types[object_type].name_known;
            if self.description(object_type).is_none() != known {
                // C also reports this with impossible() when
                // iflags.sanity_check is on; the compiled table has no
                // such entry.
                self.types[object_type].name_known = !known;
            }
        }
        self.init_class_probabilities();
        self.shuffle_all(rng);
        self.types[WAN_NOTHING].direction = if rng.below(2) != 0 { NODIR } else { IMMEDIATE };
    }

    /// Sets the gem probabilities for a level `level` ledgers deep (0 at
    /// the start of a game): the cheapest gems only appear deeper.
    /// C: o_init.c:setgemprobs()
    pub(crate) fn set_gem_probabilities(&mut self, level: i32) {
        let gems = self.bases[GEM_CLASS] as usize;
        let mut j = 0;
        while (j as i32) < 9 - level / 3 {
            self.types[gems + j].probability = 0;
            j += 1;
        }
        let first = gems + j;
        // C prints "Not enough gems?" if `first` is past the real gems,
        // which cannot happen at the start of a game.
        let real_gems = LAST_REAL_GEM + 1 - first;
        for (offset, gem) in self.types[first..=LAST_REAL_GEM].iter_mut().enumerate() {
            gem.probability = ((171 + offset) / real_gems) as i16;
        }
        let sum: i32 = (gems..self.bases[GEM_CLASS + 1] as usize)
            .map(|object_type| i32::from(self.types[object_type].probability))
            .sum();
        self.class_probability_totals[GEM_CLASS] = sum as i16;
    }

    /// Makes some gems a different color for this game.
    /// C: o_init.c:randomize_gem_colors()
    fn randomize_gem_colors(&mut self, rng: &mut GameRng) {
        if rng.below(2) != 0 {
            self.copy_description(TURQUOISE, SAPPHIRE);
        }
        if rng.below(2) != 0 {
            self.copy_description(AQUAMARINE, SAPPHIRE);
        }
        match rng.below(4) {
            1 => self.copy_description(FLUORITE, SAPPHIRE),
            2 => self.copy_description(FLUORITE, DIAMOND),
            3 => self.copy_description(FLUORITE, EMERALD),
            _ => {}
        }
    }

    /// C macro: o_init.c:COPY_OBJ_DESCR()
    fn copy_description(&mut self, to: usize, from: usize) {
        self.description_index[to] = self.description_index[from];
        self.types[to].color = self.types[from].color;
    }

    /// Sums each class's probabilities, giving each member of a class
    /// whose total is not positive probability 1.
    /// C: o_init.c:init_oclass_probs()
    pub(crate) fn init_class_probabilities(&mut self) {
        for class in 0..MAXOCLASSES {
            let members = self.bases[class] as usize..self.bases[class + 1] as usize;
            // C sums into a short.
            let mut sum: i16 = 0;
            for object_type in members.clone() {
                sum = sum.wrapping_add(self.types[object_type].probability);
            }
            if sum <= 0 && class != ILLOBJ_CLASS && !members.is_empty() {
                // C also reports this with impossible().
                for object_type in members {
                    self.types[object_type].probability = 1;
                    sum = sum.wrapping_add(1);
                }
            }
            self.class_probability_totals[class] = sum;
        }
    }

    /// The range of object types whose descriptions are shuffled with
    /// `object_type`'s, as `(low, high)`; just `object_type` if it is not shuffled.
    /// C: o_init.c:obj_shuffle_range()
    pub(super) fn shuffle_range(&self, object_type: usize) -> (usize, usize) {
        let class = self.types[object_type].class as usize;
        let (low, high) = match class {
            ARMOR_CLASS => [
                (HELMET, HELM_OF_TELEPATHY),
                (LEATHER_GLOVES, GAUNTLETS_OF_DEXTERITY),
                (CLOAK_OF_PROTECTION, CLOAK_OF_DISPLACEMENT),
                (SPEED_BOOTS, LEVITATION_BOOTS),
            ]
            .into_iter()
            .find(|&(low, high)| (low..=high).contains(&object_type))
            .unwrap_or((object_type, object_type)),
            POTION_CLASS => (self.bases[POTION_CLASS] as usize, POT_WATER - 1),
            AMULET_CLASS | SCROLL_CLASS | SPBOOK_CLASS => {
                // Non-magic and unique types keep their descriptions.
                let low = self.bases[class] as usize;
                let mut i = low;
                while self.types[i].class as usize == class
                    && !(self.types[i].unique || !self.types[i].magic)
                {
                    i += 1;
                }
                (low, i - 1)
            }
            RING_CLASS | WAND_CLASS | VENOM_CLASS => (
                self.bases[class] as usize,
                self.bases[class + 1] as usize - 1,
            ),
            _ => (object_type, object_type),
        };
        if object_type < low || object_type > high {
            (object_type, object_type)
        } else {
            (low, high)
        }
    }

    /// Shuffles the descriptions of every shuffled range.
    /// C: o_init.c:shuffle_all()
    fn shuffle_all(&mut self, rng: &mut GameRng) {
        const SHUFFLE_CLASSES: [usize; 7] = [
            AMULET_CLASS,
            POTION_CLASS,
            RING_CLASS,
            SCROLL_CLASS,
            SPBOOK_CLASS,
            WAND_CLASS,
            VENOM_CLASS,
        ];
        const SHUFFLE_TYPES: [usize; 4] =
            [HELMET, LEATHER_GLOVES, CLOAK_OF_PROTECTION, SPEED_BOOTS];
        for class in SHUFFLE_CLASSES {
            let (low, high) = self.shuffle_range(self.bases[class] as usize);
            self.shuffle(rng, low, high, true);
        }
        for object_type in SHUFFLE_TYPES {
            let (low, high) = self.shuffle_range(object_type);
            self.shuffle(rng, low, high, false);
        }
    }

    /// Shuffles the descriptions (with toughness, color and, if
    /// `shuffle_material`, material) among the types `o_low..=o_high` whose
    /// names are not known in advance.
    /// C: o_init.c:shuffle()
    fn shuffle(&mut self, rng: &mut GameRng, o_low: usize, o_high: usize, shuffle_material: bool) {
        let unknown = (o_low..=o_high)
            .filter(|&j| !self.types[j].name_known)
            .count();
        if unknown < 2 {
            return;
        }
        for j in o_low..=o_high {
            if self.types[j].name_known {
                continue;
            }
            let i = loop {
                let i = j + rng.below((o_high - j + 1) as i32) as usize;
                if !self.types[i].name_known {
                    break i;
                }
            };
            self.description_index.swap(j, i);
            let (tough, color) = (self.types[j].tough, self.types[j].color);
            self.types[j].tough = self.types[i].tough;
            self.types[j].color = self.types[i].color;
            self.types[i].tough = tough;
            self.types[i].color = color;
            if shuffle_material {
                let material = self.types[j].material;
                self.types[j].material = self.types[i].material;
                self.types[i].material = material;
            }
        }
    }
}

/// The types a Samurai knows by another name.
/// C: Japanese_items[]
pub(crate) const JAPANESE_ITEMS: [ObjectTypeId; 13] = [
    ids::SHORT_SWORD,
    ids::BROADSWORD,
    ids::FLAIL,
    ids::GLAIVE,
    ids::LOCK_PICK,
    ids::WOODEN_HARP,
    ids::MAGIC_HARP,
    ids::KNIFE,
    ids::PLATE_MAIL,
    ids::HELMET,
    ids::LEATHER_GLOVES,
    ids::FOOD_RATION,
    ids::POT_BOOZE,
];

impl crate::game::Game {
    /// Records that the hero knows object type `object_type` (with
    /// `mark_as_known`) or has met one (with `mark_as_encountered`).
    ///
    /// With `credit_hero`, that exercises wisdom.
    /// C: o_init.c:discover_object()
    pub(crate) fn discover_object(
        &mut self,
        object_type: ObjectTypeId,
        mark_as_known: bool,
        mark_as_encountered: bool,
        credit_hero: bool,
    ) {
        if object_type < ids::FIRST_OBJECT {
            return;
        }
        let i = object_type.index();
        let japanese = self.hero_extras.role.species == ids::PM_SAMURAI
            && JAPANESE_ITEMS.contains(&object_type);
        let types = &mut self.catalog.object_types;
        let known = types.types[i].name_known;
        if (!known && mark_as_known) || (!types.encountered[i] && mark_as_encountered) || japanese {
            let class = types.types[i].class as usize;
            let mut description_index = types.bases[class] as usize;
            while types.discoveries[description_index] != ObjectTypeId(0)
                && types.discoveries[description_index] != object_type
            {
                description_index += 1;
            }
            types.discoveries[description_index] = object_type;
            if mark_as_encountered {
                types.encountered[i] = true;
            }
            if !known && mark_as_known {
                types.types[i].name_known = true;
                if credit_hero {
                    self.exercise(ids::A_WIS, true);
                }
                // Not for the initial inventory or the final disclosure.
                if self.program.state.in_move_loop && !self.program.state.game_over {
                    if self.catalog.object_types.types[i].class == ids::GEM_CLASS {
                        // Could affect price of unpaid gems.
                        self.reprice_gems(Some(object_type));
                    }
                    self.update_inventory();
                }
            }
        }
    }

    /// Forgets object type `object_type`, which the player no longer calls
    /// anything, unless the hero has met one.
    /// C: o_init.c:undiscover_object()
    pub(crate) fn undiscover_object(&mut self, object_type: ObjectTypeId) {
        let types = &mut self.catalog.object_types;
        let i = object_type.index();
        if types.types[i].name_known || types.encountered[i] {
            return;
        }
        let class = types.types[i].class;
        let mut found = false;
        let mut description_index = types.bases[class as usize] as usize;
        while description_index < NUM_OBJECTS
            && types.discoveries[description_index] != ObjectTypeId(0)
            && types.types[description_index].class == class
        {
            if found {
                types.discoveries[description_index - 1] = types.discoveries[description_index];
            } else if types.discoveries[description_index] == object_type {
                found = true;
            }
            description_index += 1;
        }
        if found {
            types.discoveries[description_index - 1] = ObjectTypeId(0);
        } else {
            // Only a damaged file names a type left out of the discoveries.
            self.impossible("named object not in disco");
        }
        if class == ids::GEM_CLASS {
            self.reprice_gems(Some(object_type)); // It's actually been unlearned.
        }
    }

    /// C macro: hack.h:makeknown()
    pub(crate) fn make_known(&mut self, object_type: ObjectTypeId) {
        self.discover_object(object_type, true, true, true);
    }

    /// The hero sees object `object` up close.
    /// C: o_init.c:observe_object()
    pub(crate) fn observe_object(&mut self, object: crate::game::ObjectId) {
        let object_type = self.objects.get(object).kind;
        if object_type >= ids::FIRST_OBJECT && !self.hero.hallucination() {
            self.objects.get_mut(object).description_known = true;
            self.discover_object(object_type, false, true, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shuffled_ranges_keep_their_descriptions() {
        let mut types = ObjectTypes::default();
        let mut rng = GameRng::new(7, 7);
        types.init_objects(&mut rng);
        for class in [AMULET_CLASS, POTION_CLASS, RING_CLASS, WAND_CLASS] {
            let (low, high) = types.shuffle_range(types.bases[class] as usize);
            let mut before: Vec<_> = (low..=high).map(|o| OBJECTS[o].description).collect();
            let mut after: Vec<_> = (low..=high).map(|o| types.description(o)).collect();
            before.sort();
            after.sort();
            assert_eq!(before, after, "class {class}");
        }
        assert_eq!(types.bases[MAXOCLASSES], NUM_OBJECTS as i32);
        assert_eq!(types.description(POT_WATER), OBJECTS[POT_WATER].description);
    }

    fn started_types() -> ObjectTypes {
        let mut types = ObjectTypes::default();
        types.init_objects(&mut GameRng::new(7, 7));
        types
    }

    /// C's setgemprobs() in o_init.c: the 9 - level / 3 cheapest-first gems
    /// get no chance, the rest share 171 (each (171 + i) / count), and the
    /// class total counts glass and stones (691 + 138) as well.
    #[test]
    fn shallow_levels_make_no_precious_gems() {
        let mut types = started_types();
        let gem = |types: &ObjectTypes, kind: ObjectTypeId| types.types[kind.index()].probability;
        for (level, zeroed, first_share) in
            [(0, 9, 13), (3, 8, 12), (5, 8, 12), (27, 0, 7), (40, 0, 7)]
        {
            types.set_gem_probabilities(level);
            let first = ids::DILITHIUM_CRYSTAL.index();
            for (kind, gem) in types.types.iter().enumerate().skip(first).take(zeroed) {
                assert_eq!(gem.probability, 0, "level {level} gem {kind}");
            }
            assert_eq!(
                types.types[first + zeroed].probability,
                first_share,
                "level {level}"
            );
            let real: i32 = (first..=LAST_REAL_GEM)
                .map(|kind| i32::from(types.types[kind].probability))
                .sum();
            assert_eq!(real, 171, "level {level}");
            assert_eq!(
                types.class_probability_totals[GEM_CLASS], 1000,
                "level {level}"
            );
        }
        types.set_gem_probabilities(0);
        assert_eq!(gem(&types, ids::CITRINE), 0);
        assert_eq!(gem(&types, ids::AQUAMARINE), 13);
        assert_eq!(gem(&types, ids::AGATE), 14);
        assert_eq!(gem(&types, ids::JADE), 14);
        assert_eq!(gem(&types, ids::WORTHLESS_ORANGE_GLASS), 76);
        types.set_gem_probabilities(27);
        assert_eq!(gem(&types, ids::DILITHIUM_CRYSTAL), 7);
        assert_eq!(gem(&types, ids::EMERALD), 8);
    }

    /// C's init_oclass_probs() in o_init.c: each class's total is the sum
    /// of its members' chances; a class whose total is not positive gives
    /// each member a chance of 1, but the generic objects stay at 0.
    #[test]
    fn a_class_with_no_chances_gives_each_member_one() {
        let mut types = started_types();
        let potions = types.bases[POTION_CLASS] as usize..types.bases[POTION_CLASS + 1] as usize;
        let table: i32 = potions
            .clone()
            .map(|kind| i32::from(OBJECTS[kind].probability))
            .sum();
        assert_eq!(
            i32::from(types.class_probability_totals[POTION_CLASS]),
            table
        );
        assert_eq!(types.class_probability_totals[ILLOBJ_CLASS], 0);
        for kind in potions.clone() {
            types.types[kind].probability = 0;
        }
        types.types[potions.start].probability = -3;
        types.init_class_probabilities();
        assert_eq!(
            types.class_probability_totals[POTION_CLASS] as usize,
            potions.len() - 3
        );
        assert!(
            potions
                .clone()
                .all(|kind| types.types[kind].probability == 1)
        );
        assert_eq!(types.class_probability_totals[ILLOBJ_CLASS], 0);
    }

    /// C's obj_shuffle_range() in o_init.c: the ranges whose descriptions are
    /// shuffled together; amulets, scrolls and spellbooks stop at the first
    /// non-magic or unique type, potions before water.
    #[test]
    fn shuffled_ranges_follow_the_class() {
        let types = started_types();
        let range = |kind: ObjectTypeId| {
            let (low, high) = types.shuffle_range(kind.index());
            (ObjectTypeId(low as i16), ObjectTypeId(high as i16))
        };
        for (kind, low, high) in [
            (
                ids::HELM_OF_BRILLIANCE,
                ids::HELM_OF_BRILLIANCE,
                ids::HELM_OF_BRILLIANCE,
            ),
            (ids::HELMET, ids::HELMET, ids::HELM_OF_TELEPATHY),
            (ids::HELM_OF_TELEPATHY, ids::HELMET, ids::HELM_OF_TELEPATHY),
            (
                ids::LEATHER_GLOVES,
                ids::LEATHER_GLOVES,
                ids::GAUNTLETS_OF_DEXTERITY,
            ),
            (ids::ELVEN_CLOAK, ids::ELVEN_CLOAK, ids::ELVEN_CLOAK),
            (
                ids::CLOAK_OF_PROTECTION,
                ids::CLOAK_OF_PROTECTION,
                ids::CLOAK_OF_DISPLACEMENT,
            ),
            (
                ids::LEVITATION_BOOTS,
                ids::SPEED_BOOTS,
                ids::LEVITATION_BOOTS,
            ),
            (ids::PLATE_MAIL, ids::PLATE_MAIL, ids::PLATE_MAIL),
            (ids::POT_OIL, ids::POT_GAIN_ABILITY, ids::POT_OIL),
            (ids::POT_WATER, ids::POT_WATER, ids::POT_WATER),
            (
                ids::AMULET_OF_ESP,
                ids::AMULET_OF_ESP,
                ids::AMULET_OF_FLYING,
            ),
            (
                ids::FAKE_AMULET_OF_YENDOR,
                ids::FAKE_AMULET_OF_YENDOR,
                ids::FAKE_AMULET_OF_YENDOR,
            ),
            (
                ids::AMULET_OF_YENDOR,
                ids::AMULET_OF_YENDOR,
                ids::AMULET_OF_YENDOR,
            ),
            (
                ids::SCR_STINKING_CLOUD,
                ids::SCR_ENCHANT_ARMOR,
                ObjectTypeId(ids::SCR_MAIL.0 - 1),
            ),
            (ids::SCR_MAIL, ids::SCR_MAIL, ids::SCR_MAIL),
            (
                ids::SCR_BLANK_PAPER,
                ids::SCR_BLANK_PAPER,
                ids::SCR_BLANK_PAPER,
            ),
            (ids::SPE_DIG, ids::SPE_DIG, ids::SPE_CHAIN_LIGHTNING),
            (ids::SPE_NOVEL, ids::SPE_NOVEL, ids::SPE_NOVEL),
            (
                ids::RIN_ADORNMENT,
                ids::RIN_ADORNMENT,
                ids::RIN_PROTECTION_FROM_SHAPE_CHAN,
            ),
            (ids::WAN_DEATH, ids::WAN_LIGHT, ids::WAN3),
            (ids::ACID_VENOM, ids::BLINDING_VENOM, ids::ACID_VENOM),
            (ids::RUBY, ids::RUBY, ids::RUBY),
            (ids::LONG_SWORD, ids::LONG_SWORD, ids::LONG_SWORD),
        ] {
            assert_eq!(range(kind), (low, high), "{kind:?}");
        }
    }
}

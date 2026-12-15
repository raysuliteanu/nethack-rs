//! The object types of one game: C `objects[]` after `init_objects()` has
//! shuffled the descriptions, with the class ranges and probabilities that
//! object creation reads.

use crate::rng::GameRng;
use crate::tables::ids;
use crate::tables::{OBJECTS, ObjectType};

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
pub const MAXOCLASSES: usize = ids::MAXOCLASSES as usize;

/// The object types this file names, as indexes into `objects[]`.
const NUM_OBJECTS: usize = ids::NUM_OBJECTS as usize;
const AQUAMARINE: usize = ids::AQUAMARINE as usize;
const CLOAK_OF_DISPLACEMENT: usize = ids::CLOAK_OF_DISPLACEMENT as usize;
const CLOAK_OF_PROTECTION: usize = ids::CLOAK_OF_PROTECTION as usize;
const DIAMOND: usize = ids::DIAMOND as usize;
const EMERALD: usize = ids::EMERALD as usize;
const FLUORITE: usize = ids::FLUORITE as usize;
const GAUNTLETS_OF_DEXTERITY: usize = ids::GAUNTLETS_OF_DEXTERITY as usize;
const HELM_OF_TELEPATHY: usize = ids::HELM_OF_TELEPATHY as usize;
const HELMET: usize = ids::HELMET as usize;
const LAST_REAL_GEM: usize = ids::LAST_REAL_GEM as usize;
const LEATHER_GLOVES: usize = ids::LEATHER_GLOVES as usize;
const LEVITATION_BOOTS: usize = ids::LEVITATION_BOOTS as usize;
const POT_WATER: usize = ids::POT_WATER as usize;
const SAPPHIRE: usize = ids::SAPPHIRE as usize;
const SPEED_BOOTS: usize = ids::SPEED_BOOTS as usize;
const TURQUOISE: usize = ids::TURQUOISE as usize;
const WAN_NOTHING: usize = ids::WAN_NOTHING as usize;

/// C `oc_dir` values (`objclass.h`).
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
    /// C `oc_descr_idx` of each entry: the `obj_descr[]` entry whose
    /// description it shows. C `oc_name_idx` is always the entry's own
    /// index once `init_objects()` has run, so it is not kept.
    /// C: descr_idx
    pub description_index: Vec<i16>,
    /// C `svb.bases`: the first entry of each class; `[MAXOCLASSES]` and
    /// `[MAXOCLASSES + 1]` are `NUM_OBJECTS`.
    pub bases: [i32; MAXOCLASSES + 2],
    /// Each class's total probability.
    /// C: go.oclass_prob_totals
    pub class_probability_totals: [i16; MAXOCLASSES],
    /// C `oc_encountered` of each entry: the hero has seen or felt one.
    pub encountered: Vec<bool>,
    /// The object types discovered, grouped by class from
    /// `bases[]`, in discovery order within a class.
    /// C: svd.disco[]
    pub discoveries: Vec<i16>,
    /// C `oc_uname` of each entry: what the player calls it.
    /// C: uname
    pub called_names: Vec<Option<String>>,
    /// The prices shopkeepers have quoted for each entry.
    pub quoted_prices: Vec<QuotedPrices>,
}

/// The lowest and highest prices the hero was quoted for a kind of object.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QuotedPrices {
    /// C: oc_buy_minseen, oc_buy_maxseen
    pub to_buy: Option<(i64, i64)>,
    /// C: oc_sell_minseen, oc_sell_maxseen
    pub to_sell: Option<(i64, i64)>,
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
            discoveries: vec![0; NUM_OBJECTS],
            called_names: vec![None; OBJECTS.len()],
            quoted_prices: vec![QuotedPrices::default(); OBJECTS.len()],
        }
    }
}

impl ObjectTypes {
    /// C `OBJ_DESCR(objects[otyp])`: the description `object_type` shows while
    /// its name is unknown.
    pub fn description(&self, object_type: usize) -> Option<&'static str> {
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
            if class > 0 && class < MAXOCLASSES {
                assert_eq!(
                    self.types[class].class as usize, class,
                    "init_objects: class for generic object #{class} doesn't match"
                );
            }
        }
        // Not the terminating entry past NUM_OBJECTS.
        for (index, descr_idx) in self.description_index[..NUM_OBJECTS].iter_mut().enumerate() {
            *descr_idx = index as i16;
        }
        let mut first = MAXOCLASSES;
        let mut prevoclass = -1;
        while first < NUM_OBJECTS {
            let object_class = self.types[first].class;
            assert!(
                i32::from(object_class) >= prevoclass,
                "objects[{first}] class #{object_class} not in order!"
            );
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
            prevoclass = i32::from(object_class);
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

    /// C `COPY_OBJ_DESCR()`.
    fn copy_description(&mut self, to: usize, from: usize) {
        self.description_index[to] = self.description_index[from];
        self.types[to].color = self.types[from].color;
    }

    /// Sums each class's probabilities, giving each member of a class
    /// whose total is not positive probability 1.
    /// C: o_init.c:init_oclass_probs()
    pub fn init_class_probabilities(&mut self) {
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
    pub fn object_shuffle_range(&self, object_type: usize) -> (usize, usize) {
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
            let (low, high) = self.object_shuffle_range(self.bases[class] as usize);
            self.shuffle(rng, low, high, true);
        }
        for object_type in SHUFFLE_TYPES {
            let (low, high) = self.object_shuffle_range(object_type);
            self.shuffle(rng, low, high, false);
        }
    }

    /// Shuffles the descriptions (with toughness, color and, if
    /// `domaterial`, material) among the types `o_low..=o_high` whose
    /// names are not known in advance.
    /// C: o_init.c:shuffle()
    fn shuffle(&mut self, rng: &mut GameRng, o_low: usize, o_high: usize, domaterial: bool) {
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
            if domaterial {
                let material = self.types[j].material;
                self.types[j].material = self.types[i].material;
                self.types[i].material = material;
            }
        }
    }
}

/// C `Japanese_items[]` (`objnam.c`): the types a Samurai knows by another
/// name.
pub(crate) const JAPANESE_ITEMS: [i16; 13] = [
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
    /// Records that the hero knows object type `oindx` (with
    /// `mark_as_known`) or has met one (with `mark_as_encountered`).
    ///
    /// With `credit_hero`, that exercises wisdom.
    /// C: o_init.c:discover_object()
    pub fn discover_object(
        &mut self,
        oindx: i16,
        mark_as_known: bool,
        mark_as_encountered: bool,
        credit_hero: bool,
    ) {
        if oindx < ids::FIRST_OBJECT {
            return;
        }
        let i = oindx as usize;
        let japanese = self.role.species == ids::PM_SAMURAI && JAPANESE_ITEMS.contains(&oindx);
        let types = &mut self.object_types;
        let known = types.types[i].name_known;
        if (!known && mark_as_known) || (!types.encountered[i] && mark_as_encountered) || japanese {
            let acls = types.types[i].class as usize;
            let mut dindx = types.bases[acls] as usize;
            while types.discoveries[dindx] != 0 && types.discoveries[dindx] != oindx {
                dindx += 1;
            }
            types.discoveries[dindx] = oindx;
            if mark_as_encountered {
                types.encountered[i] = true;
            }
            if !known && mark_as_known {
                types.types[i].name_known = true;
                if credit_hero {
                    const A_WIS: usize = 2;
                    self.exercise(A_WIS, true);
                }
                // Not for the initial inventory or the final disclosure.
                if self.program_state.in_moveloop && !self.program_state.gameover {
                    if self.object_types.types[i].class == ids::GEM_CLASS {
                        // Could affect price of unpaid gems.
                        self.reprice_gems(Some(oindx));
                    }
                    self.update_inventory();
                }
            }
        }
    }

    /// Forgets object type `oindx`, which the player no longer calls
    /// anything, unless the hero has met one.
    /// C: o_init.c:undiscover_object()
    pub fn undiscover_object(&mut self, oindx: i16) {
        let types = &mut self.object_types;
        let i = oindx as usize;
        if types.types[i].name_known || types.encountered[i] {
            return;
        }
        let acls = types.types[i].class;
        let mut found = false;
        let mut dindx = types.bases[acls as usize] as usize;
        while dindx < NUM_OBJECTS
            && types.discoveries[dindx] != 0
            && types.types[dindx].class == acls
        {
            if found {
                types.discoveries[dindx - 1] = types.discoveries[dindx];
            } else if types.discoveries[dindx] == oindx {
                found = true;
            }
            dindx += 1;
        }
        assert!(found, "named object not in disco");
        types.discoveries[dindx - 1] = 0;
        if acls == ids::GEM_CLASS {
            self.reprice_gems(Some(oindx)); // It's actually been unlearned.
        }
    }

    /// C `makeknown()`.
    pub fn make_known(&mut self, object_type: i16) {
        self.discover_object(object_type, true, true, true);
    }

    /// The hero sees object `object` up close.
    ///
    /// C skips this while the hero hallucinates; the hero's intrinsics are
    /// not ported yet.
    /// C: o_init.c:observe_object()
    pub fn observe_object(&mut self, object: crate::game::ObjectId) {
        let object_type = self.objects.get(object).kind;
        if object_type >= ids::FIRST_OBJECT {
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
            let (low, high) = types.object_shuffle_range(types.bases[class] as usize);
            let mut before: Vec<_> = (low..=high).map(|o| OBJECTS[o].description).collect();
            let mut after: Vec<_> = (low..=high).map(|o| types.description(o)).collect();
            before.sort();
            after.sort();
            assert_eq!(before, after, "class {class}");
        }
        assert_eq!(types.bases[MAXOCLASSES], NUM_OBJECTS as i32);
        assert_eq!(types.description(POT_WATER), OBJECTS[POT_WATER].description);
    }
}

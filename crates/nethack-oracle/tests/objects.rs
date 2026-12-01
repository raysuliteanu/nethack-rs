//! `ObjectTypes::init_objects` matches C `init_objects()`: every field of
//! every object type, the descriptions, the class bases and probability
//! totals, and the RNG draws.

use nethack_oracle::tables::c_objects;
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::objects::{self as o, ObjectTypes};
use nethack_rs::rng::GameRng;

#[test]
fn object_constants_match_c() {
    let classes = [
        (o::ILLOBJ_CLASS, c::objclass_classes_ILLOBJ_CLASS),
        (o::ARMOR_CLASS, c::objclass_classes_ARMOR_CLASS),
        (o::RING_CLASS, c::objclass_classes_RING_CLASS),
        (o::AMULET_CLASS, c::objclass_classes_AMULET_CLASS),
        (o::POTION_CLASS, c::objclass_classes_POTION_CLASS),
        (o::SCROLL_CLASS, c::objclass_classes_SCROLL_CLASS),
        (o::SPBOOK_CLASS, c::objclass_classes_SPBOOK_CLASS),
        (o::WAND_CLASS, c::objclass_classes_WAND_CLASS),
        (o::GEM_CLASS, c::objclass_classes_GEM_CLASS),
        (o::VENOM_CLASS, c::objclass_classes_VENOM_CLASS),
        (o::MAXOCLASSES, c::objclass_classes_MAXOCLASSES),
    ];
    for (rust, c) in classes {
        assert_eq!(rust, c as usize);
    }
    let types = [
        (o::HELMET, c::objects_nums_HELMET),
        (o::HELM_OF_TELEPATHY, c::objects_nums_HELM_OF_TELEPATHY),
        (o::CLOAK_OF_PROTECTION, c::objects_nums_CLOAK_OF_PROTECTION),
        (
            o::CLOAK_OF_DISPLACEMENT,
            c::objects_nums_CLOAK_OF_DISPLACEMENT,
        ),
        (o::LEATHER_GLOVES, c::objects_nums_LEATHER_GLOVES),
        (
            o::GAUNTLETS_OF_DEXTERITY,
            c::objects_nums_GAUNTLETS_OF_DEXTERITY,
        ),
        (o::SPEED_BOOTS, c::objects_nums_SPEED_BOOTS),
        (o::LEVITATION_BOOTS, c::objects_nums_LEVITATION_BOOTS),
        (o::POT_WATER, c::objects_nums_POT_WATER),
        (o::SPE_LIGHT, c::objects_nums_SPE_LIGHT),
        (o::WAN_NOTHING, c::objects_nums_WAN_NOTHING),
        (o::DIAMOND, c::objects_nums_DIAMOND),
        (o::SAPPHIRE, c::objects_nums_SAPPHIRE),
        (o::EMERALD, c::objects_nums_EMERALD),
        (o::TURQUOISE, c::objects_nums_TURQUOISE),
        (o::AQUAMARINE, c::objects_nums_AQUAMARINE),
        (o::FLUORITE, c::objects_nums_FLUORITE),
        (o::LAST_REAL_GEM, c::objects_nums_LAST_REAL_GEM),
        (o::NUM_OBJECTS, c::objects_nums_NUM_OBJECTS),
    ];
    for (rust, c) in types {
        assert_eq!(rust, c as usize);
    }
    assert_eq!(u32::from(o::NODIR), g::NODIR);
    assert_eq!(u32::from(o::IMMEDIATE), g::IMMEDIATE);
}

#[test]
fn init_objects_matches_c() {
    let mut oracle = Oracle::new();
    for seed in 0..300 {
        let context = format!("seed {seed}");
        // SAFETY: the oracle owns the C globals; a new game starts from the
        // compiled table, which an earlier init_objects() has shuffled.
        unsafe { c::objects_globals_init() };
        oracle.seed(seed, seed);
        // SAFETY: as above.
        let ((), c_draws) = oracle.call(|| unsafe { c::init_objects() });

        let mut rng = GameRng::new(seed, seed);
        rng.start_trace();
        let mut types = ObjectTypes::default();
        types.init_objects(&mut rng);
        assert_same_draws(&c_draws, &rng.take_trace(), &context);

        // SAFETY: as above.
        let (objects, svb, go) = unsafe {
            (
                &*(&raw const g::objects),
                &*(&raw const g::svb),
                &*(&raw const g::go),
            )
        };
        let c_classes = c_objects();
        for (otyp, (c_class, rust_class)) in c_classes.iter().zip(&types.classes).enumerate() {
            assert_eq!(c_class, rust_class, "{context}: objects[{otyp}]");
        }
        let c_descr_idx: Vec<i16> = objects.iter().map(|o| o.oc_descr_idx).collect();
        assert_eq!(c_descr_idx, types.descr_idx, "{context}: oc_descr_idx");
        assert!(
            objects[..o::NUM_OBJECTS]
                .iter()
                .enumerate()
                .all(|(otyp, o)| o.oc_name_idx as usize == otyp),
            "{context}: oc_name_idx"
        );
        assert_eq!(svb.bases, types.bases, "{context}: bases");
        assert_eq!(
            go.oclass_prob_totals, types.oclass_prob_totals,
            "{context}: oclass_prob_totals"
        );
    }
}

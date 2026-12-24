//! `ObjectTypes::init_objects` matches C `init_objects()`: every field of
//! every object type, the descriptions, the class bases and probability
//! totals, and the RNG draws.

use nethack_data::rng::GameRng;
use nethack_oracle::tables::c_objects;
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::object::types::{self as o, ObjectTypes};
use nethack_verification::rng_trace;

#[test]
fn object_constants_match_c() {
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
        rng_trace::start(&mut rng);
        let mut types = ObjectTypes::default();
        types.init_objects(&mut rng);
        assert_same_draws(&c_draws, &rng_trace::take(&mut rng), &context);

        // SAFETY: as above.
        let (objects, svb, go) = unsafe {
            (
                &*(&raw const g::objects),
                &*(&raw const g::svb),
                &*(&raw const g::go),
            )
        };
        let c_classes = c_objects();
        for (object_type, (c_class, rust_class)) in c_classes.iter().zip(&types.types).enumerate() {
            assert_eq!(c_class, rust_class, "{context}: objects[{object_type}]");
        }
        let c_descr_idx: Vec<i16> = objects.iter().map(|o| o.oc_descr_idx).collect();
        assert_eq!(
            c_descr_idx, types.description_index,
            "{context}: oc_descr_idx"
        );
        assert!(
            objects[..nethack_data::tables::ids::NUM_OBJECTS as usize]
                .iter()
                .enumerate()
                .all(|(object_type, o)| o.oc_name_idx as usize == object_type),
            "{context}: oc_name_idx"
        );
        assert_eq!(svb.bases, types.bases, "{context}: bases");
        assert_eq!(
            go.oclass_prob_totals, types.class_probability_totals,
            "{context}: oclass_prob_totals"
        );
    }
}

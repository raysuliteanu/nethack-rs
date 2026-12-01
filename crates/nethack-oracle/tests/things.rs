//! The recorded C layouts of `struct obj` and `struct monst` (for the save
//! codecs of Phase 10), and the obj/monst conversions the other oracle tests
//! rely on.

use std::mem::offset_of;

use nethack_oracle_sys as c;
use nethack_rs::monst::MONST_C_SIZE;
use nethack_rs::obj::OBJ_C_SIZE;

/// Checks each `(field, offset)` pair against bindgen's layout.
macro_rules! assert_layout {
    ($type:ty, $size:expr; $($field:ident = $offset:expr),* $(,)?) => {
        assert_eq!(size_of::<$type>(), $size, "sizeof({})", stringify!($type));
        $(
            assert_eq!(
                offset_of!($type, $field),
                $offset,
                "offsetof({}, {})",
                stringify!($type),
                stringify!($field)
            );
        )*
    };
}

#[test]
fn obj_layout_matches_the_record() {
    // `_bitfield_1` holds the 5 bytes of bitfields, `cursed` through
    // `named_how`, in declaration order from bit 0.
    assert_layout!(c::obj, OBJ_C_SIZE;
        nobj = 0, v = 8, cobj = 16, o_id = 24, ox = 28, oy = 30, otyp = 32,
        owt = 36, quan = 40, spe = 48, oclass = 49, invlet = 50,
        oartifact = 51, where_ = 52, timed = 54, _bitfield_1 = 56,
        corpsenm = 64, usecount = 68, oeaten = 72, age = 80, owornmask = 88,
        lua_ref_cnt = 96, omigr_from_dnum = 100, omigr_from_dlevel = 102,
        oextra = 104,
    );
}

#[test]
fn monst_layout_matches_the_record() {
    // `_bitfield_1` holds the bitfields, `female` through `mgenmklev`.
    assert_layout!(c::monst, MONST_C_SIZE;
        nmon = 0, data = 8, m_id = 16, mnum = 20, cham = 22, movement = 24,
        m_lev = 26, malign = 27, mx = 28, my = 30, mux = 32, muy = 34,
        mtrack = 36, mhp = 52, mhpmax = 56, mappearance = 60, m_ap_type = 64,
        mtame = 65, mintrinsics = 66, mextrinsics = 68, seen_resistance = 72,
        mspec_used = 80, _bitfield_1 = 84, mstrategy = 96, mgoal = 104,
        mtrapseen = 112, mlstmv = 120, mstate = 128, migflags = 136,
        mspare1 = 144, minvent = 152, mw = 160, misc_worn_check = 168,
        weapon_check = 176, meating = 180, mextra = 184,
    );
}

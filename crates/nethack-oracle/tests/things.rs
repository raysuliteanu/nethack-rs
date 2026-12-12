//! The recorded C layouts of `struct obj` and `struct monst` (for the save
//! codecs of Phase 10), and the obj/monst conversions the other oracle tests
//! rely on.

use std::mem::offset_of;

use nethack_oracle_sys as c;
use nethack_rs::monster::MONST_C_SIZE;
use nethack_rs::object::OBJ_C_SIZE;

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
    // `_bitfield_1` holds the bitfields, `female` through `made_by_level_generation`.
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

#[test]
fn epri_layout_matches_the_record() {
    assert_layout!(c::epri, nethack_rs::monster::EPRI_C_SIZE;
        parentmid = 0, shralign = 4, shroom = 5, shrpos = 6, shrlevel = 10,
        cheapskate_count = 16, intone_time = 24, enter_time = 32,
        hostile_time = 40, peaceful_time = 48,
    );
}

#[test]
fn eshk_layout_matches_the_record() {
    assert_layout!(c::bill_x, nethack_rs::monster::BILL_X_C_SIZE;
        bo_id = 0, useup = 4, price = 8, bquan = 16,
    );
    assert_layout!(c::eshk, nethack_rs::monster::ESHK_C_SIZE;
        parentmid = 0, robbed = 8, credit = 16, debit = 24, loan = 32,
        shoptype = 40, shoproom = 44, unused = 45, following = 46,
        surcharge = 47, dismiss_kops = 48, shk = 50, shd = 54, shoplevel = 58,
        billct = 64, bill = 72, bill_p = 4872, break_seq = 4880,
        seq_peaceful = 4888, visitct = 4892, customer = 4896, shknam = 4928,
    );
    // C BILLSZ: `bill` runs up to `bill_p`.
    assert_eq!(
        nethack_rs::monster::BILLSZ * size_of::<c::bill_x>(),
        offset_of!(c::eshk, bill_p) - offset_of!(c::eshk, bill)
    );
}

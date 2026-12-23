//! Saved C layout and creation behavior for traps.

use nethack_oracle_sys as c;

#[test]
fn trap_layout_matches_the_record() {
    c::claim_process();
    assert_eq!(nethack_rs::dungeon::trap::TRAP_C_SIZE, size_of::<c::trap>());
    assert_eq!(0, std::mem::offset_of!(c::trap, ntrap));
    assert_eq!(8, std::mem::offset_of!(c::trap, tx));
    assert_eq!(10, std::mem::offset_of!(c::trap, ty));
    assert_eq!(12, std::mem::offset_of!(c::trap, dst));
    assert_eq!(16, std::mem::offset_of!(c::trap, launch));
    assert_eq!(20, std::mem::offset_of!(c::trap, _bitfield_1));
    assert_eq!(22, std::mem::offset_of!(c::trap, vl));
}

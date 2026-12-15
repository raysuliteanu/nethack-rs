//! Monsters fighting monsters (`mhitm.c`).
//!
//! C: mhitm.c

/// What came of an attack, as bits.
/// C: M_ATTK_MISS
pub const ATTACK_MISSED: i32 = 0x0;
pub const ATTACK_HIT: i32 = 0x1;
pub const ATTACK_DEFENDER_DIED: i32 = 0x2;
pub const ATTACK_AGGRESSOR_DIED: i32 = 0x4;
/// The aggressor is done with its turn.
pub const ATTACK_AGGRESSOR_DONE: i32 = 0x8;

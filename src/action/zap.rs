// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from zap.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Wands, rays and spells that work like them (`zap.c`).
//! C: zap.c

use crate::dungeon::level::Terrain;

pub(crate) mod item_destruction;
pub(crate) mod monster_effects;
mod object_effects;
pub(crate) mod terrain_effects;
pub(super) mod wands;

/// The state of a door.
/// C: D_*
pub(super) const D_NODOOR: u8 = 0;
pub(crate) const D_BROKEN: u8 = 1;
const D_ISOPEN: u8 = 2;
const D_CLOSED: u8 = 4;
const D_LOCKED: u8 = 8;
const D_TRAPPED: u8 = 16;

/// Kinds of ray, as remainders of a type by 10. Types 0 to 9 are wands', 10
/// to 19 spells' and 20 to 29 breath.
/// C: ZT_*
pub(crate) const ZT_MAGIC_MISSILE: i32 = 0;
pub(crate) const ZT_FIRE: i32 = 1;
pub(crate) const ZT_POISON_GAS: i32 = 6;
pub(crate) const ZT_ACID: i32 = 7;
pub(crate) const ZT_COLD: i32 = 2;
pub(crate) const ZT_SLEEP: i32 = 3;
pub(crate) const ZT_DEATH: i32 = 4;
pub(crate) const ZT_LIGHTNING: i32 = 5;

/// Rays pass through.
/// C macro: rm.h:ZAP_POS()
pub(crate) fn zap_position(terrain: Terrain) -> bool {
    !terrain.is_obstructed()
}

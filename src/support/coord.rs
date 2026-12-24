// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from global.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! A map position.
//!
//! C: global.h

/// A map position; each axis is C's `int16_t` coordinate type.
/// C: coordxy
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}

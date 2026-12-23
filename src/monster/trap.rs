// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from trap.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Monsters and traps (`trap.c`): setting them off, being held by them and
//! getting free.
//!
//! C: trap.c

use crate::dungeon::level::Coord;
use crate::dungeon::trap::{is_floor_triggered, is_hole, is_pit};
use crate::game::{Game, MonsterId};
use crate::monster::movement::TrapResult;
use crate::tables::ids::*;

/// C: FORCETRAP, in the flags of [`Game::trigger_monster_trap`].
pub(crate) const FORCETRAP: u32 = 0x01;
/// C: FORCEBUNGLE
pub(crate) const FORCEBUNGLE: u32 = 0x04;
/// C: RECURSIVETRAP
pub(crate) const RECURSIVETRAP: u32 = 0x08;
/// A web says nothing.
pub(crate) const NOWEBMSG: u32 = 0x02;
/// C: TOOKPLUNGE
pub(crate) const TOOKPLUNGE: u32 = 0x10;
/// C: VIASITTING
pub(crate) const VIASITTING: u32 = 0x20;
/// C: FAILEDUNTRAP
pub(crate) const FAILEDUNTRAP: u32 = 0x40;
/// C: HURTLING
pub(crate) const HURTLING: u32 = 0x80;

impl Game {
    /// Whether monster `monster` is in the air over a trap.
    /// C: trap.c:check_in_air(), for a monster
    fn is_over_trap(&self, monster: MonsterId, flags: u32) -> bool {
        let t = self.monster_type_of(monster);
        let plunged = flags & (TOOKPLUNGE | VIASITTING) != 0;
        flags & HURTLING != 0 || t.is_floater() || (t.is_flyer() && !plunged)
    }

    /// Whether monster `monster` gets out of pits with ease.
    /// C: trap.c:m_easy_escape_pit()
    fn escapes_pits_easily(&self, monster: MonsterId) -> bool {
        let t = self.monster_type_of(monster);
        t.index == i32::from(PM_PIT_FIEND) || t.size >= MZ_HUGE
    }

    /// Monster `monster` has come to a position, or tries to leave the trap
    /// that holds it there.
    /// C: trap.c:mintrap()
    pub(crate) fn trigger_monster_trap(&mut self, monster: MonsterId, flags: u32) -> TrapResult {
        let m = self.monsters.get(monster);
        let (x, y, trapped) = (m.x, m.y, m.trapped);
        let Some(trap) = self.trap_at(Coord { x, y }) else {
            // Perhaps teleported?
            self.monsters.get_mut(monster).trapped = false;
            return TrapResult::Finished;
        };
        if trapped {
            return self.monster_struggles(monster, trap);
        }
        let kind = i32::from(self.level.traps[trap].kind);
        let by_hero = self.level.traps[trap].made_by_hero;
        let mut flags = flags;
        let mut forced = flags & FORCETRAP != 0;
        // Monster has seen such a trap before.
        let m = self.monsters.get(monster);
        let knows = m.monster_knows_traps(kind)
            || (kind == HOLE && !self.monster_type_of(monster).mindless());
        if self.is_fixed_teleport_trap(trap) {
            flags |= FORCETRAP;
            forced = true;
        }
        // True when called from dotrap, inescapable is not an option.
        let inescapable = self.hero.steed == Some(monster)
            || (self.sokoban_rules() && (is_pit(kind) || is_hole(kind)) && !by_hero);
        if !inescapable && !forced {
            if is_floor_triggered(kind) && self.is_over_trap(monster, flags) {
                return TrapResult::Finished;
            }
            if knows && self.rng.below(4) != 0 && flags & FORCEBUNGLE == 0 {
                return TrapResult::Finished;
            }
        }
        self.monsters.get_mut(monster).monster_learns_traps(kind);
        // Other monsters that see it learn too.
        self.monsters_see_trap(trap);
        // Monster is aggravated by being trapped by you. Recognizing who made
        // the trap isn't completely unreasonable; everybody has their own
        // style.
        if by_hero {
            let luck = self.luck();
            if self.rng.luck_adjusted(5, luck) != 0 {
                self.make_monster_angry(monster, false);
            }
        }
        let result = self.trap_affects_monster(monster, trap, flags);
        let m = self.monsters.get(monster);
        if !m.is_dead() && m.trapped {
            let (x, y) = (m.x, m.y);
            let spotted = self.can_spot_monster(monster);
            self.maybe_unhide_at(x, y);
            if !spotted && self.can_see_monster(monster) {
                let name = self.a_monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} appears."));
            }
        }
        result
    }

    /// Monster `monster`, held by trap `trap`, tries to get free.
    /// C: trap.c:mintrap()
    fn monster_struggles(&mut self, monster: MonsterId, trap: usize) -> TrapResult {
        let kind = i32::from(self.level.traps[trap].kind);
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        if !self.level.traps[trap].seen
            && self.vision.can_see_location(x, y)
            && self.can_see_monster(monster)
            && (is_pit(kind) || matches!(kind, BEAR_TRAP | HOLE | WEB))
        {
            // If you come upon an obviously trapped monster, then you must be
            // able to see the trap it's in too.
            self.see_trap(trap);
        }
        let easily = self.escapes_pits_easily(monster);
        if self.rng.below(40) == 0 || (is_pit(kind) && easily) {
            if self.object_kind_at(BOULDER, x, y) && is_pit(kind) {
                if self.rng.below(2) == 0 {
                    self.monsters.get_mut(monster).trapped = false;
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(Some(monster), &format!("{name} pulls free..."));
                    }
                    self.fill_pit(x, y);
                }
            } else {
                if self.can_see_monster(monster) {
                    self.set_message_location(x, y);
                    if is_pit(kind) {
                        let name = self.monster_name_upper(monster);
                        let how = if easily { "easily " } else { "" };
                        self.print_message(&format!("{name} climbs {how}out of the pit."));
                    } else if matches!(kind, BEAR_TRAP | WEB) {
                        let (name, what) = self.in_call_order(
                            |g| g.monster_name_upper(monster),
                            |g| g.trap_name(kind as u8, false),
                        );
                        self.print_message(&format!("{name} pulls free of the {what}."));
                    }
                }
                self.monsters.get_mut(monster).trapped = false;
            }
        } else if self.monster_type_of(monster).metallivorous() {
            let seen = self.can_see_monster(monster);
            if kind == BEAR_TRAP {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} eats a bear trap!"));
                }
                self.delete_trap(trap);
                let m = self.monsters.get_mut(monster);
                m.eating_timeout = 5;
                m.trapped = false;
            } else if kind == SPIKED_PIT {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(
                        Some(monster),
                        &format!("{name} munches on some spikes!"),
                    );
                }
                self.level.traps[trap].kind = PIT as u8;
                self.monsters.get_mut(monster).eating_timeout = 5;
            }
        }
        if self.monsters.get(monster).trapped {
            TrapResult::Caught
        } else {
            TrapResult::Finished
        }
    }

    /// Cuts pit `trap` off from the pits that it is joined to.
    /// C: trap.c:clear_conjoined_pits()
    /// C macro: hack.h:DIR_180()
    fn separate_joined_pits(&mut self, trap: usize) {
        let at = self.level.traps[trap].position;
        let joined = std::mem::take(&mut self.level.traps[trap].launch_info[0]);
        for direction in 0..8 {
            if joined & (1 << direction) == 0 {
                continue;
            }
            let x = at.x + i16::from(crate::command::XDIR[direction]);
            let y = at.y + i16::from(crate::command::YDIR[direction]);
            if let Some(other) = self.trap_at(Coord { x, y })
                && is_pit(i32::from(self.level.traps[other].kind))
            {
                self.level.traps[other].launch_info[0] &= !(1 << ((direction + 4) % 8));
            }
        }
    }

    /// Removes trap `trap` from the level.
    /// C: trap.c:deltrap()
    pub(crate) fn delete_trap(&mut self, trap: usize) {
        let kind = i32::from(self.level.traps[trap].kind);
        if is_pit(kind) {
            self.separate_joined_pits(trap);
        }
        self.level.traps.remove(trap);
        if matches!(kind, PIT | HOLE) {
            self.check_sokoban_finished();
        }
    }
}

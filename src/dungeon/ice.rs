// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, trap.c and mkobj.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Melting ice, and things on it.
//!
//! C: zap.c
//! C: trap.c

use crate::dungeon::level::Level;
use crate::dungeon::level::Terrain;
use crate::game::{Game, ObjectId};
use crate::object::ObjectStore;
use crate::object::{OBJ_BURIED, OBJ_CONTAINED, OBJ_FLOOR};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::{
    BEAR_TRAP, BEARTRAP, BOULDER, LAND_MINE, LANDMINE, MAGIC_PORTAL, VIBRATING_SQUARE,
};

/// Where an object is with respect to ice.
/// C: NOT_ON_ICE, SET_ON_ICE, BURIED_UNDER_ICE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OnIce {
    No,
    OnTop,
    Under,
}

impl Game {
    /// Ice at `at` has had its time.
    /// C: zap.c:melt_ice_away()
    pub(crate) fn ice_melts_away(&mut self, at: Coord) {
        // What happens to a monster there isn't the hero's doing.
        let monster_moving = std::mem::replace(&mut self.context.action.monster_moving, true);
        self.melt_ice(at, Some("Some ice melts away."));
        self.context.action.monster_moving = monster_moving;
    }

    /// The ice at `at` turns to water, which `message` (or a usual one)
    /// says.
    /// C: zap.c:melt_ice()
    pub(crate) fn melt_ice(&mut self, at: Coord, message: Option<&str>) {
        let Coord { x, y } = at;
        let at = Coord { x, y };
        let cell = self
            .level
            .cell_mut(at)
            .expect("ice that melts is on the map");
        if matches!(
            cell.terrain,
            Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
        ) {
            cell.door_flags &= !crate::dungeon::drawbridge::DB_ICE; // Revert to moat.
        } else {
            // The ice remembers what it covers.
            cell.terrain = if cell.door_flags == crate::level_generation::caves::ICED_POOL {
                Terrain::Pool
            } else {
                Terrain::Moat
            };
            cell.door_flags = 0;
        }
        // No more ice to melt away.
        self.level_extras
            .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
        if self.level.trap_at(at).is_some() {
            self.trap_loses_ice(at);
        }
        self.object_ice_effects(x, y, false);
        self.unearth_objects(x, y);
        self.update_location(x, y);
        if self.underwater() {
            self.recalculate_vision(1);
        }
        self.update_location(x, y);
        if self.display.vision.can_see_location(x, y) || self.hero.is_at(x, y) {
            self.message_no_repeat(message.unwrap_or("The ice crackles and melts."));
        }
        if let Some(first) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
            if self.display.vision.can_see_location(x, y) {
                let name = self.object_name(first);
                let name = crate::object::names::grammar::capitalized(
                    crate::object::names::grammar::an(&name),
                );
                self.print_message(&format!("{name} settles..."));
            }
            let mut next = Some(first);
            while let Some(boulder) = next {
                self.extract_object(boulder); // Boulder isn't being pushed.
                if !self.boulder_hits_pool(boulder, x, y, false) {
                    self.impossible("melt_ice: no pool?");
                }
                // Try again if there's another boulder and pool didn't fill.
                next = self
                    .level
                    .object_kind_id_at(&self.objects, BOULDER, x, y)
                    .filter(|_| self.is_pool(x, y));
            }
            self.update_location(x, y);
        }
        if self.hero.is_at(x, y) {
            self.spot_effects(true); // Possibly drown, notice objects.
        } else if self.is_pool(x, y)
            && let Some(monster) = self.level.monster_at_position(x, y)
        {
            self.monster_in_liquid(monster);
        }
    }

    /// The trap at `at` loses the ice that it was on.
    /// C: trap.c:trap_ice_effects()
    fn trap_loses_ice(&mut self, at: Coord) {
        let Some(trap) = self.level.trap_at(at) else {
            return;
        };
        if let Some(monster) = self.level.monster_at_position(at.x, at.y) {
            self.monsters.get_mut(monster).trapped = false;
        }
        match i32::from(self.level.traps[trap].kind) {
            // It falls into the water.
            LANDMINE => self.trap_becomes_object(trap, LAND_MINE, 1, true),
            BEAR_TRAP => self.trap_becomes_object(trap, BEARTRAP, 1, true),
            MAGIC_PORTAL | VIBRATING_SQUARE => {}
            _ => self.delete_trap(trap),
        }
    }

    /// Trap `trap` turns into `count` objects of type `kind`, and is buried if
    /// `buries`.
    /// C: trap.c:cnv_trap_obj()
    pub(crate) fn trap_becomes_object(
        &mut self,
        trap: usize,
        kind: ObjectTypeId,
        count: i32,
        buries: bool,
    ) {
        let Coord { x, y } = self.level.traps[trap].position;
        let object = self.make_object(kind, true, false);
        let o = self.objects.get_mut(object);
        o.quantity = count.into();
        // Only dart traps are capable of being poisonous.
        if kind != nethack_data::tables::ids::DART {
            o.trapped = false;
        }
        let weight = self.objects.weight(&self.catalog, object);
        self.objects.get_mut(object).weight = weight as u32;
        self.place_object(object, x, y);
        if buries {
            // Magical digging first disarms this trap, then will unearth it.
            self.bury_an_object(object);
        } else {
            // Sell your own traps only...
            if self.level.traps[trap].made_by_hero {
                self.sell_object(object, x, y);
            }
            self.stack_object(object);
        }
        self.update_location(x, y);
        if self.hero.trap_turns != 0 && self.hero.is_at(x, y) {
            self.free_hero_from_trap(true);
        }
        if let Some(monster) = self.level.monster_at_position(x, y) {
            self.monsters.get_mut(monster).trapped = false;
        }
        self.delete_trap(trap);
    }
}

impl ObjectStore {
    /// Whether `object`, or what holds it, is on or under ice.
    /// C: mkobj.c:item_on_ice()
    pub(crate) fn object_on_ice(&self, level: &Level, object: ObjectId) -> OnIce {
        let mut outer = object;
        while self.get(outer).location == OBJ_CONTAINED {
            outer = self
                .get(outer)
                .container
                .expect("an object contained in another records its container");
        }
        let o = self.get(outer);
        match o.location {
            OBJ_FLOOR if level.is_ice(o.position.x, o.position.y) => OnIce::OnTop,
            OBJ_BURIED if level.is_ice(o.position.x, o.position.y) => OnIce::Under,
            _ => OnIce::No,
        }
    }
}

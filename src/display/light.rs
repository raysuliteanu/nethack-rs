// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from light.c. The Git history records each
// change and its date.
//
// Copyright (c) Dean Luick, 1994
// NetHack may be freely redistributed.  See license for details.

//! Light sources (`light.c`): objects and monsters that light the map
//! around them.
//! C: light.c

use crate::display::Display;
use crate::game::LevelExtras;
use crate::game::{Game, MonsterId, ObjectId};
use crate::object::ObjectStore;
use crate::object::creation::is_candle;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::CANDELABRUM_OF_INVOCATION;
use nethack_data::tables::ids::TALLOW_CANDLE;
use nethack_data::tables::ids::WAX_CANDLE;

/// The largest light radius.
/// C: MAX_RADIUS
pub(crate) const MAX_RADIUS: i16 = 16;
/// What a light source is attached to.
/// C: LS_OBJECT, LS_MONSTER
pub const LS_OBJECT: i16 = 1;
pub const LS_MONSTER: i16 = 2;

/// What a light source belongs to (C keeps it in an `anything`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightId {
    Object(ObjectId),
    Monster(MonsterId),
    /// The hero, as a monster that emits light.
    Hero,
    /// A camera's flash (C's null object).
    Flash,
}

/// One light source.
/// C: light_source
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightSource {
    /// C: x, y
    pub position: Coord,
    pub range: i16,
    pub flags: i16,
    /// C: type
    pub kind: i16,
    pub id: LightId,
}

impl Game {
    /// Removes the light source of type `kind` for `id`.
    /// C: light.c:del_light_source()
    /// C: light.c:delete_ls()
    pub(crate) fn delete_light_source(&mut self, type_: i16, id: LightId) {
        if let Some(index) = self
            .level_extras
            .lights
            .iter()
            .position(|light| light.kind == type_ && light.id == id)
        {
            self.level_extras.lights.remove(index);
            self.display.vision.full_recalc = true;
        } else {
            // C prints the address of the id; the port prints 0.
            self.impossible(&format!("del_light_source: not found type={type_}, id=0x0"));
        }
    }
}

impl LevelExtras {
    /// Adds a light of `range` at (`x`, `y`) to the front of the list.
    ///
    /// C reports an illegal range with impossible() and adds nothing.
    /// C: light.c:new_light_source()
    /// C: light.c:new_light_core()
    pub(crate) fn new_light_source(
        &mut self,
        display: &mut Display,
        x: i16,
        y: i16,
        range: i16,
        type_: i16,
        id: LightId,
    ) {
        if !(0..=MAX_RADIUS).contains(&range) || range == 0 {
            return;
        }
        self.lights.insert(
            0,
            LightSource {
                position: Coord { x, y },
                range,
                flags: 0,
                kind: type_,
                id,
            },
        );
        // Make the light show up.
        display.vision.full_recalc = true;
    }
}

impl Game {
    /// A camera's flash lights `at` a moment.
    /// C: light.c:show_transient_light()
    pub(crate) fn show_transient_light(&mut self, at: Coord) {
        if self
            .level
            .cell(at)
            .expect("callers flash at a position on the map")
            .lit
        {
            return;
        }
        self.level_extras.lights.insert(
            0,
            LightSource {
                position: at,
                range: 0,
                flags: 0,
                kind: LS_OBJECT,
                id: LightId::Flash,
            },
        );
        self.display.vision.full_recalc = true;
        self.recalculate_vision(0);
        self.flush_screen(false);
        // The flash lights just the one spot.
        self.light_up_monsters(at, 0);
    }

    /// Monsters that light of radius `range` at `at` shows are lit for a
    /// moment.
    /// C: light.c:show_transient_light()
    fn light_up_monsters(&mut self, at: Coord, range: i32) {
        let Coord { x, y } = at;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if !m.is_dead()
                && !(m.is_guard && m.position.x == 0)
                && nethack_data::support::util::distance_squared(m.position, Coord { x, y })
                    <= range * range
                && self.can_see_monster(monster)
            {
                self.monsters.get_mut(monster).temporarily_lit = true;
            }
        }
    }

    /// Lit `object`, flying by, lights up the surroundings of (`x`, `y`) for a
    /// moment.
    /// C: light.c:show_transient_light()
    pub(crate) fn show_lit_object_flying(&mut self, object: ObjectId, x: i16, y: i16) {
        let range = self
            .level_extras
            .lights
            .iter()
            .find(|l| l.kind == LS_OBJECT && l.id == LightId::Object(object))
            .map(|l| i32::from(l.range));
        // Only a damaged file has an object lit without a light source.
        let Some(range) = range else {
            let lit = if self.objects.get(object).lit {
                "lit"
            } else {
                "unlit"
            };
            let name = self.simple_object_names(object);
            let are = self.objects.object_tense(&self.catalog, object, "are");
            self.impossible(&format!(
                "transient light {lit} {name} {are} not a light source?"
            ));
            return;
        };
        // Put lit candle or lamp temporarily on the map.
        self.place_object(object, x, y);
        // Full recalc; finds the light sources' places.
        self.recalculate_vision(0);
        self.flush_screen(false);
        self.light_up_monsters(Coord { x, y }, range);
        self.window.delay_output();
        self.remove_object(object);
    }

    /// The flashes go out; what they showed is remembered as unseen.
    /// C: light.c:transient_light_cleanup()
    /// C: light.c:discard_flashes()
    pub(crate) fn transient_light_cleanup(&mut self) {
        let n = self.level_extras.lights.len();
        self.level_extras.lights.retain(|l| l.id != LightId::Flash);
        if self.level_extras.lights.len() != n {
            self.display.vision.full_recalc = true;
        }
        if self.display.vision.full_recalc {
            self.recalculate_vision(0);
        }
        let mut any = false;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            // A vault guard parked at <0,0> is left alone.
            if m.is_dead() || (m.is_guard && m.position.x == 0) || !m.temporarily_lit {
                continue;
            }
            let (x, y) = (m.position.x, m.position.y);
            self.monsters.get_mut(monster).temporarily_lit = false;
            any = true;
            if !self.can_spot_monster(monster) {
                self.map_invisible(x, y);
            }
        }
        if any {
            self.flush_screen(false);
        }
    }

    /// Gives stack `destination`, split off lit stack `source`, its own light.
    /// C: light.c:obj_split_light_source()
    pub(crate) fn object_split_light_source(&mut self, source: ObjectId, destination: ObjectId) {
        let Some(i) = self
            .level_extras
            .lights
            .iter()
            .position(|l| l.kind == LS_OBJECT && l.id == LightId::Object(source))
        else {
            return;
        };
        let mut new = self.level_extras.lights[i];
        if is_candle(self.objects.get(source).kind) {
            self.level_extras.lights[i].range = self.objects.candle_light_range(source);
            new.range = self.objects.candle_light_range(destination);
            self.display.vision.full_recalc = true;
        }
        new.id = LightId::Object(destination);
        self.level_extras.lights.insert(0, new);
        self.objects.get_mut(destination).lit = true;
    }

    /// Puts out lit stack `source`, which merged into `destination` (or is the
    /// candelabrum `destination` itself), whose light grows.
    /// C: light.c:obj_merge_light_sources()
    pub(crate) fn object_merge_light_sources(&mut self, source: ObjectId, destination: ObjectId) {
        if source != destination {
            self.end_burn(source, true);
        }
        let range = self.objects.candle_light_range(destination);
        if let Some(light_source) = self
            .level_extras
            .lights
            .iter_mut()
            .find(|l| l.kind == LS_OBJECT && l.id == LightId::Object(destination))
        {
            light_source.range = range;
            self.display.vision.full_recalc = true;
        }
    }
}

impl ObjectStore {
    /// The light radius of lit candles `object`.
    /// C: light.c:candle_light_range()
    pub(crate) fn candle_light_range(&self, object: crate::game::ObjectId) -> i16 {
        let o = self.get(object);
        if o.kind == CANDELABRUM_OF_INVOCATION {
            if o.special < 4 {
                2
            } else if o.special < 7 {
                3
            } else {
                4
            }
        } else if o.kind == TALLOW_CANDLE || o.kind == WAX_CANDLE {
            let n = o.quantity;
            let mut radius: i16 = 1;
            while i64::from(radius) * i64::from(radius) <= n
                && radius < crate::display::light::MAX_RADIUS
            {
                radius += 1;
            }
            radius
        } else {
            3
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;
    use nethack_data::tables::ids::OIL_LAMP;

    /// C's candle_light_range() in light.c: the Candelabrum gives 2, 3 or 4
    /// by its candles; candles add a square of range each time their number
    /// reaches the next square number, up to MAX_RADIUS; anything else lights
    /// like a lamp, 3.
    #[test]
    fn candle_light_grows_with_the_square_root_of_the_candles() {
        let range = |kind, quantity: i64, special: i8| {
            let mut objects = ObjectStore::default();
            let object = objects.insert(Object {
                kind,
                quantity,
                special,
                ..Object::default()
            });
            objects.candle_light_range(object)
        };
        let cases = [
            (CANDELABRUM_OF_INVOCATION, 1, 0, 2),
            (CANDELABRUM_OF_INVOCATION, 1, 3, 2),
            (CANDELABRUM_OF_INVOCATION, 1, 4, 3),
            (CANDELABRUM_OF_INVOCATION, 1, 6, 3),
            (CANDELABRUM_OF_INVOCATION, 1, 7, 4),
            (WAX_CANDLE, 0, 0, 1),
            (WAX_CANDLE, 1, 0, 2),
            (TALLOW_CANDLE, 3, 0, 2),
            (TALLOW_CANDLE, 4, 0, 3),
            (WAX_CANDLE, 8, 0, 3),
            (WAX_CANDLE, 9, 0, 4),
            (WAX_CANDLE, 15, 0, 4),
            (WAX_CANDLE, 16, 0, 5),
            (WAX_CANDLE, 225, 0, 16),
            (WAX_CANDLE, 100_000, 0, 16),
            (OIL_LAMP, 1, 0, 3),
        ];
        for (kind, quantity, special, expected) in cases {
            assert_eq!(
                range(kind, quantity, special),
                expected,
                "{kind:?} x{quantity} spe {special}"
            );
        }
    }
}

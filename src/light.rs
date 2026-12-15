//! Light sources (`light.c`): objects and monsters that light the map
//! around them. Vision, which reads them, is ported later.

use crate::game::{Game, MonsterId, ObjectId};

/// C `MAX_RADIUS`: the largest light radius.
pub const MAX_RADIUS: i16 = 16;
/// C `LS_OBJECT`, `LS_MONSTER` (`vision.h`): what a light source is
/// attached to.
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

/// One light source; the original C type is `light_source`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightSource {
    pub x: i16,
    pub y: i16,
    pub range: i16,
    pub flags: i16,
    /// C: type
    pub kind: i16,
    pub id: LightId,
}

impl Game {
    /// Removes the light source of type `kind` for `id`.
    ///
    /// C reports a missing light with impossible().
    /// C: light.c:del_light_source()
    pub fn del_light_source(&mut self, type_: i16, id: LightId) {
        if let Some(index) = self
            .lights
            .iter()
            .position(|light| light.kind == type_ && light.id == id)
        {
            self.lights.remove(index);
            self.vision.full_recalc = true;
        }
    }

    /// Adds a light of `range` at (`x`, `y`) to the front of the list.
    ///
    /// C reports an illegal range with impossible() and adds nothing.
    /// C: light.c:new_light_source()
    /// C: light.c:new_light_core()
    pub fn new_light_source(&mut self, x: i16, y: i16, range: i16, type_: i16, id: LightId) {
        if !(0..=MAX_RADIUS).contains(&range) || range == 0 {
            return;
        }
        self.lights.insert(
            0,
            LightSource {
                x,
                y,
                range,
                flags: 0,
                kind: type_,
                id,
            },
        );
        // Make the light show up.
        self.vision.full_recalc = true;
    }
}

impl Game {
    /// A camera's flash lights (`x`, `y`) a moment. Lit things flying by
    /// are Phase 9.2.
    /// C: light.c:show_transient_light()
    pub fn show_transient_light(&mut self, x: i16, y: i16) {
        if self
            .level
            .cell(crate::level::Coord { x, y })
            .expect("on the map")
            .lit
        {
            return;
        }
        self.lights.insert(
            0,
            LightSource {
                x,
                y,
                range: 0,
                flags: 0,
                kind: LS_OBJECT,
                id: LightId::Flash,
            },
        );
        self.vision.full_recalc = true;
        self.recalculate_vision(0);
        self.flush_screen(false);
        // The flash lights just the one spot.
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if !m.is_dead() && (m.x, m.y) == (x, y) && self.can_see_monster(monster) {
                self.monsters.get_mut(monster).temporarily_lit = true;
            }
        }
    }

    /// The flashes go out; what they showed is remembered as unseen.
    /// C: light.c:transient_light_cleanup()
    /// C: light.c:discard_flashes()
    pub fn transient_light_cleanup(&mut self) {
        let n = self.lights.len();
        self.lights.retain(|l| l.id != LightId::Flash);
        if self.lights.len() != n {
            self.vision.full_recalc = true;
        }
        if self.vision.full_recalc {
            self.recalculate_vision(0);
        }
        let mut any = false;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead() || !m.temporarily_lit {
                continue;
            }
            let (x, y) = (m.x, m.y);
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

    /// Gives stack `dest`, split off lit stack `src`, its own light.
    /// C: light.c:obj_split_light_source()
    pub fn object_split_light_source(&mut self, src: ObjectId, dest: ObjectId) {
        let Some(i) = self
            .lights
            .iter()
            .position(|l| l.kind == LS_OBJECT && l.id == LightId::Object(src))
        else {
            return;
        };
        let mut new = self.lights[i];
        if Self::is_candle(self.objects.get(src).kind) {
            self.lights[i].range = self.candle_light_range(src);
            new.range = self.candle_light_range(dest);
            self.vision.full_recalc = true;
        }
        new.id = LightId::Object(dest);
        self.lights.insert(0, new);
        self.objects.get_mut(dest).lit = true;
    }

    /// Puts out lit stack `src`, which merged into `dest` (or is the
    /// candelabrum `dest` itself), whose light grows.
    /// C: light.c:obj_merge_light_sources()
    pub fn object_merge_light_sources(&mut self, src: ObjectId, dest: ObjectId) {
        if src != dest {
            self.end_burn(src, true);
        }
        let range = self.candle_light_range(dest);
        if let Some(ls) = self
            .lights
            .iter_mut()
            .find(|l| l.kind == LS_OBJECT && l.id == LightId::Object(dest))
        {
            ls.range = range;
            self.vision.full_recalc = true;
        }
    }
}

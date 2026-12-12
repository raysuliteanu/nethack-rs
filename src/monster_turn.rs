//! The monsters' side of the move loop (`mon.c`): movement allotments and
//! the monster turn. With no monsters on the level (Phase 7's scenarios),
//! the monster turn does nothing; `dochug()` and the rest are Phase 8.
//!
//! C: mon.c

use crate::game::{Game, MonsterId};
use crate::game_loop::NORMAL_SPEED;
use crate::teleport::is_on_map;

impl Game {
    /// Lets each monster with enough movement act; true if any could.
    /// C: mon.c:movemon()
    pub fn move_monsters(&mut self) -> bool {
        self.loop_state.somebody_can_move = false;
        // C: iter_mons_safe(movemon_singlemon)
        assert!(
            self.level.monsters.is_none(),
            "monster movement (movemon_singlemon()) is Phase 8"
        );
        if !self.lights.is_empty() {
            // In case a monster moved with a light source.
            self.vision.full_recalc = true;
        }
        // Reset object bypasses after the last monster moved.
        if self.action_context.bypasses {
            self.clear_bypasses();
        }
        // C: clear_splitobjs()
        self.action_context.object_split.parent_id = 0;
        self.action_context.object_split.child_id = 0;
        self.free_dead_monsters();
        // A monster may have sent the hero to another level.
        if self.hero.level_change_flags != 0 {
            self.do_deferred_level_change();
            self.loop_state.somebody_can_move = false;
        }
        self.loop_state.somebody_can_move
    }

    /// Updates each monster's timed troubles for the new turn.
    /// C: mon.c:mcalcdistress()
    pub fn monster_distress(&mut self) {
        assert!(self.level.monsters.is_none(), "m_calcdistress() is Phase 8");
    }

    /// Monster `monster`'s movement for a turn: its speed, adjusted for being
    /// slowed or hasted, and with `m_moving` randomly rounded to a
    /// multiple of `NORMAL_SPEED`.
    /// C: mon.c:mcalcmove()
    pub fn monster_movement(&mut self, monster: MonsterId, m_moving: bool) -> i16 {
        let m = self.monsters.get(monster);
        let mut mmove = i32::from(self.monster_types[m.species as usize].speed);
        if m.speed == crate::worn::MSLOW {
            // Slowing works better against faster monsters.
            if mmove < NORMAL_SPEED {
                mmove = (2 * mmove + 1) / 3;
            } else {
                mmove = 4 + mmove / 3;
            }
        } else if m.speed == crate::worn::MFAST {
            mmove = (4 * mmove + 2) / 3;
        }
        if self.hero.steed == Some(monster)
            && self.hero.gallop_turns != 0
            && self.action_context.multi_turn_move
        {
            // 1.5 times, with more variance.
            mmove = (if self.rng.below(2) != 0 { 4 } else { 5 }) * mmove / 3;
        }
        if m_moving {
            // Randomly round to a multiple of NORMAL_SPEED, so that free
            // turns cannot be predicted.
            let mmove_adj = mmove % NORMAL_SPEED;
            mmove -= mmove_adj;
            if self.rng.below(NORMAL_SPEED) < mmove_adj {
                mmove += NORMAL_SPEED;
            }
        }
        mmove as i16
    }

    /// Notes the monsters the hero sees up close for the first time.
    /// C: mon.c:see_nearby_monsters()
    pub fn see_nearby_monsters(&mut self) {
        if self.hallucination() || (self.blind() && !self.blind_telepathy()) {
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if is_on_map(x, y) {
                    assert!(
                        self.monster_at_position(x, y).is_none(),
                        "see_monster_closeup() is Phase 8"
                    );
                }
            }
        }
    }

    /// Whether a hostile monster the hero can see is next to the hero.
    /// C: hack.c:monster_nearby()
    pub fn monster_nearby(&mut self) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if !is_on_map(x, y) || self.hero_at(x, y) {
                    continue;
                }
                assert!(
                    self.monster_at_position(x, y).is_none(),
                    "monster_nearby() with monsters is Phase 8"
                );
            }
        }
        false
    }

    /// C `Blind_telepat`.
    pub fn blind_telepathy(&self) -> bool {
        let p = self.hero.properties[crate::tables::ids::TELEPAT];
        p.intrinsic != 0 || p.extrinsic != 0
    }

    /// Frees objects whose deletion was deferred; nothing defers one yet.
    /// C: mkobj.c:dobjsfree()
    pub fn free_dead_objects(&mut self) {}

    /// Clears the objects' bypass bits.
    /// C: worn.c:clear_bypasses()
    pub fn clear_bypasses(&mut self) {
        let lists = [
            self.level.floor_objects,
            self.inventory,
            self.migrating_objects,
            self.level.buried_objects,
        ];
        for head in lists {
            self.bypass_object_list(head, false);
        }
        // C then clears monsters' objects (none: Phase 8) and polymorph
        // control of long worms.
        self.action_context.bypasses = false;
    }

    /// Whether it is night by the clock.
    /// C: calendar.c:night()
    pub fn night(&self) -> bool {
        crate::calendar::night(&crate::calendar::LocalTime::from_epoch(self.now))
    }
}

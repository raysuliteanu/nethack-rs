//! What the monster code calls but Phase 8 has not ported yet. Each of these
//! panics, naming the checklist item that replaces it; this file goes when
//! the last of them is ported.

use crate::game::{Game, MonsterId, ObjectId};

#[allow(unused_variables)] // the parameters the ported functions will use
impl Game {
    pub fn make_statue_of(
        &mut self,
        monster: MonsterId,
        species: i16,
        x: i16,
        y: i16,
        flags: i8,
    ) -> ObjectId {
        panic!("make_statue_of() is Phase 8.1 (mon.c)");
    }

    pub fn dry_up_fountain(&mut self, x: i16, y: i16, by_hero: bool) {
        panic!("dry_up_fountain() is Phase 8.1 (mon.c)");
    }

    pub fn fire_damage_chain(
        &mut self,
        head: Option<ObjectId>,
        force: bool,
        here: bool,
        x: i16,
        y: i16,
    ) -> i32 {
        panic!("fire_damage_chain() is Phase 8.1 (mon.c)");
    }

    pub fn unstick_hero(&mut self) {
        panic!("unstick_hero() is Phase 8.3 (combat)");
    }

    pub fn dismount(&mut self, reason: crate::monster_death::DismountReason) {
        panic!("dismount() is Phase 8.3 (combat)");
    }

    pub fn monster_lightning(&mut self, dice: i32, x: i16, y: i16, dx: i16, dy: i16) {
        panic!("monster_lightning() is Phase 8.3 (combat)");
    }

    pub fn quest_nemesis_dies(&mut self, nemesis: MonsterId, x: i16, y: i16) {
        panic!("quest_nemesis_dies() is Phase 8.6 (special monsters)");
    }

    pub fn monster_cures_slime(&mut self, monster: MonsterId, by_hero: bool) -> bool {
        panic!("monster_cures_slime() is Phase 8.4 (items, spells and theft)");
    }
}

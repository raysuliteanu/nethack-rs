//! What the monster code calls but a later phase ports. Each of these
//! panics, naming that phase.

use crate::game::Game;

#[allow(unused_variables)] // the parameters the ported functions will use
impl Game {
    pub fn dismount(&mut self, reason: crate::monster_death::DismountReason) {
        panic!("dismount() is Phase 9.2 (riding)");
    }
}

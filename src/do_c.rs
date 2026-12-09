//! `do.c`: going up and down stairs and changing level. The module is
//! named after the C file, whose name is a Rust keyword. Dropping
//! objects is Phase 7.3.

use crate::game::Game;

impl Game {
    /// Takes a level change that was scheduled for the end of the move.
    /// C: do.c:deferred_goto()
    pub fn deferred_goto(&mut self) {
        panic!("level changes (deferred_goto()) are not ported yet");
    }
}

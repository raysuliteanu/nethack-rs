//! What the hero sees drawn on the map (`display.c`). Phase 5.5.5 ports
//! the display proper; until then `newsym()` records nothing.

use crate::game::Game;

impl Game {
    /// Redraws map position (`x`, `y`) from what the hero sees or
    /// remembers there. The display memory and glyphs come in Phase
    /// 5.5.5; vision (5.5.4) already calls this where C does.
    /// C: display.c:newsym()
    pub fn newsym(&mut self, x: i16, y: i16) {
        let _ = (x, y);
    }
}

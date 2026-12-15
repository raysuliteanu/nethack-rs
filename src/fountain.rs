//! Fountains drying up.
//!
//! C: fountain.c

use crate::game::{Game, MonsterId};
use crate::level::{Coord, Terrain};
use crate::object_names::{ARM, HEAD, make_plural};

/// In a fountain's flags: the watch has warned the hero.
/// C: F_WARNED
const WARNED: u8 = 2;

impl Game {
    /// The fountain at (`x`, `y`) may dry up, through the doing of the hero
    /// or of a monster.
    /// C: fountain.c:dryup()
    pub fn dry_up_fountain(&mut self, x: i16, y: i16, by_hero: bool) {
        let at = Coord { x, y };
        if self.terrain_at(x, y) != Terrain::Fountain {
            return;
        }
        let warned = |g: &Self| g.level.cell(at).expect("a fountain").door_flags & WARNED != 0;
        if self.rng.below(3) != 0 && !warned(self) {
            return;
        }
        if by_hero && self.level.in_town(at) && !warned(self) {
            self.level.cell_mut(at).expect("a fountain").door_flags |= WARNED;
            // Warn about future fountain use.
            let told = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .any(|m| !self.monsters.get(m).is_dead() && self.watchman_warns_of_fountain(m));
            // You can see or hear this effect.
            if !told {
                self.print_message_the("flow reduces to a trickle.");
            }
            return;
        }
        if self.vision.can_see_location(x, y) {
            let glyph = self.glyph_at(x, y);
            let cloud = crate::display::glyph_is_map_symbol(glyph)
                && crate::display::glyph_map_symbol(glyph) == crate::tables::ids::S_cloud;
            if !cloud {
                self.print_message_the("fountain dries up!");
            }
        }
        // Replace the fountain with ordinary floor.
        self.set_terrain_if_allowed(x, y, Terrain::Room as i8);
        let cell = self.level.cell_mut(at).expect("a fountain");
        cell.door_flags = 0;
        cell.horizontal = false; // It is no longer blessed.
        // The location is seen if the hero/monster is invisible or felt if the
        // hero is blind.
        self.update_location(x, y);
        if by_hero && self.level.in_town(at) {
            self.anger_guards(false);
        }
    }

    /// `monster` warns the hero, if it is a watchman who can.
    /// C: fountain.c:watchman_warn_fountain()
    fn watchman_warns_of_fountain(&mut self, monster: MonsterId) -> bool {
        let t = self.monster_type_of(monster);
        let m = self.monsters.get(monster);
        if !t.is_watch() || !self.vision.could_see(m.x, m.y) || !m.peaceful {
            return false;
        }
        let name = self.a_monster_name_upper(monster);
        if !self.deaf() {
            self.print_message(&format!("{name} yells:"));
            self.verbalize("Hey, stop using that fountain!");
            return true;
        }
        let his = self.monster_his(monster);
        let how = if t.has_no_limbs() {
            let head = self.monster_body_part(monster, HEAD);
            format!("shakes {his} {head}")
        } else {
            let arm = self.monster_body_part(monster, ARM);
            let arms = String::from_utf8_lossy(&make_plural(arm.as_bytes())).into_owned();
            format!("waves {his} {arms}")
        };
        self.print_message(&format!("{name} earnestly {how}!"));
        true
    }
}

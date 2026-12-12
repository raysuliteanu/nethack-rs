//! Doors and locks (`lock.c`): opening a door the hero walks into. The
//! `o`pen and `c`lose commands, locking and forcing are Phase 9.1.

use crate::command::{ECMD_OK, ECMD_TIME};
use crate::game::Game;
use crate::level::{Coord, Terrain};
use crate::tables::ids::*;

/// C door states (`D_*`, `rm.h`).
const D_NODOOR: u8 = 0;
const D_BROKEN: u8 = 1;
const D_ISOPEN: u8 = 2;
const D_CLOSED: u8 = 4;
const D_TRAPPED: u8 = 16;

impl Game {
    /// Tries to open the door at (`x`, `y`), as walking into it with the
    /// `autoopen` option does.
    /// C: lock.c:doopen_indir()
    pub fn open_door_in_direction(&mut self, x: i16, y: i16) -> i32 {
        let mut res = ECMD_OK;
        if self.monster_types[self.hero.current_species as usize].has_no_hands() {
            self.you_cant("open anything -- you have no hands!");
            return ECMD_OK;
        }
        assert!(x > 0 && y >= 0, "get_adjacent_loc() is Phase 9.1");
        let cc = Coord { x, y };
        // Opening at the hero's own spot loots instead.
        assert!(!self.hero_at(x, y), "doloot() is Phase 9.1");
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::trap::TT_PIT {
            self.you_cant("reach over the edge of the pit.");
            return ECMD_OK;
        }
        // C: stumble_on_door_mimic()
        assert!(
            self.monster_at_position(x, y).is_none(),
            "door mimics are Phase 8"
        );
        // Impaired direction choosing uses a turn either way.
        if self.confusion() || self.stunned() {
            res = ECMD_TIME;
        }
        // C: is_drawbridge_wall()
        assert!(
            !matches!(
                self.terrain_at(x, y),
                Terrain::DrawbridgeWall | Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
            ),
            "drawbridges are Phase 9.1"
        );
        {
            let idx = crate::level::cell_index(x, y);
            let oldglyph = self.level.memory[idx].glyph;
            // C: dungeon.c:update_mapseen_for(), whose recalc_mapseen()
            // updates the hero's own spot.
            if !self.levitation() {
                let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
                self.update_last_seen_terrain(hero_x, hero_y);
            }
            let oldlastseentyp = self.level.memory[idx].last_seen_terrain;
            self.update_location(x, y);
            if self.level.memory[idx].glyph != oldglyph
                || self.level.memory[idx].last_seen_terrain != oldlastseentyp
            {
                // Learned something.
                res = ECMD_TIME;
            }
        }
        let door = *self.level.cell(cc).expect("on the map");
        if door.terrain != Terrain::Door {
            panic!("opening where there is no door is Phase 9.1");
        }
        if door.door_flags & D_CLOSED == 0 {
            let (mesg, locked) = match door.door_flags {
                D_BROKEN => (" is broken", false),
                D_NODOOR => ("way has no door", false),
                D_ISOPEN => (" is already open", false),
                _ => (" is locked", true),
            };
            self.set_message_location(x, y);
            self.print_message(&format!("This door{mesg}."));
            assert!(
                !(locked && self.would_auto_unlock()),
                "opening a door with a key is Phase 9.1"
            );
            return res;
        }
        if self.monster_types[self.hero.current_species as usize].is_very_small() {
            self.print_message("You're too small to pull the door open.");
            return res;
        }
        // The door is known to be closed.
        let luck = self.luck();
        let stat = (i32::from(self.condensed_strength())
            + i32::from(self.current_attribute(A_DEX))
            + i32::from(self.current_attribute(A_CON)))
            / 3;
        if self.rng.luck_adjusted(20, luck) < stat {
            self.set_message_location(x, y);
            self.print_message_the("door opens.");
            assert!(
                door.door_flags & D_TRAPPED == 0,
                "trapped doors are Phase 9.1"
            );
            self.level.cell_mut(cc).expect("on the map").door_flags = D_ISOPEN;
            // The hero knows the door is open.
            self.feel_or_update_location(x, y);
            // Vision: a new view through there.
            self.recalculate_block_point(x, y);
        } else {
            self.exercise(A_STR, true);
            self.set_message_location(x, y);
            self.print_message_the("door resists!");
        }
        ECMD_TIME
    }
}

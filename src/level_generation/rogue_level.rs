// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from extralev.c and do_name.c. The Git
// history records each change and its date.
//
// Copyright 1988, 1989 by Ken Arromdee
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! The Rogue level: a 3 by 3 grid of rooms and crossings in the style of
//! the game Rogue, with the ghost of a Rogue player.
//!
//! C: extralev.c

use crate::dungeon::level::Level;
use crate::dungeon::level::{D_NODOOR, Terrain};
use crate::game::Catalog;
use crate::game::Game;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::{
    ARROW, BOW, FAKE_AMULET_OF_YENDOR, FOOD_RATION, MACE, NO_MM_FLAGS, PLATE_MAIL, PM_GHOST,
    RING_MAIL, TWO_HANDED_SWORD,
};

const XL_UP: u8 = 1;
const XL_DOWN: u8 = 2;
const XL_LEFT: u8 = 4;
const XL_RIGHT: u8 = 8;

/// One section of the grid: a room, or a crossing of corridors where
/// there is none; the original C type is the anonymous struct of
/// `gr.r[][]`.
#[derive(Clone, Copy, Debug, Default)]
struct RogueSection {
    real: bool,
    /// Where the room's floor starts in its section, or the crossing.
    /// C: rlx
    floor_x: i16,
    /// C: rly
    floor_y: i16,
    /// The room's floor size.
    /// C: dx
    width: i16,
    /// C: dy
    height: i16,
    /// The `XL_*` directions of corridors still to make.
    /// C: doortable
    corridor_directions: u8,
    /// The room's index.
    /// C: nroom
    room_index: usize,
}

type Sections = [[RogueSection; 3]; 3];

impl Game {
    /// A doorway in room `room_index`'s wall at `(x, y)`.
    fn rogue_door(&mut self, at: Coord, room_count: usize) {
        // C reports a missing wall with impossible().
        let mut level = std::mem::take(&mut self.level);
        let mut rng = std::mem::replace(&mut self.rng, nethack_data::rng::GameRng::new(0, 0));
        level.add_door(room_count, at, &mut rng, self);
        self.level = level;
        self.rng = rng;
        self.level
            .cell_mut(at)
            .expect("the rogue level's rooms and their doors lie on the map")
            .door_flags = D_NODOOR;
    }

    /// Where a corridor leaves section `(x, y)`: by a doorway in its
    /// room's wall on the side `side` picks, or from its crossing.
    fn rogue_end(&mut self, r: &Sections, x: usize, y: usize, wall: (i16, i16)) -> (i16, i16) {
        let s = r[x][y];
        let (origin_x, origin_y) = (1 + 26 * x as i16, 7 * y as i16);
        if !s.real {
            return (s.floor_x + origin_x, s.floor_y + origin_y);
        }
        let (dx, dy) = wall;
        let (from_x, from_y) = (dx + origin_x, dy + origin_y);
        self.rogue_door(
            Coord {
                x: from_x,
                y: from_y,
            },
            s.room_index,
        );
        (from_x, from_y)
    }

    /// Makes the corridor from section `(x, y)` down or right.
    /// C: extralev.c:roguecorr()
    fn rogue_corridor(&mut self, r: &mut Sections, x: usize, y: usize, direction: u8) {
        if direction == XL_DOWN {
            r[x][y].corridor_directions &= !XL_DOWN;
            let (fromx, mut fromy);
            {
                let s = r[x][y];
                let wall = if s.real {
                    (
                        s.floor_x + self.rng.below(i32::from(s.width)) as i16,
                        s.floor_y + s.height,
                    )
                } else {
                    (0, 0)
                };
                (fromx, fromy) = self.rogue_end(r, x, y, wall);
                if s.real {
                    fromy += 1;
                }
            }
            // Should not happen: a door from the bottom row.
            if y >= 2 {
                return;
            }
            let y = y + 1;
            r[x][y].corridor_directions &= !XL_UP;
            let s = r[x][y];
            let wall = if s.real {
                (
                    s.floor_x + self.rng.below(i32::from(s.width)) as i16,
                    s.floor_y - 1,
                )
            } else {
                (0, 0)
            };
            let (end_x, mut end_y) = self.rogue_end(r, x, y, wall);
            if s.real {
                end_y -= 1;
            }
            self.level
                .rogue_join(&mut self.rng, fromx, fromy, end_x, end_y, false);
        } else if direction == XL_RIGHT {
            r[x][y].corridor_directions &= !XL_RIGHT;
            let (mut fromx, fromy);
            {
                let s = r[x][y];
                let wall = if s.real {
                    (
                        s.floor_x + s.width,
                        s.floor_y + self.rng.below(i32::from(s.height)) as i16,
                    )
                } else {
                    (0, 0)
                };
                (fromx, fromy) = self.rogue_end(r, x, y, wall);
                if s.real {
                    fromx += 1;
                }
            }
            // Should not happen: a door from the right column.
            if x >= 2 {
                return;
            }
            let x = x + 1;
            r[x][y].corridor_directions &= !XL_LEFT;
            let s = r[x][y];
            let wall = if s.real {
                (
                    s.floor_x - 1,
                    s.floor_y + self.rng.below(i32::from(s.height)) as i16,
                )
            } else {
                (0, 0)
            };
            let (mut end_x, end_y) = self.rogue_end(r, x, y, wall);
            if s.real {
                end_x -= 1;
            }
            self.level
                .rogue_join(&mut self.rng, fromx, fromy, end_x, end_y, true);
        }
        // C reports any other direction with impossible().
    }

    /// Makes the Rogue level's rooms and corridors: each of the 3 by 3
    /// sections holds a room or a crossing.
    /// C: extralev.c:makeroguerooms()
    // C visits `r[x][y]` row by row, which these index loops keep.
    #[allow(clippy::needless_range_loop)]
    pub(super) fn make_rogue_rooms(&mut self) {
        let mut r: Sections = Default::default();
        let mut room_count = 0;
        for y in 0..3 {
            for x in 0..3 {
                // At least one room: if the first eight are crossings, the
                // last is a room.
                let s = &mut r[x][y];
                let last_row = y == 2;
                if self.rng.below(5) == 0 && (room_count > 0 || (x < 2 && y < 2)) {
                    s.real = false;
                    s.floor_x = self.rng.range(22, 2) as i16;
                    s.floor_y = self.rng.range(if last_row { 4 } else { 3 }, 2) as i16;
                } else {
                    s.real = true;
                    s.width = self.rng.range(22, 2) as i16;
                    s.height = self.rng.range(if last_row { 4 } else { 3 }, 2) as i16;
                    s.floor_x = self.rng.roll(i32::from(23 - s.width + 1)) as i16;
                    s.floor_y = self
                        .rng
                        .roll(i32::from(if last_row { 5 } else { 4 } - s.height + 1))
                        as i16;
                    room_count += 1;
                }
                s.corridor_directions = 0;
            }
        }
        // Upstream bug UB-022: bug-compatible with C, whose
        // miniwalk(rn2(3), rn2(3)) draws in the lane's argument order.
        let (x, y) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
            let y = self.rng.below(3) as usize;
            (self.rng.below(3) as usize, y)
        } else {
            let x = self.rng.below(3) as usize;
            (x, self.rng.below(3) as usize)
        };
        mini_walk(&mut self.rng, &mut r, x, y);
        let mut room_count = 0;
        for y in 0..3 {
            for x in 0..3 {
                let s = r[x][y];
                if !s.real {
                    continue;
                }
                r[x][y].room_index = room_count;
                self.level.connected_room[room_count] = room_count;
                let low_x = 1 + 26 * x as i16 + s.floor_x;
                let low_y = 7 * y as i16 + s.floor_y;
                // Lit only above level 10, strictly, but Rogue levels are
                // always below it.
                let lit = self.rng.below(7) == 0;
                // Upstream bug UB-020 (docs/upstream-bugs.md): bug-compatible
                // with C, whose rooms here keep needfill 0, so nothing
                // fills them.
                self.level.add_generated_room(
                    low_x,
                    low_y,
                    low_x + s.width - 1,
                    low_y + s.height - 1,
                    lit,
                );
                room_count += 1;
            }
        }
        // The connecting corridors. C reports a section left unconnected
        // to its left or above with impossible().
        for y in 0..3 {
            for x in 0..3 {
                if r[x][y].corridor_directions & XL_DOWN != 0 {
                    self.rogue_corridor(&mut r, x, y, XL_DOWN);
                }
                if r[x][y].corridor_directions & XL_RIGHT != 0 {
                    self.rogue_corridor(&mut r, x, y, XL_RIGHT);
                }
            }
        }
    }

    /// Leaves a sleeping ghost of a Rogue player, with its gear, in a
    /// random room.
    /// C: extralev.c:makerogueghost()
    /// C: do_name.c:roguename()
    pub(super) fn make_rogue_ghost(&mut self) {
        let room_count = self.level.rooms.len();
        if room_count == 0 {
            return;
        }
        let room =
            crate::dungeon::level::RoomHandle::Room(self.rng.below(room_count as i32) as usize);
        let x = self.level.random_x(room, &mut self.rng);
        let y = self.level.random_y(room, &mut self.rng);
        let Some(ghost) = self.make_monster(Some(PM_GHOST), Coord { x, y }, NO_MM_FLAGS) else {
            return;
        };
        self.monsters.get_mut(ghost).sleeping = true;
        // C first takes a name from ROGUEOPTS in the environment; the
        // port has no such configuration.
        let name = if self.rng.below(3) != 0 {
            if self.rng.below(2) != 0 {
                "Michael Toy"
            } else {
                "Kenneth Arnold"
            }
        } else {
            "Glenn Wichman"
        };
        self.monsters.name_monster(ghost, name);

        if self.rng.below(4) != 0 {
            let o = self.make_object_at(FOOD_RATION, x, y, false, false);
            let quantity = i64::from(self.rng.roll(7));
            self.objects.get_mut(o).quantity = quantity;
            self.objects.reweigh(&self.catalog, o);
        }
        let (weapon, spe_of) = if self.rng.below(2) != 0 {
            (MACE, 0)
        } else {
            (TWO_HANDED_SWORD, 1)
        };
        let o = self.make_object_at(weapon, x, y, false, false);
        let special = if spe_of == 0 {
            self.rng.roll(3)
        } else {
            self.rng.roll(5) - 2
        };
        self.objects.get_mut(o).special = special as i8;
        self.maybe_curse(o);

        let o = self.make_object_at(BOW, x, y, false, false);
        self.objects.get_mut(o).special = 1;
        self.maybe_curse(o);

        let o = self.make_object_at(ARROW, x, y, false, false);
        self.objects.get_mut(o).special = 0;
        let quantity = i64::from(self.rng.range(10, 25));
        self.objects.get_mut(o).quantity = quantity;
        self.objects.reweigh(&self.catalog, o);
        self.maybe_curse(o);

        let (armor, ring) = if self.rng.below(2) != 0 {
            (RING_MAIL, true)
        } else {
            (PLATE_MAIL, false)
        };
        let o = self.make_object_at(armor, x, y, false, false);
        let special = if ring {
            self.rng.below(3)
        } else {
            self.rng.roll(5) - 2
        };
        self.objects.get_mut(o).special = special as i8;
        if self.rng.below(3) == 0 {
            self.objects.get_mut(o).erosion_proof = true;
        }
        self.maybe_curse(o);

        if self.rng.below(2) != 0 {
            let o = self.make_object_at(FAKE_AMULET_OF_YENDOR, x, y, true, false);
            self.objects.get_mut(o).known = true;
        }
    }

    /// Curses `o` three times in four.
    fn maybe_curse(&mut self, o: crate::game::ObjectId) {
        if self.rng.below(4) != 0 {
            self.curse(o);
        }
    }
}

impl ObjectStore {
    fn reweigh(&mut self, catalog: &Catalog, o: crate::game::ObjectId) {
        let weight = self.weight(catalog, o) as u32;
        self.get_mut(o).weight = weight;
    }
}

impl Level {
    /// Makes a corridor square, now and then a hidden one.
    /// C: extralev.c:corr()
    fn make_corridor_square(&mut self, rng: &mut GameRng, x: i16, y: i16) {
        let terrain = if rng.below(50) != 0 {
            Terrain::Corridor
        } else {
            Terrain::SecretCorridor
        };
        self.cell_mut(Coord { x, y })
            .expect("corridors join doors of the rogue level's rooms, on the map")
            .terrain = terrain;
    }

    /// Joins two points by a corridor with one bend in its middle.
    /// C: extralev.c:roguejoin()
    fn rogue_join(
        &mut self,
        rng: &mut GameRng,
        x1: i16,
        y1: i16,
        x2: i16,
        y2: i16,
        horizontal: bool,
    ) {
        if horizontal {
            let middle = x1 + rng.below(i32::from(x2 - x1 + 1)) as i16;
            for x in x1.min(middle)..=x1.max(middle) {
                self.make_corridor_square(rng, x, y1);
            }
            for y in y1.min(y2)..=y1.max(y2) {
                self.make_corridor_square(rng, middle, y);
            }
            for x in middle.min(x2)..=middle.max(x2) {
                self.make_corridor_square(rng, x, y2);
            }
        } else {
            let middle = y1 + rng.below(i32::from(y2 - y1 + 1)) as i16;
            for y in y1.min(middle)..=y1.max(middle) {
                self.make_corridor_square(rng, x1, y);
            }
            for x in x1.min(x2)..=x1.max(x2) {
                self.make_corridor_square(rng, x, middle);
            }
            for y in middle.min(y2)..=middle.max(y2) {
                self.make_corridor_square(rng, x2, y);
            }
        }
    }
}

/// Walks the 3 by 3 grid as a maze, marking the corridors to make,
/// with a few extra connections. C recurses here, and so does the
/// port, so that its draws come in the same order.
/// C: extralev.c:miniwalk()
fn mini_walk(rng: &mut GameRng, r: &mut Sections, mut x: usize, mut y: usize) {
    loop {
        let mut dirs = [0usize; 4];
        let mut q = 0;
        let here = r[x][y].corridor_directions;
        if x > 0
            && here & XL_LEFT == 0
            && (r[x - 1][y].corridor_directions == 0 || rng.below(10) == 0)
        {
            dirs[q] = 0;
            q += 1;
        }
        if x < 2
            && here & XL_RIGHT == 0
            && (r[x + 1][y].corridor_directions == 0 || rng.below(10) == 0)
        {
            dirs[q] = 1;
            q += 1;
        }
        if y > 0
            && here & XL_UP == 0
            && (r[x][y - 1].corridor_directions == 0 || rng.below(10) == 0)
        {
            dirs[q] = 2;
            q += 1;
        }
        if y < 2
            && here & XL_DOWN == 0
            && (r[x][y + 1].corridor_directions == 0 || rng.below(10) == 0)
        {
            dirs[q] = 3;
            q += 1;
        }
        if q == 0 {
            return;
        }
        match dirs[rng.below(q as i32) as usize] {
            0 => {
                r[x][y].corridor_directions |= XL_LEFT;
                x -= 1;
                r[x][y].corridor_directions |= XL_RIGHT;
            }
            1 => {
                r[x][y].corridor_directions |= XL_RIGHT;
                x += 1;
                r[x][y].corridor_directions |= XL_LEFT;
            }
            2 => {
                r[x][y].corridor_directions |= XL_UP;
                y -= 1;
                r[x][y].corridor_directions |= XL_DOWN;
            }
            _ => {
                r[x][y].corridor_directions |= XL_DOWN;
                y += 1;
                r[x][y].corridor_directions |= XL_UP;
            }
        }
        mini_walk(rng, r, x, y);
    }
}

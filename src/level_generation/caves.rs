// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mkmap.c and sp_lev.c. The Git history
// records each change and its date.
//
// Copyright (c) J. C. Collet, M. Stephenson and D. Cohrs, 1992
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Cave maps (`mkmap.c`): random caverns such as the Gnomish Mines'.
//!
//! C: mkmap.c

use crate::dungeon::level::{COLNO, Level, ROWNO, Room, Terrain};
use crate::game::Game;
use nethack_data::support::coord::Coord;

/// The area a map fills.
/// C: HEIGHT, WIDTH
const HEIGHT: i16 = ROWNO as i16 - 1;
const WIDTH: i16 = COLNO as i16 - 2;
/// C: NO_ROOM, ROOMOFFSET
const NO_ROOM: u8 = 0;
pub(crate) const ROOMOFFSET: usize = 3;
/// What was under the ice, kept in an ice location's flags.
/// C: ICED_POOL, ICED_MOAT
pub(crate) const ICED_POOL: u8 = 8;
pub(crate) const ICED_MOAT: u8 = 16;

/// The eight neighbors.
/// C: dirs[]
const DIRS: [(i16, i16); 8] = [
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, -1),
    (0, 1),
    (1, -1),
    (1, 0),
    (1, 1),
];

/// How a level script asks for a random map.
/// C: lev_init
#[derive(Clone, Copy, Debug)]
pub struct LevelInit {
    /// C: fg
    pub foreground: Terrain,
    /// C: bg
    pub background: Terrain,
    pub smoothed: bool,
    pub joined: bool,
    /// Lit (1), unlit (0) or random (-1).
    pub lit: i16,
    pub walled: bool,
    /// C: icedpools
    pub iced_pools: bool,
}

impl Level {
    pub(super) fn terrain_on_map(&self, x: i16, y: i16) -> Terrain {
        self.cell(Coord { x, y })
            .expect("callers pass a spot of the map array, as C's levl[][] needs")
            .terrain
    }

    pub(crate) fn set_terrain_at(&mut self, x: i16, y: i16, terrain: Terrain) {
        self.cell_mut(Coord { x, y })
            .expect("callers pass a spot of the map array, as C's levl[][] needs")
            .terrain = terrain;
    }

    /// C: mkmap.c:init_map()
    fn init_map(&mut self, background: Terrain) {
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows");
                cell.room_no = NO_ROOM;
                cell.terrain = background;
                cell.lit = false;
            }
        }
    }

    /// C: mkmap.c:get_map()
    fn get_map(&self, column: i16, row: i16, background: Terrain) -> Terrain {
        if column <= 0 || row < 0 || column > WIDTH || row >= HEIGHT {
            background
        } else {
            self.terrain_on_map(column, row)
        }
    }

    fn count_neighbors(&self, x: i16, y: i16, background: Terrain, foreground: Terrain) -> i32 {
        DIRS.iter()
            .filter(|(dx, dy)| self.get_map(x + dx, y + dy, background) == foreground)
            .count() as i32
    }

    /// C: mkmap.c:pass_one()
    fn pass_one(&mut self, background: Terrain, foreground: Terrain) {
        for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                match self.count_neighbors(x, y, background, foreground) {
                    // Death.
                    0..=2 => self.set_terrain_at(x, y, background),
                    5..=8 => self.set_terrain_at(x, y, foreground),
                    _ => {}
                }
            }
        }
    }

    /// C: mkmap.c:pass_two()
    /// C: mkmap.c:pass_three()
    fn pass_two_three(&mut self, background: Terrain, foreground: Terrain, three: bool) {
        let mut new_locations = vec![Terrain::Stone; ((WIDTH + 1) * HEIGHT) as usize];
        let location_index = |x: i16, y: i16| (y * (WIDTH + 1) + x) as usize;
        for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                let count = self.count_neighbors(x, y, background, foreground);
                let clear = if three { count < 3 } else { count == 5 };
                new_locations[location_index(x, y)] = if clear {
                    background
                } else {
                    self.get_map(x, y, background)
                };
            }
        }
        for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                self.set_terrain_at(x, y, new_locations[location_index(x, y)]);
            }
        }
    }

    /// Walls around the floor in an area; walls next to floor rows are
    /// horizontal, others vertical.
    /// C: sp_lev.c:wallify_map()
    pub(crate) fn wallify_map(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        let (x1, y1) = (x1.max(1), y1.max(0));
        let (x2, y2) = (x2.min(COLNO as i16 - 1), y2.min(ROWNO as i16 - 1));
        for y in y1..=y2 {
            let low_y = if y > 0 { y - 1 } else { 0 };
            let high_y = if y < y2 { y + 1 } else { y2 };
            for x in x1..=x2 {
                if self.terrain_on_map(x, y) != Terrain::Stone {
                    continue;
                }
                let low_x = if x > 1 { x - 1 } else { 1 };
                let high_x = if x < x2 { x + 1 } else { x2 };
                'found: for yy in low_y..=high_y {
                    for xx in low_x..=high_x {
                        let t = self.terrain_on_map(xx, yy);
                        // C IS_ROOM()
                        if t >= Terrain::Room || t == Terrain::CrossWall {
                            let wall = if yy != y {
                                Terrain::HorizontalWall
                            } else {
                                Terrain::VerticalWall
                            };
                            self.set_terrain_at(x, y, wall);
                            break 'found;
                        }
                    }
                }
            }
        }
    }

    /// C: mkmap.c:finish_map()
    fn finish_map(
        &mut self,
        foreground: Terrain,
        background: Terrain,
        lit: bool,
        walled: bool,
        iced_pools: bool,
    ) {
        if walled {
            self.wallify_map(1, 0, COLNO as i16 - 1, ROWNO as i16 - 1);
        }
        if lit {
            // C IS_OBSTRUCTED(): below POOL.
            let open = |t: Terrain| t >= Terrain::Pool;
            for x in 1..COLNO as i16 {
                for y in 0..ROWNO as i16 {
                    let t = self.terrain_on_map(x, y);
                    if (open(foreground) && t == foreground)
                        || (open(background) && t == background)
                        || (background == Terrain::Tree && t == background)
                        || (walled && t.is_wall())
                    {
                        self.cell_mut(Coord { x, y })
                            .expect("x and y run over the map's columns and rows")
                            .lit = true;
                    }
                }
            }
            for room in &mut self.rooms {
                room.lit = true;
            }
        }
        // Light lava even if everything else is unlit; ice might be a
        // frozen pool rather than a frozen moat.
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows");
                if cell.terrain == Terrain::LavaPool {
                    cell.lit = true;
                } else if cell.terrain == Terrain::Ice {
                    cell.door_flags = if iced_pools { ICED_POOL } else { ICED_MOAT };
                }
            }
        }
    }

    /// C: mkmap.c:join_map_cleanup()
    fn join_map_cleanup(&mut self) {
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                self.cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows")
                    .room_no = NO_ROOM;
            }
        }
        self.rooms.clear();
        self.subrooms.clear();
    }
}

impl Game {
    /// Finds the separate areas of `foreground` with temporary rooms, erasing
    /// tiny ones, and joins them with passages of it.
    /// C: mkmap.c:join_map()
    fn join_map(&mut self, background: Terrain, foreground: Terrain) {
        'joinm: for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                let cell = *self
                    .level
                    .cell(Coord { x, y })
                    .expect("x and y stay inside WIDTH and HEIGHT, on the map");
                if cell.terrain != foreground || cell.room_no != NO_ROOM {
                    continue;
                }
                let room_number = self.level.rooms.len() + ROOMOFFSET;
                // C keeps room numbers in 6 bits; its fill would not stop
                // with more.
                assert!(
                    room_number < 64,
                    "the level scripts' maps have fewer areas than C's 6-bit room numbers hold"
                );
                let room_number = room_number as u8;
                let mut bounds = crate::level_generation::rooms::Rect {
                    low_x: x,
                    low_y: y,
                    high_x: x,
                    high_y: y,
                };
                let filled_count =
                    self.level
                        .flood_fill_room(x, y, room_number, false, false, &mut bounds);
                if filled_count > 3 {
                    // C add_room() of an unlit, wall-less ("special") room.
                    let index = self.level.rooms.len();
                    let mut room =
                        Room::ordinary(bounds.low_x, bounds.high_x, bounds.low_y, bounds.high_y);
                    room.index = index;
                    room.irregular = true;
                    room.first_door = self.level.doors.len();
                    self.level.rooms.push(room);
                    if self.level.rooms.len() >= crate::dungeon::level::MAX_ROOMS * 2 {
                        break 'joinm;
                    }
                } else {
                    // A tiny hole; erase it so the hero can't get stuck there.
                    for spot_x in bounds.low_x..=bounds.high_x {
                        for spot_y in bounds.low_y..=bounds.high_y {
                            let cell = self
                                .level
                                .cell_mut(Coord {
                                    x: spot_x,
                                    y: spot_y,
                                })
                                .expect("flood_fill_room() keeps an area's bounds on the map");
                            if cell.room_no == room_number {
                                cell.terrain = background;
                                cell.room_no = NO_ROOM;
                            }
                        }
                    }
                }
            }
        }
        // Join the areas; they are already in order.
        let (mut current_room, mut second_room) = (0, 1);
        while second_room < self.level.rooms.len() {
            let a = crate::dungeon::level::RoomHandle::Room(current_room);
            let b = crate::dungeon::level::RoomHandle::Room(second_room);
            let (ok_a, mut first_spot) = self.level.random_room_spot(a, &mut self.rng);
            let (ok_b, mut second_spot) = if ok_a {
                self.level.random_room_spot(b, &mut self.rng)
            } else {
                (false, Coord::default())
            };
            if !ok_a || !ok_b {
                // C reports this with impossible() and uses the centers.
                let (first, second) = (
                    &self.level.rooms[current_room],
                    &self.level.rooms[second_room],
                );
                first_spot = Coord {
                    x: first.low_x + (first.high_x - first.low_x) / 2,
                    y: first.low_y + (first.high_y - first.low_y) / 2,
                };
                second_spot = Coord {
                    x: second.low_x + (second.high_x - second.low_x) / 2,
                    y: second.low_y + (second.high_y - second.low_y) / 2,
                };
            }
            self.with_corridor_hooks(|level, rng, game| {
                level.dig_corridor(
                    first_spot,
                    second_spot,
                    false,
                    foreground,
                    background,
                    rng,
                    game,
                );
            });
            // Move on only if the two don't overlap.
            let (first, second) = (
                &self.level.rooms[current_room],
                &self.level.rooms[second_room],
            );
            if second.low_x > first.high_x
                || ((second.low_y > first.high_y || second.high_y < first.low_y)
                    && self.rng.below(3) != 0)
            {
                current_room = second_room;
            }
            second_room += 1;
        }
        self.level.join_map_cleanup();
    }

    /// Fills the map with a random cave of `settings`'s terrain.
    /// C: mkmap.c:mkmap()
    /// C: mkmap.c:init_fill()
    pub fn make_cave_map(&mut self, settings: &LevelInit) {
        let (background, foreground) = (settings.background, settings.foreground);
        let depth = self.topology.depth(self.hero.level);
        let lit =
            crate::level_generation::rooms::random_lit_state(settings.lit, depth, &mut self.rng);
        self.level.init_map(background);
        let limit = (i32::from(WIDTH) * i32::from(HEIGHT) * 2) / 5;
        let mut count = 0;
        while count < limit {
            let x = self.rng.range(i32::from(WIDTH) - 1, 2) as i16;
            let y = self.rng.roll(i32::from(HEIGHT) - 1) as i16;
            if self.level.terrain_on_map(x, y) == background {
                self.level.set_terrain_at(x, y, foreground);
                count += 1;
            }
        }
        self.level.pass_one(background, foreground);
        self.level.pass_two_three(background, foreground, false);
        if settings.smoothed {
            for _ in 0..2 {
                self.level.pass_two_three(background, foreground, true);
            }
        }
        if settings.joined {
            self.join_map(background, foreground);
        }
        self.level.finish_map(
            foreground,
            background,
            lit,
            settings.walled,
            settings.iced_pools,
        );
        // A walled, joined level is cavernous, not mazelike.
        if settings.walled && settings.joined {
            self.level.is_maze = false;
            self.level.is_cavernous = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKGROUND: Terrain = Terrain::Stone;
    const FOREGROUND: Terrain = Terrain::Room;

    /// A level with `pattern` ('#' for the foreground) drawn from (10, 4).
    fn cave(pattern: &[&str]) -> Level {
        let mut level = Level::default();
        for (row, line) in pattern.iter().enumerate() {
            for (column, c) in line.bytes().enumerate() {
                if c == b'#' {
                    level.set_terrain_at(10 + column as i16, 4 + row as i16, FOREGROUND);
                }
            }
        }
        level
    }

    fn drawn(level: &Level, rows: usize, columns: usize) -> Vec<String> {
        (0..rows as i16)
            .map(|row| {
                (0..columns as i16)
                    .map(|column| {
                        if level.terrain_on_map(10 + column, 4 + row) == FOREGROUND {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect()
    }

    const PATTERN: [&str; 6] = [
        "........", ".##.#...", ".#.###..", "..####..", ".#..#.#.", "........",
    ];

    /// C's get_map() in mkmap.c, as the neighbour count of pass_one() and
    /// the others uses it: column 0, the last column, the last row and
    /// anything off the map read as background, whatever is there.
    #[test]
    fn neighbours_outside_the_cave_area_count_as_background() {
        let mut level = Level::default();
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                level.set_terrain_at(x, y, FOREGROUND);
            }
        }
        let cases = [
            ((10, 5), 8),
            ((78, 19), 3),
            ((1, 0), 3),
            ((2, 1), 8),
            ((78, 1), 5),
        ];
        for ((x, y), count) in cases {
            assert_eq!(
                level.count_neighbors(x, y, BACKGROUND, FOREGROUND),
                count,
                "({x}, {y})"
            );
        }
        assert_eq!(level.get_map(WIDTH + 1, 5, BACKGROUND), BACKGROUND);
        assert_eq!(level.get_map(5, HEIGHT, BACKGROUND), BACKGROUND);
        assert_eq!(level.get_map(WIDTH, HEIGHT - 1, BACKGROUND), FOREGROUND);
    }

    /// C's pass_one() in mkmap.c: column by column, a square with two
    /// foreground neighbours or fewer becomes background and one with five
    /// or more foreground, in place, so that squares already changed count
    /// for those after them. Expected maps come from running C's loop on
    /// the pattern.
    #[test]
    fn the_first_cave_pass_changes_squares_in_place() {
        let mut level = cave(&PATTERN);
        level.pass_one(BACKGROUND, FOREGROUND);
        assert_eq!(
            drawn(&level, 6, 8),
            [
                "........", "....#...", "...###..", "...###..", "....#...", "........"
            ]
        );
    }

    /// C's pass_two() and pass_three() in mkmap.c: both count on the map
    /// as it was before the pass; the second clears squares with exactly
    /// five foreground neighbours, the third those with fewer than three.
    #[test]
    fn the_later_cave_passes_count_on_the_map_before_them() {
        let mut level = cave(&PATTERN);
        level.pass_two_three(BACKGROUND, FOREGROUND, false);
        assert_eq!(
            drawn(&level, 6, 8),
            [
                "........", ".##.#...", ".#.###..", "..#.#...", ".#..#.#.", "........"
            ]
        );
        let mut level = cave(&PATTERN);
        level.pass_two_three(BACKGROUND, FOREGROUND, true);
        assert_eq!(
            drawn(&level, 6, 8),
            [
                "........", "..#.#...", ".#.###..", "..####..", "....#...", "........"
            ]
        );
    }
    /// C's wallify_map() in sp_lev.c: in the area, stone beside a room
    /// square or a cross wall becomes a wall, horizontal when that square is
    /// in another row; walls made in the pass do not count, and the last row
    /// of the area does not look below itself (it does look above the
    /// first). Expected map from running C's loop on the pattern.
    #[test]
    fn wallify_walls_in_room_squares_within_the_area() {
        let pattern = [
            ".......", ".......", "..RR...", ".....X.", ".......", "R......",
        ];
        let mut level = Level::default();
        for (row, line) in pattern.iter().enumerate() {
            for (column, c) in line.bytes().enumerate() {
                let terrain = match c {
                    b'R' => Terrain::Room,
                    b'X' => Terrain::CrossWall,
                    _ => continue,
                };
                level.set_terrain_at(10 + column as i16, 3 + row as i16, terrain);
            }
        }
        level.wallify_map(11, 4, 15, 7);
        let drawn: Vec<String> = (3..9)
            .map(|y| {
                (10..17)
                    .map(|x| match level.terrain_on_map(x, y) {
                        Terrain::Stone => 'S',
                        Terrain::Room => 'R',
                        Terrain::CrossWall => 'X',
                        Terrain::HorizontalWall => '-',
                        Terrain::VerticalWall => '|',
                        other => unreachable!("wallify_map() makes only walls, not {other:?}"),
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            drawn,
            [
                "SSSSSSS", "S----SS", "S|RR|-S", "S----XS", "SSSS--S", "RSSSSSS"
            ]
        );
    }
}

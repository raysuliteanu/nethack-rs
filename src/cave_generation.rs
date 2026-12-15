//! Cave maps (`mkmap.c`): random caverns such as the Gnomish Mines'.
//!
//! C: mkmap.c

use crate::game::Game;
use crate::level::{COLNO, Coord, Level, ROWNO, Room, Terrain};

/// C `HEIGHT` and `WIDTH`: the area a map fills.
const HEIGHT: i16 = ROWNO as i16 - 1;
const WIDTH: i16 = COLNO as i16 - 2;
/// C `NO_ROOM` and `ROOMOFFSET`.
const NO_ROOM: u8 = 0;
pub(crate) const ROOMOFFSET: usize = 3;
/// C `ICED_POOL` and `ICED_MOAT`, kept in an ice location's flags.
pub(crate) const ICED_POOL: u8 = 8;
pub(crate) const ICED_MOAT: u8 = 16;

/// C `dirs[]`: the eight neighbors.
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

/// C `lev_init`: how a level script asks for a random map.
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
    fn terrain_of(&self, x: i16, y: i16) -> Terrain {
        self.cell(Coord { x, y }).expect("on the map").terrain
    }

    fn set_terrain_of(&mut self, x: i16, y: i16, terrain: Terrain) {
        self.cell_mut(Coord { x, y }).expect("on the map").terrain = terrain;
    }

    /// C: mkmap.c:init_map()
    fn init_map(&mut self, bg_typ: Terrain) {
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = self.cell_mut(Coord { x, y }).expect("on the map");
                cell.room_no = NO_ROOM;
                cell.terrain = bg_typ;
                cell.lit = false;
            }
        }
    }

    /// C: mkmap.c:get_map()
    fn get_map(&self, col: i16, row: i16, bg_typ: Terrain) -> Terrain {
        if col <= 0 || row < 0 || col > WIDTH || row >= HEIGHT {
            bg_typ
        } else {
            self.terrain_of(col, row)
        }
    }

    fn count_neighbors(&self, x: i16, y: i16, bg_typ: Terrain, fg_typ: Terrain) -> i32 {
        DIRS.iter()
            .filter(|(dx, dy)| self.get_map(x + dx, y + dy, bg_typ) == fg_typ)
            .count() as i32
    }

    /// C: mkmap.c:pass_one()
    fn pass_one(&mut self, bg_typ: Terrain, fg_typ: Terrain) {
        for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                match self.count_neighbors(x, y, bg_typ, fg_typ) {
                    // Death.
                    0..=2 => self.set_terrain_of(x, y, bg_typ),
                    5..=8 => self.set_terrain_of(x, y, fg_typ),
                    _ => {}
                }
            }
        }
    }

    /// C: mkmap.c:pass_two()
    /// C: mkmap.c:pass_three()
    fn pass_two_three(&mut self, bg_typ: Terrain, fg_typ: Terrain, three: bool) {
        let mut new_locations = vec![Terrain::Stone; ((WIDTH + 1) * HEIGHT) as usize];
        let new_loc = |x: i16, y: i16| (y * (WIDTH + 1) + x) as usize;
        for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                let count = self.count_neighbors(x, y, bg_typ, fg_typ);
                let clear = if three { count < 3 } else { count == 5 };
                new_locations[new_loc(x, y)] = if clear {
                    bg_typ
                } else {
                    self.get_map(x, y, bg_typ)
                };
            }
        }
        for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                self.set_terrain_of(x, y, new_locations[new_loc(x, y)]);
            }
        }
    }

    /// Walls around the floor in an area; walls next to floor rows are
    /// horizontal, others vertical.
    /// C: sp_lev.c:wallify_map()
    pub fn wallify_map(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        let (x1, y1) = (x1.max(1), y1.max(0));
        let (x2, y2) = (x2.min(COLNO as i16 - 1), y2.min(ROWNO as i16 - 1));
        for y in y1..=y2 {
            let lo_yy = if y > 0 { y - 1 } else { 0 };
            let hi_yy = if y < y2 { y + 1 } else { y2 };
            for x in x1..=x2 {
                if self.terrain_of(x, y) != Terrain::Stone {
                    continue;
                }
                let lo_xx = if x > 1 { x - 1 } else { 1 };
                let hi_xx = if x < x2 { x + 1 } else { x2 };
                'found: for yy in lo_yy..=hi_yy {
                    for xx in lo_xx..=hi_xx {
                        let t = self.terrain_of(xx, yy);
                        // C IS_ROOM()
                        if t >= Terrain::Room || t == Terrain::CrossWall {
                            let wall = if yy != y {
                                Terrain::HorizontalWall
                            } else {
                                Terrain::VerticalWall
                            };
                            self.set_terrain_of(x, y, wall);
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
        fg_typ: Terrain,
        bg_typ: Terrain,
        lit: bool,
        walled: bool,
        icedpools: bool,
    ) {
        if walled {
            self.wallify_map(1, 0, COLNO as i16 - 1, ROWNO as i16 - 1);
        }
        if lit {
            // C IS_OBSTRUCTED(): below POOL.
            let open = |t: Terrain| t >= Terrain::Pool;
            for x in 1..COLNO as i16 {
                for y in 0..ROWNO as i16 {
                    let t = self.terrain_of(x, y);
                    if (open(fg_typ) && t == fg_typ)
                        || (open(bg_typ) && t == bg_typ)
                        || (bg_typ == Terrain::Tree && t == bg_typ)
                        || (walled && t.is_wall())
                    {
                        self.cell_mut(Coord { x, y }).expect("on the map").lit = true;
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
                let cell = self.cell_mut(Coord { x, y }).expect("on the map");
                if cell.terrain == Terrain::LavaPool {
                    cell.lit = true;
                } else if cell.terrain == Terrain::Ice {
                    cell.door_flags = if icedpools { ICED_POOL } else { ICED_MOAT };
                }
            }
        }
    }

    /// C: mkmap.c:join_map_cleanup()
    fn join_map_cleanup(&mut self) {
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                self.cell_mut(Coord { x, y }).expect("on the map").room_no = NO_ROOM;
            }
        }
        self.rooms.clear();
        self.subrooms.clear();
    }
}

impl Game {
    /// Finds the separate areas of `fg_typ` with temporary rooms, erasing
    /// tiny ones, and joins them with passages of it.
    /// C: mkmap.c:join_map()
    fn join_map(&mut self, bg_typ: Terrain, fg_typ: Terrain) {
        'joinm: for x in 2..=WIDTH {
            for y in 1..HEIGHT {
                let cell = *self.level.cell(Coord { x, y }).expect("on the map");
                if cell.terrain != fg_typ || cell.room_no != NO_ROOM {
                    continue;
                }
                let rmno = self.level.rooms.len() + ROOMOFFSET;
                // C keeps room numbers in 6 bits; its fill would not stop
                // with more.
                assert!(rmno < 64, "join_map: more areas than room numbers");
                let rmno = rmno as u8;
                let mut bounds = crate::room_generation::Rect {
                    low_x: x,
                    low_y: y,
                    high_x: x,
                    high_y: y,
                };
                let mut n_loc_filled = 0;
                self.level.flood_fill_room(
                    x,
                    y,
                    rmno,
                    false,
                    false,
                    &mut bounds,
                    &mut n_loc_filled,
                );
                if n_loc_filled > 3 {
                    // C add_room() of an unlit, wall-less ("special") room.
                    let index = self.level.rooms.len();
                    let mut room =
                        Room::ordinary(bounds.low_x, bounds.high_x, bounds.low_y, bounds.high_y);
                    room.room_index = index;
                    room.irregular = true;
                    room.first_door = self.level.doors.len();
                    self.level.rooms.push(room);
                    if self.level.rooms.len() >= crate::level::MAX_ROOMS * 2 {
                        break 'joinm;
                    }
                } else {
                    // A tiny hole; erase it so the hero can't get stuck there.
                    for sx in bounds.low_x..=bounds.high_x {
                        for sy in bounds.low_y..=bounds.high_y {
                            let cell = self
                                .level
                                .cell_mut(Coord { x: sx, y: sy })
                                .expect("on the map");
                            if cell.room_no == rmno {
                                cell.terrain = bg_typ;
                                cell.room_no = NO_ROOM;
                            }
                        }
                    }
                }
            }
        }
        // Join the areas; they are already in order.
        let (mut current_room, mut croom2) = (0, 1);
        while croom2 < self.level.rooms.len() {
            let a = crate::level::RoomRef::Room(current_room);
            let b = crate::level::RoomRef::Room(croom2);
            let (ok_a, mut sm) = self.level.random_room_spot(a, &mut self.rng);
            let (ok_b, mut em) = if ok_a {
                self.level.random_room_spot(b, &mut self.rng)
            } else {
                (false, Coord::default())
            };
            if !ok_a || !ok_b {
                // C reports this with impossible() and uses the centers.
                let (r1, r2) = (&self.level.rooms[current_room], &self.level.rooms[croom2]);
                sm = Coord {
                    x: r1.low_x + (r1.high_x - r1.low_x) / 2,
                    y: r1.low_y + (r1.high_y - r1.low_y) / 2,
                };
                em = Coord {
                    x: r2.low_x + (r2.high_x - r2.low_x) / 2,
                    y: r2.low_y + (r2.high_y - r2.low_y) / 2,
                };
            }
            self.with_corridor_hooks(|level, rng, game| {
                level.dig_corridor(sm, em, false, fg_typ, bg_typ, rng, game);
            });
            // Move on only if the two don't overlap.
            let (r1, r2) = (&self.level.rooms[current_room], &self.level.rooms[croom2]);
            if r2.low_x > r1.high_x
                || ((r2.low_y > r1.high_y || r2.high_y < r1.low_y) && self.rng.below(3) != 0)
            {
                current_room = croom2;
            }
            croom2 += 1;
        }
        self.level.join_map_cleanup();
    }

    /// Fills the map with a random cave of `init_lev`'s terrain.
    /// C: mkmap.c:mkmap()
    /// C: mkmap.c:init_fill()
    pub fn make_cave_map(&mut self, init_lev: &LevelInit) {
        let (bg_typ, fg_typ) = (init_lev.background, init_lev.foreground);
        let depth = self.topology.depth(self.hero.level);
        let lit = crate::room_generation::random_lit_state(init_lev.lit, depth, &mut self.rng);
        self.level.init_map(bg_typ);
        // C: mkmap.c:init_fill()
        let limit = (i32::from(WIDTH) * i32::from(HEIGHT) * 2) / 5;
        let mut count = 0;
        while count < limit {
            let x = self.rng.range(i32::from(WIDTH) - 1, 2) as i16;
            let y = self.rng.roll(i32::from(HEIGHT) - 1) as i16;
            if self.level.terrain_of(x, y) == bg_typ {
                self.level.set_terrain_of(x, y, fg_typ);
                count += 1;
            }
        }
        self.level.pass_one(bg_typ, fg_typ);
        self.level.pass_two_three(bg_typ, fg_typ, false);
        if init_lev.smoothed {
            for _ in 0..2 {
                self.level.pass_two_three(bg_typ, fg_typ, true);
            }
        }
        if init_lev.joined {
            self.join_map(bg_typ, fg_typ);
        }
        self.level
            .finish_map(fg_typ, bg_typ, lit, init_lev.walled, init_lev.iced_pools);
        // A walled, joined level is cavernous, not mazelike.
        if init_lev.walled && init_lev.joined {
            self.level.is_maze = false;
            self.level.is_cavernous = true;
        }
    }
}

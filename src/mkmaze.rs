//! Random mazes (`mkmaze.c`).

use crate::game::Game;
use crate::level::{Coord, Terrain};
use crate::tables::ids::{BOULDER, GEM_CLASS, NO_MM_FLAGS, PM_MINOTAUR};

/// C `mz_move()`: one step in direction `dir` (0 north, 1 east, 2 south,
/// 3 west).
fn mz_move(x: &mut i16, y: &mut i16, dir: usize) {
    match dir {
        0 => *y -= 1,
        1 => *x += 1,
        2 => *y += 1,
        3 => *x -= 1,
        _ => panic!("mz_move: bad direction {dir}"),
    }
}

impl Game {
    fn typ_at(&self, x: i16, y: i16) -> Terrain {
        self.level.cell(Coord { x, y }).expect("on the map").terrain
    }

    fn set_typ(&mut self, x: i16, y: i16, typ: Terrain) {
        self.level
            .cell_mut(Coord { x, y })
            .expect("on the map")
            .terrain = typ;
    }

    /// Whether the maze can grow two steps from (`x`, `y`) in `dir`.
    /// C: mkmaze.c:okay()
    fn okay(&self, mut x: i16, mut y: i16, dir: usize) -> bool {
        mz_move(&mut x, &mut y, dir);
        mz_move(&mut x, &mut y, dir);
        !(x < 3
            || y < 3
            || x > self.x_maze_max
            || y > self.y_maze_max
            || self.typ_at(x, y) != Terrain::Stone)
    }

    /// A random starting point for maze generation.
    /// C: mkmaze.c:maze0xy()
    fn maze0xy(&mut self) -> Coord {
        let x = 3 + 2 * self.rng.rn2(i32::from(self.x_maze_max >> 1) - 1) as i16;
        let y = 3 + 2 * self.rng.rn2(i32::from(self.y_maze_max >> 1) - 1) as i16;
        Coord { x, y }
    }

    /// C: mkmaze.c:maze_inbounds()
    fn maze_inbounds(&self, x: i16, y: i16) -> bool {
        x >= 2
            && y >= 2
            && x < self.x_maze_max
            && y < self.y_maze_max
            && crate::teleport::isok(x, y)
    }

    /// Opens a wall at random next to dead ends.
    /// C: mkmaze.c:maze_remove_deadends()
    fn maze_remove_deadends(&mut self, typ: Terrain) {
        // C ACCESSIBLE()
        let accessible = |t: Terrain| t >= Terrain::Door;
        for x in 2..self.x_maze_max {
            for y in 2..self.y_maze_max {
                if !(accessible(self.typ_at(x, y)) && x % 2 != 0 && y % 2 != 0) {
                    continue;
                }
                let mut dirok = Vec::new();
                let mut idx2 = 0;
                for dir in 0..4 {
                    let (mut dx, mut dy) = (x, y);
                    mz_move(&mut dx, &mut dy, dir);
                    if !self.maze_inbounds(dx, dy) {
                        idx2 += 1;
                        continue;
                    }
                    let (mut dx2, mut dy2) = (x, y);
                    mz_move(&mut dx2, &mut dy2, dir);
                    mz_move(&mut dx2, &mut dy2, dir);
                    if !self.maze_inbounds(dx2, dy2) {
                        idx2 += 1;
                        continue;
                    }
                    if !accessible(self.typ_at(dx, dy)) && accessible(self.typ_at(dx2, dy2)) {
                        dirok.push(dir);
                        idx2 += 1;
                    }
                }
                if idx2 >= 3 && !dirok.is_empty() {
                    let dir = dirok[self.rng.rn2(dirok.len() as i32) as usize];
                    let (mut dx, mut dy) = (x, y);
                    mz_move(&mut dx, &mut dy, dir);
                    self.set_typ(dx, dy, typ);
                }
            }
        }
    }

    /// Makes a maze with corridors `corrwid` wide and walls `wallthick`
    /// thick (-1 for random), optionally without dead ends.
    /// C: mkmaze.c:create_maze()
    pub fn create_maze(&mut self, mut corrwid: i32, mut wallthick: i32, rmdeadends: bool) {
        let tmp_xmax = self.x_maze_max;
        let tmp_ymax = self.y_maze_max;
        if corrwid == -1 {
            corrwid = self.rng.rnd(4);
        }
        if wallthick == -1 {
            wallthick = self.rng.rnd(4) - corrwid;
        }
        wallthick = wallthick.clamp(1, 5);
        corrwid = corrwid.clamp(1, 5);
        let scale = corrwid + wallthick;
        let rdx = i32::from(self.x_maze_max) / scale;
        let rdy = i32::from(self.y_maze_max) / scale;
        let (rdx2, rdy2) = ((rdx * 2) as i16, (rdy * 2) as i16);
        if self.level.corrmaze {
            for x in 2..rdx2 {
                for y in 2..rdy2 {
                    self.set_typ(x, y, Terrain::Stone);
                }
            }
        } else {
            for x in 2..=rdx2 {
                for y in 2..=rdy2 {
                    let typ = if x % 2 != 0 && y % 2 != 0 {
                        Terrain::Stone
                    } else {
                        Terrain::HorizontalWall
                    };
                    self.set_typ(x, y, typ);
                }
            }
        }
        // Bounds for maze0xy() and walkfrom().
        self.x_maze_max = rdx2;
        self.y_maze_max = rdy2;
        let mm = self.maze0xy();
        self.walkfrom(mm.x, mm.y, None);
        if rmdeadends {
            self.maze_remove_deadends(if self.level.corrmaze {
                Terrain::Corridor
            } else {
                Terrain::Room
            });
        }
        self.x_maze_max = tmp_xmax;
        self.y_maze_max = tmp_ymax;
        // Scale the maze up if needed.
        if scale > 2 {
            let mut tmpmap = vec![vec![Terrain::Stone; crate::level::ROWNO]; crate::level::COLNO];
            for x in 1..self.x_maze_max {
                for y in 1..self.y_maze_max {
                    tmpmap[x as usize][y as usize] = self.typ_at(x, y);
                }
            }
            let (mut rx, mut x) = (2, 2);
            while rx < self.x_maze_max {
                let mx = if x % 2 != 0 {
                    corrwid
                } else if x == 2 || x == rdx2 {
                    1
                } else {
                    wallthick
                } as i16;
                let (mut ry, mut y) = (2, 2);
                while ry < self.y_maze_max {
                    let my = if y % 2 != 0 {
                        corrwid
                    } else if y == 2 || y == rdy2 {
                        1
                    } else {
                        wallthick
                    } as i16;
                    for dx in 0..mx {
                        for dy in 0..my {
                            if rx + dx >= self.x_maze_max || ry + dy >= self.y_maze_max {
                                break;
                            }
                            self.set_typ(rx + dx, ry + dy, tmpmap[x as usize][y as usize]);
                        }
                    }
                    ry += my;
                    y += 1;
                }
                rx += mx;
                x += 1;
            }
        }
    }

    /// Carves a maze of `typ` (a corridor or floor by the level's kind of
    /// maze for `None`) from (`x`, `y`). Like C's, it recurses, and each
    /// call carries on from where its last recursion started.
    /// C: mkmaze.c:walkfrom()
    pub fn walkfrom(&mut self, mut x: i16, mut y: i16, typ: Option<Terrain>) {
        let typ = typ.unwrap_or(if self.level.corrmaze {
            Terrain::Corridor
        } else {
            Terrain::Room
        });
        let cell = self.level.cell_mut(Coord { x, y }).expect("on the map");
        // It might still be on the edge of a map; don't overwrite.
        if cell.terrain != Terrain::Door {
            cell.terrain = typ;
            cell.doormask = 0;
        }
        loop {
            let dirs: Vec<usize> = (0..4).filter(|&a| self.okay(x, y, a)).collect();
            if dirs.is_empty() {
                return;
            }
            let dir = dirs[self.rng.rn2(dirs.len() as i32) as usize];
            mz_move(&mut x, &mut y, dir);
            self.set_typ(x, y, typ);
            mz_move(&mut x, &mut y, dir);
            self.walkfrom(x, y, Some(typ));
        }
    }

    /// A random spot in the maze's passages.
    /// C: mkmaze.c:mazexy()
    pub fn mazexy(&mut self) -> Coord {
        let allowedtyp = if self.level.corrmaze {
            Terrain::Corridor
        } else {
            Terrain::Room
        };
        for _ in 0..100 {
            let x = self.rng.rnd(i32::from(self.x_maze_max)) as i16;
            let y = self.rng.rnd(i32::from(self.y_maze_max)) as i16;
            if self.typ_at(x, y) == allowedtyp {
                return Coord { x, y };
            }
        }
        // 100 random attempts failed; try every spot.
        for x in 1..=self.x_maze_max {
            for y in 1..=self.y_maze_max {
                if self.typ_at(x, y) == allowedtyp {
                    return Coord { x, y };
                }
            }
        }
        panic!("mazexy: can't find a place!");
    }

    /// Picks where the vibrating square goes on the invocation level: far
    /// enough from the up stairs and the map's edges for the invocation
    /// area.
    /// C: mkmaze.c:pick_vibrasquare_location()
    pub(crate) fn pick_vibrasquare_location(&mut self) -> Coord {
        const X_MAZE_MIN: i32 = 2;
        const Y_MAZE_MIN: i32 = 2;
        const INVPOS_X_MARGIN: i32 = 6 - 2;
        const INVPOS_Y_MARGIN: i32 = 5 - 2;
        const INVPOS_DISTANCE: i32 = 11;
        let x_range = i32::from(self.x_maze_max) - X_MAZE_MIN - 2 * INVPOS_X_MARGIN - 1;
        let y_range = i32::from(self.y_maze_max) - Y_MAZE_MIN - 2 * INVPOS_Y_MARGIN - 1;
        // C reports a maze too small with debugpline.
        self.level.invocation_pos = None;
        let mut trycnt = 0;
        let (mut x, mut y);
        loop {
            x = self.rng.rn1(x_range, X_MAZE_MIN + INVPOS_X_MARGIN + 1) as i16;
            y = self.rng.rn1(y_range, Y_MAZE_MIN + INVPOS_Y_MARGIN + 1) as i16;
            // Not too near the stairs, nor on a spot in use.
            trycnt += 1;
            if trycnt > 1000 {
                break;
            }
            let Some(st) = self.level.stairs.iter().find(|s| s.up).map(|s| s.position) else {
                break;
            };
            let typ = self.typ_at(x, y);
            let bad = x == st.x
                || y == st.y
                || (x - st.x).abs() == (y - st.y).abs()
                || crate::hacklib::distmin(x, y, st.x, st.y) <= INVPOS_DISTANCE
                || typ <= Terrain::Door
                || self.level.occupied(Coord { x, y });
            if !bad {
                break;
            }
        }
        let pos = Coord { x, y };
        self.level.invocation_pos = Some(pos);
        pos
    }

    /// Objects, boulders, minotaurs, monsters, gold and traps in a random
    /// maze.
    /// C: mkmaze.c:populate_maze()
    fn populate_maze(&mut self) {
        for _ in 0..self.rng.rn1(8, 11) {
            let mm = self.mazexy();
            let class = if self.rng.rn2(2) != 0 {
                GEM_CLASS
            } else {
                crate::mkobj::RANDOM_CLASS
            };
            self.mkobj_at(class, mm.x, mm.y, true);
        }
        for _ in 0..self.rng.rn1(10, 2) {
            let mm = self.mazexy();
            self.mksobj_at(BOULDER, mm.x, mm.y, true, false);
        }
        for _ in 0..self.rng.rn2(3) {
            let mm = self.mazexy();
            self.makemon(Some(PM_MINOTAUR), mm.x, mm.y, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.rn1(5, 7) {
            let mm = self.mazexy();
            self.makemon(None, mm.x, mm.y, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.rn1(6, 7) {
            let mm = self.mazexy();
            self.mkgold(0, mm.x, mm.y);
        }
        for _ in 0..self.rng.rn1(6, 7) {
            self.mktrap(0, crate::trap::MKTRAP_MAZEFLAG, None, None);
        }
    }

    /// Makes a random maze: what C `makemaz()` does with no level file.
    /// C also places the vibrating square on the invocation level, which
    /// always has a level file.
    /// C: mkmaze.c:makemaz()
    pub(crate) fn makemaz_random(&mut self) {
        let uz = self.hero.level;
        // C's Invocation_lev() is in Gehennom, whose levels have a file.
        assert!(
            !self.topology.in_hell(uz),
            "the vibrating square (pick_vibrasquare_location()) is not ported yet"
        );
        self.level.is_maze_lev = true;
        self.level.corrmaze = self.rng.rn2(3) == 0;
        if self.rng.rn2(2) != 0 {
            let rmdeadends = self.rng.rn2(5) == 0;
            self.create_maze(-1, -1, rmdeadends);
        } else {
            self.create_maze(1, 1, false);
        }
        if !self.level.corrmaze {
            self.level
                .wallification(2, 2, self.x_maze_max, self.y_maze_max);
        }
        let mm = self.mazexy();
        self.mkstairs(mm.x, mm.y, true, false);
        let mm = self.mazexy();
        self.mkstairs(mm.x, mm.y, false, false);
        let branch = self.topology.is_branchlev(uz);
        self.place_branch(branch, 0, 0);
        self.populate_maze();
    }
}

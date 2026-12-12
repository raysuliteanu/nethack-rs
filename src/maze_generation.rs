//! Random mazes (`mkmaze.c`).
//!
//! C: mkmaze.c

use crate::game::Game;
use crate::game::MonsterId;
use crate::level::{COLNO, Coord, ROWNO, Terrain};
use crate::tables::ids::{
    BOULDER, C_RATION, CORPSE, EGG, FOOD_CLASS, GAUNTLETS_OF_DEXTERITY, GEM_CLASS, GOLD_PIECE,
    K_RATION, LEATHER_GLOVES, LEMBAS_WAFER, LONG_SWORD, M2_ORC, MM_NONAME, NO_MM_FLAGS,
    PM_MINOTAUR, PM_ORC, PM_ORC_CAPTAIN, PM_ORC_SHAMAN, RING_CLASS, ROCK, SILVER_SABER,
    SKELETON_KEY, SLIME_MOLD, STRANGE_OBJECT, TALLOW_CANDLE, TIN, TRIPE_RATION, WAX_CANDLE,
};

/// C `mz_move()`: one step in direction `dir` (0 north, 1 east, 2 south,
/// 3 west).
fn maze_move(x: &mut i16, y: &mut i16, dir: usize) {
    match dir {
        0 => *y -= 1,
        1 => *x += 1,
        2 => *y += 1,
        3 => *x -= 1,
        _ => panic!("mz_move: bad direction {dir}"),
    }
}

impl Game {
    fn level_terrain_at(&self, x: i16, y: i16) -> Terrain {
        self.level.cell(Coord { x, y }).expect("on the map").terrain
    }

    fn set_level_terrain(&mut self, x: i16, y: i16, terrain: Terrain) {
        self.level
            .cell_mut(Coord { x, y })
            .expect("on the map")
            .terrain = terrain;
    }

    /// Whether the maze can grow two steps from (`x`, `y`) in `dir`.
    /// C: mkmaze.c:okay()
    fn maze_step_ok(&self, mut x: i16, mut y: i16, dir: usize) -> bool {
        maze_move(&mut x, &mut y, dir);
        maze_move(&mut x, &mut y, dir);
        !(x < 3
            || y < 3
            || x > self.maze_max_x
            || y > self.maze_max_y
            || self.level_terrain_at(x, y) != Terrain::Stone)
    }

    /// A random starting point for maze generation.
    /// C: mkmaze.c:maze0xy()
    fn maze_start_position(&mut self) -> Coord {
        let x = 3 + 2 * self.rng.below(i32::from(self.maze_max_x >> 1) - 1) as i16;
        let y = 3 + 2 * self.rng.below(i32::from(self.maze_max_y >> 1) - 1) as i16;
        Coord { x, y }
    }

    /// C: mkmaze.c:maze_inbounds()
    fn maze_in_bounds(&self, x: i16, y: i16) -> bool {
        x >= 2
            && y >= 2
            && x < self.maze_max_x
            && y < self.maze_max_y
            && crate::teleport::is_on_map(x, y)
    }

    /// Opens a wall at random next to dead ends.
    /// C: mkmaze.c:maze_remove_deadends()
    fn maze_remove_dead_ends(&mut self, terrain: Terrain) {
        // C ACCESSIBLE()
        let accessible = |t: Terrain| t >= Terrain::Door;
        for x in 2..self.maze_max_x {
            for y in 2..self.maze_max_y {
                if !(accessible(self.level_terrain_at(x, y)) && x % 2 != 0 && y % 2 != 0) {
                    continue;
                }
                let mut dirok = Vec::new();
                let mut idx2 = 0;
                for dir in 0..4 {
                    let (mut dx, mut dy) = (x, y);
                    maze_move(&mut dx, &mut dy, dir);
                    if !self.maze_in_bounds(dx, dy) {
                        idx2 += 1;
                        continue;
                    }
                    let (mut dx2, mut dy2) = (x, y);
                    maze_move(&mut dx2, &mut dy2, dir);
                    maze_move(&mut dx2, &mut dy2, dir);
                    if !self.maze_in_bounds(dx2, dy2) {
                        idx2 += 1;
                        continue;
                    }
                    if !accessible(self.level_terrain_at(dx, dy))
                        && accessible(self.level_terrain_at(dx2, dy2))
                    {
                        dirok.push(dir);
                        idx2 += 1;
                    }
                }
                if idx2 >= 3 && !dirok.is_empty() {
                    let dir = dirok[self.rng.below(dirok.len() as i32) as usize];
                    let (mut dx, mut dy) = (x, y);
                    maze_move(&mut dx, &mut dy, dir);
                    self.set_level_terrain(dx, dy, terrain);
                }
            }
        }
    }

    /// Makes a maze with corridors `corrwid` wide and walls `wallthick`
    /// thick (-1 for random), optionally without dead ends.
    /// C: mkmaze.c:create_maze()
    pub fn create_maze(&mut self, mut corrwid: i32, mut wallthick: i32, rmdeadends: bool) {
        let tmp_xmax = self.maze_max_x;
        let tmp_ymax = self.maze_max_y;
        if corrwid == -1 {
            corrwid = self.rng.roll(4);
        }
        if wallthick == -1 {
            wallthick = self.rng.roll(4) - corrwid;
        }
        wallthick = wallthick.clamp(1, 5);
        corrwid = corrwid.clamp(1, 5);
        let scale = corrwid + wallthick;
        let rdx = i32::from(self.maze_max_x) / scale;
        let rdy = i32::from(self.maze_max_y) / scale;
        let (rdx2, rdy2) = ((rdx * 2) as i16, (rdy * 2) as i16);
        if self.level.corridor_maze {
            for x in 2..rdx2 {
                for y in 2..rdy2 {
                    self.set_level_terrain(x, y, Terrain::Stone);
                }
            }
        } else {
            for x in 2..=rdx2 {
                for y in 2..=rdy2 {
                    let terrain = if x % 2 != 0 && y % 2 != 0 {
                        Terrain::Stone
                    } else {
                        Terrain::HorizontalWall
                    };
                    self.set_level_terrain(x, y, terrain);
                }
            }
        }
        // Bounds for maze0xy() and walkfrom().
        self.maze_max_x = rdx2;
        self.maze_max_y = rdy2;
        let mm = self.maze_start_position();
        self.walk_from(mm.x, mm.y, None);
        if rmdeadends {
            self.maze_remove_dead_ends(if self.level.corridor_maze {
                Terrain::Corridor
            } else {
                Terrain::Room
            });
        }
        self.maze_max_x = tmp_xmax;
        self.maze_max_y = tmp_ymax;
        // Scale the maze up if needed.
        if scale > 2 {
            let mut tmpmap = vec![vec![Terrain::Stone; crate::level::ROWNO]; crate::level::COLNO];
            for x in 1..self.maze_max_x {
                for y in 1..self.maze_max_y {
                    tmpmap[x as usize][y as usize] = self.level_terrain_at(x, y);
                }
            }
            let (mut rx, mut x) = (2, 2);
            while rx < self.maze_max_x {
                let mx = if x % 2 != 0 {
                    corrwid
                } else if x == 2 || x == rdx2 {
                    1
                } else {
                    wallthick
                } as i16;
                let (mut ry, mut y) = (2, 2);
                while ry < self.maze_max_y {
                    let my = if y % 2 != 0 {
                        corrwid
                    } else if y == 2 || y == rdy2 {
                        1
                    } else {
                        wallthick
                    } as i16;
                    for dx in 0..mx {
                        for dy in 0..my {
                            if rx + dx >= self.maze_max_x || ry + dy >= self.maze_max_y {
                                break;
                            }
                            self.set_level_terrain(
                                rx + dx,
                                ry + dy,
                                tmpmap[x as usize][y as usize],
                            );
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

    /// Carves a maze of `terrain` (a corridor or floor by the level's kind of
    /// maze for `None`) from (`x`, `y`). Like C's, it recurses, and each
    /// call carries on from where its last recursion started.
    /// C: mkmaze.c:walkfrom()
    pub fn walk_from(&mut self, mut x: i16, mut y: i16, terrain: Option<Terrain>) {
        let terrain = terrain.unwrap_or(if self.level.corridor_maze {
            Terrain::Corridor
        } else {
            Terrain::Room
        });
        let cell = self.level.cell_mut(Coord { x, y }).expect("on the map");
        // It might still be on the edge of a map; don't overwrite.
        if cell.terrain != Terrain::Door {
            cell.terrain = terrain;
            cell.door_flags = 0;
        }
        loop {
            let dirs: Vec<usize> = (0..4).filter(|&a| self.maze_step_ok(x, y, a)).collect();
            if dirs.is_empty() {
                return;
            }
            let dir = dirs[self.rng.below(dirs.len() as i32) as usize];
            maze_move(&mut x, &mut y, dir);
            self.set_level_terrain(x, y, terrain);
            maze_move(&mut x, &mut y, dir);
            self.walk_from(x, y, Some(terrain));
        }
    }

    /// A random spot in the maze's passages.
    /// C: mkmaze.c:mazexy()
    pub fn random_maze_position(&mut self) -> Coord {
        let allowedtyp = if self.level.corridor_maze {
            Terrain::Corridor
        } else {
            Terrain::Room
        };
        for _ in 0..100 {
            let x = self.rng.roll(i32::from(self.maze_max_x)) as i16;
            let y = self.rng.roll(i32::from(self.maze_max_y)) as i16;
            if self.level_terrain_at(x, y) == allowedtyp {
                return Coord { x, y };
            }
        }
        // 100 random attempts failed; try every spot.
        for x in 1..=self.maze_max_x {
            for y in 1..=self.maze_max_y {
                if self.level_terrain_at(x, y) == allowedtyp {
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
    pub(crate) fn pick_vibrating_square_location(&mut self) -> Coord {
        const X_MAZE_MIN: i32 = 2;
        const Y_MAZE_MIN: i32 = 2;
        const INVPOS_X_MARGIN: i32 = 6 - 2;
        const INVPOS_Y_MARGIN: i32 = 5 - 2;
        const INVPOS_DISTANCE: i32 = 11;
        let x_range = i32::from(self.maze_max_x) - X_MAZE_MIN - 2 * INVPOS_X_MARGIN - 1;
        let y_range = i32::from(self.maze_max_y) - Y_MAZE_MIN - 2 * INVPOS_Y_MARGIN - 1;
        // C reports a maze too small with debugpline.
        self.level.invocation_position = None;
        let mut trycnt = 0;
        let (mut x, mut y);
        loop {
            x = self.rng.range(x_range, X_MAZE_MIN + INVPOS_X_MARGIN + 1) as i16;
            y = self.rng.range(y_range, Y_MAZE_MIN + INVPOS_Y_MARGIN + 1) as i16;
            // Not too near the stairs, nor on a spot in use.
            trycnt += 1;
            if trycnt > 1000 {
                break;
            }
            let Some(st) = self.level.stairs.iter().find(|s| s.up).map(|s| s.position) else {
                break;
            };
            let terrain = self.level_terrain_at(x, y);
            let bad = x == st.x
                || y == st.y
                || (x - st.x).abs() == (y - st.y).abs()
                || crate::util::chebyshev_distance(x, y, st.x, st.y) <= INVPOS_DISTANCE
                || terrain <= Terrain::Door
                || self.level.occupied(Coord { x, y });
            if !bad {
                break;
            }
        }
        let pos = Coord { x, y };
        self.level.invocation_position = Some(pos);
        pos
    }

    /// Objects, boulders, minotaurs, monsters, gold and traps in a random
    /// maze.
    /// C: mkmaze.c:populate_maze()
    fn populate_maze(&mut self) {
        for _ in 0..self.rng.range(8, 11) {
            let mm = self.random_maze_position();
            let class = if self.rng.below(2) != 0 {
                GEM_CLASS
            } else {
                crate::object_creation::RANDOM_CLASS
            };
            self.make_random_object_at(class, mm.x, mm.y, true);
        }
        for _ in 0..self.rng.range(10, 2) {
            let mm = self.random_maze_position();
            self.make_object_at(BOULDER, mm.x, mm.y, true, false);
        }
        for _ in 0..self.rng.below(3) {
            let mm = self.random_maze_position();
            self.make_monster(Some(PM_MINOTAUR), mm.x, mm.y, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.range(5, 7) {
            let mm = self.random_maze_position();
            self.make_monster(None, mm.x, mm.y, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.range(6, 7) {
            let mm = self.random_maze_position();
            self.make_gold(0, mm.x, mm.y);
        }
        for _ in 0..self.rng.range(6, 7) {
            self.make_random_trap(0, crate::trap::MKTRAP_MAZEFLAG, None, None);
        }
    }

    /// Makes a random maze: what C `makemaz()` does with no level file.
    /// C also places the vibrating square on the invocation level, which
    /// always has a level file.
    /// C: mkmaze.c:makemaz()
    pub(crate) fn make_random_maze(&mut self) {
        let uz = self.hero.level;
        // C's Invocation_lev() is in Gehennom, whose levels have a file.
        assert!(
            !self.topology.in_hell(uz),
            "the vibrating square (pick_vibrasquare_location()) is not ported yet"
        );
        self.level.is_maze = true;
        self.level.corridor_maze = self.rng.below(3) == 0;
        if self.rng.below(2) != 0 {
            let rmdeadends = self.rng.below(5) == 0;
            self.create_maze(-1, -1, rmdeadends);
        } else {
            self.create_maze(1, 1, false);
        }
        if !self.level.corridor_maze {
            self.level.wallify(2, 2, self.maze_max_x, self.maze_max_y);
        }
        let mm = self.random_maze_position();
        self.place_stairs(mm.x, mm.y, true, false);
        let mm = self.random_maze_position();
        self.place_stairs(mm.x, mm.y, false, false);
        let branch = self.topology.is_branch_level(uz);
        self.place_branch(branch, 0, 0);
        self.populate_maze();
    }
}

/// C `mkmaze.c:orcfruit[]`: what an orc gang calls its slime molds.
const ORCFRUIT: [&[u8]; 2] = [b"paddle cactus", b"dwarven root"];

/// C `mkmaze.c:ORC_LEADER`, a `migrate_orc()` flag.
const ORC_LEADER: u64 = 1;

impl Game {
    /// A random orcish name.
    /// C: do_name.c:rndorcname()
    fn random_orc_name(&mut self) -> Vec<u8> {
        const V: [&[u8]; 4] = [b"a", b"ai", b"og", b"u"];
        const SND: [&[u8]; 11] = [
            b"gor", b"gris", b"un", b"bane", b"ruk", b"oth", b"ul", b"z", b"thos", b"akh", b"hai",
        ];
        let iend = self.rng.range(2, 3);
        let mut vstart = self.rng.below(2);
        let mut s = Vec::new();
        for i in 0..iend {
            vstart = 1 - vstart;
            // Upstream bug UB-022: bug-compatible with C, whose Sprintf()
            // arguments draw in the lane's order.
            let hyphen = |game: &mut Game| i > 0 && game.rng.below(30) == 0;
            let part = |game: &mut Game| {
                if vstart != 0 {
                    V[game.rng.below(V.len() as i32) as usize]
                } else {
                    SND[game.rng.below(SND.len() as i32) as usize]
                }
            };
            let (hyphen, part) = if crate::rng::C_ARGS_RIGHT_TO_LEFT {
                let part = part(self);
                (hyphen(self), part)
            } else {
                let hyphen = hyphen(self);
                (hyphen, part(self))
            };
            if hyphen {
                s.push(b'-');
            }
            s.extend_from_slice(part);
        }
        s
    }

    /// Names orc `monster` a member of `gang`, or else with the suffix
    /// `other`.
    /// C: do_name.c:christen_orc()
    pub(crate) fn christen_orc(&mut self, monster: MonsterId, gang: Option<&[u8]>, other: &str) {
        let mut orcname = self.random_orc_name();
        crate::util::upstart(&mut orcname);
        let orcname = String::from_utf8_lossy(&orcname).into_owned();
        // C also gives up on a name too long for its buffer, which these
        // never are.
        let name = match gang {
            Some(gang) => {
                let mut gang = gang.to_vec();
                crate::util::upstart(&mut gang);
                format!("{orcname} of {}", String::from_utf8_lossy(&gang))
            }
            None => format!("{orcname}{other}"),
        };
        self.name_monster(monster, &name);
    }

    /// Gives orc `monster` some gold, a gem and a shiny ring, perhaps.
    /// C: mkmaze.c:shiny_orc_stuff()
    fn shiny_orc_stuff(&mut self, monster: MonsterId) {
        let is_captain = self.monsters.get(monster).species == PM_ORC_CAPTAIN;
        let goldprob = if is_captain { 600 } else { 300 };
        let gemprob = goldprob / 4;
        if self.rng.below(1000) < goldprob {
            let object = self.make_object(GOLD_PIECE, true, false);
            let quan = 1 + i64::from(self.rng.roll(goldprob));
            self.objects.get_mut(object).quantity = quan;
            let owt = self.weight(object) as u32;
            self.objects.get_mut(object).weight = owt;
            self.add_to_monster_inventory(monster, object);
        }
        if self.rng.below(1000) < gemprob {
            let object = self.make_random_object(GEM_CLASS, false);
            if self.objects.get(object).kind == ROCK {
                self.free_object(object);
            } else {
                self.add_to_monster_inventory(monster, object);
            }
        }
        if is_captain || self.rng.below(8) == 0 {
            // C: objnam.c:shiny_obj()
            let object_type = self.random_type_by_name_or_description(b"shiny", RING_CLASS, 0);
            if object_type != STRANGE_OBJECT {
                let object = self.make_object(object_type, true, false);
                self.add_to_monster_inventory(monster, object);
            }
        }
    }

    /// Sends orc `monster` deeper into this dungeon: its leader to the
    /// bottom, to collect what is left of the loot.
    /// C: mkmaze.c:migrate_orc()
    /// C: dungeon.c:get_level()
    fn migrate_orc(&mut self, monster: MonsterId, mflags: u64) {
        const MIGR_LEFTOVERS: i64 = 8192;
        const MIGR_RANDOM: i16 = 0;
        let uz = self.hero.level;
        let dungeon = &self.topology.dungeons[uz.dungeon as usize];
        let depth_start = dungeon.depth_start.unwrap_or(0);
        let cur_depth = self.topology.depth(uz);
        let max_depth = i32::from(dungeon.level_count) + depth_start - 1;
        let nlev = if mflags == ORC_LEADER {
            self.monsters.get_mut(monster).migration_flags |= MIGR_LEFTOVERS;
            // Once in a blue moon, not at the very bottom.
            if self.rng.below(40) == 0 {
                max_depth - 1
            } else {
                max_depth
            }
        } else {
            let mut nlev = self.rng.below(max_depth - cur_depth + 1) + cur_depth;
            if nlev == cur_depth {
                nlev += 1;
            }
            self.monsters.get_mut(monster).migration_flags &= !MIGR_LEFTOVERS;
            nlev.min(max_depth)
        };
        // Always within this dungeon here.
        assert!(
            nlev >= depth_start,
            "get_level() into a parent dungeon is not ported yet"
        );
        let dest = crate::dungeon::LevelAddress {
            dungeon: uz.dungeon,
            level: (nlev - depth_start + 1) as i16,
        };
        self.migrate_to_level(monster, dest, MIGR_RANDOM);
    }

    /// Makes an object of the gang's loot, for orcs below to carry.
    /// C: mkmaze.c:migr_booty_item()
    fn migrate_booty_item(&mut self, object_type: i16, gang: &[u8]) {
        let object = self.make_object_migrating_to_species(object_type, M2_ORC, true, false);
        // C: new_oname(), then the name copied in.
        self.objects
            .get_mut(object)
            .extensions
            .get_or_insert_with(Default::default)
            .name = Some(String::from_utf8_lossy(gang).into_owned());
        if self.object_types.types[object_type as usize].class == FOOD_CLASS {
            if object_type == SLIME_MOLD {
                let fruit = ORCFRUIT[self.rng.below(ORCFRUIT.len() as i32) as usize];
                let fid = self.add_fruit(fruit);
                self.objects.get_mut(object).special = fid as i8;
            }
            let more = i64::from(self.rng.below(3));
            self.objects.get_mut(object).quantity += more;
            let owt = self.weight(object) as u32;
            self.objects.get_mut(object).weight = owt;
        }
    }

    /// Orcish Town: the orc gang that overran Minetown has fled deeper
    /// with its loot, which its members carry; most orcs left behind
    /// join the gang.
    /// C: mkmaze.c:stolen_booty()
    pub(crate) fn stolen_booty(&mut self) {
        let mut gang = self.random_orc_name();
        // What the gang took.
        let count = self.rng.roll(4);
        for _ in 0..count {
            let object_type = if self.rng.below(4) != 0 {
                TALLOW_CANDLE
            } else {
                WAX_CANDLE
            };
            self.migrate_booty_item(object_type, &gang);
        }
        let count = self.rng.roll(3);
        for _ in 0..count {
            self.migrate_booty_item(SKELETON_KEY, &gang);
        }
        let object_type = self.rng.range(
            i32::from(GAUNTLETS_OF_DEXTERITY - LEATHER_GLOVES) + 1,
            i32::from(LEATHER_GLOVES),
        ) as i16;
        self.migrate_booty_item(object_type, &gang);
        let count = self.rng.roll(10);
        for _ in 0..count {
            // Food, but no lembas, nothing that is never made at random
            // apart from K- and C-rations, and nothing whose corpsenm the
            // delivery needs.
            let object_type = self
                .rng
                .range(i32::from(TIN - TRIPE_RATION) + 1, i32::from(TRIPE_RATION))
                as i16;
            if object_type != LEMBAS_WAFER
                && (self.object_types.types[object_type as usize].probability != 0
                    || object_type == C_RATION
                    || object_type == K_RATION)
                && object_type != CORPSE
                && object_type != EGG
                && object_type != TIN
            {
                self.migrate_booty_item(object_type, &gang);
            }
        }
        let object_type = if self.rng.below(2) != 0 {
            LONG_SWORD
        } else {
            SILVER_SABER
        };
        self.migrate_booty_item(object_type, &gang);
        // C's upstart() capitalizes the gang's name in place from here on.
        crate::util::upstart(&mut gang);
        // The gang's leader.
        if let Some(monster) = self.make_monster(Some(PM_ORC_CAPTAIN), 0, 0, MM_NONAME) {
            self.name_monster(monster, &String::from_utf8_lossy(&gang));
            self.monsters.get_mut(monster).peaceful = false;
            self.set_malign(monster);
            self.shiny_orc_stuff(monster);
            self.migrate_orc(monster, ORC_LEADER);
        }
        // Most orcs on the level join the gang; the orc captain the
        // level places leads a rival horde.
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.hit_points < 1 {
                continue;
            }
            if self.monster_types[m.species as usize].is_orc()
                && !m
                    .extensions
                    .as_ref()
                    .is_some_and(|x| x.given_name.is_some())
                && self.rng.below(10) != 0
                && self.monsters.get(monster).species != PM_ORC_CAPTAIN
            {
                self.christen_orc(monster, Some(&gang), "");
            }
        }
        // More of the gang along the way, who will carry the loot.
        let count = self.rng.below(10) + 5;
        for _ in 0..count {
            let mtyp =
                (self.rng.below(i32::from(PM_ORC_SHAMAN - PM_ORC) + 1) + i32::from(PM_ORC)) as i16;
            if let Some(monster) = self.make_monster(Some(mtyp), 0, 0, MM_NONAME) {
                self.shiny_orc_stuff(monster);
                self.migrate_orc(monster, 0);
            }
        }
        self.ransacked = false;
    }
}

/// C `mk_bubble()`'s `bmask[]`: each bubble's width, height and row bit
/// masks, shaped for a terminal's tall characters.
const BUBBLE_MASKS: [&[u8]; 7] = [
    &[2, 1, 0x3],
    &[3, 2, 0x7, 0x7],
    &[4, 3, 0x6, 0xf, 0x6],
    &[5, 3, 0xe, 0x1f, 0xe],
    &[6, 4, 0x1e, 0x3f, 0x3f, 0x1e],
    &[7, 4, 0x3e, 0x7f, 0x7f, 0x3e],
    &[8, 4, 0x7e, 0xff, 0xff, 0x7e],
];

impl Game {
    /// C `gbxmin`, `gbymin`, `gbxmax`, `gbymax`: where bubbles may be.
    fn bubble_bounds(&self) -> (i16, i16, i16, i16) {
        let [xmin, ymin, xmax, ymax] = self.level.bubble_area;
        (xmin + 1, ymin + 1, xmax - 1, ymax - 1)
    }

    /// Fills the Plane of Water or Air: the stone left by the level
    /// script becomes water or air, with bubbles or clouds spread over
    /// it. C also makes the whole level remembered as water or air,
    /// which the port's missing display memory has no place for.
    /// C: mkmaze.c:setup_waterlevel()
    pub(crate) fn setup_water_level(&mut self) {
        let water = self.topology.is_named(self.hero.level, "water");
        assert!(
            water || self.topology.is_named(self.hero.level, "air"),
            "setup_waterlevel(): neither 'Water' nor 'Air'"
        );
        let xmax = 78.min(COLNO as i16 - 2);
        let ymax = 20.min(ROWNO as i16 - 1);
        self.level.bubble_area = [3, 1, xmax, ymax];
        let terrain = if water { Terrain::Water } else { Terrain::Air };
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = self.level.cell_mut(Coord { x, y }).expect("on the map");
                if cell.terrain == Terrain::Stone {
                    cell.terrain = terrain;
                }
            }
        }
        let (xskip, yskip) = if water {
            (10 + self.rng.below(10), 4 + self.rng.below(4))
        } else {
            (6 + self.rng.below(4), 3 + self.rng.below(3))
        };
        let (bxmin, bymin, bxmax, bymax) = self.bubble_bounds();
        let mut x = bxmin;
        while x <= bxmax {
            let mut y = bymin;
            while y <= bymax {
                let n = self.rng.below(7) as usize;
                self.make_bubble(x, y, n);
                y += yskip as i16;
            }
            x += xskip as i16;
        }
    }

    /// Adds bubble shape `n` at (`x`, `y`), kept inside the bubbles' area.
    /// C: mkmaze.c:mk_bubble()
    fn make_bubble(&mut self, mut x: i16, mut y: i16, n: usize) {
        let (_, _, bxmax, bymax) = self.bubble_bounds();
        if x >= bxmax || y >= bymax {
            return;
        }
        let mask = BUBBLE_MASKS[n];
        let (w, h) = (i16::from(mask[0]), i16::from(mask[1]));
        if x + w - 1 > bxmax {
            x = bxmax - w + 1;
        }
        if y + h - 1 > bymax {
            y = bymax - h + 1;
        }
        let dx = (1 - self.rng.below(3)) as i8;
        let dy = (1 - self.rng.below(3)) as i8;
        let mut bm = [0; crate::level::MAX_BMASK + 2];
        bm[..mask.len()].copy_from_slice(mask);
        self.level.bubbles.push(crate::level::Bubble {
            x,
            y,
            dx,
            dy,
            bitmap: bm,
        });
        let index = self.level.bubbles.len() - 1;
        self.move_bubble(index, 0, 0, true);
    }

    /// Moves bubble `index` by (`dx`, `dy`), bouncing off the area's
    /// borders, and draws it. Bubbles carry nothing yet, and C's vision
    /// updates have no counterpart while a level is made.
    /// C: mkmaze.c:mv_bubble()
    fn move_bubble(&mut self, index: usize, mut dx: i16, mut dy: i16, ini: bool) {
        let water = self.topology.is_named(self.hero.level, "water");
        let (bxmin, bymin, bxmax, bymax) = self.bubble_bounds();
        let mut colli = 0;
        // Clouds move slowly.
        if water || self.rng.below(6) == 0 {
            if !(-1..=1).contains(&dx) || !(-1..=1).contains(&dy) {
                dx = dx.signum();
                dy = dy.signum();
            }
            let b = &mut self.level.bubbles[index];
            let (w, h) = (i16::from(b.bitmap[0]), i16::from(b.bitmap[1]));
            // Colliding with the borders: 1 horizontal, 2 vertical.
            if b.x <= bxmin {
                colli |= 2;
            }
            if b.y <= bymin {
                colli |= 1;
            }
            if b.x + w > bxmax {
                colli |= 2;
            }
            if b.y + h > bymax {
                colli |= 1;
            }
            // C reports a bubble beyond the borders with pline().
            b.x = b.x.max(bxmin);
            b.y = b.y.max(bymin);
            if b.x + w - 1 > bxmax {
                b.x = bxmax - w + 1;
            }
            if b.y + h - 1 > bymax {
                b.y = bymax - h + 1;
            }
            // Bounce rather than move off the border.
            if b.x == bxmin && dx < 0 {
                dx = -dx;
            }
            if b.x + w - 1 == bxmax && dx > 0 {
                dx = -dx;
            }
            if b.y == bymin && dy < 0 {
                dy = -dy;
            }
            if b.y + h - 1 == bymax && dy > 0 {
                dy = -dy;
            }
            b.x += dx;
            b.y += dy;
        }
        let b = self.level.bubbles[index];
        for i in 0..i16::from(b.bitmap[0]) {
            for j in 0..i16::from(b.bitmap[1]) {
                if b.bitmap[j as usize + 2] & (1 << i) != 0 {
                    let cell = self
                        .level
                        .cell_mut(Coord {
                            x: b.x + i,
                            y: b.y + j,
                        })
                        .expect("bubbles stay on the map");
                    cell.terrain = if water { Terrain::Air } else { Terrain::Cloud };
                    cell.lit = true;
                }
            }
        }
        // Boing?
        let b = &mut self.level.bubbles[index];
        match colli {
            1 => b.dy = -b.dy,
            3 => {
                b.dy = -b.dy;
                b.dx = -b.dx;
            }
            2 => b.dx = -b.dx,
            // Now and then a new direction anyway, more often for still
            // bubbles.
            _ => {
                if !ini {
                    let still = b.dx == 0 && b.dy == 0;
                    let change = if still {
                        self.rng.below(5) == 0
                    } else {
                        self.rng.below(20) == 0
                    };
                    if change {
                        let dx = (1 - self.rng.below(3)) as i8;
                        let dy = (1 - self.rng.below(3)) as i8;
                        let b = &mut self.level.bubbles[index];
                        (b.dx, b.dy) = (dx, dy);
                    }
                }
            }
        }
    }
}

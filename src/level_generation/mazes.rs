// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mkmaze.c, stairs.c, objnam.c and
// do_name.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Random mazes (`mkmaze.c`).
//!
//! C: mkmaze.c

use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain};
use crate::end_of_game::game_panic;
use crate::game::Game;
use crate::game::MonsterId;
use crate::level_generation::LevelGeneration;
use crate::monster::MonsterStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::{
    BOULDER, C_RATION, CORPSE, EGG, FOOD_CLASS, GAUNTLETS_OF_DEXTERITY, GEM_CLASS, GOLD_PIECE,
    K_RATION, LEATHER_GLOVES, LEMBAS_WAFER, LONG_SWORD, M2_ORC, MM_NONAME, NO_MM_FLAGS,
    PM_MINOTAUR, PM_ORC, PM_ORC_CAPTAIN, PM_ORC_SHAMAN, RING_CLASS, ROCK, SILVER_SABER,
    SKELETON_KEY, SLIME_MOLD, STRANGE_OBJECT, TALLOW_CANDLE, TIN, TRIPE_RATION, WAX_CANDLE,
};

/// C `mz_move()`: one step in direction `direction` (0 north, 1 east, 2 south,
/// 3 west).
fn maze_move(x: &mut i16, y: &mut i16, direction: usize) {
    match direction {
        0 => *y -= 1,
        1 => *x += 1,
        2 => *y += 1,
        3 => *x -= 1,
        _ => game_panic(format_args!("mz_move: bad direction {direction}")),
    }
}

impl Game {
    /// Picks where the vibrating square goes on the invocation level: far
    /// enough from the up stairs and the map's edges for the invocation
    /// area.
    /// C: mkmaze.c:pick_vibrasquare_location()
    /// C: stairs.c:stairway_find_dir()
    pub(crate) fn pick_vibrating_square_location(&mut self) -> Coord {
        const X_MAZE_MIN: i32 = 2;
        const Y_MAZE_MIN: i32 = 2;
        const INVPOS_X_MARGIN: i32 = 6 - 2;
        const INVPOS_Y_MARGIN: i32 = 5 - 2;
        const INVPOS_DISTANCE: i32 = 11;
        let x_range =
            i32::from(self.level_generation.maze_max_x) - X_MAZE_MIN - 2 * INVPOS_X_MARGIN - 1;
        let y_range =
            i32::from(self.level_generation.maze_max_y) - Y_MAZE_MIN - 2 * INVPOS_Y_MARGIN - 1;
        // C reports a maze too small with debugpline.
        self.level.invocation_position = None;
        let mut tries = 0;
        let (mut x, mut y);
        loop {
            x = self.rng.range(x_range, X_MAZE_MIN + INVPOS_X_MARGIN + 1) as i16;
            y = self.rng.range(y_range, Y_MAZE_MIN + INVPOS_Y_MARGIN + 1) as i16;
            // Not too near the stairs, nor on a spot in use.
            tries += 1;
            if tries > 1000 {
                break;
            }
            let Some(st) = self.level.stairs.iter().find(|s| s.up).map(|s| s.position) else {
                break;
            };
            let terrain = self.level.terrain_on_map(x, y);
            let bad = x == st.x
                || y == st.y
                || (x - st.x).abs() == (y - st.y).abs()
                || nethack_data::support::util::chebyshev_distance(Coord { x, y }, st)
                    <= INVPOS_DISTANCE
                || terrain <= Terrain::Door
                || self.level.occupied(Coord { x, y });
            if !bad {
                break;
            }
        }
        let position = Coord { x, y };
        self.level.invocation_position = Some(position);
        self.level_extras.invocation_position = position;
        position
    }

    /// Objects, boulders, minotaurs, monsters, gold and traps in a random
    /// maze.
    /// C: mkmaze.c:populate_maze()
    fn populate_maze(&mut self) {
        for _ in 0..self.rng.range(8, 11) {
            let start = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            let class = if self.rng.below(2) != 0 {
                GEM_CLASS
            } else {
                crate::object::creation::RANDOM_CLASS
            };
            self.make_random_object_at(class, start.x, start.y, true);
        }
        for _ in 0..self.rng.range(10, 2) {
            let start = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            self.make_object_at(BOULDER, start.x, start.y, true, false);
        }
        for _ in 0..self.rng.below(3) {
            let start = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            self.make_monster(Some(PM_MINOTAUR), start, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.range(5, 7) {
            let start = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            self.make_monster(None, start, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.range(6, 7) {
            let start = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            self.make_gold(0, start.x, start.y);
        }
        for _ in 0..self.rng.range(6, 7) {
            self.make_random_trap(0, crate::dungeon::trap::MKTRAP_MAZEFLAG, None, None);
        }
    }

    /// Makes a random maze: what C `makemaz()` does with no level file.
    /// C also places the vibrating square on the invocation level, which
    /// always has a level file.
    /// C: mkmaze.c:makemaz()
    pub(super) fn make_random_maze(&mut self) {
        let level = self.hero.level;
        // C's Invocation_lev() is in Gehennom, whose levels have a file.
        assert!(
            !self.topology.in_hell(level),
            "every level of Gehennom is made by a level script"
        );
        self.level.is_maze = true;
        self.level.corridor_maze = self.rng.below(3) == 0;
        if self.rng.below(2) != 0 {
            let remove_dead_ends = self.rng.below(5) == 0;
            self.level.create_maze(
                &mut self.level_generation,
                &mut self.rng,
                -1,
                -1,
                remove_dead_ends,
            );
        } else {
            self.level
                .create_maze(&mut self.level_generation, &mut self.rng, 1, 1, false);
        }
        if !self.level.corridor_maze {
            self.level.wallify(
                2,
                2,
                self.level_generation.maze_max_x,
                self.level_generation.maze_max_y,
            );
        }
        let start = self
            .level
            .random_maze_position(&self.level_generation, &mut self.rng);
        self.place_stairs(start, true, false);
        let start = self
            .level
            .random_maze_position(&self.level_generation, &mut self.rng);
        self.place_stairs(start, false, false);
        let branch = self.topology.is_branch_level(level);
        self.place_branch(branch, 0, 0);
        self.populate_maze();
    }
}

impl Level {
    /// Whether the maze can grow two steps from (`x`, `y`) in `direction`.
    /// C: mkmaze.c:okay()
    fn maze_step_ok(
        &self,
        level_generation: &LevelGeneration,
        mut x: i16,
        mut y: i16,
        direction: usize,
    ) -> bool {
        maze_move(&mut x, &mut y, direction);
        maze_move(&mut x, &mut y, direction);
        !(x < 3
            || y < 3
            || x > level_generation.maze_max_x
            || y > level_generation.maze_max_y
            || self.terrain_on_map(x, y) != Terrain::Stone)
    }

    /// Opens a wall at random next to dead ends.
    /// C: mkmaze.c:maze_remove_deadends()
    fn maze_remove_dead_ends(
        &mut self,
        level_generation: &LevelGeneration,
        rng: &mut GameRng,
        terrain: Terrain,
    ) {
        // C ACCESSIBLE()
        let accessible = |t: Terrain| t >= Terrain::Door;
        for x in 2..level_generation.maze_max_x {
            for y in 2..level_generation.maze_max_y {
                if !(accessible(self.terrain_on_map(x, y)) && x % 2 != 0 && y % 2 != 0) {
                    continue;
                }
                let mut open_directions = Vec::new();
                let mut direction_count = 0;
                for direction in 0..4 {
                    let (mut dx, mut dy) = (x, y);
                    maze_move(&mut dx, &mut dy, direction);
                    if !level_generation.maze_in_bounds(dx, dy) {
                        direction_count += 1;
                        continue;
                    }
                    let (mut dx2, mut dy2) = (x, y);
                    maze_move(&mut dx2, &mut dy2, direction);
                    maze_move(&mut dx2, &mut dy2, direction);
                    if !level_generation.maze_in_bounds(dx2, dy2) {
                        direction_count += 1;
                        continue;
                    }
                    if !accessible(self.terrain_on_map(dx, dy))
                        && accessible(self.terrain_on_map(dx2, dy2))
                    {
                        open_directions.push(direction);
                        direction_count += 1;
                    }
                }
                if direction_count >= 3 && !open_directions.is_empty() {
                    let direction =
                        open_directions[rng.below(open_directions.len() as i32) as usize];
                    let (mut dx, mut dy) = (x, y);
                    maze_move(&mut dx, &mut dy, direction);
                    self.set_terrain_at(dx, dy, terrain);
                }
            }
        }
    }

    /// Makes a maze with corridors `corridor_width` wide and walls `wall_thickness`
    /// thick (-1 for random), optionally without dead ends.
    /// C: mkmaze.c:create_maze()
    pub(crate) fn create_maze(
        &mut self,
        level_generation: &mut LevelGeneration,
        rng: &mut GameRng,
        mut corridor_width: i32,
        mut wall_thickness: i32,
        remove_dead_ends: bool,
    ) {
        let saved_max_x = level_generation.maze_max_x;
        let saved_max_y = level_generation.maze_max_y;
        if corridor_width == -1 {
            corridor_width = rng.roll(4);
        }
        if wall_thickness == -1 {
            wall_thickness = rng.roll(4) - corridor_width;
        }
        wall_thickness = wall_thickness.clamp(1, 5);
        corridor_width = corridor_width.clamp(1, 5);
        let scale = corridor_width + wall_thickness;
        let half_width = i32::from(level_generation.maze_max_x) / scale;
        let half_height = i32::from(level_generation.maze_max_y) / scale;
        let (width_step, height_step) = ((half_width * 2) as i16, (half_height * 2) as i16);
        if self.corridor_maze {
            for x in 2..width_step {
                for y in 2..height_step {
                    self.set_terrain_at(x, y, Terrain::Stone);
                }
            }
        } else {
            for x in 2..=width_step {
                for y in 2..=height_step {
                    let terrain = if x % 2 != 0 && y % 2 != 0 {
                        Terrain::Stone
                    } else {
                        Terrain::HorizontalWall
                    };
                    self.set_terrain_at(x, y, terrain);
                }
            }
        }
        // Bounds for maze0xy() and walkfrom().
        level_generation.maze_max_x = width_step;
        level_generation.maze_max_y = height_step;
        let start = level_generation.maze_start_position(rng);
        self.walk_from(level_generation, rng, start.x, start.y, None);
        if remove_dead_ends {
            self.maze_remove_dead_ends(
                level_generation,
                rng,
                if self.corridor_maze {
                    Terrain::Corridor
                } else {
                    Terrain::Room
                },
            );
        }
        level_generation.maze_max_x = saved_max_x;
        level_generation.maze_max_y = saved_max_y;
        // Scale the maze up if needed.
        if scale > 2 {
            let mut open_map = vec![
                vec![Terrain::Stone; crate::dungeon::level::ROWNO];
                crate::dungeon::level::COLNO
            ];
            for x in 1..level_generation.maze_max_x {
                for y in 1..level_generation.maze_max_y {
                    open_map[x as usize][y as usize] = self.terrain_on_map(x, y);
                }
            }
            let (mut cell_x, mut x) = (2, 2);
            while cell_x < level_generation.maze_max_x {
                let cell_width = if x % 2 != 0 {
                    corridor_width
                } else if x == 2 || x == width_step {
                    1
                } else {
                    wall_thickness
                } as i16;
                let (mut cell_y, mut y) = (2, 2);
                while cell_y < level_generation.maze_max_y {
                    let cell_height = if y % 2 != 0 {
                        corridor_width
                    } else if y == 2 || y == height_step {
                        1
                    } else {
                        wall_thickness
                    } as i16;
                    for dx in 0..cell_width {
                        for dy in 0..cell_height {
                            if cell_x + dx >= level_generation.maze_max_x
                                || cell_y + dy >= level_generation.maze_max_y
                            {
                                break;
                            }
                            self.set_terrain_at(
                                cell_x + dx,
                                cell_y + dy,
                                open_map[x as usize][y as usize],
                            );
                        }
                    }
                    cell_y += cell_height;
                    y += 1;
                }
                cell_x += cell_width;
                x += 1;
            }
        }
    }

    /// Carves a maze of `terrain` (a corridor or floor by the level's kind of
    /// maze for `None`) from (`x`, `y`). Like C's, it recurses, and each
    /// call carries on from where its last recursion started.
    /// C: mkmaze.c:walkfrom()
    pub(crate) fn walk_from(
        &mut self,
        level_generation: &LevelGeneration,
        rng: &mut GameRng,
        mut x: i16,
        mut y: i16,
        terrain: Option<Terrain>,
    ) {
        let terrain = terrain.unwrap_or(if self.corridor_maze {
            Terrain::Corridor
        } else {
            Terrain::Room
        });
        let cell = self
            .cell_mut(Coord { x, y })
            .expect("the walk starts and steps inside the maze's bounds");
        // It might still be on the edge of a map; don't overwrite.
        if cell.terrain != Terrain::Door {
            cell.terrain = terrain;
            cell.door_flags = 0;
        }
        loop {
            let dirs: Vec<usize> = (0..4)
                .filter(|&a| self.maze_step_ok(level_generation, x, y, a))
                .collect();
            if dirs.is_empty() {
                return;
            }
            let direction = dirs[rng.below(dirs.len() as i32) as usize];
            maze_move(&mut x, &mut y, direction);
            self.set_terrain_at(x, y, terrain);
            maze_move(&mut x, &mut y, direction);
            self.walk_from(level_generation, rng, x, y, Some(terrain));
        }
    }

    /// A random spot in the maze's passages.
    /// C: mkmaze.c:mazexy()
    pub(crate) fn random_maze_position(
        &self,
        level_generation: &LevelGeneration,
        rng: &mut GameRng,
    ) -> Coord {
        let allowed_terrain = if self.corridor_maze {
            Terrain::Corridor
        } else {
            Terrain::Room
        };
        for _ in 0..100 {
            let x = rng.roll(i32::from(level_generation.maze_max_x)) as i16;
            let y = rng.roll(i32::from(level_generation.maze_max_y)) as i16;
            if self.terrain_on_map(x, y) == allowed_terrain {
                return Coord { x, y };
            }
        }
        // 100 random attempts failed; try every spot.
        for x in 1..=level_generation.maze_max_x {
            for y in 1..=level_generation.maze_max_y {
                if self.terrain_on_map(x, y) == allowed_terrain {
                    return Coord { x, y };
                }
            }
        }
        game_panic("mazexy: can't find a place!");
    }
}

impl LevelGeneration {
    /// C: mkmaze.c:maze_inbounds()
    fn maze_in_bounds(&self, x: i16, y: i16) -> bool {
        x >= 2
            && y >= 2
            && x < self.maze_max_x
            && y < self.maze_max_y
            && crate::dungeon::level::is_on_map(x, y)
    }

    /// A random starting point for maze generation.
    /// C: mkmaze.c:maze0xy()
    fn maze_start_position(&self, rng: &mut GameRng) -> Coord {
        let x = 3 + 2 * rng.below(i32::from(self.maze_max_x >> 1) - 1) as i16;
        let y = 3 + 2 * rng.below(i32::from(self.maze_max_y >> 1) - 1) as i16;
        Coord { x, y }
    }
}

/// C `mkmaze.c:orcfruit[]`: what an orc gang calls its slime molds.
const ORCFRUIT: [&[u8]; 2] = [b"paddle cactus", b"dwarven root"];

/// C `mkmaze.c:ORC_LEADER`, a `migrate_orc()` flag.
const ORC_LEADER: u64 = 1;

impl Game {
    /// Gives orc `monster` some gold, a gem and a shiny ring, perhaps.
    /// C: mkmaze.c:shiny_orc_stuff()
    /// C: objnam.c:shiny_obj()
    fn shiny_orc_stuff(&mut self, monster: MonsterId) {
        let is_captain = self.monsters.get(monster).species == PM_ORC_CAPTAIN;
        let gold_percent = if is_captain { 600 } else { 300 };
        let gem_percent = gold_percent / 4;
        if self.rng.below(1000) < gold_percent {
            let object = self.make_object(GOLD_PIECE, true, false);
            let quantity = 1 + i64::from(self.rng.roll(gold_percent));
            self.objects.get_mut(object).quantity = quantity;
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
            self.add_to_monster_inventory(monster, object);
        }
        if self.rng.below(1000) < gem_percent {
            let object = self.make_random_object(GEM_CLASS, false);
            if self.objects.get(object).kind == ROCK {
                self.free_object(object);
            } else {
                self.add_to_monster_inventory(monster, object);
            }
        }
        if is_captain || self.rng.below(8) == 0 {
            let object_type = self.catalog.random_type_by_name_or_description(
                &mut self.rng,
                b"shiny",
                RING_CLASS,
                0,
            );
            if object_type != STRANGE_OBJECT {
                let object = self.make_object(object_type, true, false);
                self.add_to_monster_inventory(monster, object);
            }
        }
    }

    /// Sends orc `monster` deeper into this dungeon: its leader to the
    /// bottom, to collect what is left of the loot.
    /// C: mkmaze.c:migrate_orc()
    fn migrate_orc(&mut self, monster: MonsterId, leader_flags: u64) {
        use crate::action::drop::MIGR_LEFTOVERS;
        use crate::monster::items::MIGR_RANDOM;
        let here = self.hero.level;
        let dungeon = &self.topology.dungeons[here.dungeon as usize];
        let depth_start = dungeon.depth_start.unwrap_or(0);
        let cur_depth = self.topology.depth(here);
        let max_depth = i32::from(dungeon.level_count) + depth_start - 1;
        let new_level = if leader_flags == ORC_LEADER {
            self.monsters.get_mut(monster).migration_flags |= MIGR_LEFTOVERS;
            // Once in a blue moon, not at the very bottom.
            if self.rng.below(40) == 0 {
                max_depth - 1
            } else {
                max_depth
            }
        } else {
            let mut new_level = self.rng.below(max_depth - cur_depth + 1) + cur_depth;
            if new_level == cur_depth {
                new_level += 1;
            }
            self.monsters.get_mut(monster).migration_flags &= !MIGR_LEFTOVERS;
            new_level.min(max_depth)
        };
        let destination = self.topology.get_level(here, new_level);
        self.migrate_to_level(monster, destination, MIGR_RANDOM);
    }

    /// Makes an object of the gang's loot, for orcs below to carry.
    /// C: mkmaze.c:migr_booty_item()
    /// C: do_name.c:new_oname()
    fn migrate_booty_item(&mut self, object_type: ObjectTypeId, gang: &[u8]) {
        let object = self.make_object_migrating_to_species(object_type, M2_ORC, true, false);
        // As C's `new_oname()`, then the name copied in.
        self.objects
            .get_mut(object)
            .extensions
            .get_or_insert_with(Default::default)
            .name = Some(String::from_utf8_lossy(gang).into_owned());
        if self.catalog.object_types.types[object_type.index()].class == FOOD_CLASS {
            if object_type == SLIME_MOLD {
                let fruit = ORCFRUIT[self.rng.below(ORCFRUIT.len() as i32) as usize];
                let fruit_id = self
                    .catalog
                    .add_fruit(&mut self.flags, &mut self.rng, fruit);
                self.objects.get_mut(object).special = fruit_id as i8;
            }
            let more = i64::from(self.rng.below(3));
            self.objects.get_mut(object).quantity += more;
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
        }
    }

    /// Orcish Town: the orc gang that overran Minetown has fled deeper
    /// with its loot, which its members carry; most orcs left behind
    /// join the gang.
    /// C: mkmaze.c:stolen_booty()
    pub(super) fn stolen_booty(&mut self) {
        let mut gang = random_orc_name(&mut self.rng);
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
        let object_type = ObjectTypeId(self.rng.range(
            i32::from(GAUNTLETS_OF_DEXTERITY.0 - LEATHER_GLOVES.0) + 1,
            i32::from(LEATHER_GLOVES.0),
        ) as i16);

        self.migrate_booty_item(object_type, &gang);
        let count = self.rng.roll(10);
        for _ in 0..count {
            // Food, but no lembas, nothing that is never made at random
            // apart from K- and C-rations, and nothing whose corpsenm the
            // delivery needs.
            let object_type = ObjectTypeId(self.rng.range(
                i32::from(TIN.0 - TRIPE_RATION.0) + 1,
                i32::from(TRIPE_RATION.0),
            ) as i16);

            if object_type != LEMBAS_WAFER
                && (self.catalog.object_types.types[object_type.index()].probability != 0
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
        nethack_data::support::util::capitalize_first(&mut gang);
        // The gang's leader.
        if let Some(monster) =
            self.make_monster(Some(PM_ORC_CAPTAIN), Coord { x: 0, y: 0 }, MM_NONAME)
        {
            self.monsters
                .name_monster(monster, &String::from_utf8_lossy(&gang));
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
            if self.catalog.monster_types[m.species.index()].is_orc()
                && !m
                    .extensions
                    .as_ref()
                    .is_some_and(|x| x.given_name.is_some())
                && self.rng.below(10) != 0
                && self.monsters.get(monster).species != PM_ORC_CAPTAIN
            {
                self.monsters
                    .christen_orc(&mut self.rng, monster, Some(&gang), "");
            }
        }
        // More of the gang along the way, who will carry the loot.
        let count = self.rng.below(10) + 5;
        for _ in 0..count {
            let kind = Species(
                (self.rng.below(i32::from(PM_ORC_SHAMAN.0 - PM_ORC.0) + 1) + i32::from(PM_ORC.0))
                    as i16,
            );
            if let Some(monster) = self.make_monster(Some(kind), Coord { x: 0, y: 0 }, MM_NONAME) {
                self.shiny_orc_stuff(monster);
                self.migrate_orc(monster, 0);
            }
        }
        self.level_extras.ransacked = false;
    }
}

impl MonsterStore {
    /// Names orc `monster` a member of `gang`, or else with the suffix
    /// `other`.
    /// C: do_name.c:christen_orc()
    pub(crate) fn christen_orc(
        &mut self,
        rng: &mut GameRng,
        monster: MonsterId,
        gang: Option<&[u8]>,
        other: &str,
    ) {
        let mut orc_name = random_orc_name(rng);
        nethack_data::support::util::capitalize_first(&mut orc_name);
        let orc_name = String::from_utf8_lossy(&orc_name).into_owned();
        // C also gives up on a name too long for its buffer, which these
        // never are.
        let name = match gang {
            Some(gang) => {
                let mut gang = gang.to_vec();
                nethack_data::support::util::capitalize_first(&mut gang);
                format!("{orc_name} of {}", String::from_utf8_lossy(&gang))
            }
            None => format!("{orc_name}{other}"),
        };
        self.name_monster(monster, &name);
    }
}

/// A random orcish name.
/// C: do_name.c:rndorcname()
fn random_orc_name(rng: &mut GameRng) -> Vec<u8> {
    const V: [&[u8]; 4] = [b"a", b"ai", b"og", b"u"];
    const SND: [&[u8]; 11] = [
        b"gor", b"gris", b"un", b"bane", b"ruk", b"oth", b"ul", b"z", b"thos", b"akh", b"hai",
    ];
    let step_count = rng.range(2, 3);
    let mut vertical_first = rng.below(2);
    let mut s = Vec::new();
    for i in 0..step_count {
        vertical_first = 1 - vertical_first;
        // Upstream bug UB-022: bug-compatible with C, whose Sprintf()
        // arguments draw in the lane's order.
        let hyphen = |rng: &mut GameRng| i > 0 && rng.below(30) == 0;
        let part = |rng: &mut GameRng| {
            if vertical_first != 0 {
                V[rng.below(V.len() as i32) as usize]
            } else {
                SND[rng.below(SND.len() as i32) as usize]
            }
        };
        let (hyphen, part) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
            let part = part(rng);
            (hyphen(rng), part)
        } else {
            let hyphen = hyphen(rng);
            (hyphen, part(rng))
        };
        if hyphen {
            s.push(b'-');
        }
        s.extend_from_slice(part);
    }
    s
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
    /// Fills the Plane of Water or Air: the stone left by the level
    /// script becomes water or air, with bubbles or clouds spread over
    /// it.
    /// C: mkmaze.c:setup_waterlevel()
    pub(super) fn setup_water_level(&mut self) {
        let water = self.topology.is_named(self.hero.level, "water");
        if !water && !self.topology.is_named(self.hero.level, "air") {
            let level = self.hero.level;
            game_panic(format_args!(
                "setup_waterlevel(): [{}:{}] neither 'Water' nor 'Air'",
                level.dungeon, level.level
            ));
        }
        let max_x = 78.min(COLNO as i16 - 2);
        let max_y = 20.min(ROWNO as i16 - 1);
        self.level.bubble_area = [3, 1, max_x, max_y];
        let terrain = if water { Terrain::Water } else { Terrain::Air };
        let glyph = self.topology.map_symbol_glyph(
            &self.hero,
            if water {
                nethack_data::tables::ids::S_water
            } else {
                nethack_data::tables::ids::S_air
            },
        );
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                // The hero remembers the whole level as water or air.
                self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph = glyph as _;
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows");
                if cell.terrain == Terrain::Stone {
                    cell.terrain = terrain;
                }
            }
        }
        let (skip_x, skip_y) = if water {
            (10 + self.rng.below(10), 4 + self.rng.below(4))
        } else {
            (6 + self.rng.below(4), 3 + self.rng.below(3))
        };
        let (bxmin, bymin, bxmax, bymax) = self.level.bubble_bounds();
        let mut x = bxmin;
        while x <= bxmax {
            let mut y = bymin;
            while y <= bymax {
                let n = self.rng.below(7) as usize;
                self.make_bubble(x, y, n);
                y += skip_y as i16;
            }
            x += skip_x as i16;
        }
    }

    /// Adds bubble shape `n` at (`x`, `y`), kept inside the bubbles' area.
    /// C: mkmaze.c:mk_bubble()
    fn make_bubble(&mut self, mut x: i16, mut y: i16, n: usize) {
        let (_, _, bxmax, bymax) = self.level.bubble_bounds();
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
        let mut padded_mask = [0; crate::dungeon::level::MAX_BMASK + 2];
        padded_mask[..mask.len()].copy_from_slice(mask);
        self.level.bubbles.push(crate::dungeon::level::Bubble {
            top_left: nethack_data::support::coord::Coord { x, y },
            dx,
            dy,
            bitmap: padded_mask,
        });
        let index = self.level.bubbles.len() - 1;
        self.move_bubble(index, 0, 0, true, Vec::new());
    }

    /// Moves bubble `index` by (`dx`, `dy`), bouncing off the area's
    /// borders, draws it, and puts down its `cargo`.
    /// C: mkmaze.c:mv_bubble()
    pub(crate) fn move_bubble(
        &mut self,
        index: usize,
        mut dx: i16,
        mut dy: i16,
        initial: bool,
        cargo: Vec<crate::dungeon::elemental_planes::Cargo>,
    ) {
        let water = self.topology.is_named(self.hero.level, "water");
        // While a game is saved or restored, the level may be neither.
        let air = self.topology.is_named(self.hero.level, "air");
        let (bxmin, bymin, bxmax, bymax) = self.level.bubble_bounds();
        let mut collisions = 0;
        // Clouds move slowly.
        if !air || self.rng.below(6) == 0 {
            if !(-1..=1).contains(&dx) || !(-1..=1).contains(&dy) {
                dx = dx.signum();
                dy = dy.signum();
            }
            let b = &mut self.level.bubbles[index];
            let (w, h) = (i16::from(b.bitmap[0]), i16::from(b.bitmap[1]));
            // Colliding with the borders: 1 horizontal, 2 vertical.
            if b.top_left.x <= bxmin {
                collisions |= 2;
            }
            if b.top_left.y <= bymin {
                collisions |= 1;
            }
            if b.top_left.x + w > bxmax {
                collisions |= 2;
            }
            if b.top_left.y + h > bymax {
                collisions |= 1;
            }
            // C reports a bubble beyond the borders with pline().
            b.top_left.x = b.top_left.x.max(bxmin);
            b.top_left.y = b.top_left.y.max(bymin);
            if b.top_left.x + w - 1 > bxmax {
                b.top_left.x = bxmax - w + 1;
            }
            if b.top_left.y + h - 1 > bymax {
                b.top_left.y = bymax - h + 1;
            }
            // Bounce rather than move off the border.
            if b.top_left.x == bxmin && dx < 0 {
                dx = -dx;
            }
            if b.top_left.x + w - 1 == bxmax && dx > 0 {
                dx = -dx;
            }
            if b.top_left.y == bymin && dy < 0 {
                dy = -dy;
            }
            if b.top_left.y + h - 1 == bymax && dy > 0 {
                dy = -dy;
            }
            b.top_left.x += dx;
            b.top_left.y += dy;
        }
        let b = self.level.bubbles[index];
        for i in 0..i16::from(b.bitmap[0]) {
            for j in 0..i16::from(b.bitmap[1]) {
                if (water || air) && b.bitmap[j as usize + 2] & (1 << i) != 0 {
                    let cell = self
                        .level
                        .cell_mut(Coord {
                            x: b.top_left.x + i,
                            y: b.top_left.y + j,
                        })
                        .expect("a bubble lies inside the bubble area, which is on the map");
                    cell.terrain = if water { Terrain::Air } else { Terrain::Cloud };
                    cell.lit = true;
                    // Vision starts over once a level is made.
                    if self.level_generation.making_level {
                        continue;
                    }
                    if water {
                        self.display
                            .unblock_point(b.top_left.x + i, b.top_left.y + j);
                    } else {
                        self.display.block_point(b.top_left.x + i, b.top_left.y + j);
                    }
                }
            }
        }
        self.unload_bubble(cargo, dx, dy);
        // Boing?
        let b = &mut self.level.bubbles[index];
        match collisions {
            1 => b.dy = -b.dy,
            3 => {
                b.dy = -b.dy;
                b.dx = -b.dx;
            }
            2 => b.dx = -b.dx,
            // Now and then a new direction anyway, more often for still
            // bubbles.
            _ => {
                if !initial {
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

impl Level {
    /// C `gbxmin`, `gbymin`, `gbxmax`, `gbymax`: where bubbles may be.
    pub(crate) fn bubble_bounds(&self) -> (i16, i16, i16, i16) {
        let [min_x, min_y, max_x, max_y] = self.bubble_area;
        (min_x + 1, min_y + 1, max_x - 1, max_y - 1)
    }
}

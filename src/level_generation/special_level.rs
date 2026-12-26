// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sp_lev.c, mkmaze.c, nhlua.c, detect.c,
// worm.c and mondata.c. The Git history records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Special levels (`sp_lev.c`): loading a level file and finishing the
//! level it describes.
//!
//! C: sp_lev.c
//! C: mkmaze.c

use std::path::Path;

use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain, cell_index};
use crate::game::{Catalog, Game};
use crate::level_generation::LevelGenerationError;
use crate::lua::LuaEngine;
use crate::lua::selection::Selection;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::{HOLE, MAGIC_PORTAL, NO_MM_FLAGS, TRAPDOOR, VIBRATING_SQUARE};

/// What `sp_lev.c` keeps while a level script runs.
/// C: struct sp_coder
#[derive(Clone, Debug)]
pub struct LevelScriptState {
    pub(crate) premapped: bool,
    pub(crate) solidify: bool,
    pub(crate) check_inaccessibles: bool,
    /// Bit 1: may flip top to bottom; bit 2: left to right.
    pub(crate) allow_flips: i32,
    /// C: lvl_is_joined
    pub(crate) level_is_joined: bool,
    /// Ice in the level is frozen pools, not moat.
    /// C: icedpools
    pub(crate) iced_pools: bool,
    /// C: splev_init_present
    pub(crate) init_present: bool,
    /// The locations the script set explicitly.
    /// C: SpLev_Map
    pub(crate) script_set_locations: Vec<bool>,
    /// Locations must be good for stairs (`good_stair_loc()`).
    /// C: is_ok_location_func
    pub(crate) stair_locations: bool,
}

/// What a level region or an exclusion zone is for: stairs, a branch, a
/// portal, arrivals, or keeping monster generation out. A newtype, not an
/// enum, because exclusion zones are saved and a level file can hold any
/// `i16` here, which C simply never matches.
/// C: LR_DOWNSTAIR and the other `LR_*`
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LevelRegionKind(pub i16);

/// C: LR_DOWNSTAIR
const LEVEL_REGION_DOWN_STAIRS: LevelRegionKind = LevelRegionKind(0);
/// C: LR_UPSTAIR
const LEVEL_REGION_UP_STAIRS: LevelRegionKind = LevelRegionKind(1);
/// C: LR_PORTAL
const LEVEL_REGION_PORTAL: LevelRegionKind = LevelRegionKind(2);
/// C: LR_BRANCH
const LEVEL_REGION_BRANCH: LevelRegionKind = LevelRegionKind(3);
/// C: LR_TELE
pub(crate) const LEVEL_REGION_TELEPORT: LevelRegionKind = LevelRegionKind(4);
/// C: LR_UPTELE
pub(crate) const LEVEL_REGION_UP_TELEPORT: LevelRegionKind = LevelRegionKind(5);
/// C: LR_DOWNTELE
pub(crate) const LEVEL_REGION_DOWN_TELEPORT: LevelRegionKind = LevelRegionKind(6);
/// C: LR_MONGEN, where no monsters are created
pub(crate) const LEVEL_REGION_NO_MONSTERS: LevelRegionKind = LevelRegionKind(7);

/// An area of a special level where stairs, a branch, a portal or arrivals
/// go, avoiding an inner area.
/// C: lev_region
#[derive(Clone, Debug)]
pub(crate) struct LevelRegion {
    /// C: inarea
    pub(crate) area: [i16; 4],
    /// C: delarea
    pub(crate) excluded_area: [i16; 4],
    /// C: rtype
    pub(crate) kind: LevelRegionKind,
    /// A portal's destination level, by name or number.
    /// C: rname
    pub(crate) destination_name: Option<String>,
}

/// Where arrivals from above or below land.
/// C: dest_area
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DestinationArea {
    /// C: lx
    pub(crate) low_x: i16,
    /// C: ly
    pub(crate) low_y: i16,
    /// C: hx
    pub(crate) high_x: i16,
    /// C: hy
    pub(crate) high_y: i16,
    /// C: nlx
    pub(crate) excluded_low_x: i16,
    /// C: nly
    pub(crate) excluded_low_y: i16,
    /// C: nhx
    pub(crate) excluded_high_x: i16,
    /// C: nhy
    pub(crate) excluded_high_y: i16,
}

/// Which ways `Game::flip_level` flips the level, and the area that flips.
#[derive(Clone, Copy)]
struct LevelFlip {
    flips_y: bool,
    flips_x: bool,
    min_x: i16,
    min_y: i16,
    max_x: i16,
    max_y: i16,
}

impl LevelFlip {
    fn flip_x(&self, v: i16) -> i16 {
        self.max_x - v + self.min_x
    }

    fn flip_y(&self, v: i16) -> i16 {
        self.max_y - v + self.min_y
    }

    fn in_area(&self, x: i16, y: i16) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    /// Flips `c` if it is set and in the area, as C's `Flip_coord()` does.
    /// C: sp_lev.c:flip_level()
    fn flip_coord(&self, c: &mut Coord) {
        if c.x != 0 && self.in_area(c.x, c.y) {
            if self.flips_y {
                c.y = self.flip_y(c.y);
            }
            if self.flips_x {
                c.x = self.flip_x(c.x);
            }
        }
    }

    /// Flips the rows `low` to `high`, keeping `low` the smaller.
    fn flip_y_range(&self, low: &mut i16, high: &mut i16) {
        flip_range(low, high, |v| self.flip_y(v));
    }

    /// Flips the columns `low` to `high`, keeping `low` the smaller.
    fn flip_x_range(&self, low: &mut i16, high: &mut i16) {
        flip_range(low, high, |v| self.flip_x(v));
    }

    /// The direction bits of a conjoined pit, flipped.
    /// C: sp_lev.c:flip_encoded_dir_bits()
    fn flip_encoded_dir_bits(&self, mut value: i32) -> i32 {
        use nethack_data::support::util::swap_bits;
        if self.flips_y {
            value = swap_bits(value, 1, 7);
            value = swap_bits(value, 2, 6);
            value = swap_bits(value, 3, 5);
        }
        if self.flips_x {
            value = swap_bits(value, 1, 3);
            value = swap_bits(value, 0, 4);
            value = swap_bits(value, 7, 5);
        }
        value
    }
}

/// Flips `low` and `high` with `flip`, keeping `low` the smaller.
fn flip_range(low: &mut i16, high: &mut i16, flip: impl Fn(i16) -> i16) {
    *low = flip(*low);
    *high = flip(*high);
    if *low > *high {
        std::mem::swap(low, high);
    }
}

impl Game {
    /// The level script's coder, made on first use.
    /// C: sp_lev.c:create_des_coder()
    /// C: sp_lev.c:sp_level_coder_init()
    pub fn des_coder(&mut self) -> &mut LevelScriptState {
        if self.level_generation.level_script.is_none() {
            self.level_generation.current_room = None;
            self.level_generation.filling_containers.clear();
            self.level_generation.inventory_carrying_monster = None;
            self.level.is_maze = false;
            self.level.temperature = i8::from(self.topology.in_hell(self.hero.level));
            self.level.random_monster_generation = true;
            self.level.death_drops = true;
            self.level_generation.reset_map_origin_and_size();
            self.level_generation.level_script = Some(LevelScriptState {
                premapped: false,
                solidify: false,
                check_inaccessibles: false,
                allow_flips: 3,
                level_is_joined: false,
                iced_pools: false,
                init_present: false,
                script_set_locations: vec![false; COLNO * ROWNO],
                stair_locations: false,
            });
        }
        self.level_generation
            .level_script
            .as_mut()
            .expect("the branch above made it if it was missing")
    }

    /// Loads and runs level file `name` and finishes its level. C reports
    /// a file that fails to load and makes a maze instead; the port's
    /// errors name what is not ported.
    /// C: sp_lev.c:load_special()
    /// C: nhlua.c:load_lua()
    pub(crate) fn load_special(
        &mut self,
        data_dir: &Path,
        name: &str,
    ) -> Result<(), LevelGenerationError> {
        self.des_coder();
        {
            let mut engine = LuaEngine::new(self)?;
            engine.load_nethack_library(data_dir)?;
            engine.load_file(&data_dir.join(name))?;
        }
        self.level.link_doors_rooms();
        self.remove_boundary_symbols();
        if self.des_coder().check_inaccessibles {
            self.ensure_way_out();
        }
        self.map_cleanup();
        if !self.level.corridor_maze {
            self.level.wallify(1, 0, COLNO as i16 - 1, ROWNO as i16 - 1);
        }
        let flips = self.des_coder().allow_flips;
        self.flip_level_randomly(flips, false);
        self.level.count_level_features();
        if self.des_coder().solidify {
            self.solidify_map();
        }
        self.fixup_special()?;
        if self.des_coder().premapped {
            self.premap_detect();
        }
        self.level_generation.level_script = None;
        Ok(())
    }

    /// Completes the level that a script has replaced while the hero is on it.
    /// C: sp_lev.c:lspo_finalize_level()
    pub(crate) fn finish_scripted_level(&mut self) -> Result<(), LevelGenerationError> {
        self.level.link_doors_rooms();
        self.remove_boundary_symbols();
        self.map_cleanup();
        if !self.level.corridor_maze {
            self.level.wallify(1, 0, COLNO as i16 - 1, ROWNO as i16 - 1);
        }
        self.level.count_level_features();
        self.fixup_special()?;
        self.level_finalize_topology();
        for room in 0..self.level.rooms.len() {
            self.fill_special_room(crate::dungeon::level::RoomHandle::Room(room))
                .expect("every kind of room is ported");
        }
        Ok(())
    }

    /// Fills the level with `filling`, lit or not.
    /// C: sp_lev.c:lvlfill_solid()
    pub(crate) fn fill_solid(&mut self, filling: i8, lit: i8) {
        for x in 2..=self.level_generation.maze_max_x {
            for y in 0..=self.level_generation.maze_max_y {
                if !self.set_terrain_and_lit_if_allowed(x, y, filling, lit) {
                    continue;
                }
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("x and y stay inside the maze bounds, on the map");
                cell.door_flags = 0;
                cell.horizontal = false;
                cell.room_no = 0;
                cell.edge = false;
            }
        }
    }

    /// A swamp: a "relaxed blockwise maze" of `foreground` in `background`.
    /// C: sp_lev.c:lvlfill_swamp()
    pub(crate) fn fill_swamp(&mut self, foreground: i8, background: i8, lit: i8) {
        self.fill_solid(background, lit);
        let terrain = |game: &Game, x: i16, y: i16| {
            game.level
                .cell(Coord { x, y })
                .expect("the swamp's loops stay inside the maze bounds, on the map")
                .terrain as i8
        };
        let mut x = 2;
        while x <= self.level_generation.maze_max_x.min(COLNO as i16 - 2) {
            let mut y = 0;
            while y <= self.level_generation.maze_max_y.min(ROWNO as i16 - 2) {
                self.set_terrain_and_lit_if_allowed(x, y, foreground, lit);
                let c = [(x + 1, y), (x, y + 1), (x + 1, y + 1)]
                    .iter()
                    .filter(|&&(cell_x, cell_y)| terrain(self, cell_x, cell_y) == background)
                    .count();
                if c == 3 {
                    match self.rng.below(3) {
                        0 => self.set_terrain_and_lit_if_allowed(x + 1, y, foreground, lit),
                        1 => self.set_terrain_and_lit_if_allowed(x, y + 1, foreground, lit),
                        _ => self.set_terrain_and_lit_if_allowed(x + 1, y + 1, foreground, lit),
                    };
                }
                y += 2;
            }
            x += 2;
        }
    }

    /// A random odd spot in the maze the script did not set, suiting
    /// `humidity`.
    /// C: sp_lev.c:maze1xy()
    fn random_maze_spot(&mut self, humidity: i32) -> Coord {
        let mut tries = 2000;
        loop {
            let x = self
                .rng
                .range(i32::from(self.level_generation.maze_max_x) - 3, 3)
                as i16;
            let y = self
                .rng
                .range(i32::from(self.level_generation.maze_max_y) - 3, 3)
                as i16;
            tries -= 1;
            if tries < 0 {
                return Coord { x, y };
            }
            let marked = self.des_coder().script_set_locations[cell_index(x, y)];
            if x % 2 != 0
                && y % 2 != 0
                && !marked
                && crate::lua::des::is_ok_location(self, x, y, humidity)
            {
                return Coord { x, y };
            }
        }
    }

    /// Objects, boulders, monsters, gold and traps for the part of a maze
    /// the script left empty.
    /// C: sp_lev.c:fill_empty_maze()
    pub(crate) fn fill_empty_maze(&mut self) {
        use nethack_data::tables::ids::{BOULDER, GEM_CLASS, NO_MM_FLAGS, PM_MINOTAUR};
        const DRY: i32 = 0x01;
        let mut map_count = (i32::from(self.level_generation.maze_max_x) - 2)
            * (i32::from(self.level_generation.maze_max_y) - 2);
        let map_count_max = map_count / 2;
        for x in 2..self.level_generation.maze_max_x {
            for y in 0..self.level_generation.maze_max_y {
                if self.des_coder().script_set_locations[cell_index(x, y)] {
                    map_count -= 1;
                }
            }
        }
        if map_count <= map_count_max / 10 {
            return;
        }
        let map_fraction = (i64::from(map_count) * 100 / i64::from(map_count_max)) as i32;
        for _ in 0..self.rng.roll(20 * map_fraction / 100) {
            let spot = self.random_maze_spot(DRY);
            let class = if self.rng.below(2) != 0 {
                GEM_CLASS
            } else {
                crate::object::creation::RANDOM_CLASS
            };
            self.make_random_object_at(class, spot.x, spot.y, true);
        }
        for _ in 0..self.rng.roll(12 * map_fraction / 100) {
            let spot = self.random_maze_spot(DRY);
            if let Some(t) = self.level.trap_at(spot) {
                let trap_type = i32::from(self.level.traps[t].kind);
                if crate::dungeon::trap::is_pit(trap_type)
                    || crate::dungeon::trap::is_hole(trap_type)
                {
                    continue;
                }
            }
            self.make_object_at(BOULDER, spot.x, spot.y, true, false);
        }
        for _ in 0..self.rng.below(2) {
            let spot = self.random_maze_spot(DRY);
            self.make_monster(Some(PM_MINOTAUR), spot, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.roll(12 * map_fraction / 100) {
            let spot = self.random_maze_spot(DRY);
            self.make_monster(None, spot, NO_MM_FLAGS);
        }
        for _ in 0..self.rng.below(15 * map_fraction / 100) {
            let spot = self.random_maze_spot(DRY);
            self.make_gold(0, spot.x, spot.y);
        }
        for _ in 0..self.rng.below(15 * map_fraction / 100) {
            let spot = self.random_maze_spot(DRY);
            let mut tried_trap = self.random_trap_type();
            if self
                .level
                .object_kind_at(&self.objects, BOULDER, spot.x, spot.y)
            {
                while crate::dungeon::trap::is_pit(tried_trap)
                    || crate::dungeon::trap::is_hole(tried_trap)
                {
                    tried_trap = self.random_trap_type();
                }
            }
            self.make_trap(spot, tried_trap);
        }
    }

    /// Turns the invisible boundaries (cross walls) the script set into
    /// floor.
    /// C: sp_lev.c:remove_boundary_syms()
    fn remove_boundary_symbols(&mut self) {
        let has_bounds = (0..COLNO as i16 - 1).any(|x| {
            (0..ROWNO as i16 - 1).any(|y| {
                self.level
                    .cell(Coord { x, y })
                    .expect("x and y run over the map's columns and rows")
                    .terrain
                    == Terrain::CrossWall
            })
        });
        if !has_bounds {
            return;
        }
        for x in 0..self.level_generation.maze_max_x {
            for y in 0..self.level_generation.maze_max_y {
                let marked = self.des_coder().script_set_locations[cell_index(x, y)];
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("x and y stay inside the maze bounds, on the map");
                if cell.terrain == Terrain::CrossWall && marked {
                    cell.terrain = Terrain::Room;
                }
            }
        }
    }

    /// Removes boulders, traps and engravings from water and lava.
    /// C: sp_lev.c:map_cleanup()
    fn map_cleanup(&mut self) {
        use nethack_data::tables::ids::{BOULDER, MAGIC_PORTAL, VIBRATING_SQUARE};
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let t = self
                    .level
                    .cell(Coord { x, y })
                    .expect("x and y run over the map's columns and rows")
                    .terrain;
                // C IS_LAVA() and IS_POOL()
                if !matches!(
                    t,
                    Terrain::LavaPool
                        | Terrain::LavaWall
                        | Terrain::Pool
                        | Terrain::Moat
                        | Terrain::Water
                        | Terrain::DrawbridgeUp
                ) {
                    continue;
                }
                while let Some(object) = self
                    .objects
                    .next_here_chain(self.level.objects_at[cell_index(x, y)])
                    .into_iter()
                    .find(|&o| self.objects.get(o).kind == BOULDER)
                {
                    self.extract_object(object);
                    self.free_object_tree(object);
                }
                if let Some(t) = self.level.trap_at(Coord { x, y }) {
                    // C undestroyable_trap()
                    let trap_type = i32::from(self.level.traps[t].kind);
                    if trap_type != MAGIC_PORTAL && trap_type != VIBRATING_SQUARE {
                        self.level.traps.remove(t);
                    }
                }
                if self.level.engraving_at(x, y).is_some() {
                    self.level.delete_engraving_at(x, y);
                }
            }
        }
    }

    /// Maps the level for the hero, as on Sokoban levels.
    /// C: detect.c:premap_detect()
    /// C: detect.c:skip_premap_detect()
    fn premap_detect(&mut self) {
        use crate::dungeon::level::{W_NONDIGGABLE, W_NONPASSWALL};
        use nethack_data::tables::ids::BOULDER;
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows");
                if cell.terrain == Terrain::Stone
                    && cell.door_flags & (W_NONDIGGABLE | W_NONPASSWALL) != 0
                {
                    continue;
                }
                if cell.terrain == Terrain::SecretDoor {
                    cell.door_flags = 0;
                }
                let here = Coord { x, y };
                self.level
                    .set_seen_angles(here, crate::display::vision::SVALL);
                self.level.set_was_lit(here, true);
                self.map_background(x, y, true);
                if let Some(boulder) =
                    self.level
                        .first_object_of_kind_at(&self.objects, BOULDER, x, y)
                {
                    self.map_object(boulder, true);
                }
            }
        }
        for trap in 0..self.level.traps.len() {
            self.level.traps[trap].seen = true;
            self.map_trap(trap, true);
        }
    }

    /// Makes the walls the script did not set undiggable and impassable.
    /// C: sp_lev.c:solidify_map()
    fn solidify_map(&mut self) {
        use crate::dungeon::level::{W_NONDIGGABLE, W_NONPASSWALL};
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let marked = self.des_coder().script_set_locations[cell_index(x, y)];
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows");
                if cell.terrain <= Terrain::DrawbridgeWall && !marked {
                    cell.door_flags |= W_NONDIGGABLE | W_NONPASSWALL;
                }
            }
        }
    }

    /// Flips the level top to bottom and left to right at random, as far
    /// as `flips` allows; `in_play`, with the hero on it.
    /// C: sp_lev.c:flip_level_rnd()
    pub(crate) fn flip_level_randomly(&mut self, flips: i32, in_play: bool) {
        let mut c = 0;
        if flips & 1 != 0 && self.rng.below(2) != 0 {
            c |= 1;
        }
        if flips & 2 != 0 && self.rng.below(2) != 0 {
            c |= 2;
        }
        if c != 0 {
            self.flip_level(c, in_play);
        }
    }

    /// Transposes the level top to bottom (`flips` bit 1) and left to right
    /// (bit 2) within its extent, as when a new special level is made, or with
    /// all that the hero and others know of a level `in_play`.
    /// C: sp_lev.c:flip_level()
    pub(crate) fn flip_level(&mut self, flips: i32, in_play: bool) {
        if flips & 3 == 0 {
            return;
        }
        let (min_x, min_y, max_x, max_y) = self.level.extents();
        let (min_x, min_y) = (min_x.max(1), min_y.max(0));
        let (max_x, max_y) = (max_x.min(COLNO as i16 - 1), max_y.min(ROWNO as i16 - 1));
        let (flips_y, flips_x) = (flips & 1 != 0, flips & 2 != 0);
        let flip = LevelFlip {
            flips_y,
            flips_x,
            min_x,
            min_y,
            max_x,
            max_y,
        };
        let ball_lifted = self.lift_ball_across_flip_edge(&flip, in_play);
        self.flip_stairs_and_traps(&flip);
        self.flip_objects(&flip);
        self.flip_monsters(&flip, in_play);
        self.flip_engravings_and_regions(&flip);
        self.flip_rooms_and_doors(&flip);
        self.flip_map(&flip, in_play);
        self.flip_timers_and_exclusion_zones(&flip);
        if in_play {
            let hero = self.hero.position;
            if flip.in_area(hero.x, hero.y) {
                flip.flip_coord(&mut self.hero.position);
                self.hero.previous_position = self.hero.position;
            }
            if ball_lifted {
                self.place_ball_and_chain();
            }
            flip.flip_coord(&mut self.options.instance_flags.travel_destination);
            flip.flip_coord(&mut self.context.action.digging.position);
        }
        self.level
            .fix_wall_spines(1, 0, COLNO as i16 - 1, ROWNO as i16 - 1);
        if in_play {
            self.level.set_wall_state();
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    self.flip_remembered_look(x, y, flips);
                }
            }
            self.vision_reset();
        } // Else vision is reset on arrival.
    }

    /// Someone punished stays attached, if need be by moving the ball: lifts
    /// the ball and chain of a level `in_play` when the flip would part them
    /// from the hero; true if it did.
    /// C: sp_lev.c:flip_level()
    fn lift_ball_across_flip_edge(&mut self, flip: &LevelFlip, in_play: bool) -> bool {
        let mut ball_lifted = false;
        if in_play
            && let (Some(ball), Some(chain)) =
                (self.hero_extras.worn.ball, self.hero_extras.worn.chain)
            && self.objects.get(ball).location != crate::object::OBJ_FREE
        {
            let hero = self.hero.position;
            let o = self.objects.get_mut(ball);
            if o.location == crate::object::OBJ_INVENT {
                o.position = Coord {
                    x: hero.x,
                    y: hero.y,
                };
            }
            let ball_inside = flip.in_area(o.position.x, o.position.y);
            let o = self.objects.get(chain);
            if ball_inside != flip.in_area(o.position.x, o.position.y)
                || ball_inside != flip.in_area(hero.x, hero.y)
            {
                self.lift_ball_and_chain();
                ball_lifted = true;
            }
        }
        ball_lifted
    }

    /// Flips the stairs and ladders, and the traps with where a rolling
    /// boulder starts and which way conjoined pits join.
    /// C: sp_lev.c:flip_level()
    fn flip_stairs_and_traps(&mut self, flip: &LevelFlip) {
        // Stairs and ladders.
        for stairway in &mut self.level.stairs {
            if flip.flips_y {
                stairway.position.y = flip.flip_y(stairway.position.y);
            }
            if flip.flips_x {
                stairway.position.x = flip.flip_x(stairway.position.x);
            }
        }
        // Traps.
        for t in &mut self.level.traps {
            if !flip.in_area(t.position.x, t.position.y) {
                continue;
            }
            let rolling = i32::from(t.kind) == nethack_data::tables::ids::ROLLING_BOULDER_TRAP;
            let conjoined_pit =
                crate::dungeon::trap::is_pit(i32::from(t.kind)) && t.launch_info[0] != 0;
            let mut launch2 = Coord {
                x: i16::from_le_bytes([t.launch_info[0], t.launch_info[1]]),
                y: i16::from_le_bytes([t.launch_info[2], t.launch_info[3]]),
            };
            for (on, vertical) in [(flip.flips_y, true), (flip.flips_x, false)] {
                if !on {
                    continue;
                }
                if vertical {
                    t.position.y = flip.flip_y(t.position.y);
                } else {
                    t.position.x = flip.flip_x(t.position.x);
                }
                if rolling {
                    if vertical {
                        t.launch.y = flip.flip_y(t.launch.y);
                        launch2.y = flip.flip_y(launch2.y);
                    } else {
                        t.launch.x = flip.flip_x(t.launch.x);
                        launch2.x = flip.flip_x(launch2.x);
                    }
                    t.launch_info[..2].copy_from_slice(&launch2.x.to_le_bytes());
                    t.launch_info[2..].copy_from_slice(&launch2.y.to_le_bytes());
                } else if conjoined_pit {
                    // C flips the bits for both directions each time.
                    t.launch_info[0] =
                        flip.flip_encoded_dir_bits(i32::from(t.launch_info[0])) as u8;
                }
            }
        }
    }

    /// Flips the objects on the floor, the buried ones, and those the level
    /// script placed.
    /// C: sp_lev.c:flip_level()
    fn flip_objects(&mut self, flip: &LevelFlip) {
        // Objects on the floor and buried.
        for list in [self.level.floor_objects, self.level.buried_objects] {
            for o in self.objects.object_chain(list) {
                let o = self.objects.get_mut(o);
                if !flip.in_area(o.position.x, o.position.y) {
                    continue;
                }
                if flip.flips_y {
                    o.position.y = flip.flip_y(o.position.y);
                }
                if flip.flips_x {
                    o.position.x = flip.flip_x(o.position.x);
                }
            }
        }
        for o in &mut self.level.objects {
            if flip.in_area(o.position.x, o.position.y) {
                if flip.flips_y {
                    o.position.y = flip.flip_y(o.position.y);
                }
                if flip.flips_x {
                    o.position.x = flip.flip_x(o.position.x);
                }
            }
        }
    }

    /// Flips the monsters with their goals, the places priests, shopkeepers
    /// and guards remember, and long worms' tails; on a level `in_play`, also
    /// what those away from it remember of it.
    /// C: sp_lev.c:flip_level()
    /// C: worm.c:flip_worm_segs_vertical()
    /// C: worm.c:flip_worm_segs_horizontal()
    fn flip_monsters(&mut self, flip: &LevelFlip, in_play: bool) {
        let flip_coord = |c: &mut Coord| flip.flip_coord(c);
        // Monsters.
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get_mut(id);
            if in_play && m.is_guard {
                m.flip_guard_memory(&flip_coord);
            }
            if m.is_guard && m.position.x == 0 {
                continue;
            }
            // The occasional earth elemental outside the area stays.
            if !flip.in_area(m.position.x, m.position.y) {
                continue;
            }
            if flip.flips_y {
                m.position.y = flip.flip_y(m.position.y);
            }
            if flip.flips_x {
                m.position.x = flip.flip_x(m.position.x);
            }
            flip_coord(&mut m.goal);
            let worm_number = m.worm_number as usize;
            let (is_priest, is_shopkeeper) = (m.is_priest, m.is_shopkeeper);
            if let Some(x) = m.extensions.as_mut() {
                if is_priest {
                    if let Some(priest_info) = x.priest.as_mut() {
                        flip_coord(&mut priest_info.shrine_position);
                    }
                } else if is_shopkeeper && let Some(shopkeeper_info) = x.shopkeeper.as_mut() {
                    flip_coord(&mut shopkeeper_info.usual_position);
                    flip_coord(&mut shopkeeper_info.door);
                }
            }
            // A priest or shopkeeper polymorphed into a long worm has segments.
            if worm_number != 0
                && let Some(segs) = self.level.worms.segments[worm_number].as_mut()
            {
                for segment in segs {
                    if flip.flips_y {
                        segment.y = flip.max_y - segment.y + flip.min_y;
                    }
                    if flip.flips_x {
                        segment.x = flip.max_x - segment.x + flip.min_x;
                    }
                }
            }
        }
        if in_play {
            // Those who belong here, but are away.
            let here = self.hero.level;
            for id in self
                .monsters
                .monster_chain(self.off_level_lists.migrating_monsters)
            {
                let m = self.monsters.get_mut(id);
                let (guard, priest, shopkeeper) = (m.is_guard, m.is_priest, m.is_shopkeeper);
                let Some(x) = m.extensions.as_mut() else {
                    continue;
                };
                if guard && x.guard.as_ref().is_some_and(|g| g.level == here) {
                    m.flip_guard_memory(&flip_coord);
                } else if let Some(info) = x.priest.as_mut()
                    && priest
                    && info.shrine_level == here
                {
                    flip_coord(&mut info.shrine_position);
                } else if let Some(info) = x.shopkeeper.as_mut()
                    && shopkeeper
                    && info.shop_level == here
                {
                    flip_coord(&mut info.usual_position);
                    flip_coord(&mut info.door);
                }
            }
        }
    }

    /// Flips the engravings, the level (teleport) regions and the regions
    /// such as gas clouds.
    /// C: sp_lev.c:flip_level()
    fn flip_engravings_and_regions(&mut self, flip: &LevelFlip) {
        // Engravings.
        for e in &mut self.level.engravings {
            if flip.flips_y {
                e.position.y = flip.flip_y(e.position.y);
            }
            if flip.flips_x {
                e.position.x = flip.flip_x(e.position.x);
            }
        }
        // Level (teleport) regions.
        for r in &mut self.level_generation.level_regions {
            for area in [&mut r.area, &mut r.excluded_area] {
                let [x1, y1, x2, y2] = area;
                if flip.flips_y {
                    flip.flip_y_range(y1, y2);
                }
                if flip.flips_x {
                    flip.flip_x_range(x1, x2);
                }
            }
        }
        // Regions (gas clouds and the like).
        for region in &mut self.level.regions {
            for rect in std::iter::once(&mut region.bounding_box).chain(region.rects.iter_mut()) {
                if flip.flips_y {
                    let (a, b) = (flip.flip_y(rect.low_y), flip.flip_y(rect.high_y));
                    (rect.low_y, rect.high_y) = (a.min(b), a.max(b));
                }
                if flip.flips_x {
                    let (a, b) = (flip.flip_x(rect.low_x), flip.flip_x(rect.high_x));
                    (rect.low_x, rect.high_x) = (a.min(b), a.max(b));
                }
            }
        }
    }

    /// Flips the rooms, their subrooms, and the doors.
    /// C: sp_lev.c:flip_level()
    fn flip_rooms_and_doors(&mut self, flip: &LevelFlip) {
        // Rooms and their subrooms, but not the subrooms of those: UB-082
        // (docs/upstream-bugs.md), bug-compatible with C.
        let flip_room = |room: &mut crate::dungeon::level::Room| {
            if flip.flips_y {
                flip.flip_y_range(&mut room.low_y, &mut room.high_y);
            }
            if flip.flips_x {
                flip.flip_x_range(&mut room.low_x, &mut room.high_x);
            }
        };
        for room in &mut self.level.rooms {
            flip_room(room);
            for &subroom in &room.subrooms {
                flip_room(&mut self.level.subrooms[subroom]);
            }
        }
        // Doors.
        for d in &mut self.level.doors {
            flip.flip_coord(d);
        }
    }

    /// Flips the map, with what is on each spot and, on a level `in_play`,
    /// what the hero remembers of it; drawbridges turn to face the same way.
    /// C: sp_lev.c:flip_level()
    /// C: sp_lev.c:flip_dbridge_horizontal()
    /// C: sp_lev.c:flip_dbridge_vertical()
    fn flip_map(&mut self, flip: &LevelFlip, in_play: bool) {
        let flip_drawbridge = |cell: &mut crate::dungeon::level::Cell, vertical: bool| {
            use crate::dungeon::drawbridge::{DB_DIR, DB_EAST, DB_NORTH, DB_SOUTH, DB_WEST};
            if !matches!(
                cell.terrain,
                Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
            ) {
                return;
            }
            let (a, b) = if vertical {
                (DB_NORTH, DB_SOUTH)
            } else {
                (DB_WEST, DB_EAST)
            };
            let direction = cell.door_flags & DB_DIR;
            if direction == a {
                cell.door_flags = (cell.door_flags & !a) | b;
            } else if direction == b {
                cell.door_flags = (cell.door_flags & !b) | a;
            }
        };
        let swap = |level: &mut crate::dungeon::level::Level,
                    (x, y): (i16, i16),
                    (new_x, new_y): (i16, i16),
                    vertical: bool| {
            let (i, j) = (cell_index(x, y), cell_index(new_x, new_y));
            flip_drawbridge(&mut level.cells[i], vertical);
            flip_drawbridge(&mut level.cells[j], vertical);
            level.cells.swap(i, j);
            if in_play {
                // C keeps where the hero saw what terrain apart.
                level.memory.swap(i, j);
                let seen = level.memory[i].last_seen_terrain;
                level.memory[i].last_seen_terrain = level.memory[j].last_seen_terrain;
                level.memory[j].last_seen_terrain = seen;
            }
            level.objects_at.swap(i, j);
            level.monster_at.swap(i, j);
        };
        let LevelFlip {
            min_x,
            min_y,
            max_x,
            max_y,
            ..
        } = *flip;
        if flip.flips_y {
            for x in min_x..=max_x {
                for y in min_y..min_y + (max_y - min_y + 1) / 2 {
                    swap(&mut self.level, (x, y), (x, flip.flip_y(y)), true);
                }
            }
        }
        if flip.flips_x {
            for x in min_x..min_x + (max_x - min_x + 1) / 2 {
                for y in min_y..=max_y {
                    swap(&mut self.level, (x, y), (flip.flip_x(x), y), false);
                }
            }
        }
    }

    /// Flips where ice melts away and the exclusion zones.
    /// C: sp_lev.c:flip_level()
    fn flip_timers_and_exclusion_zones(&mut self, flip: &LevelFlip) {
        // Timed effects.
        for t in &mut self.level_extras.timers {
            if t.function_index == crate::timer::MELT_ICE_AWAY
                && let crate::timer::TimerArg::Location(c) = &mut t.argument
            {
                if flip.flips_y {
                    c.y = flip.flip_y(c.y);
                }
                if flip.flips_x {
                    c.x = flip.flip_x(c.x);
                }
            }
        }
        // Exclusion zones.
        for zone in &mut self.level.exclusion_zones {
            if flip.flips_y {
                flip.flip_y_range(&mut zone.low_y, &mut zone.high_y);
            }
            if flip.flips_x {
                flip.flip_x_range(&mut zone.low_x, &mut zone.high_x);
            }
        }
    }

    /// The hero remembers what they saw at (`x`, `y`) from the other side, and
    /// a wall as it looks now.
    /// C: sp_lev.c:flip_visuals()
    fn flip_remembered_look(&mut self, x: i16, y: i16, flips: i32) {
        use nethack_data::support::util::swap_bits;
        let at = Coord { x, y };
        let mut seen = i32::from(self.level.seen_angles_at(at));
        if seen == 0 {
            return;
        }
        if seen != i32::from(crate::display::vision::SVALL) {
            if flips & 1 != 0 {
                seen = swap_bits(seen, 2, 4);
                seen = swap_bits(seen, 1, 5);
                seen = swap_bits(seen, 0, 6);
            }
            if flips & 2 != 0 {
                seen = swap_bits(seen, 2, 0);
                seen = swap_bits(seen, 3, 7);
                seen = swap_bits(seen, 4, 6);
            }
            self.level.set_seen_angles(at, seen as u8);
        }
        let terrain = self.level.terrain_at(x, y);
        if (terrain.is_wall() || terrain == Terrain::SecretDoor)
            && crate::display::glyph_is_map_symbol(self.level.memory[cell_index(x, y)].glyph)
        {
            self.level.memory[cell_index(x, y)].glyph = self.back_to_glyph(x, y);
        }
    }

    /// Puts what a level region of type `kind` holds somewhere in `area`
    /// but not in `excluded`; an `area` starting at x 0 means the whole level.
    /// C: mkmaze.c:place_lregion()
    pub(crate) fn place_level_region(
        &mut self,
        area: [i16; 4],
        excluded: [i16; 4],
        region_type: LevelRegionKind,
        level: Option<crate::dungeon::LevelAddress>,
    ) -> Result<(), LevelGenerationError> {
        let [mut low_x, mut low_y, mut high_x, mut high_y] = area;
        if low_x == 0 {
            // Let place_branch() keep branches out of corridors.
            if region_type == LEVEL_REGION_BRANCH && !self.level.rooms.is_empty() {
                let branch = self.topology.is_branch_level(self.hero.level);
                self.place_branch(branch, 0, 0);
                return Ok(());
            }
            (low_x, high_x, low_y, high_y) = (1, COLNO as i16 - 1, 0, ROWNO as i16 - 1);
        }
        low_x = low_x.max(1);
        high_x = high_x.min(COLNO as i16 - 1);
        low_y = low_y.max(0);
        high_y = high_y.min(ROWNO as i16 - 1);
        let one_shot = low_x == high_x && low_y == high_y;
        for _ in 0..200 {
            let x = self
                .rng
                .range(i32::from(high_x - low_x) + 1, i32::from(low_x)) as i16;
            let y = self
                .rng
                .range(i32::from(high_y - low_y) + 1, i32::from(low_y)) as i16;
            if self.put_level_region_here(x, y, excluded, region_type, one_shot, level)? {
                return Ok(());
            }
        }
        for x in low_x..=high_x {
            for y in low_y..=high_y {
                if self.put_level_region_here(x, y, excluded, region_type, true, level)? {
                    return Ok(());
                }
            }
        }
        // C reports the failure with impossible().
        Ok(())
    }

    /// C: mkmaze.c:put_lregion_here()
    fn put_level_region_here(
        &mut self,
        x: i16,
        y: i16,
        excluded: [i16; 4],
        region_type: LevelRegionKind,
        one_shot: bool,
        level: Option<crate::dungeon::LevelAddress>,
    ) -> Result<bool, LevelGenerationError> {
        if self.level.bad_location(Coord { x, y }, excluded)
            || self.level.is_exclusion_zone(region_type, x, y)
        {
            if !one_shot {
                return Ok(false);
            }
            // Make do with the only spot; a misplaced trap goes.
            if let Some(t) = self.level.trap_at(Coord { x, y }) {
                let trap_type = i32::from(self.level.traps[t].kind);
                if trap_type != nethack_data::tables::ids::MAGIC_PORTAL
                    && trap_type != nethack_data::tables::ids::VIBRATING_SQUARE
                {
                    if let Some(m) = self.level.monster_at[cell_index(x, y)] {
                        self.monsters.get_mut(m).trapped = false;
                    }
                    self.level.traps.remove(t);
                }
            }
            if self.level.bad_location(Coord { x, y }, excluded)
                || self.level.is_exclusion_zone(region_type, x, y)
            {
                return Ok(false);
            }
        }
        match region_type {
            LEVEL_REGION_TELEPORT | LEVEL_REGION_UP_TELEPORT | LEVEL_REGION_DOWN_TELEPORT => {
                if let Some(monster) = self.level.monster_at_position(x, y) {
                    // Move the monster if no choice, or just try again.
                    if !one_shot {
                        return Ok(false);
                    }
                    self.relocate_monster(monster);
                }
                self.hero_on_new_position(x, y);
            }
            LEVEL_REGION_PORTAL => self.make_portal(
                Coord { x, y },
                level.expect("fixup_special() gives a portal's region its level"),
            ),
            LEVEL_REGION_DOWN_STAIRS | LEVEL_REGION_UP_STAIRS => {
                self.place_stairs(Coord { x, y }, region_type == LEVEL_REGION_UP_STAIRS, false)
            }
            LEVEL_REGION_BRANCH => {
                let branch = self.topology.is_branch_level(self.hero.level);
                self.place_branch(branch, x, y);
            }
            _ => {}
        }
        Ok(true)
    }

    /// Makes statue `otmp` on Medusa's level a petrified monster: of a type
    /// that would turn to stone, holding that monster's inventory.
    /// C: sp_lev.c:create_object(), the Medusa level case.
    pub(crate) fn medusa_statue(&mut self, object: crate::game::ObjectId) {
        use nethack_data::tables::ids::{MM_NOCOUNTBIRTH, MM_NOMSG, STONE_RES};
        let mut was = None;
        let mut old_species = self.objects.get(object).corpse_species;
        // Bounded in case makemon always fails.
        for i in 0..1000 {
            if i > 0 {
                old_species = self.random_monster_species();
            }
            // makemon without rndmonst() might make a group.
            if let Some(w) = self.make_monster(
                Some(Species(old_species as i16)),
                Coord { x: 0, y: 0 },
                MM_NOCOUNTBIRTH | MM_NOMSG,
            ) {
                if !self.resists_element(w, STONE_RES)
                    && !self.catalog.poly_when_stoned_now(old_species)
                {
                    self.catalog
                        .propagate(Species(old_species as i16), true, false);
                    was = Some(w);
                    break;
                }
                self.remove_monster(w);
            }
        }
        if let Some(w) = was {
            self.set_corpse_species(object, old_species);
            while let Some(item) = self.monsters.get(w).inventory {
                self.objects.get_mut(item).worn_mask = WornSlots::empty();
                self.extract_object(item);
                self.add_to_container(object, item);
            }
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
            self.remove_monster(w);
        }
    }

    /// More statues in Medusa's first room, none of a type that resists
    /// petrification.
    /// C: mkmaze.c:fixup_special(), the Medusa level case.
    fn fixup_medusa_statues(&mut self) {
        use nethack_data::tables::ids::{MR_STONE, STATUE};
        // somex(croom), somey(croom) as arguments of one call. Upstream
        // bug UB-022: bug-compatible with C, which draws them in the lane's
        // argument order.
        let random_position = |game: &mut Game| {
            let r = crate::dungeon::level::RoomHandle::Room(0);
            if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                let y = game.level.random_y(r, &mut game.rng);
                (game.level.random_x(r, &mut game.rng), y)
            } else {
                let x = game.level.random_x(r, &mut game.rng);
                (x, game.level.random_y(r, &mut game.rng))
            }
        };
        let resists = |game: &Game, species: i32| {
            game.catalog.monster_types[species as usize].resists & MR_STONE != 0
        };
        for _ in 0..self.rng.roll(4) {
            // Separate statements in C, so always x first.
            let r = crate::dungeon::level::RoomHandle::Room(0);
            let x = self.level.random_x(r, &mut self.rng);
            let y = self.level.random_y(r, &mut self.rng);
            if self.good_position(x, y, None, NO_MM_FLAGS) {
                let object = self.make_topten_object(STATUE, x, y);
                let mut more_tries = 0;
                loop {
                    more_tries += 1;
                    let statue_species = self.objects.get(object).corpse_species;
                    if !(more_tries < 100
                        && (self.catalog.poly_when_stoned_now(statue_species)
                            || resists(self, statue_species)))
                    {
                        break;
                    }
                    let n = self.random_monster_species();
                    self.set_corpse_species(object, n);
                }
            }
        }
        let object = if self.rng.below(2) != 0 {
            let (x, y) = random_position(self);
            self.make_topten_object(STATUE, x, y)
        } else {
            // Medusa's statues don't contain books.
            let (x, y) = random_position(self);
            self.make_corpse_or_statue(STATUE, None, x, y, nethack_data::tables::ids::CORPSTAT_NONE)
        };
        let mut tries = 0;
        loop {
            tries += 1;
            let statue_species = self.objects.get(object).corpse_species;
            if !(tries < 100
                && (resists(self, statue_species)
                    || self.catalog.poly_when_stoned_now(statue_species)))
            {
                break;
            }
            let n = self.random_monster_species();
            self.set_corpse_species(object, n);
        }
    }

    /// Makes sure every accessible spot of the level connects to its
    /// stairs or an unremovable way down, adding secret doors, holes or
    /// escape items where it does not.
    /// C: sp_lev.c:ensure_way_out()
    /// C macro: trap.h:undestroyable_trap()
    fn ensure_way_out(&mut self) {
        let mut overlay = Selection::default();
        let hero_level = self.hero.level;
        let stairs: Vec<Coord> = self
            .level
            .stairs
            .iter()
            .filter(|s| s.destination.dungeon == hero_level.dungeon)
            .map(|s| s.position)
            .collect();
        for Coord { x, y } in stairs {
            overlay.flood_fill(self, x, y, true, flood_fill_accessible);
        }
        let traps: Vec<(Coord, i32)> = self
            .level
            .traps
            .iter()
            .map(|t| (t.position, i32::from(t.kind)))
            .collect();
        for (Coord { x, y }, trap_type) in traps {
            let undestroyable = trap_type == MAGIC_PORTAL || trap_type == VIBRATING_SQUARE;
            if (undestroyable || crate::dungeon::trap::is_hole(trap_type)) && !overlay.get(x, y) {
                overlay.flood_fill(self, x, y, true, flood_fill_accessible);
            }
        }
        // One unconnected area at a time, until none is left.
        'again: loop {
            for x in 1..COLNO as i16 {
                for y in 0..ROWNO as i16 {
                    if self.level.terrain_on_map(x, y) >= Terrain::Door && !overlay.get(x, y) {
                        if self.generate_way_out_method(x, y, &overlay) {
                            overlay.flood_fill(self, x, y, true, flood_fill_accessible);
                        }
                        continue 'again;
                    }
                }
            }
            break;
        }
    }

    /// Connects the area around (`new_x`, `new_y`), apart from `overlay`, by a
    /// secret door, a hole or trap door, or an escape item; false if
    /// none could be made.
    /// C: sp_lev.c:generate_way_out_method()
    fn generate_way_out_method(&mut self, new_x: i16, new_y: i16, overlay: &Selection) -> bool {
        use nethack_data::tables::ids::{
            DWARVISH_MATTOCK, PICK_AXE, RIN_TELEPORTATION, SCR_TELEPORTATION, WAN_DIGGING,
            WAN_TELEPORTATION,
        };
        const ESCAPEITEMS: [ObjectTypeId; 6] = [
            PICK_AXE,
            DWARVISH_MATTOCK,
            WAN_DIGGING,
            WAN_TELEPORTATION,
            SCR_TELEPORTATION,
            RIN_TELEPORTATION,
        ];
        let on_map = crate::dungeon::level::is_on_map;
        let mut area = Selection::default();
        area.flood_fill(self, new_x, new_y, true, flood_fill_accessible);
        // The area's points, listed once, then tried in random order.
        let bounds = area.bounds_of();
        let mut points = Vec::new();
        for x in bounds.low_x..=bounds.high_x {
            for y in bounds.low_y..=bounds.high_y {
                if area.get(x, y) {
                    points.push((x, y));
                }
            }
        }
        // Try to make a secret door.
        for left in (1..=points.len()).rev() {
            let (x, y) = way_out_draw(&mut self.rng, &mut points, left);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (wall_x, wall_y) = (x + dx, y + dy);
                let (beyond_x, beyond_y) = (x + 2 * dx, y + 2 * dy);
                if on_map(wall_x, wall_y)
                    && !overlay.get(wall_x, wall_y)
                    && self.level.terrain_on_map(wall_x, wall_y).is_wall()
                    && on_map(beyond_x, beyond_y)
                    && overlay.get(beyond_x, beyond_y)
                    && self.level.terrain_on_map(beyond_x, beyond_y) >= Terrain::Door
                {
                    self.level
                        .cell_mut(Coord {
                            x: wall_x,
                            y: wall_y,
                        })
                        .expect("on_map() was checked for the wall first")
                        .terrain = Terrain::SecretDoor;
                    return true;
                }
            }
        }
        // Try to make a hole or a trap door.
        if self.level.can_fall_through(&self.topology, self.hero.level) {
            for left in (1..=points.len()).rev() {
                let (x, y) = way_out_draw(&mut self.rng, &mut points, left);
                let trap_type = if self.rng.below(2) != 0 {
                    HOLE
                } else {
                    TRAPDOOR
                };
                if self.make_trap(Coord { x, y }, trap_type).is_some() {
                    return true;
                }
            }
        }
        // Make one of the escape items.
        if !points.is_empty() {
            let (x, y) = points[self.rng.below(points.len() as i32) as usize];
            let object_type = ESCAPEITEMS[self.rng.below(ESCAPEITEMS.len() as i32) as usize];
            self.make_object_at(object_type, x, y, true, false);
            return true;
        }
        false
    }

    /// Wallifies Baalzebub's lair, a level-sized beetle whose legs are
    /// walls in solid rock that ordinary wallification would remove.
    /// C: mkmaze.c:baalz_fixup()
    fn baalzebub_fixup(&mut self) {
        use crate::dungeon::level::W_NONDIGGABLE;
        let wall_info = |game: &Game, x: i16, y: i16| {
            game.level
                .cell(Coord { x, y })
                .expect("Baalzebub's lair has its walls inside the map's edges, so the scans stay on it")
                .door_flags
        };
        let (mut in_x1, mut in_y1) = (0, 0);
        // The x range of the part to wallify.
        let y = ROWNO as i16 / 2;
        let mut last_x = 0;
        let mut x = 0;
        while x < COLNO as i16 {
            if wall_info(self, x, y) & W_NONDIGGABLE != 0 {
                if last_x == 0 {
                    in_x1 = x + 1;
                }
                last_x = x;
            }
            x += 1;
        }
        let in_x2 = if last_x > in_x1 { last_x } else { x } - 1;
        // And its y range.
        let x = in_x1;
        let mut lasty = 0;
        let mut y = 0;
        while y < ROWNO as i16 {
            if wall_info(self, x, y) & W_NONDIGGABLE != 0 {
                if lasty == 0 {
                    in_y1 = y + 1;
                }
                lasty = y;
            }
            y += 1;
        }
        let in_y2 = if lasty > in_y1 { lasty } else { y } - 1;
        self.level.kept_walls_area = Some([in_x1, in_y1, in_x2, in_y2]);
        // Two pools mark where fix-ups are needed after wallification.
        let mut first_excluded: Option<Coord> = None;
        let mut second_excluded: Option<Coord> = None;
        for x in in_x1..=in_x2 {
            for y in in_y1..=in_y2 {
                let t = self
                    .level
                    .cell(Coord { x, y })
                    .expect("the lair's bounds were found on the map above")
                    .terrain;
                if t == Terrain::Pool {
                    self.level
                        .cell_mut(Coord { x, y })
                        .expect("the lair's bounds were found on the map above")
                        .terrain = Terrain::HorizontalWall;
                    if first_excluded.is_none() {
                        first_excluded = Some(Coord { x, y });
                    } else {
                        second_excluded = Some(Coord { x, y });
                    }
                } else if t == Terrain::IronBars {
                    // Digging is allowed in front of the eyes.
                    let clear = |game: &mut Game, x: i16, y: i16| {
                        if let Ok(c) = game.level.cell_mut(Coord { x, y }) {
                            c.door_flags &= !W_NONDIGGABLE;
                        }
                    };
                    if crate::dungeon::level::is_on_map(x - 1, y)
                        && wall_info(self, x - 1, y) & W_NONDIGGABLE != 0
                    {
                        clear(self, x - 1, y);
                        if crate::dungeon::level::is_on_map(x - 2, y) {
                            clear(self, x - 2, y);
                        }
                    } else if crate::dungeon::level::is_on_map(x + 1, y)
                        && wall_info(self, x + 1, y) & W_NONDIGGABLE != 0
                    {
                        clear(self, x + 1, y);
                        if crate::dungeon::level::is_on_map(x + 2, y) {
                            clear(self, x + 2, y);
                        }
                    }
                }
            }
        }
        self.level.wallify(
            (in_x1 - 2).max(1),
            (in_y1 - 2).max(0),
            (in_x2 + 2).min(COLNO as i16 - 1),
            (in_y2 + 2).min(ROWNO as i16 - 1),
        );
        // The rearmost legs' first joints get a bogus connection to the
        // room area; separate them again.
        let terrain =
            |game: &Game, x: i16, y: i16| game.level.cell(Coord { x, y }).ok().map(|c| c.terrain);
        if let Some(Coord { x, y }) = first_excluded
            && matches!(
                terrain(self, x, y),
                Some(Terrain::TLeftWall | Terrain::TRightWall)
            )
            && terrain(self, x, y + 1) == Some(Terrain::TUpWall)
        {
            let corner = if terrain(self, x, y) == Some(Terrain::TLeftWall) {
                Terrain::BottomRightCorner
            } else {
                Terrain::BottomLeftCorner
            };
            self.level
                .cell_mut(Coord { x, y })
                .expect("terrain() found a wall there, on the map")
                .terrain = corner;
            self.level
                .cell_mut(Coord { x, y: y + 1 })
                .expect("terrain() found a wall there, on the map")
                .terrain = Terrain::HorizontalWall;
            // Something at the temporary pool.
            if let Some(m) = self.level.monster_at_position(x, y) {
                self.relocate_monster(m);
            }
        }
        if let Some(Coord { x, y }) = second_excluded
            && matches!(
                terrain(self, x, y),
                Some(Terrain::TLeftWall | Terrain::TRightWall)
            )
            && terrain(self, x, y - 1) == Some(Terrain::TDownWall)
        {
            let corner = if terrain(self, x, y) == Some(Terrain::TLeftWall) {
                Terrain::TopRightCorner
            } else {
                Terrain::TopLeftCorner
            };
            self.level
                .cell_mut(Coord { x, y })
                .expect("terrain() found a wall there, on the map")
                .terrain = corner;
            self.level
                .cell_mut(Coord { x, y: y - 1 })
                .expect("terrain() found a wall there, on the map")
                .terrain = Terrain::HorizontalWall;
            // Something at the temporary pool.
            if let Some(m) = self.level.monster_at_position(x, y) {
                self.relocate_monster(m);
            }
        }
        // Reset, so that no other level's wallification skips anything.
        self.level.kept_walls_area = None;
    }

    /// Places the level regions the script asked for and does what some
    /// special levels need beyond their script.
    /// C: mkmaze.c:fixup_special()
    fn fixup_special(&mut self) -> Result<(), LevelGenerationError> {
        let hero_level = self.hero.level;
        if self.topology.is_named(hero_level, "water") || self.topology.is_named(hero_level, "air")
        {
            self.level.hero_memory = false;
            // Set up before the level regions are placed.
            self.setup_water_level();
        }
        let mut added_branch = false;
        for r in std::mem::take(&mut self.level_generation.level_regions) {
            match r.kind {
                LEVEL_REGION_BRANCH => {
                    added_branch = true;
                    self.place_level_region(r.area, r.excluded_area, r.kind, None)?;
                }
                LEVEL_REGION_PORTAL => {
                    let name = r
                        .destination_name
                        .as_deref()
                        .expect("the level scripts name the level of every portal");
                    let level_address = if name.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                        // "Chutes and ladders".
                        crate::dungeon::LevelAddress {
                            level: name.parse().unwrap_or(0),
                            ..hero_level
                        }
                    } else {
                        self.topology
                            .named_levels
                            .get(name)
                            .copied()
                            .expect("a portal's level is one that the dungeon names")
                    };
                    self.place_level_region(r.area, r.excluded_area, r.kind, Some(level_address))?;
                }
                LEVEL_REGION_UP_STAIRS | LEVEL_REGION_DOWN_STAIRS => {
                    self.place_level_region(r.area, r.excluded_area, r.kind, None)?;
                }
                LEVEL_REGION_TELEPORT | LEVEL_REGION_UP_TELEPORT | LEVEL_REGION_DOWN_TELEPORT => {
                    // Saved for goto_level().
                    let area = DestinationArea {
                        low_x: r.area[0],
                        low_y: r.area[1],
                        high_x: r.area[2],
                        high_y: r.area[3],
                        excluded_low_x: r.excluded_area[0],
                        excluded_low_y: r.excluded_area[1],
                        excluded_high_x: r.excluded_area[2],
                        excluded_high_y: r.excluded_area[3],
                    };
                    if r.kind == LEVEL_REGION_TELEPORT || r.kind == LEVEL_REGION_UP_TELEPORT {
                        self.level_extras.up_destination = area;
                    }
                    if r.kind == LEVEL_REGION_TELEPORT || r.kind == LEVEL_REGION_DOWN_TELEPORT {
                        self.level_extras.down_destination = area;
                    }
                }
                _ => {}
            }
        }
        if !added_branch && self.topology.is_branch_level(hero_level).is_some() {
            self.place_level_region([0; 4], [0; 4], LEVEL_REGION_BRANCH, None)?;
        }
        if self.topology.is_named(hero_level, "medusa") {
            self.fixup_medusa_statues();
        } else if self.topology.in_quest(hero_level)
            && self.hero_extras.role.species == nethack_data::tables::ids::PM_CLERIC
        {
            // Fewer undead corpses lured from lower morgues.
            self.level.graveyard = true;
        } else if self.topology.is_named(hero_level, "castle") {
            self.level.graveyard = true;
        } else if self.topology.is_named(hero_level, "baalz") {
            self.baalzebub_fixup();
        } else if hero_level.dungeon == self.topology.special_dungeons.mines
            && self.level_extras.ransacked
        {
            self.stolen_booty();
        }
        if self
            .topology
            .is_special(hero_level)
            .is_some_and(|special| special.flags.town)
        {
            self.level.has_town = true;
        }
        Ok(())
    }
}

/// A random point among the first `left` of `points`, swapped to the
/// last of them, so that calls with `left` counting down to 1 deal every
/// point once.
/// C: sp_lev.c:way_out_draw()
fn way_out_draw(rng: &mut GameRng, points: &mut [(i16, i16)], left: usize) -> (i16, i16) {
    let i = rng.below(left as i32) as usize;
    points.swap(i, left - 1);
    points[left - 1]
}

impl Level {
    /// The grid a maze is carved from: `filling` walls between stone
    /// cells.
    /// C: sp_lev.c:lvlfill_maze_grid()
    pub(crate) fn fill_maze_grid(&mut self, x1: i16, y1: i16, x2: i16, y2: i16, filling: Terrain) {
        for x in x1..=x2 {
            for y in y1..=y2 {
                let terrain = if self.corridor_maze || y < 2 || (x % 2 != 0 && y % 2 != 0) {
                    Terrain::Stone
                } else {
                    filling
                };
                self.cell_mut(Coord { x, y })
                    .expect("callers pass bounds on the map")
                    .terrain = terrain;
            }
        }
    }

    /// Sets the orientation of every door and adds it to the rooms it is
    /// in the walls of.
    /// C: sp_lev.c:link_doors_rooms()
    fn link_doors_rooms(&mut self) {
        for y in 0..ROWNO as i16 {
            for x in 0..COLNO as i16 {
                let t = self
                    .cell(Coord { x, y })
                    .expect("x and y run over the map's columns and rows")
                    .terrain;
                if t != Terrain::Door && t != Terrain::SecretDoor {
                    continue;
                }
                self.set_door_orientation(x, y);
                for i in 0..self.rooms.len() {
                    self.maybe_add_door(Coord { x, y }, crate::dungeon::level::RoomHandle::Room(i));
                    for m in 0..self.rooms[i].subrooms.len() {
                        let needle = self.rooms[i].subrooms[m];
                        self.maybe_add_door(
                            Coord { x, y },
                            crate::dungeon::level::RoomHandle::Subroom(needle),
                        );
                    }
                }
            }
        }
    }

    /// Whether a level region of type `kind` may not go at (`x`, `y`).
    /// C: mkmaze.c:is_exclusion_zone()
    pub(crate) fn is_exclusion_zone(&self, region_type: LevelRegionKind, x: i16, y: i16) -> bool {
        self.exclusion_zones.iter().any(|zone| {
            ((region_type == LEVEL_REGION_DOWN_TELEPORT
                && (zone.zone_type == LEVEL_REGION_DOWN_TELEPORT
                    || zone.zone_type == LEVEL_REGION_TELEPORT))
                || (region_type == LEVEL_REGION_UP_TELEPORT
                    && (zone.zone_type == LEVEL_REGION_UP_TELEPORT
                        || zone.zone_type == LEVEL_REGION_TELEPORT))
                || region_type == zone.zone_type)
                && x >= zone.low_x
                && x <= zone.high_x
                && y >= zone.low_y
                && y <= zone.high_y
        })
    }

    /// C: mkmaze.c:bad_location()
    fn bad_location(&self, at: Coord, excluded: [i16; 4]) -> bool {
        let Coord { x, y } = at;
        // A level's own areas give places of the map; a damaged file's give
        // places off it, where C reads past its map: no good place then.
        let Ok(cell) = self.cell(Coord { x, y }) else {
            return true;
        };
        let t = cell.terrain;
        self.occupied(Coord { x, y })
            || (x >= excluded[0] && x <= excluded[2] && y >= excluded[1] && y <= excluded[3])
            || !((t == Terrain::Corridor && self.is_maze)
                || t == Terrain::Room
                || t == Terrain::Air)
    }
}

impl Catalog {
    /// Whether the monster type would become a stone golem when petrified.
    /// C: mondata.c:poly_when_stoned()
    fn poly_when_stoned_now(&self, species: i32) -> bool {
        use nethack_data::tables::ids::{G_GENOD, PM_STONE_GOLEM};
        let genocided = self.monster_vitals[PM_STONE_GOLEM.index()]
            .flags
            .intersects(G_GENOD);
        self.monster_types[species as usize].polymorphs_when_stoned(genocided)
    }
}

/// C: sp_lev.c:floodfillchk_match_accessible()
fn flood_fill_accessible(game: &Game, x: i16, y: i16) -> bool {
    let terrain = game
        .level
        .cell(Coord { x, y })
        .expect("the flood fill visits only spots on the map")
        .terrain;
    // C macro: rm.h:ACCESSIBLE()
    terrain >= Terrain::Door || terrain == Terrain::SecretDoor || terrain == Terrain::SecretCorridor
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::level::ExclusionZone;

    const FLIP: LevelFlip = LevelFlip {
        flips_y: false,
        flips_x: false,
        min_x: 3,
        min_y: 1,
        max_x: 75,
        max_y: 19,
    };

    /// C's Flip_coord(), FlipX() and FlipY() in sp_lev.c: a set coordinate
    /// inside the area is mirrored within it; one with x 0 (unset) or
    /// outside the area stays.
    #[test]
    fn flipped_coordinates_mirror_within_the_area() {
        let both = LevelFlip {
            flips_y: true,
            flips_x: true,
            ..FLIP
        };
        let only_x = LevelFlip {
            flips_x: true,
            ..FLIP
        };
        let only_y = LevelFlip {
            flips_y: true,
            ..FLIP
        };
        let cases = [
            (both, (10, 5), (68, 15)),
            (only_x, (10, 5), (68, 5)),
            (only_y, (10, 5), (10, 15)),
            (both, (3, 1), (75, 19)),
            (both, (0, 5), (0, 5)),
            (both, (2, 5), (2, 5)),
            (both, (76, 5), (76, 5)),
            (both, (10, 20), (10, 20)),
        ];
        for (flip, (x, y), expected) in cases {
            let mut c = Coord { x, y };
            flip.flip_coord(&mut c);
            assert_eq!((c.x, c.y), expected, "({x}, {y})");
        }
        let (mut low, mut high) = (4, 10);
        both.flip_x_range(&mut low, &mut high);
        assert_eq!((low, high), (68, 74));
        let (mut low, mut high) = (1, 19);
        both.flip_y_range(&mut low, &mut high);
        assert_eq!((low, high), (1, 19));
    }

    /// C's flip_encoded_dir_bits() in sp_lev.c with swapbits() in
    /// hacklib.c: a vertical flip swaps bits 1-7, 2-6 and 3-5, a horizontal
    /// one 1-3, 0-4 and 7-5, the vertical first; other bits stay.
    #[test]
    fn pit_direction_bits_follow_the_flip() {
        let vertical = LevelFlip {
            flips_y: true,
            ..FLIP
        };
        let horizontal = LevelFlip {
            flips_x: true,
            ..FLIP
        };
        let both = LevelFlip {
            flips_y: true,
            flips_x: true,
            ..FLIP
        };
        let cases = [
            (vertical, 0x02, 0x80),
            (vertical, 0x04, 0x40),
            (vertical, 0x11, 0x11),
            (vertical, 0x28, 0x28),
            (horizontal, 0x02, 0x08),
            (horizontal, 0x01, 0x10),
            (horizontal, 0x80, 0x20),
            (horizontal, 0x44, 0x44),
            (both, 0x02, 0x20),
            (both, 0x01, 0x10),
            (both, 0x04, 0x40),
            (both, 0xff, 0xff),
            (both, 0x100, 0x100),
            (FLIP, 0x02, 0x02),
        ];
        for (flip, value, flipped) in cases {
            assert_eq!(flip.flip_encoded_dir_bits(value), flipped, "{value:#x}");
        }
    }

    /// C's lvlfill_maze_grid() in sp_lev.c: the top two rows and squares
    /// with odd x and odd y are stone, the rest the filling; a corridor
    /// maze is all stone.
    #[test]
    fn a_maze_grid_leaves_stone_at_odd_squares() {
        let mut level = Level::default();
        level.fill_maze_grid(2, 0, 6, 4, Terrain::HorizontalWall);
        let drawn: Vec<String> = (0..=4)
            .map(|y| {
                (2..=6)
                    .map(|x| match level.terrain_at(x, y) {
                        Terrain::Stone => '.',
                        _ => '-',
                    })
                    .collect()
            })
            .collect();
        assert_eq!(drawn, [".....", ".....", "-----", "-.-.-", "-----"]);
        let mut level = Level {
            corridor_maze: true,
            ..Level::default()
        };
        level.fill_maze_grid(2, 0, 6, 4, Terrain::HorizontalWall);
        assert!((2..=6).all(|x| (0..=4).all(|y| level.terrain_at(x, y) == Terrain::Stone)));
    }

    /// C's is_exclusion_zone() in mkmaze.c: a zone excludes its own type,
    /// and a plain teleport zone also excludes the up and down teleports;
    /// bounds are inclusive.
    #[test]
    fn exclusion_zones_cover_their_type_and_plain_teleports() {
        let zone = |zone_type| ExclusionZone {
            zone_type,
            low_x: 10,
            low_y: 5,
            high_x: 12,
            high_y: 7,
        };
        let cases = [
            (LEVEL_REGION_TELEPORT, LEVEL_REGION_TELEPORT, true),
            (LEVEL_REGION_TELEPORT, LEVEL_REGION_UP_TELEPORT, true),
            (LEVEL_REGION_TELEPORT, LEVEL_REGION_DOWN_TELEPORT, true),
            (LEVEL_REGION_UP_TELEPORT, LEVEL_REGION_UP_TELEPORT, true),
            (LEVEL_REGION_UP_TELEPORT, LEVEL_REGION_DOWN_TELEPORT, false),
            (LEVEL_REGION_UP_TELEPORT, LEVEL_REGION_TELEPORT, false),
            (LEVEL_REGION_DOWN_TELEPORT, LEVEL_REGION_DOWN_TELEPORT, true),
            (LEVEL_REGION_PORTAL, LEVEL_REGION_PORTAL, true),
            (LEVEL_REGION_TELEPORT, LEVEL_REGION_PORTAL, false),
            (LEVEL_REGION_BRANCH, LEVEL_REGION_UP_STAIRS, false),
        ];
        for (zone_type, asked, excluded) in cases {
            let level = Level {
                exclusion_zones: vec![zone(zone_type)],
                ..Level::default()
            };
            assert_eq!(
                level.is_exclusion_zone(asked, 11, 6),
                excluded,
                "{zone_type:?} {asked:?}"
            );
        }
        let level = Level {
            exclusion_zones: vec![zone(LEVEL_REGION_TELEPORT)],
            ..Level::default()
        };
        for ((x, y), inside) in [
            ((10, 5), true),
            ((12, 7), true),
            ((9, 6), false),
            ((11, 8), false),
        ] {
            assert_eq!(
                level.is_exclusion_zone(LEVEL_REGION_TELEPORT, x, y),
                inside,
                "({x}, {y})"
            );
        }
    }

    /// C's bad_location() in mkmaze.c, with occupied() in mklev.c: a spot is
    /// bad if a trap, furniture, lava or water is there, if it is inside the
    /// excluded area, or unless it is room floor, air, or a corridor of a
    /// maze level.
    #[test]
    fn a_bad_location_is_taken_excluded_or_not_floor() {
        let at = Coord { x: 10, y: 5 };
        let none = [0, 0, -1, -1];
        let check = |terrain: Terrain, is_maze: bool, excluded: [i16; 4], trap: bool| {
            let mut level = Level {
                is_maze,
                ..Level::default()
            };
            level.cell_mut(at).expect("on the map").terrain = terrain;
            if trap {
                level.traps.push(crate::dungeon::trap::Trap {
                    position: at,
                    destination: crate::dungeon::LevelAddress::default(),
                    launch: Coord { x: -1, y: -1 },
                    kind: 1,
                    seen: false,
                    once: false,
                    made_by_hero: false,
                    launch_info: [0; 4],
                });
            }
            level.bad_location(at, excluded)
        };
        let cases = [
            (Terrain::Room, false, none, false, false),
            (Terrain::Air, false, none, false, false),
            (Terrain::Corridor, false, none, false, true),
            (Terrain::Corridor, true, none, false, false),
            (Terrain::Ice, false, none, false, true),
            (Terrain::Stone, true, none, false, true),
            (Terrain::Room, false, none, true, true),
            (Terrain::Room, false, [10, 5, 10, 5], false, true),
            (Terrain::Room, false, [11, 5, 12, 6], false, false),
            (Terrain::Fountain, false, none, false, true),
            (Terrain::Pool, false, none, false, true),
        ];
        for (terrain, is_maze, excluded, trap, bad) in cases {
            assert_eq!(
                check(terrain, is_maze, excluded, trap),
                bad,
                "{terrain:?} maze {is_maze} {excluded:?} trap {trap}"
            );
        }
    }
}

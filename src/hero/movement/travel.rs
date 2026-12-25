// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from hack.c and teleport.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The travel command's path finding.
//! C: hack.c
//! C: teleport.c

use super::{DIRS_ORD, TEST_MOVE, TEST_TRAP, TEST_TRAV, TRAVP_GUESS, TRAVP_TRAVEL, TRAVP_VALID};
use crate::dungeon::level::Terrain;
use crate::game::Game;
use nethack_data::support::coord::Coord;

impl Game {
    /// Whether the hero could stand at (`x`, `y`), or fly over it if
    /// `over_liquid`.
    /// C: teleport.c:goodpos(), for the hero.
    pub(crate) fn hero_good_position(&mut self, x: i16, y: i16, over_liquid: bool) -> bool {
        if !crate::dungeon::level::is_on_map(x, y) {
            return false;
        }
        if self.level.monster_at_position(x, y).is_some() {
            return false;
        }
        let you = self.catalog.monster_types[self.hero.current_species.index()];
        let hero_level = self.hero.level;
        if self.is_pool(x, y) && !over_liquid {
            return self.swimming()
                || self.hero.hero_amphibious(&self.catalog)
                || (!self.topology.is_named(hero_level, "water")
                    && !self.level.is_water_wall(x, y)
                    && (self.hero.levitation()
                        || self.flying()
                        || self.hero.water_walking(&self.topology)));
        } else if you.symbol == nethack_data::tables::ids::S_EEL
            && self.rng.below(13) != 0
            && !over_liquid
        {
            return false;
        } else if self.level.is_lava(x, y) && !over_liquid {
            let fire = self.hero.properties[nethack_data::tables::ids::FIRE_RES];
            return self.hero.levitation()
                || self.flying()
                || ((fire.intrinsic != 0 || !fire.extrinsic.is_empty())
                    && self.hero.water_walking(&self.topology)
                    && self
                        .hero_extras
                        .worn
                        .boots
                        .is_some_and(|o| self.objects.get(o).erosion_proof))
                || (self.hero.hero_polymorphed() && you.likes_lava());
        }
        if you.passes_walls() && self.level.may_pass_wall(x, y) {
            return true;
        }
        if you.amorphous() && self.level.closed_door(x, y) {
            return true;
        }
        let liquid = self.is_pool(x, y) || self.level.is_lava(x, y);
        if !self.level.accessible(x, y) && !(over_liquid && liquid) {
            return false;
        }
        // Boulders block most creatures.
        !(self
            .level
            .object_kind_at(&self.objects, nethack_data::tables::ids::BOULDER, x, y)
            && !you.throws_rocks())
    }

    /// Whether the hero may step diagonally (or straight) to `at`
    /// next to it, for travel.
    /// C: hack.c:crawl_destination()
    pub(in crate::hero) fn crawl_destination(&mut self, at: Coord) -> bool {
        let Coord { x, y } = at;
        if !self.hero_good_position(x, y, false) {
            return false;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        // Orthogonal movement is unrestricted when the spot is fine.
        if x == hero_x || y == hero_y {
            return true;
        }
        if self.hero.current_species == nethack_data::tables::ids::PM_GRID_BUG {
            return false;
        }
        if self.hero.hero_passes_walls() {
            return true;
        }
        if self.level.terrain_at(x, y) == Terrain::Door
            && (!self.doorless_door(x, y) || self.block_door(x, y))
        {
            return false;
        }
        let you = self.hero.current_species;
        !(self.bad_rock(you, hero_x, y)
            && self.bad_rock(you, x, hero_y)
            && self.hero_cant_squeeze_through() != 0)
    }

    /// Finds the first step of a shortest path from the hero to the
    /// travel destination (`u.tx`, `u.ty`), searching back from the
    /// destination; with `TRAVP_GUESS`, toward the closest spot the hero
    /// knows of. True if a path was found.
    /// C: hack.c:findtravelpath()
    pub(super) fn find_travel_path(&mut self, mode: i32) -> bool {
        use crate::dungeon::level::{COLNO, ROWNO};
        if self.context.loop_state.travel_map.is_none() {
            self.context.loop_state.travel_map = Some(vec![false; COLNO * ROWNO]);
        }
        let (here_x, here_y) = (self.hero.position.x, self.hero.position.y);
        let (travel_x, travel_y) = (self.hero.travel_goal.x, self.hero.travel_goal.y);
        // Travel to a reachable spot next to the hero uses normal moves.
        if (mode == TRAVP_TRAVEL || mode == TRAVP_VALID)
            && self.context.action.travel_first_step
            && nethack_data::support::util::distance_squared(
                Coord {
                    x: here_x,
                    y: here_y,
                },
                Coord {
                    x: travel_x,
                    y: travel_y,
                },
            ) <= 2
            && self.crawl_destination(Coord {
                x: travel_x,
                y: travel_y,
            })
        {
            self.end_running(false);
            if self.test_move(
                here_x,
                here_y,
                travel_x - here_x,
                travel_y - here_y,
                TEST_MOVE,
            ) {
                if mode == TRAVP_TRAVEL {
                    self.hero.dx = i32::from(travel_x - here_x);
                    self.hero.dy = i32::from(travel_y - here_y);
                    self.set_multi_turn(0);
                    self.options.instance_flags.travel_destination =
                        nethack_data::support::coord::Coord { x: 0, y: 0 };
                }
                return true;
            }
            if mode == TRAVP_TRAVEL {
                self.context.action.run_mode = 8;
            }
        }
        if travel_x == here_x && travel_y == here_y {
            // found:
            self.hero.dx = 0;
            self.hero.dy = 0;
            self.set_multi_turn(0);
            return false;
        }
        let mut mode = mode;
        // Guessing first finds the "obvious" goal: the known spot nearest
        // the target.
        let (mut target_x, mut target_y, mut hero_x, mut hero_y) =
            if mode == TRAVP_GUESS || mode == TRAVP_VALID {
                (here_x, here_y, travel_x, travel_y)
            } else {
                (travel_x, travel_y, here_x, here_y)
            };
        let index = |x: i16, y: i16| x as usize * ROWNO + y as usize;
        let mut travel = vec![0i32; COLNO * ROWNO];
        loop {
            // noguess:
            travel.iter_mut().for_each(|t| *t = 0);
            let mut steps: [Vec<(i16, i16)>; 2] = [vec![(target_x, target_y)], Vec::new()];
            let mut set = 0;
            let mut radius = 1;
            while !steps[set].is_empty() {
                let mut next = Vec::new();
                let current = std::mem::take(&mut steps[set]);
                for &(x, y) in &current {
                    let direction_count =
                        if self.hero.current_species == nethack_data::tables::ids::PM_GRID_BUG {
                            4
                        } else {
                            8
                        };
                    let mut already_repeated = false;
                    for &d in DIRS_ORD.iter().take(direction_count) {
                        let next_x = x + i16::from(crate::command::XDIR[d]);
                        let next_y = y + i16::from(crate::command::YDIR[d]);
                        // Guessing leaves out spots that would never be
                        // picked as a guess, so travel doesn't dither.
                        if !crate::dungeon::level::is_on_map(next_x, next_y)
                            || (mode == TRAVP_GUESS
                                && !self.display.vision.could_see(next_x, next_y))
                        {
                            continue;
                        }
                        if (!self.hero.hero_passes_walls() && self.level.closed_door(x, y))
                            || (self.level.object_kind_at(
                                &self.objects,
                                nethack_data::tables::ids::BOULDER,
                                x,
                                y,
                            ) && !self.could_move_onto_boulder(x, y))
                            || self.test_move(x, y, next_x - x, next_y - y, TEST_TRAP)
                        {
                            // Closed doors and boulders usually delay, so
                            // prefer another path.
                            if travel[index(x, y)] > radius - 3 {
                                if !already_repeated {
                                    next.push((x, y));
                                    already_repeated = true;
                                }
                                continue;
                            }
                        }
                        if self.test_move(x, y, next_x - x, next_y - y, TEST_TRAV)
                            && (self
                                .level
                                .seen_angles_at(nethack_data::support::coord::Coord {
                                    x: next_x,
                                    y: next_y,
                                })
                                != 0
                                || (!self.hero.blind()
                                    && self.display.vision.could_see(next_x, next_y)))
                        {
                            if next_x == hero_x && next_y == hero_y {
                                if mode == TRAVP_TRAVEL || mode == TRAVP_VALID {
                                    let visited = self
                                        .context
                                        .loop_state
                                        .travel_map
                                        .as_ref()
                                        .is_some_and(|m| m[index(x, y)]);
                                    self.hero.dx = i32::from(x - hero_x);
                                    self.hero.dy = i32::from(y - hero_y);
                                    if mode == TRAVP_TRAVEL
                                        && ((x == self.hero.travel_goal.x
                                            && y == self.hero.travel_goal.y)
                                            || visited)
                                    {
                                        self.set_multi_turn(0);
                                        // Reset run so domove's run checks
                                        // work.
                                        self.context.action.run_mode = 8;
                                        if visited {
                                            self.you("stop, unsure which way to go.");
                                        } else {
                                            self.options.instance_flags.travel_destination =
                                                nethack_data::support::coord::Coord { x: 0, y: 0 };
                                        }
                                    }
                                    let (path_x, path_y) =
                                        (self.hero.position.x, self.hero.position.y);
                                    if let Some(map) = self.context.loop_state.travel_map.as_mut() {
                                        map[index(path_x, path_y)] = true;
                                    }
                                    return true;
                                }
                            } else if travel[index(next_x, next_y)] == 0 {
                                next.push((next_x, next_y));
                                travel[index(next_x, next_y)] = radius;
                            }
                        }
                    }
                }
                steps[1 - set] = next;
                set = 1 - set;
                radius += 1;
            }
            // Guessing: go to the best spot in the travel matrix.
            if mode == TRAVP_GUESS {
                let (mut path_x, mut path_y) = (target_x, target_y);
                let mut distance = nethack_data::support::util::chebyshev_distance(
                    Coord {
                        x: hero_x,
                        y: hero_y,
                    },
                    Coord {
                        x: target_x,
                        y: target_y,
                    },
                );
                let mut best_distance = nethack_data::support::util::distance_squared(
                    Coord {
                        x: hero_x,
                        y: hero_y,
                    },
                    Coord {
                        x: target_x,
                        y: target_y,
                    },
                );
                let mut previous_travel = (COLNO * ROWNO) as i32;
                for candidate_x in 1..COLNO as i16 {
                    for candidate_y in 0..ROWNO as i16 {
                        let travel_distance = travel[index(candidate_x, candidate_y)];
                        if self.display.vision.could_see(candidate_x, candidate_y)
                            && travel_distance > 0
                        {
                            let next_distance = nethack_data::support::util::chebyshev_distance(
                                Coord {
                                    x: hero_x,
                                    y: hero_y,
                                },
                                Coord {
                                    x: candidate_x,
                                    y: candidate_y,
                                },
                            );
                            if next_distance == distance && travel_distance < previous_travel {
                                let new_distance = nethack_data::support::util::distance_squared(
                                    Coord {
                                        x: hero_x,
                                        y: hero_y,
                                    },
                                    Coord {
                                        x: candidate_x,
                                        y: candidate_y,
                                    },
                                );
                                if new_distance < best_distance {
                                    // Prefer a non-zigzag path.
                                    path_x = candidate_x;
                                    path_y = candidate_y;
                                    best_distance = new_distance;
                                    previous_travel = travel_distance;
                                }
                            } else if next_distance < distance {
                                path_x = candidate_x;
                                path_y = candidate_y;
                                distance = next_distance;
                                best_distance = nethack_data::support::util::distance_squared(
                                    Coord {
                                        x: hero_x,
                                        y: hero_y,
                                    },
                                    Coord {
                                        x: candidate_x,
                                        y: candidate_y,
                                    },
                                );
                                previous_travel = travel_distance;
                            }
                        }
                    }
                }
                if self.hero.hero_at(path_x, path_y) {
                    // No guesses: just go in the general direction.
                    let (current_x, current_y) = (self.hero.position.x, self.hero.position.y);
                    self.hero.dx = i32::from((self.hero.travel_goal.x - current_x).signum());
                    self.hero.dy = i32::from((self.hero.travel_goal.y - current_y).signum());
                    let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
                    if self.test_move(current_x, current_y, dx, dy, TEST_MOVE) {
                        if let Some(map) = self.context.loop_state.travel_map.as_mut() {
                            map[index(current_x, current_y)] = true;
                        }
                        return true;
                    }
                    // found:
                    self.hero.dx = 0;
                    self.hero.dy = 0;
                    self.set_multi_turn(0);
                    return false;
                }
                target_x = path_x;
                target_y = path_y;
                hero_x = self.hero.position.x;
                hero_y = self.hero.position.y;
                mode = TRAVP_TRAVEL;
                continue;
            }
            return false;
        }
    }

    /// Whether travel could reach (`x`, `y`).
    /// C: hack.c:is_valid_travelpt()
    pub(crate) fn is_valid_travel_point(&mut self, x: i16, y: i16) -> bool {
        let (target_x, target_y) = (self.hero.travel_goal.x, self.hero.travel_goal.y);
        let glyph = self.glyph_at(x, y);
        if self.hero.hero_at(x, y) {
            return true;
        }
        if crate::dungeon::level::is_on_map(x, y)
            && crate::display::glyph_is_map_symbol(glyph)
            && crate::display::glyph_map_symbol(glyph) == nethack_data::tables::ids::S_stone
            && self
                .level
                .seen_angles_at(nethack_data::support::coord::Coord { x, y })
                == 0
        {
            return false;
        }
        self.hero.travel_goal.x = x;
        self.hero.travel_goal.y = y;
        let result = self.find_travel_path(TRAVP_VALID);
        self.hero.travel_goal.x = target_x;
        self.hero.travel_goal.y = target_y;
        result
    }
}

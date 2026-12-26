// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from worm.c and trap.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Long worm tails (`worm.c`): each long worm on a level has a number
//! (`worm_number`) and a chain of segments behind its head.
//! C: worm.c

use crate::dungeon::level::{COLNO, Level, ROWNO};
use crate::game::{Game, MonsterId};
use crate::monster::MonsterStore;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::NO_MM_FLAGS;

/// The most long worms a level can hold, plus one.
/// C: MAX_NUM_WORMS
pub(super) const MAX_NUM_WORMS: usize = 32;

/// The eight compass directions.
/// C: xdir[], ydir[]
const XDIR: [i16; 8] = [-1, -1, 0, 1, 1, 1, 0, -1];
const YDIR: [i16; 8] = [0, -1, -1, -1, 0, 1, 1, 1];

/// The worm tails of a level; C keeps them in the file-local arrays
/// `wheads[]`, `wtails[]` and `wgrowtime[]` and saves them with the level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Worms {
    /// For each worm number, its segments from the tail end to the head
    /// (C's `nseg` chain from `wtails[]` to `wheads[]`); (0, 0) is a segment
    /// off the map. `None` is a free number.
    pub(crate) segments: Vec<Option<Vec<Coord>>>,
    /// When each worm next grows.
    /// C: wgrowtime[]
    pub(crate) grow_time: [i64; MAX_NUM_WORMS],
}

impl Default for Worms {
    fn default() -> Self {
        Self {
            segments: vec![None; MAX_NUM_WORMS],
            grow_time: [0; MAX_NUM_WORMS],
        }
    }
}

impl Game {
    /// Takes long worm `worm`'s segments, the head's included, off the map;
    /// they stay in its tail, off the map.
    /// C: worm.c:remove_worm()
    pub(crate) fn remove_worm(&mut self, worm: MonsterId) {
        let worm_number = self.monsters.get(worm).worm_number as usize;
        let count = self.level.worms.segments[worm_number]
            .as_ref()
            .map_or(0, Vec::len);
        for i in 0..count {
            let segment = |g: &mut Self| {
                g.level.worms.segments[worm_number]
                    .as_mut()
                    .map_or(Coord::default(), |s| s[i])
            };
            let Coord { x, y } = segment(self);
            if x != 0 {
                self.clear_worm_segment(Coord { x, y });
                if let Some(segments) = self.level.worms.segments[worm_number].as_mut() {
                    segments[i].x = 0;
                }
            }
        }
    }

    /// Removes the last segment of worm number `number`'s tail, if it has one.
    /// C: worm.c:shrink_worm()
    fn shrink_worm(&mut self, number: usize) {
        if let Some(segments) = self.level.worms.segments[number].as_mut()
            && segments.len() > 1
        {
            let end = segments.remove(0);
            if end.x != 0 {
                self.clear_worm_segment(end);
            }
        }
    }

    /// Long worm `worm`'s tail follows its head, which has moved already; it
    /// may grow.
    /// C: worm.c:worm_move()
    pub(crate) fn worm_moves(&mut self, worm: MonsterId) {
        /// C: MHPMAX
        const MOST_HIT_POINTS: i32 = 500;
        let w = self.monsters.get(worm);
        let number = w.worm_number as usize;
        let level = i32::from(w.level);
        let head = w.position;
        let segments = self.level.worms.segments[number]
            .as_mut()
            .expect("a monster with a worm number has its segments");
        // Place a segment at the old head.
        let old_head = *segments
            .last()
            .expect("a worm's segments always keep the head's own");
        segments.push(head);
        self.level.monster_at[crate::dungeon::level::cell_index(old_head.x, old_head.y)] =
            Some(worm);
        self.update_location(old_head.x, old_head.y);
        let grows_at = self.level.worms.grow_time[number];
        if grows_at > self.clock.moves {
            // The worm doesn't grow, so the last segment goes away.
            self.shrink_worm(number);
            return;
        }
        let mut length = self.monsters.count_worm_segments(&self.level, worm);
        // First set up for the next time to grow.
        let wait = if grows_at == 0 {
            // New worm; usually grow a tail segment on its next turn.
            self.rng.roll(5)
        } else {
            let speed = i32::from(self.monster_movement(worm, false));
            self.rng.range(10, 2) * crate::game_loop::NORMAL_SPEED / speed.max(1)
        };
        self.level.worms.grow_time[number] = self.clock.moves + i64::from(wait);
        // Increase hit points based on the number of segments; if it has
        // shrunk, it won't gain new ones until regaining its previous length.
        let mut limit = if level == 0 { 4 } else { 8 * level };
        for (above, each) in [(33, 2), (22, 4), (11, 6)] {
            if length > above {
                limit += each * (length - above);
                length = above;
            }
        }
        limit = (limit + 8 * length).min(MOST_HIT_POINTS);
        let gain = self.rng.dice(2, 2);
        let w = self.monsters.get_mut(worm);
        let previous = w.hit_points;
        w.hit_points += gain;
        if w.hit_points < limit.max(w.max_hit_points) {
            // Can't exceed the limit from its segments, unless a level
            // increase has already done so.
            if w.hit_points > limit {
                w.hit_points = previous.max(limit);
            }
            w.max_hit_points = w.max_hit_points.max(w.hit_points);
        } else {
            w.hit_points = w.hit_points.min(w.max_hit_points);
        }
    }

    /// Long worm `worm` can't move, so it shrinks.
    /// C: worm.c:worm_nomove()
    pub(super) fn worm_cannot_move(&mut self, worm: MonsterId) {
        let number = self.monsters.get(worm).worm_number as usize;
        self.shrink_worm(number);
        if self.monsters.get(worm).hit_points > self.monsters.count_worm_segments(&self.level, worm)
        {
            let loss = self.rng.dice(2, 2);
            let w = self.monsters.get_mut(worm);
            w.hit_points = (w.hit_points - loss).max(1);
        }
    }

    /// Long worm `worm` attacks the hero once more for each segment next to
    /// them; true if it dies of that.
    /// C: worm.c:wormhitu()
    pub(super) fn worm_segments_attack(&mut self, worm: MonsterId) -> bool {
        let number = self.monsters.get(worm).worm_number as usize;
        // The head has already had a chance to attack, so its own segment, the
        // last, is skipped.
        let mut i = 0;
        while let Some(segments) = &self.level.worms.segments[number]
            && i + 1 < segments.len()
        {
            let at = segments[i];
            if self.hero.distance_to(at.x, at.y) < 3 && self.monster_attacks_hero(worm) {
                return true; // The hero's passive ability killed the worm.
            }
            i += 1;
        }
        false
    }

    /// Ends long worm `worm`'s tail: it stays a long worm, but no longer
    /// grows or shrinks.
    /// C: worm.c:wormgone()
    /// C: worm.c:toss_wsegs()
    pub(super) fn worm_gone(&mut self, worm: MonsterId) {
        let worm_number = self.monsters.get(worm).worm_number as usize;
        // C reports a worm number of 0 with impossible().
        self.monsters.get_mut(worm).worm_number = 0;
        if let Some(segs) = self.level.worms.segments[worm_number].take() {
            for segment in segs {
                if segment.x != 0 {
                    self.clear_worm_segment(segment);
                }
            }
        }
        self.level.worms.grow_time[worm_number] = 0;
        // A long worm made by polymorph is polymorph-proof until now.
        let m = self.monsters.get_mut(worm);
        if m.species == nethack_data::tables::ids::PM_LONG_WORM
            && let Some(x) = m.extensions.as_mut()
        {
            x.corpse_species = i32::from(nethack_data::tables::ids::NON_PM.0);
        }
    }

    /// Redraws every segment of long worm `worm` but its head.
    /// C: worm.c:see_wsegs()
    pub(crate) fn see_worm_segments(&mut self, worm: MonsterId) {
        let worm_number = self.monsters.get(worm).worm_number as usize;
        let segs = self.level.worms.segments[worm_number]
            .clone()
            .unwrap_or_default();
        // The head is the last segment.
        for c in segs.iter().take(segs.len().saturating_sub(1)) {
            self.update_location(c.x, c.y);
        }
    }

    /// Whether the hero sees any segment of long worm `worm`.
    /// C: worm.c:worm_known()
    pub(crate) fn worm_known(&self, worm: MonsterId) -> bool {
        let worm_number = self.monsters.get(worm).worm_number as usize;
        self.level.worms.segments[worm_number]
            .as_ref()
            .is_some_and(|segs| {
                segs.iter()
                    .any(|c| self.display.vision.can_see_location(c.x, c.y))
            })
    }

    /// Long worm `worm` is hit at `at`, where it may be cut, more easily
    /// if `cuts`: by a blade or axe.
    /// C: worm.c:cutworm()
    /// C: worm.c:toss_wsegs()
    /// C: worm.c:place_wsegs()
    pub(crate) fn cut_worm(&mut self, worm: MonsterId, at: Coord, cuts: bool) {
        let Coord { x, y } = at;
        let w = self.monsters.get(worm);
        let number = w.worm_number as usize;
        if number == 0 || w.position == (Coord { x, y }) {
            return; // Hit on head.
        }
        let level = i32::from(w.level);
        // Normally 1-16 does not cut, 17-20 does; with a blade 1-6 does not
        // cut, 7-20 does.
        let chance = self.rng.roll(20) + if cuts { 10 } else { 0 };
        if chance < 17 {
            return; // Not good enough.
        }
        // Find the segment that was attacked.
        let segments = self.level.worms.segments[number]
            .as_mut()
            .expect("a monster with a worm number has its segments");
        let Some(at) = segments.iter().position(|s| (s.x, s.y) == (x, y)) else {
            self.impossible(&format!("cutworm: no segment at ({x},{y})"));
            return;
        };
        if at == 0 {
            // If this is the tail segment, then the worm just loses it.
            self.shrink_worm(number);
            return;
        }
        // Split the worm. The tail for the new worm is the old worm's tail, and
        // the segment hit becomes the dummy segment under the new head.
        let tail: Vec<Coord> = segments.drain(..=at).collect();
        let new_number = if level >= 3 && self.rng.below(3) == 0 {
            self.level.free_worm_number()
        } else {
            0
        };
        let mut clone = None;
        if new_number != 0 {
            // Clone_mon() puts the new head here.
            self.level.monster_at[crate::dungeon::level::cell_index(x, y)] = None;
            clone = self.clone_monster(worm, x, y);
        }
        let by_monster = self.context.action.monster_moving;
        let Some(clone) = clone else {
            // Sometimes the tail end dies.
            self.level.monster_at[crate::dungeon::level::cell_index(x, y)] = Some(worm);
            let name = self.monster_name(worm);
            if !by_monster {
                self.you(&format!("cut part of the tail off of {name}."));
            } else if self.can_spot_monster(worm) {
                let whose = crate::object::names::grammar::possessive(&name);
                self.print_message(&format!("Part of {whose} tail has been cut off."));
            }
            for segment in tail {
                if segment.x != 0 {
                    self.clear_worm_segment(segment);
                }
            }
            let w = self.monsters.get_mut(worm);
            if w.hit_points > 1 {
                w.hit_points /= 2;
            }
            return;
        };
        // Devalue the monster level of both halves of the worm.
        let level = (level - 2).max(3);
        self.monsters.get_mut(worm).level = level as _;
        let n = self.monsters.get_mut(clone);
        n.worm_number = new_number;
        n.cloned = false; // Treat second worm as a normal monster.
        n.level = level as _;
        // Calculate the lower-level hit points.
        let hit_points = self.rng.dice(level, 8);
        let n = self.monsters.get_mut(clone);
        n.hit_points = hit_points;
        n.max_hit_points = hit_points;
        let maximum = self.rng.dice(level, 8);
        let w = self.monsters.get_mut(worm);
        w.max_hit_points = maximum;
        w.hit_points = w.hit_points.min(maximum);
        // Place the new monster at all the segment locations.
        let mut tail = tail;
        let head = tail
            .pop()
            .expect("the tail holds at least the segment that was hit");
        for segment in &tail {
            self.level.monster_at[crate::dungeon::level::cell_index(segment.x, segment.y)] =
                Some(clone);
        }
        let n = self.monsters.get(clone);
        tail.push(n.position);
        debug_assert_eq!((head.x, head.y), (x, y));
        self.level.worms.segments[new_number as usize] = Some(tail);
        self.level.worms.grow_time[new_number as usize] = 0;
        if by_monster {
            let name = self.monster_name_upper(worm);
            self.print_message(&format!("{name} is cut in half."));
        } else {
            let name = self.monster_name(worm);
            self.you(&format!("cut {name} in half."));
        }
    }

    /// A worm segment at `at` is gone.
    fn clear_worm_segment(&mut self, at: Coord) {
        let Coord { x, y } = at;
        self.level.monster_at[crate::dungeon::level::cell_index(x, y)] = None;
        self.update_location(x, y);
    }

    /// A random good position next to (`x`, `y`) for monster `monster`.
    /// C: trap.c:rnd_nextto_goodpos()
    fn random_good_position_next_to(
        &mut self,
        x: i16,
        y: i16,
        monster: MonsterId,
    ) -> Option<Coord> {
        let mut dirs: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
        for i in (1..=8).rev() {
            let j = self.rng.below(i as i32) as usize;
            dirs.swap(j, i - 1);
        }
        let m = self.monsters.get(monster).clone();
        for direction in dirs {
            let (next_x, next_y) = (x + XDIR[direction], y + YDIR[direction]);
            if self.good_position(next_x, next_y, Some(&m), NO_MM_FLAGS) {
                return Some(Coord {
                    x: next_x,
                    y: next_y,
                });
            }
        }
        None
    }

    /// Lays long worm `worm`'s tail out from `at` in random
    /// directions, dropping the segments there is no room for.
    ///
    /// C reports a worm number without a tail with impossible().
    /// C: worm.c:place_worm_tail_randomly()
    /// C: worm.c:toss_wsegs()
    pub(crate) fn place_worm_tail_randomly(&mut self, worm: MonsterId, at: Coord) {
        let Coord { x, y } = at;
        let m = self.monsters.get(worm);
        let worm_number = m.worm_number as usize;
        let (monster_x, monster_y) = (m.position.x, m.position.y);
        let Some(old) = self.level.worms.segments[worm_number].clone() else {
            return;
        };
        if old.len() == 1 {
            self.level.worms.segments[worm_number] = Some(vec![Coord {
                x: monster_x,
                y: monster_y,
            }]);
            return;
        }
        // The old tail end becomes the head at (x, y); the old head (the
        // last segment) leaves the map; the rest follow in order.
        let mut rest: Vec<Coord> = old[1..].to_vec();
        let last = rest.len() - 1;
        rest[last] = Coord::default();
        let mut placed: Vec<Coord> = Vec::new();
        let (mut old_x, mut old_y) = (x, y);
        let mut tossed = Vec::new();
        for i in 0..rest.len() {
            match self.random_good_position_next_to(old_x, old_y, worm) {
                Some(position) => {
                    self.level.monster_at[position.x as usize * ROWNO + position.y as usize] =
                        Some(worm);
                    old_x = position.x;
                    old_y = position.y;
                    placed.push(position);
                    self.update_location(position.x, position.y);
                }
                None => {
                    tossed.extend_from_slice(&rest[i..]);
                    break;
                }
            }
        }
        for segment in tossed {
            if segment.x != 0 && (segment.x as usize) < COLNO {
                self.level.monster_at[segment.x as usize * ROWNO + segment.y as usize] = None;
            }
        }
        let mut segs: Vec<Coord> = placed.into_iter().rev().collect();
        segs.push(Coord { x, y });
        self.level.worms.segments[worm_number] = Some(segs);
    }
}

impl MonsterStore {
    /// Which segment of long worm `worm` is at `at`, counted from the
    /// head; 0 if none is.
    /// C: worm.c:wseg_at()
    pub(crate) fn worm_segment_at(&self, level: &Level, worm: MonsterId, at: Coord) -> i32 {
        let Coord { x, y } = at;
        let number = self.get(worm).worm_number as usize;
        if number == 0 || level.monster_at_position(x, y) != Some(worm) {
            return 0;
        }
        let segments = level.worms.segments[number]
            .as_ref()
            .expect("a monster with a worm number has its segments");
        segments
            .iter()
            .position(|s| *s == Coord { x, y })
            .map_or(0, |i| (segments.len() - i) as i32)
    }

    /// The number of segments behind the head of long worm `monster`.
    /// C: worm.c:count_wsegs()
    pub(crate) fn count_worm_segments(&self, level: &Level, monster: MonsterId) -> i32 {
        let worm_number = self.get(monster).worm_number as usize;
        if worm_number == 0 {
            return 0;
        }
        level.worms.segments[worm_number]
            .as_ref()
            .map_or(0, |s| s.len() as i32 - 1)
    }
}

impl Level {
    /// Gives long worm `worm` a tail of `segment_count` segments, off the map,
    /// behind a head segment at the worm.
    /// C: worm.c:initworm()
    /// C: worm.c:create_worm_tail()
    pub(crate) fn init_worm(
        &mut self,
        monsters: &MonsterStore,
        worm: MonsterId,
        segment_count: i32,
    ) {
        let m = monsters.get(worm);
        let worm_number = m.worm_number as usize;
        let len = if segment_count > 0 {
            segment_count as usize + 1
        } else {
            1
        };
        let mut segs = vec![Coord::default(); len];
        segs[len - 1] = m.position;
        self.worms.segments[worm_number] = Some(segs);
        self.worms.grow_time[worm_number] = 0;
    }

    /// Puts the tail of long worm `worm` on the map.
    /// C: worm.c:place_wsegs()
    pub(super) fn place_worm_segments(&mut self, monsters: &MonsterStore, worm: MonsterId) {
        let w = monsters.get(worm);
        let (number, head) = (w.worm_number as usize, w.position);
        let Some(segments) = self.worms.segments[number].as_mut() else {
            return;
        };
        let Some((last, tail)) = segments.split_last_mut() else {
            return;
        };
        // Head segment is co-located with worm itself.
        *last = head;
        for segment in tail {
            self.monster_at[crate::dungeon::level::cell_index(segment.x, segment.y)] = Some(worm);
        }
    }

    /// Whether a diagonal step passes between two consecutive segments of a
    /// long worm.
    /// C: worm.c:worm_cross()
    pub(crate) fn worm_crosses(
        &self,
        monsters: &MonsterStore,
        from_x: i16,
        from_y: i16,
        to_x: i16,
        to_y: i16,
    ) -> bool {
        // Attempting to pass between worm segs is only relevant for diagonal.
        if from_x == to_x || from_y == to_y {
            return false;
        }
        // Is the same monster at <x1,y2> and at <x2,y1>?
        let Some(worm) = self.monster_at_position(from_x, to_y) else {
            return false;
        };
        if self.monster_at_position(to_x, from_y) != Some(worm) {
            return false;
        }
        // It must be a worm; are the two spots of consecutive segments?
        let one = Coord { x: from_x, y: to_y };
        let other = Coord { x: to_x, y: from_y };
        let number = monsters.get(worm).worm_number as usize;
        let Some(segments) = &self.worms.segments[number] else {
            return false;
        };
        // Whichever comes first, they are consecutive iff the next is the other.
        segments
            .windows(2)
            .find(|pair| pair[0] == one || pair[0] == other)
            .is_some_and(|pair| pair[1] == if pair[0] == one { other } else { one })
    }

    /// A free worm number, or 0 if the level has the most it can hold.
    /// C: worm.c:get_wormno()
    pub(super) fn free_worm_number(&self) -> u8 {
        (1..MAX_NUM_WORMS)
            .find(|&n| self.worms.segments[n].is_none())
            .map_or(0, |n| n as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    fn at(x: i16, y: i16) -> Coord {
        Coord { x, y }
    }

    /// The worm of the diagram in C's worm_cross(): head `w` at (1, 0),
    /// segments 1 to 6 behind it, the hero `@` at (2, 1).
    ///
    /// ```text
    ///  .w1?..
    ///  ..@2..
    ///  .65!3.
    ///  ...4..
    /// ```
    fn diagram_worm() -> (Level, MonsterStore, MonsterId) {
        let mut monsters = MonsterStore::default();
        let worm = monsters.insert(Monster {
            id: 1,
            species: nethack_data::tables::ids::PM_LONG_WORM,
            worm_number: 1,
            position: at(1, 0),
            ..Monster::default()
        });
        let mut level = Level::default();
        // From the tail end to the head.
        let segments = vec![
            at(1, 2),
            at(2, 2),
            at(3, 3),
            at(4, 2),
            at(3, 1),
            at(2, 0),
            at(1, 0),
        ];
        for s in &segments {
            level.monster_at[crate::dungeon::level::cell_index(s.x, s.y)] = Some(worm);
        }
        level.worms.segments[1] = Some(segments);
        (level, monsters, worm)
    }

    /// C's worm_cross() in worm.c: a diagonal step crosses the worm when
    /// the two squares beside it hold consecutive segments.
    #[test]
    fn diagonal_steps_between_consecutive_segments_cross_the_worm() {
        let (level, monsters, _) = diagram_worm();
        for ((from_x, from_y), (to_x, to_y), expected) in [
            ((2, 1), (3, 0), true),  // @ to ?: between 1 and 2
            ((2, 1), (3, 2), false), // @ to !: between 5 and 2
            ((2, 3), (3, 2), true),  // between 4 and 5
            ((2, 1), (1, 2), false), // only one square is the worm
            ((2, 1), (1, 0), false),
            ((2, 1), (2, 2), false), // not diagonal
        ] {
            assert_eq!(
                level.worm_crosses(&monsters, from_x, from_y, to_x, to_y),
                expected,
                "({from_x},{from_y}) to ({to_x},{to_y})"
            );
        }
    }

    /// C's count_wsegs() and wseg_at() in worm.c: the segments behind the
    /// head, and a segment's place counted from the head (1).
    #[test]
    fn segments_are_counted_from_the_head() {
        let (mut level, mut monsters, worm) = diagram_worm();
        assert_eq!(monsters.count_worm_segments(&level, worm), 6);
        for (spot, expected) in [
            (at(1, 0), 1),
            (at(2, 0), 2),
            (at(3, 1), 3),
            (at(1, 2), 7),
            (at(5, 5), 0),
        ] {
            assert_eq!(
                monsters.worm_segment_at(&level, worm, spot),
                expected,
                "{spot:?}"
            );
        }
        // A spot of the worm that is not in its list of segments.
        level.monster_at[crate::dungeon::level::cell_index(6, 6)] = Some(worm);
        assert_eq!(monsters.worm_segment_at(&level, worm, at(6, 6)), 0);

        monsters.get_mut(worm).worm_number = 0;
        assert_eq!(monsters.count_worm_segments(&level, worm), 0);
        assert_eq!(monsters.worm_segment_at(&level, worm, at(1, 0)), 0);
    }

    /// C's get_wormno() in worm.c: the lowest free number from 1, or 0
    /// once all 31 are taken.
    #[test]
    fn worm_numbers_are_handed_out_from_one() {
        let mut level = Level::default();
        assert_eq!(level.free_worm_number(), 1);
        for segments in &mut level.worms.segments[1..=3] {
            *segments = Some(vec![at(0, 0)]);
        }
        assert_eq!(level.free_worm_number(), 4);
        level.worms.segments[2] = None;
        assert_eq!(level.free_worm_number(), 2);
        for segments in &mut level.worms.segments[1..MAX_NUM_WORMS] {
            *segments = Some(vec![at(0, 0)]);
        }
        assert_eq!(level.free_worm_number(), 0);
    }
}

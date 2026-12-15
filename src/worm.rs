//! Long worm tails (`worm.c`): each long worm on a level has a number
//! (`worm_number`) and a chain of segments behind its head.

use crate::game::{Game, MonsterId};
use crate::level::{COLNO, Coord, ROWNO};

/// C `MAX_NUM_WORMS`: the most long worms a level can hold, plus one.
pub const MAX_NUM_WORMS: usize = 32;

/// C `xdir[]`, `ydir[]` (`decl.c`) for the eight compass directions.
const XDIR: [i16; 8] = [-1, -1, 0, 1, 1, 1, 0, -1];
const YDIR: [i16; 8] = [0, -1, -1, -1, 0, 1, 1, 1];

/// The worm tails of a level; C keeps them in the file-local arrays
/// `wheads[]`, `wtails[]` and `wgrowtime[]` and saves them with the level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Worms {
    /// For each worm number, its segments from the tail end to the head
    /// (C's `nseg` chain from `wtails[]` to `wheads[]`); (0, 0) is a segment
    /// off the map. `None` is a free number.
    pub segments: Vec<Option<Vec<Coord>>>,
    /// When each worm next grows.
    /// C: wgrowtime[]
    pub grow_time: [i64; MAX_NUM_WORMS],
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
    /// A free worm number, or 0 if the level has the most it can hold.
    /// C: worm.c:get_wormno()
    pub fn get_worm_number(&self) -> u8 {
        (1..MAX_NUM_WORMS)
            .find(|&n| self.level.worms.segments[n].is_none())
            .map_or(0, |n| n as u8)
    }

    /// Gives long worm `worm` a tail of `wseg_count` segments, off the map,
    /// behind a head segment at the worm.
    /// C: worm.c:initworm()
    /// C: worm.c:create_worm_tail()
    pub fn init_worm(&mut self, worm: MonsterId, wseg_count: i32) {
        let m = self.monsters.get(worm);
        let wnum = m.worm_number as usize;
        let len = if wseg_count > 0 {
            wseg_count as usize + 1
        } else {
            1
        };
        let mut segs = vec![Coord::default(); len];
        segs[len - 1] = Coord { x: m.x, y: m.y };
        self.level.worms.segments[wnum] = Some(segs);
        self.level.worms.grow_time[wnum] = 0;
    }

    /// Takes long worm `worm`'s segments, the head's included, off the map;
    /// they stay in its tail, off the map.
    /// C: worm.c:remove_worm()
    pub fn remove_worm(&mut self, worm: MonsterId) {
        let wnum = self.monsters.get(worm).worm_number as usize;
        let Some(segs) = self.level.worms.segments[wnum].as_mut() else {
            return;
        };
        for seg in segs.iter_mut() {
            if seg.x != 0 {
                self.level.monster_at[seg.x as usize * ROWNO + seg.y as usize] = None;
                seg.x = 0;
            }
        }
    }

    /// Ends long worm `worm`'s tail: it stays a long worm, but no longer
    /// grows or shrinks.
    /// C: worm.c:wormgone()
    /// C: worm.c:toss_wsegs()
    pub fn worm_gone(&mut self, worm: MonsterId) {
        let wnum = self.monsters.get(worm).worm_number as usize;
        // C reports a worm number of 0 with impossible().
        self.monsters.get_mut(worm).worm_number = 0;
        if let Some(segs) = self.level.worms.segments[wnum].take() {
            for seg in segs {
                if seg.x != 0 {
                    self.level.monster_at[seg.x as usize * ROWNO + seg.y as usize] = None;
                }
            }
        }
        self.level.worms.grow_time[wnum] = 0;
        // A long worm made by polymorph is polymorph-proof until now.
        let m = self.monsters.get_mut(worm);
        if m.species == crate::tables::ids::PM_LONG_WORM
            && let Some(x) = m.extensions.as_mut()
        {
            x.corpse_species = i32::from(crate::tables::ids::NON_PM);
        }
    }

    /// Redraws every segment of long worm `worm` but its head.
    /// C: worm.c:see_wsegs()
    pub fn see_worm_segments(&mut self, worm: MonsterId) {
        let wnum = self.monsters.get(worm).worm_number as usize;
        let segs = self.level.worms.segments[wnum].clone().unwrap_or_default();
        // The head is the last segment.
        for c in segs.iter().take(segs.len().saturating_sub(1)) {
            self.update_location(c.x, c.y);
        }
    }

    /// Whether the hero sees any segment of long worm `worm`.
    /// C: worm.c:worm_known()
    pub fn worm_known(&self, worm: MonsterId) -> bool {
        let wnum = self.monsters.get(worm).worm_number as usize;
        self.level.worms.segments[wnum]
            .as_ref()
            .is_some_and(|segs| segs.iter().any(|c| self.vision.can_see_location(c.x, c.y)))
    }

    /// Whether a diagonal step passes between two consecutive segments of a
    /// long worm.
    /// C: worm.c:worm_cross()
    pub fn worm_crosses(&self, from_x: i16, from_y: i16, to_x: i16, to_y: i16) -> bool {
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
        let number = self.monsters.get(worm).worm_number as usize;
        let Some(segments) = &self.level.worms.segments[number] else {
            return false;
        };
        // Whichever comes first, they are consecutive iff the next is the other.
        segments
            .windows(2)
            .find(|pair| pair[0] == one || pair[0] == other)
            .is_some_and(|pair| pair[1] == if pair[0] == one { other } else { one })
    }

    /// The number of segments behind the head of long worm `monster`.
    /// C: worm.c:count_wsegs()
    pub fn count_worm_segments(&self, monster: MonsterId) -> i32 {
        let wnum = self.monsters.get(monster).worm_number as usize;
        if wnum == 0 {
            return 0;
        }
        self.level.worms.segments[wnum]
            .as_ref()
            .map_or(0, |s| s.len() as i32 - 1)
    }

    /// A random good position next to (`x`, `y`) for monster `monster`.
    /// C: trap.c:rnd_nextto_goodpos()
    pub fn random_good_position_next_to(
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
        for dir in dirs {
            let (next_x, next_y) = (x + XDIR[dir], y + YDIR[dir]);
            if self.good_position(next_x, next_y, Some(&m), 0) {
                return Some(Coord {
                    x: next_x,
                    y: next_y,
                });
            }
        }
        None
    }

    /// Lays long worm `worm`'s tail out from (`x`, `y`) in random
    /// directions, dropping the segments there is no room for.
    ///
    /// C reports a worm number without a tail with impossible().
    /// C: worm.c:place_worm_tail_randomly()
    /// C: worm.c:toss_wsegs()
    pub fn place_worm_tail_randomly(&mut self, worm: MonsterId, x: i16, y: i16) {
        let m = self.monsters.get(worm);
        let wnum = m.worm_number as usize;
        let (monster_x, monster_y) = (m.x, m.y);
        let Some(old) = self.level.worms.segments[wnum].clone() else {
            return;
        };
        if old.len() == 1 {
            self.level.worms.segments[wnum] = Some(vec![Coord {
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
        let (mut ox, mut oy) = (x, y);
        let mut tossed = Vec::new();
        for i in 0..rest.len() {
            match self.random_good_position_next_to(ox, oy, worm) {
                Some(pos) => {
                    self.level.monster_at[pos.x as usize * ROWNO + pos.y as usize] = Some(worm);
                    ox = pos.x;
                    oy = pos.y;
                    placed.push(pos);
                }
                None => {
                    tossed.extend_from_slice(&rest[i..]);
                    break;
                }
            }
        }
        for seg in tossed {
            if seg.x != 0 && (seg.x as usize) < COLNO {
                self.level.monster_at[seg.x as usize * ROWNO + seg.y as usize] = None;
            }
        }
        let mut segs: Vec<Coord> = placed.into_iter().rev().collect();
        segs.push(Coord { x, y });
        self.level.worms.segments[wnum] = Some(segs);
    }
}

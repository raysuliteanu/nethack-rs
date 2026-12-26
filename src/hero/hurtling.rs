// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dothrow.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Hurtling through the air.
//!
//! C: dothrow.c

use crate::dungeon::level::{D_ISOPEN, Terrain};
use crate::game::{Game, MonsterId};
use crate::monster::traits::Creature;
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// Steps along the line from `source` to `destination` until `check` says to stop:
/// if it did, the spot before that.
/// C: dothrow.c:walk_path()
pub(crate) fn walk_path(
    source: Coord,
    destination: Coord,
    mut check: impl FnMut(i16, i16) -> bool,
) -> Option<Coord> {
    // Bresenham's line algorithm, along the longer axis.
    let (dx, dy) = (destination.x - source.x, destination.y - source.y);
    let (x_change, y_change) = (if dx < 0 { -1 } else { 1 }, if dy < 0 { -1 } else { 1 });
    let (dx, dy) = (dx.abs(), dy.abs());
    let (mut x, mut y) = (source.x, source.y);
    let mut err = 0;
    for _ in 0..dx.max(dy) {
        let previous = Coord { x, y };
        if dx < dy {
            y += y_change;
            err += dx << 1;
            if err > dy {
                x += x_change;
                err -= dy << 1;
            }
        } else {
            x += x_change;
            err += dy << 1;
            if err > dx {
                y += y_change;
                err -= dx << 1;
            }
        }
        if !check(x, y) {
            return Some(previous);
        }
    }
    None
}

impl Game {
    /// The hero flies a step through the air to (`x`, `y`), as part of a
    /// jump if `jumping`, with `range` steps left: false to stop.
    /// C: dothrow.c:hurtle_step()
    /// C: dothrow.c:hurtle_jump()
    pub(crate) fn hurtle_step(&mut self, range: &mut i32, x: i16, y: i16, jumping: bool) -> bool {
        if !crate::dungeon::level::is_on_map(x, y) {
            self.you_feel("the spirits holding you back.");
            return false;
        }
        if !self.level.in_out_region(x, y) || *range == 0 {
            return false;
        }
        let stopping_short = jumping && *range < 2;
        let at = Coord { x, y };
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.level.terrain_at(x, y);
        let diagonal = hero_x != x && hero_y != y;
        let you = self.hero.current_species;
        let squeezing = diagonal && self.bad_rock(you, hero_x, y) && self.bad_rock(you, x, hero_y);
        let passes = self.hero.has_property(PASSES_WALLS);
        let may_pass = !passes || self.level.may_pass_wall(x, y);
        if !passes || !may_pass {
            let door_mask = self
                .level
                .cell(at)
                .expect("is_on_map() was checked above")
                .door_flags;
            let open_door_diagonal =
                terrain == Terrain::Door && door_mask & D_ISOPEN != 0 && diagonal;
            let mut why = None;
            if terrain.is_obstructed() || self.level.closed_door(x, y) || open_door_diagonal {
                why = Some(if self.level.is_tree(terrain) {
                    "bumping into a tree"
                } else if terrain.is_obstructed() {
                    "bumping into a wall"
                } else if open_door_diagonal {
                    "bumping into a door frame"
                } else {
                    "bumping into a closed door"
                });
                if open_door_diagonal {
                    self.you("hit the door frame!");
                }
                self.print_message("Ouch!");
            } else if terrain == Terrain::IronBars {
                why = Some("crashing into iron bars");
                self.you("crash into some iron bars.  Ouch!");
            } else if self.level.object_kind_at(&self.objects, BOULDER, x, y) {
                why = Some("bumping into a boulder");
                self.you("bump into a boulder.  Ouch!");
            } else if !may_pass {
                why = Some("touching the edge of the universe");
                self.you("smack into something!");
            } else if squeezing {
                const WT_TOOMUCH_DIAGONAL: i32 = 600;
                let too_much = self.hero_extras.inventory.is_some()
                    && self.inventory_weight() + self.weight_cap() > WT_TOOMUCH_DIAGONAL;
                if too_much || self.catalog.monster_types[you.index()].is_big() {
                    why = Some("wedging into a narrow crevice");
                    let all = if too_much {
                        "and all your belongings "
                    } else {
                        ""
                    };
                    self.you(&format!("{all}get forcefully wedged into a crevice."));
                }
            }
            if let Some(why) = why {
                let damage = self.rng.roll(2 + *range);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By(why));
                self.wake_monsters_near(x, y, 10);
                return false;
            }
        }
        if let Some(monster) = self.level.monster_at_position(x, y) {
            self.hero_bumps_into(monster, x, y);
            return false;
        }
        if squeezing && self.sokoban_rules() {
            self.you("come to an abrupt halt!");
            return false;
        }
        // Caller has already determined that dragging the ball is allowed; if
        // ball is carried we might still need to drag the chain.
        if self.hero_extras.worn.ball.is_some()
            && let Some(drag) = self.drag_ball(Coord { x, y }, true)
        {
            self.settle_ball_and_chain(drag);
        }
        self.hero_on_new_position(x, y);
        self.update_location(hero_x, hero_y);
        self.recalculate_vision(1);
        self.flush_screen(true);
        if terrain != self.level.terrain_at(hero_x, hero_y) {
            self.switch_terrain();
        }
        self.check_special_room(false);
        if self.is_pool(x, y) && !self.hero.underwater {
            if self.level.is_water_wall(x, y)
                || !(jumping
                    || self.hero.levitation()
                    || self.flying()
                    || self.hero.water_walking(&self.topology))
            {
                // Couldn't move while hurtling; allow movement now so that
                // drowning will let the hero crawl out of the water.
                self.context.multi_turn = 0;
                self.hero_enters_water();
                return false;
            }
            if !self.topology.is_water_plane(self.hero.level) && !stopping_short {
                let what = an(if self.is_moat(x, y) { "moat" } else { "pool" });
                self.message_no_repeat(&format!("You move over {what}."));
            }
        } else if self.level.is_lava(x, y) && !stopping_short {
            self.message_no_repeat("You move over some lava.");
        }
        if let Some(t) = self.level.trap_at(at).filter(|_| !stopping_short) {
            let trap_type = self.level.traps[t].kind;
            let pit_or_hole = crate::dungeon::trap::is_pit(i32::from(trap_type))
                || crate::dungeon::trap::is_hole(i32::from(trap_type));
            match i32::from(trap_type) {
                MAGIC_PORTAL => {
                    self.trigger_trap(t, 0);
                    return false;
                }
                VIBRATING_SQUARE => {
                    self.print_message("The ground vibrates as you pass it.");
                    self.trigger_trap(t, 0); // Doesn't print messages.
                }
                FIRE_TRAP => self.trigger_trap(t, 0),
                _ if pit_or_hole && self.sokoban_rules() => {
                    // Air currents overcome the recoil in Sokoban; when
                    // jumping, the caller performs the last step.
                    if !jumping {
                        self.trigger_trap(t, 0);
                    }
                    *range = 0;
                    return true;
                }
                _ if self.level.traps[t].seen => {
                    let name = self.trap_name(trap_type, false);
                    self.you(&format!("pass right over {}.", an(&name)));
                }
                _ => {}
            }
        }
        *range = (*range - 1).max(0);
        if *range != 0 {
            self.window.delay_output();
        }
        true
    }

    /// The hero, flying through the air, runs into `monster` at (`x`, `y`).
    /// C: dothrow.c:hurtle_step()
    fn hero_bumps_into(&mut self, monster: MonsterId, x: i16, y: i16) {
        use crate::monster::names::{AUGMENT_IT, Article, NameSuppression, SUPPRESS_SADDLE};
        let shown = self.glyph_at(x, y);
        let shown =
            crate::display::glyph_is_monster(shown) || shown == crate::display::GLYPH_INVISIBLE;
        self.monsters.get_mut(monster).undetected = false;
        let saddle = if self.monsters.monster_given_name(monster).is_some() {
            SUPPRESS_SADDLE
        } else {
            NameSuppression::empty()
        };
        // Yields "someone" or "something" instead of "it" for unseen monster.
        let name = self.monster_name_with(monster, Article::A, None, saddle | AUGMENT_IT, false);
        if shown {
            self.you(&format!("bump into {name}."));
        } else {
            let him = self.monster_him_never_it(monster);
            self.you(&format!("find {name} by bumping into {him}."));
        }
        self.wake_up(monster, false);
        if !self.can_spot_monster(monster) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.map_invisible(x, y);
        }
        self.make_monster_angry(monster, false);
        let w = self.hero_extras.worn;
        let bare = w.shirt.is_none() && w.body_armor.is_none() && w.cloak.is_none();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.touch_petrifies() && bare {
            let name = an(t.names[2].expect("every monster type has a neuter name"));
            self.petrify_hero(&format!("bumping into {name}"));
        }
        self.wake_monsters_near(x, y, 10);
    }

    /// Whether monster `monster` can be pushed to (`x`, `y`).
    /// C: dothrow.c:will_hurtle()
    pub(crate) fn monster_can_hurtle(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        if !crate::dungeon::level::is_on_map(x, y) {
            return false;
        }
        let m = self.monsters.get(monster).clone();
        if self.monsters.monster_type_of(&self.catalog, monster).size >= MZ_HUGE
            || self.hero.stuck_to == Some(monster)
            || m.trapped
        {
            return false;
        }
        self.good_position(x, y, Some(&m), MM_IGNOREWATER | MM_IGNORELAVA)
    }

    /// Monster `monster` is sent `range` squares in direction (`dx`, `dy`).
    /// C: dothrow.c:mhurtle()
    pub(crate) fn monster_hurtles(&mut self, monster: MonsterId, dx: i32, dy: i32, range: i32) {
        self.wake_up(monster, !self.context.action.monster_moving);
        // At the very least, debilitate the monster.
        let m = self.monsters.get_mut(monster);
        m.movement = 0;
        m.stunned = true;
        // Is the monster stuck or too heavy to push?
        let m = self.monsters.get(monster).clone();
        if self.monsters.monster_type_of(&self.catalog, monster).size >= MZ_HUGE
            || self.hero.stuck_to == Some(monster)
            || m.trapped
        {
            if self.can_see_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} doesn't budge!"));
            }
            return;
        }
        // Make sure dx and dy are [-1,0,1].
        let (dx, dy) = (dx.signum(), dy.signum());
        if range == 0 || (dx == 0 && dy == 0) {
            return;
        }
        // Don't let grid bugs be hurtled diagonally.
        if dx != 0 && dy != 0 && m.species == PM_GRID_BUG {
            return;
        }
        // Undetected monster can be moved by your strike.
        if m.undetected {
            self.monsters.get_mut(monster).undetected = false;
            self.update_location(m.position.x, m.position.y);
        }
        if self.monsters.get(monster).appearance_kind() != 0 {
            self.reveal_mimic(monster);
        }
        // Send the monster along the path.
        let m = self.monsters.get(monster);
        let source = m.position;
        let destination = Coord {
            x: source.x + (dx * range) as i16,
            y: source.y + (dy * range) as i16,
        };
        walk_path(source, destination, |x, y| {
            self.monster_hurtle_step(monster, x, y)
        });
        let m = self.monsters.get(monster);
        if !m.is_dead() {
            let at = m.position;
            if self.level.trap_at(at).is_some() {
                self.trigger_monster_trap(monster, crate::monster::trap_effects::FORCEBUNGLE);
            } else {
                self.monster_in_liquid(monster);
            }
        }
    }

    /// Monster `monster`, flying through the air, comes to (`x`, `y`): whether
    /// it goes on.
    /// C: dothrow.c:mhurtle_step()
    fn monster_hurtle_step(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        use crate::monster::movement::TrapResult;
        if !crate::dungeon::level::is_on_map(x, y) {
            return false;
        }
        if self.monster_can_hurtle(monster, x, y)
            && self
                .level
                .monster_crosses_regions(&self.monsters, monster, x, y)
        {
            if self.hero.steed == Some(monster) {
                // Steed is hurtling, move hero which will also move steed.
                let hero = self.hero.position;
                self.hero.previous_position.x = hero.x;
                self.hero.previous_position.y = hero.y;
                self.hero_on_new_position(x, y);
                self.update_location(hero.x, hero.y); // Update old position.
                self.recalculate_vision(0); // New location => different lines of sight.
            } else {
                let m = self.monsters.get(monster);
                let (from_x, from_y) = (m.position.x, m.position.y);
                self.level.take_monster_off_map(from_x, from_y);
                self.update_location(from_x, from_y);
                self.monsters.place_monster(&mut self.level, monster, x, y);
                self.update_location(x, y);
            }
            self.flush_screen(true);
            self.window.delay_output();
            self.set_believed_hero_position(monster);
            if self.level.is_water_wall(x, y) {
                return false;
            }
            return self.trigger_monster_trap(monster, crate::monster::trap_effects::HURTLING)
                == TrapResult::Finished;
        }
        const BODY_ARMOR: [WornSlots; 3] = [W_ARMU, W_ARM, W_ARMC];
        let bare = |g: &Game, m: MonsterId| {
            BODY_ARMOR
                .iter()
                .all(|&mask| g.monsters.which_armor(&g.objects, m, mask).is_none())
        };
        let by_hero = !self.context.action.monster_moving;
        if let Some(other) = self
            .level
            .monster_at_position(x, y)
            .filter(|&m| m != monster)
        {
            if self.can_see_monster(monster) || self.can_see_monster(other) {
                let (name, whom) = self.in_call_order(
                    |g| g.monster_name_upper(monster),
                    |g| g.a_monster_name(other),
                );
                self.print_message(&format!("{name} bumps into {whom}."));
            }
            self.wake_up(other, by_hero);
            // Check whether either is turned to stone by touching the other.
            for (toucher, touched) in [(monster, other), (other, monster)] {
                if self
                    .monsters
                    .monster_type_of(&self.catalog, touched)
                    .touch_petrifies()
                    && bare(self, toucher)
                {
                    self.petrify_monster(toucher, by_hero);
                    let m = self.monsters.get(toucher);
                    let (x, y) = (m.position.x, m.position.y);
                    self.update_location(x, y);
                }
            }
        } else if self.hero.is_at(x, y) {
            // A monster has caused it to hurtle against hero.
            let name = self.monster_name_or_someone_upper(monster);
            self.print_message(&format!("{name} bumps into you."));
            self.stop_occupation();
            let w = self.hero_extras.worn;
            // The monster may turn to stone by touching the hero's form.
            if self.hero.is_polymorphed()
                && self.creature_type(Creature::Hero).touch_petrifies()
                && bare(self, monster)
            {
                self.petrify_monster(monster, true);
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.update_location(x, y);
            }
            if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .touch_petrifies()
                && w.shirt.is_none()
                && w.body_armor.is_none()
                && w.cloak.is_none()
            {
                use crate::monster::names::{Article, EXACT_NAME, SUPPRESS_NAME};
                let article = if self.monsters.get(monster).tameness != 0 {
                    Article::Your
                } else {
                    Article::A
                };
                let flags = EXACT_NAME | SUPPRESS_NAME;
                let name = self.monster_name_with(monster, article, Some("hurtling"), flags, false);
                self.petrify_hero(&format!("being hit by {name}"));
                let hero = self.hero.position;
                self.update_location(hero.x, hero.y);
            }
        }
        false
    }

    /// The hero flies through the air `range` spots in direction (`dx`,
    /// `dy`).
    /// C: dothrow.c:hurtle()
    pub(crate) fn hurtle(&mut self, dx: i32, dy: i32, range: i32, verbose: bool) {
        // The chain is stretched vertically, so you shouldn't be able to move
        // very far diagonally. Rather than bother with all of that, assume
        // that there is no slack in the chain for diagonal movement.
        if self
            .hero_extras
            .worn
            .ball
            .is_some_and(|ball| !self.objects.carried(ball))
        {
            self.you_feel("a tug from the iron ball.");
            self.set_multi_turn(0);
            return;
        }
        if self.hero.trap_turns != 0 {
            let hero = self.hero.position;
            let what = match self.hero.trap_type {
                crate::dungeon::trap::HOLD_WEB => "web",
                crate::dungeon::trap::HOLD_LAVA => {
                    self.hero
                        .hallucination_liquid(&self.program, &mut self.rng, "lava")
                }
                crate::dungeon::trap::HOLD_IN_FLOOR => self.surface(hero.x, hero.y),
                crate::dungeon::trap::HOLD_BURIED_BALL => "buried ball",
                _ => "trap",
            };
            self.you(&format!("are anchored by the {what}."));
            self.set_multi_turn(0);
            return;
        }
        // Make sure dx and dy are [-1,0,1].
        let (dx, dy) = (dx.signum(), dy.signum());
        if range == 0 || (dx == 0 && dy == 0) || self.hero.stuck_to.is_some() {
            return;
        }
        self.set_multi_turn(-range);
        self.context.loop_state.multi_reason = Some("moving through the air".to_owned());
        self.context.loop_state.can_move_message = Some(String::new());
        if verbose {
            let how = if range > 1 { "hurtle" } else { "float" };
            self.you(&format!("{how} in the opposite direction."));
        }
        // If we're in the midst of shooting multiple projectiles, stop.
        self.end_volley(true);
        let source = self.hero.position;
        let destination = Coord {
            x: source.x + (dx * range) as i16,
            y: source.y + (dy * range) as i16,
        };
        let mut range = range;
        walk_path(source, destination, |x, y| {
            self.hurtle_step(&mut range, x, y, false)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i16, y: i16) -> Coord {
        Coord { x, y }
    }

    /// Walks from `source` to `destination`, stopping at `stop`: the spots
    /// checked and what walk_path() returns.
    fn walk(source: Coord, destination: Coord, stop: Option<Coord>) -> (Vec<Coord>, Option<Coord>) {
        let mut seen = Vec::new();
        let result = walk_path(source, destination, |x, y| {
            seen.push(at(x, y));
            Some(at(x, y)) != stop
        });
        (seen, result)
    }

    /// C's walk_path() in dothrow.c: Bresenham's line along the longer
    /// axis, stepping the shorter one when twice the error passes the
    /// longer distance.
    #[test]
    fn paths_follow_c_s_bresenham_line() {
        assert_eq!(
            walk(at(0, 0), at(3, 0), None),
            (vec![at(1, 0), at(2, 0), at(3, 0)], None)
        );
        assert_eq!(
            walk(at(0, 0), at(4, 2), None),
            (vec![at(1, 0), at(2, 1), at(3, 1), at(4, 2)], None)
        );
        assert_eq!(
            walk(at(5, 5), at(4, 8), None),
            (vec![at(5, 6), at(4, 7), at(4, 8)], None)
        );
        assert_eq!(walk(at(2, 2), at(2, 2), None), (vec![], None));
    }

    /// C's walk_path() in dothrow.c gives back the spot before the one the
    /// check refused.
    #[test]
    fn a_refused_step_leaves_the_spot_before_it() {
        assert_eq!(
            walk(at(0, 0), at(5, 0), Some(at(3, 0))),
            (vec![at(1, 0), at(2, 0), at(3, 0)], Some(at(2, 0)))
        );
        assert_eq!(
            walk(at(2, 2), at(2, 0), Some(at(2, 1))),
            (vec![at(2, 1)], Some(at(2, 2)))
        );
    }
}

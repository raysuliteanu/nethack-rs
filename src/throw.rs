//! Hurtling through the air (`dothrow.c`). Throwing is Phase 9.2.
//!
//! C: dothrow.c

use crate::game::Game;
use crate::level::{Coord, Terrain};
use crate::object_names::an;
use crate::tables::ids::*;

const D_ISOPEN: u8 = 2;

/// Steps along the line from `src` to `dest` until `check` says to stop:
/// if it did, the spot before that.
/// C: dothrow.c:walk_path()
pub fn walk_path(
    src: Coord,
    dest: Coord,
    mut check: impl FnMut(i16, i16) -> bool,
) -> Option<Coord> {
    // Bresenham's line algorithm, along the longer axis.
    let (dx, dy) = (dest.x - src.x, dest.y - src.y);
    let (x_change, y_change) = (if dx < 0 { -1 } else { 1 }, if dy < 0 { -1 } else { 1 });
    let (dx, dy) = (dx.abs(), dy.abs());
    let (mut x, mut y) = (src.x, src.y);
    let mut err = 0;
    for _ in 0..dx.max(dy) {
        let prev = Coord { x, y };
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
            return Some(prev);
        }
    }
    None
}

impl Game {
    /// The hero flies a step through the air to (`x`, `y`), as part of a
    /// jump if `jumping`, with `range` steps left: false to stop.
    /// C: dothrow.c:hurtle_step()
    /// C: dothrow.c:hurtle_jump()
    pub fn hurtle_step(&mut self, range: &mut i32, x: i16, y: i16, jumping: bool) -> bool {
        if !crate::teleport::is_on_map(x, y) {
            self.you_feel("the spirits holding you back.");
            return false;
        }
        if !self.in_out_region(x, y) || *range == 0 {
            return false;
        }
        let stopping_short = jumping && *range < 2;
        let at = Coord { x, y };
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let ltyp = self.terrain_at(x, y);
        let diagonal = hero_x != x && hero_y != y;
        let you = self.hero.current_species;
        let squeezing = diagonal && self.bad_rock(you, hero_x, y) && self.bad_rock(you, x, hero_y);
        let passes = self.has_property(PASSES_WALLS);
        let may_pass = !passes || self.may_pass_wall(x, y);
        if !passes || !may_pass {
            let doormask = self.level.cell(at).expect("on the map").door_flags;
            let odoor_diag = ltyp == Terrain::Door && doormask & D_ISOPEN != 0 && diagonal;
            let mut why = None;
            if ltyp.is_obstructed() || self.closed_door(x, y) || odoor_diag {
                why = Some(if ltyp == Terrain::Tree {
                    "bumping into a tree"
                } else if ltyp.is_obstructed() {
                    "bumping into a wall"
                } else if odoor_diag {
                    "bumping into a door frame"
                } else {
                    "bumping into a closed door"
                });
                if odoor_diag {
                    self.you("hit the door frame!");
                }
                self.print_message("Ouch!");
            } else if ltyp == Terrain::IronBars {
                why = Some("crashing into iron bars");
                self.you("crash into some iron bars.  Ouch!");
            } else if self.object_kind_at(BOULDER, x, y) {
                why = Some("bumping into a boulder");
                self.you("bump into a boulder.  Ouch!");
            } else if !may_pass {
                why = Some("touching the edge of the universe");
                self.you("smack into something!");
            } else if squeezing {
                const WT_TOOMUCH_DIAGONAL: i32 = 600;
                let too_much = self.inventory.is_some()
                    && self.inventory_weight() + self.weight_cap() > WT_TOOMUCH_DIAGONAL;
                if too_much || self.monster_types[you as usize].is_big() {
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
                let dmg = self.rng.roll(2 + *range);
                let dmg = self.maybe_half_physical_damage(dmg);
                self.lose_hit_points(dmg, crate::end_of_game::Killer::By(why));
                self.wake_monsters_near(x, y, 10);
                return false;
            }
        }
        assert!(
            self.monster_at_position(x, y).is_none(),
            "bumping into monsters is Phase 8"
        );
        if squeezing && self.topology.in_sokoban(self.hero.level) {
            self.you("come to an abrupt halt!");
            return false;
        }
        assert!(self.worn.ball.is_none(), "the ball and chain are Phase 9.2");
        self.hero_on_new_position(x, y);
        self.update_location(hero_x, hero_y);
        self.recalculate_vision(1);
        self.flush_screen(true);
        if ltyp != self.terrain_at(hero_x, hero_y) {
            self.switch_terrain();
        }
        self.check_special_room(false);
        if self.is_pool(x, y) && !self.hero.underwater {
            assert!(
                !self.is_water_wall(x, y)
                    && (jumping || self.levitation() || self.flying() || self.water_walking()),
                "falling into water is Phase 9.1"
            );
            if !stopping_short {
                let what = an(if self.is_moat(x, y) { "moat" } else { "pool" });
                self.message_no_repeat(&format!("You move over {what}."));
            }
        } else if self.is_lava(x, y) && !stopping_short {
            self.message_no_repeat("You move over some lava.");
        }
        if let Some(t) = self.t_at(at).filter(|_| !stopping_short) {
            let ttyp = self.level.traps[t].kind;
            let pit_or_hole =
                crate::trap::is_pit(i32::from(ttyp)) || matches!(i32::from(ttyp), HOLE | TRAPDOOR);
            assert!(
                !matches!(i32::from(ttyp), MAGIC_PORTAL | VIBRATING_SQUARE | FIRE_TRAP),
                "triggering a trap (dotrap()) is Phase 9.1"
            );
            if pit_or_hole && self.topology.in_sokoban(self.hero.level) {
                assert!(jumping, "triggering a trap (dotrap()) is Phase 9.1");
                *range = 0;
                return true;
            }
            if self.level.traps[t].seen {
                let name = self.trap_name(ttyp, false);
                self.you(&format!("pass right over {}.", an(&name)));
            }
        }
        *range = (*range - 1).max(0);
        if *range != 0 {
            self.window.delay_output();
        }
        true
    }

    /// The hero flies through the air `range` spots in direction (`dx`,
    /// `dy`).
    /// C: dothrow.c:hurtle()
    pub fn hurtle(&mut self, dx: i32, dy: i32, range: i32, verbose: bool) {
        assert!(
            self.worn.ball.is_none() && self.hero.trap_turns == 0 && self.hero.stuck_to.is_none(),
            "a hero held back is Phase 9.1"
        );
        if range == 0 || (dx == 0 && dy == 0) {
            return;
        }
        self.set_multi_turn(-range);
        self.loop_state.multi_reason = Some("moving through the air".to_owned());
        self.loop_state.can_move_message = Some(String::new());
        if verbose {
            let how = if range > 1 { "hurtle" } else { "float" };
            self.you(&format!("{how} in the opposite direction."));
        }
        let src = self.hero.position;
        let dest = Coord {
            x: src.x + (dx * range) as i16,
            y: src.y + (dy * range) as i16,
        };
        let mut range = range;
        walk_path(src, dest, |x, y| self.hurtle_step(&mut range, x, y, false));
    }
}

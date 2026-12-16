//! Hurtling through the air (`dothrow.c`). Throwing is Phase 9.2.
//!
//! C: dothrow.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::hero_attack::BlowKind;
use crate::level::{Coord, Terrain};
use crate::monster_traits::Creature;
use crate::object_names::an;
use crate::tables::ids::*;

const D_ISOPEN: u8 = 2;

/// Steps along the line from `source` to `destination` until `check` says to stop:
/// if it did, the spot before that.
/// C: dothrow.c:walk_path()
pub fn walk_path(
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
        let terrain = self.terrain_at(x, y);
        let diagonal = hero_x != x && hero_y != y;
        let you = self.hero.current_species;
        let squeezing = diagonal && self.bad_rock(you, hero_x, y) && self.bad_rock(you, x, hero_y);
        let passes = self.has_property(PASSES_WALLS);
        let may_pass = !passes || self.may_pass_wall(x, y);
        if !passes || !may_pass {
            let door_mask = self.level.cell(at).expect("on the map").door_flags;
            let open_door_diagonal =
                terrain == Terrain::Door && door_mask & D_ISOPEN != 0 && diagonal;
            let mut why = None;
            if terrain.is_obstructed() || self.closed_door(x, y) || open_door_diagonal {
                why = Some(if terrain == Terrain::Tree {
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
                let damage = self.rng.roll(2 + *range);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By(why));
                self.wake_monsters_near(x, y, 10);
                return false;
            }
        }
        if let Some(monster) = self.monster_at_position(x, y) {
            self.hero_bumps_into(monster, x, y);
            return false;
        }
        if squeezing && self.topology.in_sokoban(self.hero.level) {
            self.you("come to an abrupt halt!");
            return false;
        }
        // Caller has already determined that dragging the ball is allowed; if
        // ball is carried we might still need to drag the chain.
        if self.worn.ball.is_some()
            && let Some(drag) = self.drag_ball(x, y, true)
        {
            self.settle_ball_and_chain(drag);
        }
        self.hero_on_new_position(x, y);
        self.update_location(hero_x, hero_y);
        self.recalculate_vision(1);
        self.flush_screen(true);
        if terrain != self.terrain_at(hero_x, hero_y) {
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
        if let Some(t) = self.trap_at(at).filter(|_| !stopping_short) {
            let trap_type = self.level.traps[t].kind;
            let pit_or_hole = crate::trap::is_pit(i32::from(trap_type))
                || matches!(i32::from(trap_type), HOLE | TRAPDOOR);
            assert!(
                !matches!(
                    i32::from(trap_type),
                    MAGIC_PORTAL | VIBRATING_SQUARE | FIRE_TRAP
                ),
                "triggering a trap (dotrap()) is Phase 9.1"
            );
            if pit_or_hole && self.topology.in_sokoban(self.hero.level) {
                assert!(jumping, "triggering a trap (dotrap()) is Phase 9.1");
                *range = 0;
                return true;
            }
            if self.level.traps[t].seen {
                let name = self.trap_name(trap_type, false);
                self.you(&format!("pass right over {}.", an(&name)));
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
        use crate::monster_names::{AUGMENT_IT, Article, SUPPRESS_SADDLE};
        let shown = self.glyph_at(x, y);
        let shown =
            crate::display::glyph_is_monster(shown) || shown == crate::display::GLYPH_INVISIBLE;
        self.monsters.get_mut(monster).undetected = false;
        let saddle = if self.monster_given_name(monster).is_some() {
            SUPPRESS_SADDLE
        } else {
            0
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
            let (x, y) = (m.x, m.y);
            self.map_invisible(x, y);
        }
        self.make_monster_angry(monster, false);
        let w = self.worn;
        let bare = w.shirt.is_none() && w.body_armor.is_none() && w.cloak.is_none();
        let t = self.monster_type_of(monster);
        if t.touch_petrifies() && bare {
            let name = an(t.names[2].expect("a name"));
            self.petrify_hero(&format!("bumping into {name}"));
        }
        self.wake_monsters_near(x, y, 10);
    }

    /// Whether monster `monster` can be pushed to (`x`, `y`).
    /// C: dothrow.c:will_hurtle()
    pub fn monster_can_hurtle(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        if !crate::teleport::is_on_map(x, y) {
            return false;
        }
        let m = self.monsters.get(monster).clone();
        if self.monster_type_of(monster).size >= MZ_HUGE
            || self.hero.stuck_to == Some(monster)
            || m.trapped
        {
            return false;
        }
        self.good_position(x, y, Some(&m), MM_IGNOREWATER | MM_IGNORELAVA)
    }

    /// Monster `monster` is sent `range` squares in direction (`dx`, `dy`).
    /// C: dothrow.c:mhurtle()
    pub fn monster_hurtles(&mut self, monster: MonsterId, dx: i32, dy: i32, range: i32) {
        self.wake_up(monster, !self.action_context.monster_moving);
        // At the very least, debilitate the monster.
        let m = self.monsters.get_mut(monster);
        m.movement = 0;
        m.stunned = true;
        // Is the monster stuck or too heavy to push?
        let m = self.monsters.get(monster).clone();
        if self.monster_type_of(monster).size >= MZ_HUGE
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
            self.update_location(m.x, m.y);
        }
        if self.monsters.get(monster).appearance_kind() != 0 {
            self.reveal_mimic(monster);
        }
        // Send the monster along the path.
        let m = self.monsters.get(monster);
        let source = Coord { x: m.x, y: m.y };
        let destination = Coord {
            x: source.x + (dx * range) as i16,
            y: source.y + (dy * range) as i16,
        };
        walk_path(source, destination, |x, y| {
            self.monster_hurtle_step(monster, x, y)
        });
        let m = self.monsters.get(monster);
        if !m.is_dead() {
            let at = Coord { x: m.x, y: m.y };
            if self.trap_at(at).is_some() {
                self.trigger_monster_trap(monster, crate::monster_trap::FORCEBUNGLE);
            } else {
                self.monster_in_liquid(monster);
            }
        }
    }

    /// Monster `monster`, flying through the air, comes to (`x`, `y`): whether
    /// it goes on.
    /// C: dothrow.c:mhurtle_step()
    fn monster_hurtle_step(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        use crate::monster_movement::TrapResult;
        if !crate::teleport::is_on_map(x, y) {
            return false;
        }
        if self.monster_can_hurtle(monster, x, y) && self.monster_crosses_regions(monster, x, y) {
            if self.hero.steed == Some(monster) {
                // Steed is hurtling, move hero which will also move steed.
                let hero = self.hero.position;
                self.hero.previous_x = hero.x;
                self.hero.previous_y = hero.y;
                self.hero_on_new_position(x, y);
                self.update_location(hero.x, hero.y); // Update old position.
                self.recalculate_vision(0); // New location => different lines of sight.
            } else {
                let m = self.monsters.get(monster);
                let (from_x, from_y) = (m.x, m.y);
                self.take_monster_off_map(from_x, from_y);
                self.update_location(from_x, from_y);
                self.place_monster(monster, x, y);
                self.update_location(x, y);
            }
            self.flush_screen(true);
            self.window.delay_output();
            self.set_believed_hero_position(monster);
            if self.is_water_wall(x, y) {
                return false;
            }
            return self.trigger_monster_trap(monster, crate::monster_trap::HURTLING)
                == TrapResult::Finished;
        }
        const BODY_ARMOR: [i64; 3] = [W_ARMU, W_ARM, W_ARMC];
        let bare = |g: &Game, m: MonsterId| {
            BODY_ARMOR
                .iter()
                .all(|&mask| g.which_armor(m, mask).is_none())
        };
        let by_hero = !self.action_context.monster_moving;
        if let Some(other) = self.monster_at_position(x, y).filter(|&m| m != monster) {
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
                if self.monster_type_of(touched).touch_petrifies() && bare(self, toucher) {
                    self.petrify_monster(toucher, by_hero);
                    let m = self.monsters.get(toucher);
                    let (x, y) = (m.x, m.y);
                    self.update_location(x, y);
                }
            }
        } else if self.hero_at(x, y) {
            // A monster has caused it to hurtle against hero.
            let name = self.monster_name_or_someone_upper(monster);
            self.print_message(&format!("{name} bumps into you."));
            self.stop_occupation();
            let w = self.worn;
            // The monster may turn to stone by touching the hero's form.
            if self.hero_polymorphed()
                && self.creature_type(Creature::Hero).touch_petrifies()
                && bare(self, monster)
            {
                self.petrify_monster(monster, true);
                let m = self.monsters.get(monster);
                let (x, y) = (m.x, m.y);
                self.update_location(x, y);
            }
            if self.monster_type_of(monster).touch_petrifies()
                && w.shirt.is_none()
                && w.body_armor.is_none()
                && w.cloak.is_none()
            {
                use crate::monster_names::{Article, EXACT_NAME, SUPPRESS_NAME};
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
    pub fn hurtle(&mut self, dx: i32, dy: i32, range: i32, verbose: bool) {
        // The chain is stretched vertically, so you shouldn't be able to move
        // very far diagonally. Rather than bother with all of that, assume
        // that there is no slack in the chain for diagonal movement.
        if self.worn.ball.is_some_and(|ball| !self.carried(ball)) {
            self.you_feel("a tug from the iron ball.");
            self.set_multi_turn(0);
            return;
        }
        if self.hero.trap_turns != 0 {
            let hero = self.hero.position;
            let what = match self.hero.trap_type {
                crate::trap::TT_WEB => "web",
                crate::trap::TT_LAVA => self.hallucination_liquid("lava"),
                crate::trap::TT_INFLOOR => self.surface(hero.x, hero.y),
                crate::trap::TT_BURIEDBALL => "buried ball",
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
        self.loop_state.multi_reason = Some("moving through the air".to_owned());
        self.loop_state.can_move_message = Some(String::new());
        if verbose {
            let how = if range > 1 { "hurtle" } else { "float" };
            self.you(&format!("{how} in the opposite direction."));
        }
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

    /// Wielded `weapon`, a polearm or grappling hook, hits or misses `monster`
    /// from afar. Throwing is Phase 9.2.
    /// C: dothrow.c:thitmonst()
    pub fn hero_hits_from_afar(&mut self, monster: MonsterId, weapon: ObjectId) {
        // Differences from melee weapons: dexterity still gives a bonus, but
        // strength does not; there's a base -1 to hit; no bonuses for fleeing
        // or stunned targets; not affected by traps; distance and monster size
        // affect chance to hit.
        let level = if self.hero_polymorphed() {
            i32::from(self.creature_type(Creature::Hero).level)
        } else {
            self.hero.experience_level
        };
        let mut bonus = -1
            + self.luck()
            + self.monster_armor_class(monster)
            + i32::from(self.hero.to_hit_bonus)
            + level;
        bonus += match i32::from(self.current_attribute(A_DEX)) {
            ..4 => -3,
            4 | 5 => -2,
            6 | 7 => -1,
            8..14 => 0,
            dexterity => dexterity - 14,
        };
        // Polearms get a distance penalty even when wielded; it's hard to hit
        // at a distance.
        let m = self.monsters.get(monster);
        let (at, x, y) = (self.hero.position, m.x, m.y);
        let distance = crate::util::chebyshev_distance(at.x, at.y, x, y);
        bonus += (3 - distance).max(-4);
        bonus += self.missile_adjustment(monster, weapon, true);
        if self.monster_type_of(monster).is_orc()
            && self.hero_counts_as(PM_ELF, crate::tables::MonsterType::is_elf)
        {
            bonus += 1;
        }
        let roll = self.rng.roll(20);
        bonus += self.skill_to_hit_bonus(Some(weapon));
        if bonus < roll {
            self.hero_misses_from_afar(monster, weapon, true);
            self.wake_up(monster, true);
            return;
        }
        let chops = self.is_axe(weapon);
        self.hero.conduct.weapon_hits += 1;
        if self.hero_hits_monster(monster, Some(weapon), BlowKind::Applied, roll)
            && self.monsters.get(monster).worm_number != 0
        {
            let at = self.projectile_position;
            self.cut_worm(monster, at.x, at.y, chops);
        }
        self.exercise(A_DEX, true);
        if self.objects.contains(weapon) {
            self.defender_affects_object(Creature::Monster(monster), weapon, None);
        }
    }

    /// `weapon` misses `monster`, and may wake it.
    /// C: dothrow.c:tmiss()
    fn hero_misses_from_afar(&mut self, monster: MonsterId, weapon: ObjectId, wakes: bool) {
        let what = self.object_name(weapon);
        // If the target can't be seen or doesn't look like a valid target,
        // avoid "the arrow misses it".
        let disguised = !matches!(
            self.monsters.get(monster).appearance_kind(),
            crate::monster_creation::APPEARANCE_NOTHING
                | crate::monster_creation::APPEARANCE_MONSTER
        );
        if !self.can_see_monster(monster) || disguised {
            let what = self.the_upper(&what);
            let miss = self.object_tense(weapon, "miss");
            self.print_message(&format!("{what} {miss}."));
        } else {
            self.report_missile(&what, monster, "miss", ".");
        }
        if wakes && self.rng.below(3) == 0 {
            self.wake_up(monster, true);
        }
    }

    /// Whether `object` is a weapon meant to be thrown.
    /// C: dothrow.c:throwing_weapon()
    pub(crate) fn is_throwing_weapon(&self, object: ObjectId) -> bool {
        const PIERCE: u8 = 1;
        let o = self.objects.get(object);
        let t = &self.object_types.types[o.kind as usize];
        self.is_missile(object)
            || (o.class == WEAPON_CLASS && t.subtype == P_SPEAR)
            // Daggers and knife (excludes scalpel).
            || (self.is_blade(object) && !self.is_sword(object) && t.direction & PIERCE != 0)
            || matches!(o.kind, WAR_HAMMER | AKLYS)
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from hack.c, region.c, cmd.c, do_wear.c,
// apply.c and mon.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What arriving at a spot does: regions, hiding, spot effects, sinks and
//! terrain changes.
//! C: hack.c
//! C: region.c
//! C: cmd.c
//! C: do_wear.c
//! C: apply.c
//! C: mon.c

use crate::dungeon::level::{Level, Terrain};
use crate::game::{Context, Game};
use nethack_data::tables::WornSlots;

impl Game {
    /// Stepping near buried zombie corpses hurries them.
    /// C: hack.c:disturb_buried_zombies()
    pub(crate) fn disturb_buried_zombies(&mut self, x: i16, y: i16) {
        for o in self.objects.object_chain(self.level.buried_objects) {
            let item = self.objects.get(o);
            if item.kind == nethack_data::tables::ids::CORPSE
                && item.timer_count != 0
                && (x - 1..=x + 1).contains(&item.position.x)
                && (y - 1..=y + 1).contains(&item.position.y)
                && self
                    .level_extras
                    .peek_timer(crate::timer::ZOMBIFY_MON, crate::timer::TimerArg::Object(o))
                    > 0
            {
                let arg = crate::timer::TimerArg::Object(o);
                let t = self.stop_timer(crate::timer::ZOMBIFY_MON, arg);
                self.start_timer(
                    (t * 2 / 3).max(1),
                    crate::timer::TIMER_OBJECT,
                    crate::timer::ZOMBIFY_MON,
                    arg,
                );
            }
        }
    }

    /// The hero hides under an object, if the hero's form can.
    /// C: mon.c:hideunder()
    pub(crate) fn hero_hide_under(&mut self) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let at = nethack_data::support::coord::Coord { x, y };
        // Not while holding or held, trapped, or at a trap that isn't a
        // pit.
        // Holding or being held does not matter to the hero.
        let undetected = if self.hero.trap_turns != 0
            || self
                .level
                .trap_at(at)
                .is_some_and(|t| !crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)))
        {
            false
        } else if you.symbol == nethack_data::tables::ids::S_EEL {
            // Aquatic creatures only hide under water, not under objects.
            self.is_pool(x, y)
                && !self.topology.is_named(self.hero.level, "water")
                && (!self.underwater() || !self.display.vision.could_see(x, y))
        } else if you.hides_under()
            && let Some(top) = self.level.objects_at[crate::dungeon::level::cell_index(x, y)]
            && self.objects.can_hide_under_object(&self.level, top)
            && !(self.is_pool(x, y) || self.level.is_lava(x, y))
        {
            // Can't hide under cockatrice corpses alone.
            self.resists_stoning(crate::monster::traits::Creature::Hero)
                || self
                    .objects
                    .next_here_chain(Some(top))
                    .into_iter()
                    .any(|o| !self.objects.is_petrifying_corpse(&self.catalog, o))
        } else {
            false
        };
        let old_undetected = self.hero.undetected;
        self.hero.undetected = undetected;
        if undetected != old_undetected {
            self.update_location(x, y);
        }
        undetected
    }

    /// What arriving at a spot does: water, rooms, traps and autopickup.
    /// C: hack.c:spoteffects()
    pub(crate) fn spot_effects(&mut self, pick: bool) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let at = nethack_data::support::coord::Coord {
            x: hero_x,
            y: hero_y,
        };
        let trap = self.level.trap_at(at);
        let kind_of = |g: &Self, t: usize| g.level.traps[t].kind;
        let spot_terrain = self.level.terrain_at(hero_x, hero_y);
        // Prevent recursion from affecting 'u.ux,u.uy' more than once, except
        // when reason is transformed terrain (ice -> water) or transformed
        // trap (land mine -> pit).
        let guard = self.context.loop_state.arriving;
        if guard.depth != 0
            && guard.at == at
            && guard.terrain == Some(spot_terrain)
            && guard
                .trap
                .zip(trap)
                .is_none_or(|(old, trap)| kind_of(self, trap) == old)
        {
            return;
        }
        // Being in lava already has its own recursion.
        if self.options.instance_flags.in_lava_effects != 0 {
            return;
        }
        let arriving = &mut self.context.loop_state.arriving;
        arriving.depth += 1;
        arriving.terrain = Some(spot_terrain);
        arriving.at = at;
        self.arrive_at_spot(pick, trap, spot_terrain);
        let arriving = &mut self.context.loop_state.arriving;
        arriving.depth -= 1;
        if arriving.depth == 0 {
            arriving.terrain = None;
            arriving.at = nethack_data::support::coord::Coord::default();
        }
    }

    /// C: hack.c:spoteffects()
    fn arrive_at_spot(&mut self, pick: bool, trap: Option<usize>, spot_terrain: Terrain) {
        use crate::hero::attributes::TIMEOUT;
        use nethack_data::tables::ids::{I_SPECIAL, LEVITATION};
        let (mut pick, mut trap) = (pick, trap);
        let (x0, y0) = (self.hero.previous_position.x, self.hero.previous_position.y);
        if spot_terrain != self.level.terrain_at(x0, y0)
            || self.options.instance_flags.terrain_type == MAX_TYPE
        {
            self.switch_terrain();
        }
        if self.pool_effects(true) {
            return;
        }
        self.check_special_room(false);
        let hero = self.hero.position;
        if self.level.terrain_at(hero.x, hero.y) == Terrain::Sink && self.hero.levitation() {
            self.hero_falls_into_sink();
        }
        if !self.context.loop_state.dismounting {
            // If dismounting, check again later. If levitation is due to time
            // out at the end of this turn, allowing it to do so could give the
            // perception that a trap here is being triggered twice, so adjust
            // the timeout to prevent that.
            let p = self.hero.properties[LEVITATION];
            if trap.is_some()
                && p.intrinsic & TIMEOUT == 1
                && p.extrinsic.is_empty()
                && p.intrinsic & !(I_SPECIAL | TIMEOUT) == 0
            {
                if self.rng.below(2) != 0 {
                    self.hero.increment_intrinsic_timeout(LEVITATION, 1); // Defer timeout.
                } else if self.float_down(I_SPECIAL | TIMEOUT, WornSlots::empty()) {
                    // Timeout early; levitation has ended, and float_down()
                    // has already set off the trap and picked things up.
                    trap = None;
                    pick = false;
                }
            }
            let kind = trap.map(|t| self.level.traps[t].kind);
            // If not a pit, pick up before triggering trap. If pit, trigger
            // trap before picking up.
            let pit = kind.is_some_and(|k| crate::dungeon::trap::is_pit(i32::from(k)));
            if pick && !pit {
                self.pickup(1);
            }
            if let (Some(trap), Some(kind)) = (trap, kind)
                && self.context.loop_state.arriving.trap != Some(kind)
            {
                self.context.loop_state.arriving.trap = Some(kind);
                let flags = if self.options.instance_flags.failing_untrap != 0 {
                    crate::monster::trap_effects::FAILEDUNTRAP
                } else {
                    0
                };
                self.trigger_trap(trap, flags); // Fall into arrow trap, etc.
                self.context.loop_state.arriving.trap = None;
            }
            if pick && pit {
                self.pickup(1);
            }
        }
        // Warning alerts you to ice danger.
        let hero = self.hero.position;
        if self.hero.warning() && self.level.is_ice(hero.x, hero.y) {
            match self
                .level_extras
                .spot_time_left(&self.clock, hero, crate::timer::MELT_ICE_AWAY)
            {
                0 | 15.. => {}
                10.. => self.print_message("The ice seems very soft and slushy."),
                5.. => self.print_message("You feel the ice shift beneath you!"),
                _ => self.print_message("The ice, is gonna BREAK!"), // The Dead Zone.
            }
        }
        let at = self.hero.position;
        self.monster_surprises_hero(at);
    }

    /// The levitating hero crashes onto a sink.
    /// C: hack.c:dosinkfall()
    fn hero_falls_into_sink(&mut self) {
        use crate::end_of_game::Killer;
        use crate::hero::attributes::TIMEOUT;
        use nethack_data::tables::ids::*;
        const FELL: Killer = Killer::Plain("fell onto a sink");
        let wears_boots = |g: &Self| {
            g.hero_extras
                .worn
                .boots
                .filter(|&b| g.objects.get(b).kind == LEVITATION_BOOTS)
        };
        let boots = wears_boots(self);
        let saved = self.hero.properties[LEVITATION];
        let innate = saved.intrinsic & (FROMOUTSIDE | FROMFORM) != 0;
        let blocked = saved.blocked == WornSlots::SPECIAL;
        let falls = !innate && !blocked && !self.hero.has_property(FLYING);
        if !falls {
            self.you(if innate || blocked {
                "wobble unsteadily for a moment."
            } else {
                "gain control of your flight."
            });
        } else {
            let p = &mut self.hero.properties[LEVITATION];
            p.extrinsic = WornSlots::empty();
            p.intrinsic = 0;
            self.you("crash to the floor!");
            let most = 25 - i32::from(self.current_attribute(A_CON));
            let damage = self.rng.range(8, most);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, FELL);
            self.exercise(A_DEX, false);
            self.self_touch(); // "Falling, you"
            let hero = self.hero.position;
            let pile = self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
            for object in self.objects.next_here_chain(pile) {
                if self.objects.is_weapon_or_tool(&self.catalog, object) {
                    let name = self.full_object_name(object);
                    self.you(&format!("fell on {name}."));
                    let damage = self.rng.roll(3);
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, FELL);
                    self.exercise(A_CON, false);
                }
            }
            let p = &mut self.hero.properties[LEVITATION];
            p.extrinsic = saved.extrinsic;
            p.intrinsic = saved.intrinsic;
        }
        if falls || boots.is_some() {
            // Interrupt (if any) donning of armor.
            self.stop_dressing(boots);
        }
        // Remove worn levitation items, without float_down() having any
        // effect.
        let p = &mut self.hero.properties[LEVITATION];
        p.extrinsic &= !W_ARTI;
        p.intrinsic &= !(I_SPECIAL | TIMEOUT);
        p.intrinsic += 1;
        for left in [true, false] {
            let ring = if left {
                self.hero_extras.worn.left_ring
            } else {
                self.hero_extras.worn.right_ring
            };
            if let Some(ring) = ring.filter(|&r| self.objects.get(r).kind == RIN_LEVITATION) {
                self.ring_off(ring, false);
                self.off_message(ring);
            }
        }
        // Recalculate in case the boots have come off.
        if let Some(boots) = wears_boots(self) {
            self.armor_off(crate::action::wear::ArmorSlot::Boots);
            self.off_message(boots);
        }
        self.hero.properties[LEVITATION].intrinsic -= 1;
        // Levitation's reign might have ended, so flying might resume.
        self.float_vs_flight();
    }

    /// The hero goes under water or leaves it, which may stop or resume
    /// levitation and flight.
    /// C: hack.c:set_uinwater()
    pub(crate) fn set_underwater(&mut self, underwater: bool) {
        if self.hero.underwater != underwater {
            self.hero.underwater = underwater;
            self.switch_terrain();
        }
    }

    /// Levitation and flight stop or resume as the terrain allows.
    /// C: hack.c:switch_terrain()
    pub(crate) fn switch_terrain(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.level.terrain_at(hero_x, hero_y);
        let blocks_levitation = terrain.is_obstructed()
            || self.level.closed_door(hero_x, hero_y)
            || terrain == Terrain::Water
            || terrain == Terrain::LavaWall;
        let (was_levitating, was_flying) = (self.hero.levitation(), self.flying());
        use nethack_data::tables::ids::{FLYING, LEVITATION};
        if blocks_levitation {
            if self.hero.levitation() {
                self.you_cant("levitate in here.");
            }
            self.hero.properties[LEVITATION].blocked |= WornSlots::FROM_OUTSIDE;
        } else if !self.hero.properties[LEVITATION].blocked.is_empty() {
            self.hero.properties[LEVITATION].blocked &= !WornSlots::FROM_OUTSIDE;
            if self.hero.levitation() || !self.hero.properties[LEVITATION].blocked.is_empty() {
                self.float_up();
            }
        }
        if blocks_levitation {
            if self.flying() {
                self.you_cant("fly in here.");
            }
            self.hero.properties[FLYING].blocked |= WornSlots::FROM_OUTSIDE;
        } else if !self.hero.properties[FLYING].blocked.is_empty() {
            self.hero.properties[FLYING].blocked &= !WornSlots::FROM_OUTSIDE;
            self.float_vs_flight();
            if self.flying() {
                self.you("start flying.");
            }
        }
        if self.hero.levitation() != was_levitating || self.flying() != was_flying {
            self.display.state.update_status = true;
        }
        if self.flags.terrainstatus {
            self.classify_terrain();
        }
    }

    /// Finds out what terrain the status line names, and has it shown if that
    /// changed and the hero is not running.
    /// C: hack.c:classify_terrain()
    pub(crate) fn classify_terrain(&mut self) {
        // After the types of terrain: what the status line tells apart.
        const FLOOR: i32 = 39;
        const GROUND: i32 = 40;
        const OPEN_DOOR: i32 = 41;
        const SHUT_DOOR: i32 = 42;
        const SWAMP: i32 = 43;
        const SUBMERGED: i32 = 44;
        const SEA: i32 = 45;
        const WATER_WALL: i32 = 46;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let is_at = |name| self.topology.is_named(self.hero.level, name);
        let at = crate::dungeon::level::cell_index(x, y);
        let seen = self.level.memory[at].last_seen_terrain;
        let kind = if self.underwater() {
            SUBMERGED
        } else {
            match seen {
                Terrain::Stone if self.level.arboreal => Terrain::Tree as i32,
                Terrain::Corridor | Terrain::Room if is_at("earth") => GROUND,
                Terrain::Corridor | Terrain::Room => FLOOR,
                Terrain::Door => {
                    let door = self.level.door_flags_at(x, y);
                    const SHUT: u8 = crate::dungeon::level::D_CLOSED
                        | crate::dungeon::level::D_LOCKED
                        | crate::dungeon::level::D_TRAPPED;
                    if door & crate::dungeon::level::D_ISOPEN != 0 {
                        OPEN_DOOR
                    } else if door & SHUT != 0 {
                        SHUT_DOOR
                    } else {
                        seen as i32
                    }
                }
                Terrain::DrawbridgeUp => match self.level.surface_at(x, y) {
                    Terrain::Stone | Terrain::Room => GROUND,
                    under => under as i32,
                },
                Terrain::Moat if is_at("medusa") => SEA,
                Terrain::Moat if is_at("juiblex") => SWAMP,
                Terrain::Water if !is_at("water") => WATER_WALL,
                _ => seen as i32,
            }
        };
        if kind != self.options.instance_flags.terrain_type {
            self.options.instance_flags.terrain_type = kind;
            if self.flags.terrainstatus && self.context.action.run_mode == 0 {
                self.display.state.update_status = true;
            }
        }
    }
}

impl Level {
    /// Checks entering and leaving regions; false if a region refuses.
    /// C: region.c:in_out_region()
    pub(crate) fn in_out_region(&mut self, x: i16, y: i16) -> bool {
        for region in &self.regions {
            if region.attached_to_hero {
                continue;
            }
            let inside = region.contains(x, y);
            let hero_inside = region.player_flags & crate::dungeon::region::REG_HERO_INSIDE != 0;
            assert!(
                (inside
                    && !hero_inside
                    && region.can_enter_callback == crate::dungeon::region::NO_CALLBACK)
                    || (!inside
                        && hero_inside
                        && region.can_leave_callback == crate::dungeon::region::NO_CALLBACK)
                    || inside == hero_inside,
                "no region checks who enters or leaves"
            );
        }
        for region in &mut self.regions {
            if region.attached_to_hero {
                continue;
            }
            let inside = region.contains(x, y);
            let hero_inside = region.player_flags & crate::dungeon::region::REG_HERO_INSIDE != 0;
            if hero_inside && !inside {
                region.player_flags &= !crate::dungeon::region::REG_HERO_INSIDE;
                assert!(
                    region.leave_callback == crate::dungeon::region::NO_CALLBACK,
                    "no region acts on who leaves"
                );
            }
        }
        for region in &mut self.regions {
            if region.attached_to_hero {
                continue;
            }
            let inside = region.contains(x, y);
            let hero_inside = region.player_flags & crate::dungeon::region::REG_HERO_INSIDE != 0;
            if !hero_inside && inside {
                region.player_flags |= crate::dungeon::region::REG_HERO_INSIDE;
                assert!(
                    region.enter_callback == crate::dungeon::region::NO_CALLBACK,
                    "no region acts on who enters"
                );
            }
        }
        true
    }
}

impl Context {
    /// Ends what moving away from something interrupts.
    /// C: cmd.c:reset_occupations()
    /// C: do_wear.c:reset_remarm()
    /// C: apply.c:reset_trapset()
    pub(crate) fn reset_occupations(&mut self) {
        self.action.takeoff.what = WornSlots::empty();
        self.action.takeoff.mask = WornSlots::empty();
        self.action.takeoff.disrobing[0] = 0;
        self.loop_state.trap_setting.object = None;
        self.reset_lock_work();
    }
}
/// No terrain type.
/// C: MAX_TYPE
const MAX_TYPE: i32 = 37;

/// Keeps the effects of arriving at a spot from coming about twice.
/// C: hack.c:spoteffects(), its static variables
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ArrivalGuard {
    depth: i32,
    at: nethack_data::support::coord::Coord,
    terrain: Option<Terrain>,
    /// The kind of the trap that is going off.
    trap: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::support::coord::Coord;
    use nethack_data::tables::ids::{FLYING, LEVITATION};

    /// C's set_uinwater() in hack.c calls switch_terrain() when the flag
    /// changes, so leaving water for terrain that does not block levitation
    /// and flight lifts the block the water put on both. Needs a whole
    /// `Game`: switch_terrain() reads the level under the hero.
    #[test]
    fn leaving_water_lifts_the_block_on_levitation_and_flight() {
        let mut game = Game::new(1, 1);
        game.hero.position = Coord { x: 10, y: 10 };
        game.level
            .cell_mut(game.hero.position)
            .expect("the place is on the map")
            .terrain = Terrain::Room;
        game.hero.underwater = true;
        game.hero.properties[LEVITATION].blocked = WornSlots::FROM_OUTSIDE;
        game.hero.properties[FLYING].blocked = WornSlots::FROM_OUTSIDE;

        game.set_underwater(false);

        assert!(!game.hero.underwater);
        assert!(game.hero.properties[LEVITATION].blocked.is_empty());
        assert!(game.hero.properties[FLYING].blocked.is_empty());

        // An unchanged flag does nothing, as in C.
        game.hero.properties[LEVITATION].blocked = WornSlots::FROM_OUTSIDE;
        game.set_underwater(false);
        assert_eq!(
            game.hero.properties[LEVITATION].blocked,
            WornSlots::FROM_OUTSIDE
        );
    }
}

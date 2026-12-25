// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from hack.c, mkmaze.c, monmove.c, cmd.c,
// mthrowu.c and dothrow.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Pasi Kallinen, 2016.
// NetHack may be freely redistributed.  See license for details.

//! Moving the hero one step (`domove()`), what can stop, divert or turn
//! the step into a fight, and looking around while running.
//! C: hack.c
//! C: mkmaze.c
//! C: monmove.c
//! C: cmd.c
//! C: mthrowu.c
//! C: dothrow.c

use super::{
    DIRS_ORD, DO_MOVE, DOMOVE_RUSH, DOMOVE_WALK, MOD_ENCUMBER, OVERLOADED, SLT_ENCUMBER, TEST_MOVE,
    TRAVP_GUESS, TRAVP_TRAVEL,
};
use crate::dungeon::level::Terrain;
use crate::game::{Game, Hero, MonsterId};
use crate::monster::MonsterStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::NO_MM_FLAGS;

impl Game {
    /// Under water, the hero is pushed aside, or is too heavy to get out:
    /// whether they get nowhere.
    /// C: hack.c:water_turbulence()
    fn water_stops_hero(&mut self) -> bool {
        if !self.hero.underwater {
            return false;
        }
        self.water_turbulence();
        if self.hero.dx == 0 && self.hero.dy == 0 {
            self.set_multi_turn(0);
            return true;
        }
        // Are we trying to move out of water while carrying too much?
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        let most = if self.swimming() {
            MOD_ENCUMBER
        } else {
            SLT_ENCUMBER
        };
        if crate::dungeon::level::is_on_map(x, y)
            && !self.is_pool(x, y)
            && !self.topology.is_water_plane(self.hero.level)
            && self.near_capacity() > most
        {
            self.you("are carrying too much to climb out of the water.");
            self.set_multi_turn(0);
            return true;
        }
        false
    }

    /// Moves the hero one step in direction (`u.dx`, `u.dy`), or does
    /// what bumping into the spot there does.
    /// C: hack.c:domove()
    /// C: mkmaze.c:maybe_adjust_hero_bubble()
    pub(crate) fn move_hero(&mut self) {
        let (from_x, from_y) = (self.hero.position.x, self.hero.position.y);
        self.context.loop_state.move_succeeded = 0;
        self.move_hero_core();
        if self.context.loop_state.move_succeeded & (DOMOVE_RUSH | DOMOVE_WALK) != 0 {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.maybe_smudge_engraving(from_x, from_y, hero_x, hero_y);
            self.hero_pushes_bubble();
        }
        self.context.move_attempt = 0;
        self.context.loop_state.kicked_location =
            nethack_data::support::coord::Coord { x: 0, y: 0 };
    }

    /// C: hack.c:maybe_smudge_engr()
    fn maybe_smudge_engraving(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        if self.can_reach_floor(true) {
            use crate::action::engrave::HEADSTONE;
            if self
                .level
                .engraving_at(x1, y1)
                .is_some_and(|e| self.level.engravings[e].kind != HEADSTONE)
            {
                let count = self.rng.roll(5) as i16;
                self.level
                    .wipe_engraving_at(&mut self.rng, x1, y1, count, false);
            }
            if (x2 != x1 || y2 != y1)
                && self
                    .level
                    .engraving_at(x2, y2)
                    .is_some_and(|e| self.level.engravings[e].kind != HEADSTONE)
            {
                let count = self.rng.roll(5) as i16;
                self.level
                    .wipe_engraving_at(&mut self.rng, x2, y2, count, false);
            }
        }
    }

    /// Whether the hero carries too much to move at all, saying so.
    /// C: hack.c:carrying_too_much()
    fn carrying_too_much(&mut self) -> bool {
        let load = self.near_capacity();
        let (hit_points, max_hit_points) = if self.hero.hero_polymorphed() {
            (
                self.hero.polymorph_hit_points,
                self.hero.polymorph_max_hit_points,
            )
        } else {
            (self.hero.hit_points, self.hero.max_hit_points)
        };
        let limit = if self.hero.hero_polymorphed() { 5 } else { 10 };
        if (load >= OVERLOADED
            || (load > SLT_ENCUMBER && hit_points < limit && hit_points != max_hit_points))
            && !self.topology.is_named(self.hero.level, "air")
        {
            if load < OVERLOADED {
                self.you("don't have enough stamina to move.");
                self.exercise(nethack_data::tables::ids::A_CON, false);
            } else {
                self.you("collapse under your load.");
            }
            self.set_multi_turn(0);
            return true;
        }
        false
    }

    /// C: hack.c:move_out_of_bounds()
    fn move_out_of_bounds(&mut self, x: i16, y: i16) -> bool {
        if !crate::dungeon::level::is_on_map(x, y) {
            if self.context.action.force_fight {
                return self.move_fight_empty(x, y);
            }
            if self.flags.mention_walls {
                let (mut dx, mut dy) = (self.hero.dx, self.hero.dy);
                let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
                if dx != 0 && dy != 0 {
                    // Only as far as possible diagonally in the very
                    // corner; else whichever direction is at its limit.
                    if crate::dungeon::level::is_on_map(x, hero_y) {
                        dx = 0;
                    } else if crate::dungeon::level::is_on_map(hero_x, y) {
                        dy = 0;
                    }
                }
                let direction =
                    crate::command::direction_name(crate::command::direction_from_delta(dx, dy));
                self.you(&format!(
                    "have already gone as far {direction} as possible."
                ));
            }
            self.set_multi_turn(0);
            self.context.action.hero_moved = false;
            return true;
        }
        false
    }

    /// Whether the hero's form cannot move, with a message.
    /// C: hack.c:u_rooted()
    pub(crate) fn hero_is_rooted(&mut self) -> bool {
        if self.catalog.monster_types[self.hero.current_species.index()].speed != 0 {
            return false;
        }
        let hero_level = self.hero.level;
        let floats = self.hero.levitation()
            || self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water");
        self.you(if floats {
            "are rooted in place."
        } else {
            "are rooted to the ground."
        });
        self.set_multi_turn(0);
        true
    }

    /// Some forms leave a cloud at (`x`, `y`), where the hero was.
    /// C: monmove.c:m_postmove_effect()
    fn hero_leaves_cloud(&mut self, x: i16, y: i16) {
        match self.hero.current_species {
            nethack_data::tables::ids::PM_HEZROU => self.create_gas_cloud(x, y, 1, 8), // Stench.
            // Harmless vapor.
            nethack_data::tables::ids::PM_STEAM_VORTEX => self.create_gas_cloud(x, y, 1, 0),
            _ => {}
        }
    }

    /// Sends an impaired hero in a random direction: true if there is
    /// none to go in.
    /// C: hack.c:impaired_movement()
    fn impaired_movement(&mut self) -> bool {
        if !self.hero.hero_maybe_impaired(&mut self.rng) {
            return false;
        }
        for _ in 0..=50 {
            self.hero.confused_direction(&mut self.rng, true);
            let x = self.hero.position.x + self.hero.dx as i16;
            let y = self.hero.position.y + self.hero.dy as i16;
            if crate::dungeon::level::is_on_map(x, y)
                && !self.bad_rock(self.hero.current_species, x, y)
            {
                return false;
            }
        }
        self.set_multi_turn(0);
        true
    }

    /// The hero's step, from the travel path to the arrival.
    /// C: hack.c:domove_core()
    /// C: hack.c:air_turbulence()
    /// C: hack.c:water_turbulence()
    fn move_hero_core(&mut self) {
        if self.context.action.travel {
            if !self.find_travel_path(TRAVP_TRAVEL) {
                self.find_travel_path(TRAVP_GUESS);
            }
            self.context.action.travel_first_step = false;
        }
        if self.carrying_too_much() {
            return;
        }
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            self.hero.dx = 0;
            self.hero.dy = 0;
            let m = self.monsters.get(engulfer);
            let (x, y) = (m.position.x, m.position.y);
            self.hero_on_new_position(x, y);
            return self.move_hero_to(x, y, Some(engulfer));
        }
        if self.air_turbulence() {
            return;
        }
        self.slippery_ice_fumbling();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.impaired_movement() {
            return;
        }
        // Turbulence might alter your actual destination.
        if self.water_stops_hero() {
            return;
        }
        let x = hero_x + self.hero.dx as i16;
        let y = hero_y + self.hero.dy as i16;
        if self.move_out_of_bounds(x, y) {
            return;
        }
        if self.avoid_running_into_trap_or_liquid(x, y) {
            return;
        }
        if self.fails_to_escape_holder(Coord { x, y }) {
            return;
        }
        let monster = self.level.monster_at_position(x, y);
        if let Some(monster) = monster
            && !self.is_safe_monster(monster)
            && self.context.action.run_mode != 0
        {
            // Don't attack if you're running, and can see it. It's fine to
            // displace pets, though.
            let hidden = matches!(
                self.monsters.get(monster).appearance_kind(),
                crate::monster::creation::APPEARANCE_FURNITURE
                    | crate::monster::creation::APPEARANCE_OBJECT
            ) && !self.hero.protected_from_shape_changers();
            if (!self.hero.blind() && self.monsters.monster_visible(&self.hero, monster) && !hidden)
                || self.senses_monster(monster)
            {
                self.set_multi_turn(0);
                self.context.action.hero_moved = false;
                return;
            }
        }

        self.move_hero_to(x, y, monster);
    }

    /// The hero steps to (`x`, `y`), where `monster` is, if any; inside an
    /// engulfer, that is where they are.
    /// C: hack.c:domove_core()
    fn move_hero_to(&mut self, x: i16, y: i16, monster: Option<MonsterId>) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        self.hero.previous_position.x = hero_x;
        self.hero.previous_position.y = hero_y;
        self.context.projectile_position = nethack_data::support::coord::Coord { x, y };
        let glyph = self.glyph_at(x, y);
        let mut displaces = false;
        if let Some(monster) = monster {
            // Don't stop travel when displacing pets.
            if !self.is_safe_monster(monster) || self.context.action.force_fight {
                self.set_multi_turn(0);
            }
            if self.bumps_into_monster(monster, glyph) {
                return;
            }
            displaces = self.monster_displaces_hero(monster, x, y);
            if !displaces && self.attacks_monster_ahead(monster) {
                return;
            }
        }
        let location = self
            .level
            .cell(nethack_data::support::coord::Coord { x, y })
            .expect("on the map")
            .terrain;
        if !displaces && !self.may_step_to(x, y, location) {
            return;
        }
        // Move ball and chain.
        let drag = if self.hero_extras.worn.ball.is_some() {
            match self.drag_ball(Coord { x, y }, true) {
                Some(drag) => Some(drag),
                None => return,
            }
        } else {
            None
        };
        if !self.level.in_out_region(x, y) {
            return;
        }
        // Tentatively move the hero; CLIPPING comes later.
        self.hero.position.x += self.hero.dx as i16;
        self.hero.position.y += self.hero.dy as i16;
        self.hero_leaves_cloud(hero_x, hero_y);
        if self.hero.steed.is_some() {
            self.monsters.steed_shares_position(&self.hero);
            self.exercise_riding();
        }
        // If safepet at destination then move the pet to the hero's previous
        // location. Ceiling-hiding pets are skipped, to be caught by the normal
        // falling-monster code.
        if displaces && let Some(monster) = self.level.monster_at_position(x, y) {
            self.monster_swaps_with_hero(monster, glyph);
        } else if let Some(monster) = self.level.monster_at_position(x, y)
            && self.is_safe_monster(monster)
            && !(self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_hider()
                && self.monsters.get(monster).undetected)
            && !self.swaps_with_pet(monster, x, y)
        {
            // Didn't move after all.
            self.hero.position.x = self.hero.previous_position.x;
            self.hero.position.y = self.hero.previous_position.y;
            self.set_multi_turn(0);
        }
        let (new_x, new_y) = (self.hero.position.x, self.hero.position.y);
        self.hero_on_new_position(new_x, new_y);

        self.context.reset_occupations();
        if self.context.action.run_mode != 0
            && self.context.action.run_mode < 8
            && (location == Terrain::Door || location.is_obstructed() || location.is_furniture())
        {
            self.set_multi_turn(0);
        }
        // The hero's tread may disturb nearby buried zombies.
        if !self.hero.levitation()
            && !self.flying()
            && !self.hero.stealth()
            && self.catalog.monster_types[self.hero.current_species.index()].corpse_weight as i32
                >= WT_ELF / 2
        {
            self.disturb_buried_zombies(new_x, new_y);
        }
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        if you.hides_under()
            || you.symbol == nethack_data::tables::ids::S_EEL
            || self.hero.dx != 0
            || self.hero.dy != 0
        {
            self.hero_hide_under();
        }
        // Mimics become noticeable if they move and are imitating something
        // that doesn't move.
        if (self.hero.dx != 0 || self.hero.dy != 0)
            && matches!(
                self.hero.appearance_type,
                crate::monster::creation::APPEARANCE_OBJECT
                    | crate::monster::creation::APPEARANCE_FURNITURE
            )
        {
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
        }
        self.pull_on_leashes(self.hero.previous_position);
        if self.hero.previous_position.x != new_x || self.hero.previous_position.y != new_y {
            // Let the caller know, so that it can smudge engravings.
            self.context.loop_state.move_succeeded |=
                self.context.move_attempt & (DOMOVE_RUSH | DOMOVE_WALK);
            self.hero.moved = true;
            // Clean the old position; vision_recalc() shows the new one.
            let (x0, y0) = (self.hero.previous_position.x, self.hero.previous_position.y);
            self.update_location(x0, y0);
            self.recalculate_vision(1);
            self.invocation_message();
        }
        if let Some(drag) = drag {
            self.settle_ball_and_chain(drag); // Put back ball and chain.
        }
        if self.hero.moved {
            self.spot_effects(true);
        }
        // Delay next move because of ball dragging; must come after we
        // finished picking up, in spoteffects().
        if drag.is_some_and(|drag| drag.delays) {
            self.set_multi_turn(-2);
            self.context.loop_state.multi_reason = Some("dragging an iron ball".to_owned());
            self.context.loop_state.can_move_message = Some(String::new());
        }
        self.run_mode_delay_output();
    }

    /// A monster that holds the hero may keep them from moving to `at`.
    /// C: hack.c:escape_from_sticky_mon()
    fn fails_to_escape_holder(&mut self, at: Coord) -> bool {
        let Some(holder) = self.hero.stuck_to else {
            return false;
        };
        let m = self.monsters.get(holder);
        if m.position == (at) {
            return false;
        }
        if !self.monsters.monster_next_to_hero(&self.hero, holder) {
            // Perhaps it fled (or was teleported or ... ).
            self.hero.set_hero_stuck_to(&mut self.display, None);
            return false;
        }
        if self.catalog.monster_types[self.hero.current_species.index()].sticks() {
            // The monster is stuck to the hero, not the hero to it.
            self.hero.set_hero_stuck_to(&mut self.display, None);
            let name = self.monster_name_your(holder);
            self.you(&format!("release {name}."));
            return false;
        }
        // If holder is asleep or paralyzed: 37.5% chance of getting away, 12.5%
        // chance of waking/releasing it; otherwise: 7.5% chance of getting
        // away. If holder is tame and there is no conflict, guaranteed escape.
        let can_move = m.can_move;
        let roll = self.rng.below(if can_move { 40 } else { 8 });
        if roll == 3 && !can_move {
            // It's free to move on next turn.
            let m = self.monsters.get_mut(holder);
            m.frozen_timeout = 1;
            m.sleeping = false;
        }
        let m = self.monsters.get(holder);
        let holds = self.hero.conflict() || m.confused || m.tameness == 0;
        let name = self.monster_name_your(holder);
        if roll >= 3 && holds {
            self.you(&format!("cannot escape from {name}!"));
            self.set_multi_turn(0);
            return true;
        }
        self.hero.set_hero_stuck_to(&mut self.display, None);
        self.you(&format!("pull free from {name}."));
        false
    }

    /// With the `m` prefix, the hero only bumps into `monster`.
    /// C: hack.c:domove_bump_mon()
    fn bumps_into_monster(&mut self, monster: MonsterId, glyph: i32) -> bool {
        if !self.context.action.no_pickup
            || self.context.action.travel
            || !(self.can_spot_monster(monster)
                || crate::display::glyph_is_invisible(glyph)
                || crate::interface::pick_position::glyph_is_warning(glyph))
        {
            return false;
        }
        let m = self.monsters.get(monster);
        let disguised = m.appearance_kind() != crate::monster::creation::APPEARANCE_NOTHING;
        let peaceful = m.peaceful;
        if disguised && !self.hero.protected_from_shape_changers() && !self.senses_monster(monster)
        {
            self.stumble_onto_mimic(monster);
        } else if peaceful && !self.hero.hallucination() {
            // "dog" or "Fido", no "invisible dog" or "it".
            let name = self.monster_exact_name(monster);
            self.print_message(&format!("Pardon me, {name}."));
        } else {
            let name = self.monster_name(monster);
            self.you(&format!("move right into {name}."));
        }
        true
    }

    /// Whether the hero, who has no monster in the way, goes on to (`x`, `y`),
    /// of `terrain`.
    /// C: hack.c:domove_core()
    fn may_step_to(&mut self, x: i16, y: i16, terrain: Terrain) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.context.action.force_fight {
            if let Some(weapon) = self
                .hero_extras
                .worn
                .weapon
                .filter(|_| terrain == Terrain::IronBars)
            {
                self.hero_hits_bars(weapon, x, y);
                return false;
            }
            let web = self
                .level
                .trap_at(nethack_data::support::coord::Coord { x, y })
                .filter(|&t| {
                    let trap = &self.level.traps[t];
                    trap.seen && i32::from(trap.kind) == nethack_data::tables::ids::WEB
                });
            if let Some(web) = web {
                self.hero_cuts_web(web);
                return false;
            }
        }
        if self.move_fight_empty(x, y) {
            return false;
        }
        self.unmap_invisible(x, y);
        if (self.hero.dx != 0 || self.hero.dy != 0) && self.steed_is_stuck(false) {
            self.set_multi_turn(0);
            return false;
        }
        if self.hero_is_rooted() {
            return false;
        }
        if self.flags.is_careful(crate::flags::PARANOID_TRAP)
            && self.avoid_trap_or_region(Coord { x, y })
        {
            return false;
        }
        if self.hero.trap_turns != 0 {
            let moved = self.hero_struggles(x, y);
            if self.hero.trap_turns == 0 {
                self.display.state.update_status = true;
                self.free_hero_from_trap(true); // Might resume levitation or flight.
            }
            // Might not have escaped, or did escape but remain in same spot.
            if !moved {
                return false;
            }
        }
        let (dx, dy) = (x - hero_x, y - hero_y);
        if !self.test_move(hero_x, hero_y, dx, dy, DO_MOVE) {
            if !self.context.action.door_opened {
                self.context.action.hero_moved = false;
                self.set_multi_turn(0);
            }
            return false;
        }
        if self.swim_move_danger(x, y) {
            self.context.action.hero_moved = false;
            self.set_multi_turn(0);
            return false;
        }
        true
    }

    /// The hero strikes iron bars at (`x`, `y`) with `weapon`.
    /// C: hack.c:domove_fight_ironbars()
    /// C: mthrowu.c:hit_bars(), for the hero's weapon
    /// C: dothrow.c:hero_breaks()
    fn hero_hits_bars(&mut self, weapon: crate::game::ObjectId, x: i16, y: i16) {
        let hero = self.hero.position;
        let mut object = weapon;
        if self
            .objects
            .break_test(&self.catalog, &mut self.rng, object)
        {
            if self.objects.get(object).quantity > 1 {
                object = self.split_object(object, 1);
            } else {
                self.set_weapon(None);
            }
            self.remove_from_inventory(object);
            let acid = self.objects.get(object).kind == nethack_data::tables::ids::POT_ACID;
            let in_view = !self.hero.blind();
            self.break_message(object, in_view);
            self.break_object(
                object,
                hero.x,
                hero.y,
                crate::action::drop::Breaker::HeroHolding,
            );
            if acid {
                self.acid_hits_bars(x, y);
            }
            return;
        }
        self.hero_batters_bars(object, Coord { x, y }, 40);
    }

    /// The hero's `object` hits the iron bars at `at` and may break them
    /// apart; `odds` are the odds against that for a weak hero.
    /// C: mthrowu.c:hit_bars()
    pub(crate) fn hero_batters_bars(
        &mut self,
        object: crate::game::ObjectId,
        at: Coord,
        odds: i32,
    ) {
        let Coord { x, y } = at;
        let loud = self.bars_clang(object);
        let mut noise = if loud { 4 * 4 } else { 0 };
        let o = self.objects.get(object);
        if matches!(
            o.kind,
            nethack_data::tables::ids::WAR_HAMMER | nethack_data::tables::ids::HEAVY_IRON_BALL
        ) {
            // An iron ball's weight is normally 480 but can be increased by
            // increments of 160.
            let bonus = if o.kind == nethack_data::tables::ids::HEAVY_IRON_BALL {
                o.weight as i32 / 160
            } else {
                i32::from(o.special)
            };
            let chance = odds - i32::from(self.condensed_strength()) - bonus;
            if self.rng.below(chance.max(2)) == 0 {
                self.you("break the bars apart!");
                self.dissolve_iron_bars(x, y);
                noise *= 2;
            }
        }
        if noise != 0 {
            self.wake_monsters_near(x, y, noise);
        }
    }

    /// The hero cuts through `web`, or tries to.
    /// C: hack.c:domove_fight_web()
    fn hero_cuts_web(&mut self, web: usize) {
        use nethack_data::tables::ids::{AD_FIRE, ART_STING, P_UNSKILLED};
        let at = self.level.traps[web].position;
        let weapon = self.hero_extras.worn.weapon;
        let skill = self.wielded_weapon_skill_type();
        // Restricted or unskilled: -1, basic: 0, skilled: 1, expert: 2, and so
        // on.
        let skill_bonus = i32::from(self.hero.skill_level(skill)).max(i32::from(P_UNSKILLED)) - 2;
        // Higher value is worse for player.
        let roll = self.rng.below(if weapon.is_some() {
            20
        } else {
            45 - 5 * skill_bonus
        });
        let sting = self.hero_extras.wields_artifact(&self.objects, ART_STING);
        let burns = weapon.is_some_and(|w| {
            self.objects
                .artifact_of(&self.catalog, w)
                .is_some_and(|a| a.attack.damage_type == AD_FIRE)
        });
        if let Some(weapon) = weapon.filter(|_| sting || burns) {
            // Guaranteed success.
            let name = self.bare_artifact_name(weapon);
            let how = if sting { "cuts" } else { "burns" };
            self.print_message(&format!("{name} {how} through the web!"));
        } else if let Some(weapon) = weapon.filter(|&w| {
            !self.objects.is_blade(&self.catalog, w)
                && (!self.hero.two_weapon
                    || !self
                        .hero_extras
                        .worn
                        .swap_weapon
                        .is_some_and(|s| self.objects.is_blade(&self.catalog, s)))
        }) {
            let what = self.useless_web_cutters(weapon);
            self.you_cant(&format!("cut a web with {what}!"));
            return;
        } else {
            let bonus = weapon.map_or(0, |w| i32::from(self.objects.get(w).special) + skill_bonus);
            if roll > i32::from(self.condensed_strength()) - 2 + bonus {
                let how = if weapon.is_some() { "hack" } else { "thrash" };
                self.you(&format!("{how} ineffectually at some of the strands."));
                return;
            }
            let how = if weapon.is_some() { "cut" } else { "punch" };
            self.you(&format!("{how} through the web."));
            // Doesn't break "never hit with a wielded weapon" conduct.
            self.use_skill(skill, 1);
        }
        self.delete_trap(web);
        self.update_location(at.x, at.y);
    }

    /// What the hero wields that doesn't cut webs: `weapon` and perhaps a
    /// second one.
    /// C: hack.c:domove_fight_web()
    fn useless_web_cutters(&mut self, weapon: crate::game::ObjectId) -> String {
        let plural = |word: &str| {
            String::from_utf8_lossy(&crate::object::names::grammar::make_plural(word.as_bytes()))
                .into_owned()
        };
        let first = self.objects.weapon_description(&self.catalog, weapon);
        let second = self
            .hero_extras
            .worn
            .swap_weapon
            .filter(|_| self.hero.two_weapon)
            .map(|w| {
                (
                    self.objects.weapon_description(&self.catalog, w),
                    self.objects.get(w).quantity,
                )
            });
        // Second weapon will only be mentioned if it has a different
        // description from primary.
        let other = second.as_ref().filter(|(name, _)| *name != first);
        let one = self.objects.get(weapon).quantity == 1;
        let what = if ["armor", "food", "venom"].contains(&first.to_ascii_lowercase().as_str()) {
            first.clone()
        } else if one && !(second.is_some() && other.is_none()) {
            crate::object::names::grammar::an(&first)
        } else {
            plural(&first)
        };
        match other {
            None => what,
            Some((name, 1)) => format!("{what} or {}", crate::object::names::grammar::an(name)),
            Some((name, _)) => format!("{what} or {}", plural(name)),
        }
    }

    /// Displacer beast `monster`, which the hero walks into, decides to swap
    /// places.
    /// C: hack.c:domove_attackmon_at()
    fn monster_displaces_hero(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        if !self.sees_target_ahead(monster) {
            return false;
        }
        let m = self.monsters.get(monster).clone();
        let (old_x, old_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy) = (self.hero.dx, self.hero.dy);
        let squeezes = |g: &Self, species: Species| {
            g.bad_rock(species, x, old_y) && g.bad_rock(species, old_x, y)
        };
        m.species == nethack_data::tables::ids::PM_DISPLACER_BEAST
            && self.rng.below(2) == 0
            && m.believed_hero_position == (Coord { x: old_x, y: old_y })
            && !m.is_helpless()
            && m.eating_timeout == 0
            && !m.trapped
            && self.hero.trap_turns == 0
            && self.hero.stuck_to.is_none()
            && self.hero.steed.is_none()
            && !(dx != 0
                && dy != 0
                && (self.hero.current_species == nethack_data::tables::ids::PM_GRID_BUG
                    || squeezes(self, m.species)
                    || squeezes(self, self.hero.current_species)))
            && self.good_position(
                old_x,
                old_y,
                Some(&m),
                nethack_data::tables::ids::GP_ALLOW_U,
            )
    }

    /// `monster` takes the place that the hero has just left for its own.
    /// C: hack.c:domove_core()
    fn monster_swaps_with_hero(&mut self, monster: MonsterId, glyph: i32) {
        let noticed = self.can_spot_monster(monster)
            || crate::display::glyph_is_invisible(glyph)
            || crate::interface::pick_position::glyph_is_warning(glyph);
        let hero = self.hero.position;
        let (old_x, old_y) = (self.hero.previous_position.x, self.hero.previous_position.y);
        self.level.take_monster_off_map(hero.x, hero.y);
        self.monsters
            .place_monster(&mut self.level, monster, old_x, old_y);
        self.update_location(hero.x, hero.y);
        self.update_location(old_x, old_y);
        // It still knows where hero is.
        let m = self.monsters.get_mut(monster);
        m.believed_hero_position.x = hero.x;
        m.believed_hero_position.y = hero.y;
        let name = if noticed {
            self.monster_name_your_upper(monster)
        } else {
            "Something".to_owned()
        };
        self.print_message(&format!("{name} swaps places with you..."));
        if !self.can_spot_monster(monster) {
            self.map_invisible(old_x, old_y);
        }
        // Monster chose to swap places; hero doesn't get any credit or blame
        // if something bad happens to it.
        self.context.action.monster_moving = true;
        if !self.monster_in_liquid(monster) {
            self.trigger_monster_trap(monster, crate::monster::movement::NO_TRAP_FLAGS);
        }
        self.context.action.monster_moving = false;
    }

    /// Whether the hero would attack `monster`, which is in the way.
    /// C: hack.c:domove_attackmon_at()
    fn sees_target_ahead(&self, monster: MonsterId) -> bool {
        // Only attack if we know it's there or if we used the 'F' command to
        // fight blindly or if it hides_under, in which case we call
        // do_attack() to print the Wait! message.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        self.context.action.force_fight
            || !self.monsters.get(monster).undetected
            || self.senses_monster(monster)
            || ((t.hides_under() || t.symbol == nethack_data::tables::ids::S_EEL)
                && !self.is_safe_monster(monster))
    }

    /// The hero attacks `monster`, which is in the way; false if they go on
    /// into its place.
    /// C: hack.c:domove_attackmon_at()
    fn attacks_monster_ahead(&mut self, monster: MonsterId) -> bool {
        self.sees_target_ahead(monster) && self.hero_attacks(monster)
    }

    /// The hero, who has tentatively moved to (`x`, `y`), swaps places with the
    /// pet or peaceful `monster` there; false if they cannot.
    /// C: hack.c:domove_swap_with_pet()
    fn swaps_with_pet(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        use crate::monster::movement::{NO_TRAP_FLAGS, TrapResult};
        use crate::monster::names::{Article, NameSuppression, SUPPRESS_SADDLE};
        use nethack_data::tables::ids::BOULDER;
        const TOO_HEAVY: i32 = 600;
        let (old_x, old_y) = (self.hero.previous_position.x, self.hero.previous_position.y);
        // Upstream bug UB-036 (docs/upstream-bugs.md): bug-compatible with C,
        // which looks where the hero is going, not where the pet is.
        let with_boulder = self.level.object_kind_at(&self.objects, BOULDER, x, y);
        // Seemimic/newsym should be done before moving hero, otherwise the
        // display code will draw the hero here before we possibly cancel the
        // swap below.
        self.hero.position = nethack_data::support::coord::Coord { x: old_x, y: old_y };
        self.monsters.get_mut(monster).undetected = false;
        if self.monsters.get(monster).appearance_kind()
            != crate::monster::creation::APPEARANCE_NOTHING
        {
            self.reveal_mimic(monster);
        }
        self.hero.position = nethack_data::support::coord::Coord { x, y }; // Resume swapping positions.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let trap = self
            .level
            .trap_at(nethack_data::support::coord::Coord { x, y })
            .filter(|_| self.monsters.get(monster).trapped);
        if trap.is_none() {
            self.monsters.get_mut(monster).trapped = false;
        }
        let trapped = trap.is_some();
        let in_pit = trap.is_some_and(|trap| {
            crate::dungeon::trap::is_pit(i32::from(self.level.traps[trap].kind))
        });
        if in_pit && self.level.object_kind_at(&self.objects, BOULDER, x, y) {
            // Can't swap places with pet pinned in a pit by a boulder.
            return false;
        }
        let diagonal = old_x != x && old_y != y;
        let load = self.monster_load(monster);
        let species = Species(t.index as i16);
        let peaceful = self.monsters.get(monster).peaceful;
        let why = if diagonal && species == nethack_data::tables::ids::PM_GRID_BUG {
            Some("can't move diagonally.".to_owned())
        } else if with_boulder
            && !(t.is_very_small()
                && (self.monsters.get(monster).inventory.is_none() || load <= TOO_HEAVY))
        {
            Some("won't fit into the same spot that you're at.".to_owned())
        } else if diagonal
            && self.bad_rock(species, x, old_y)
            && self.bad_rock(species, old_x, y)
            && (t.is_big() || load > TOO_HEAVY)
        {
            Some("won't fit through.".to_owned())
        } else if peaceful && let Some(trap) = trap {
            // All mtame are also mpeaceful, so this affects pets too.
            let kind = self.level.traps[trap].kind;
            let what = self.trap_name(kind, false);
            let what = if self.level.traps[trap].seen {
                format!("that {what}")
            } else {
                self.feel_trap(trap); // Show on map once mtmp is out of the way.
                crate::object::names::grammar::an(&what)
            };
            Some(format!("can't move out of {what}."))
        } else if peaceful && {
            let m = self.monsters.get(monster);
            let fixed = m.is_priest
                || m.is_shopkeeper
                || m.is_guard
                || species == nethack_data::tables::ids::PM_ORACLE
                || m.id == self.hero_extras.quest_status.leader_id; // These stay where they are.
            let m = m.clone();
            !self.good_position(old_x, old_y, Some(&m), NO_MM_FLAGS)
                || self
                    .level
                    .trap_at(nethack_data::support::coord::Coord { x: old_x, y: old_y })
                    .is_some()
                || fixed
        } {
            // Displacing peaceful into unsafe or trapped space, or trying to
            // displace quest leader, Oracle, shk, priest, or vault guard.
            Some("doesn't want to swap places.".to_owned())
        } else {
            None
        };
        if let Some(why) = why {
            let name = self.monster_name_your_upper(monster);
            self.you(&format!("stop.  {name} {why}"));
            if trapped && peaceful && why.starts_with("can't move out") {
                self.handle_tip(crate::interface::pick_position::TIP_UNTRAP_MONSTER);
            }
            return false;
        }
        self.monsters.get_mut(monster).trapped = false;
        self.level.take_monster_off_map(x, y);
        self.monsters
            .place_monster(&mut self.level, monster, old_x, old_y);
        self.update_location(x, y);
        self.update_location(old_x, old_y);
        let m = self.monsters.get(monster);
        let tame = m.tameness != 0;
        let named = self.monsters.monster_given_name(monster).is_some();
        let article = if tame {
            Article::Your
        } else if !named && !t.type_is_proper_name() {
            Article::The
        } else {
            Article::None
        };
        let name = self.monster_name_with(
            monster,
            article,
            (peaceful && !tame).then_some("peaceful"),
            if named {
                SUPPRESS_SADDLE
            } else {
                NameSuppression::empty()
            },
            false,
        );
        let how = if peaceful {
            "swap places with"
        } else {
            "frighten"
        };
        self.you(&format!("{how} {name}."));
        // Check for displacing it into pools and traps.
        let result = if self.monster_in_liquid(monster) {
            TrapResult::Killed
        } else {
            self.trigger_monster_trap(monster, NO_TRAP_FLAGS)
        };
        match result {
            TrapResult::Finished => {}
            TrapResult::Caught | TrapResult::Moved => {
                // There's already been a trap message, reinforce it.
                self.abuse_pet(monster);
                self.adjust_alignment(-3);
            }
            TrapResult::Killed => {
                // You killed your pet by direct action, so get experience and
                // possibly penalties.
                if self.hero.first_breach(|c| &mut c.kills) {
                    self.live_log(
                        crate::command::chronicle::LOG_CONDUCT,
                        "killed for the first time",
                    );
                }
                let dead = self.monsters.get(monster).clone();
                let killed = i32::from(self.catalog.monster_vitals[dead.species.index()].died);
                let experience = self.experience_for_kill(&dead, killed);
                self.more_experienced(experience, 0);
                self.check_new_experience_level(); // Will decide if you go up.
                // That's no way to treat a pet! Your god gets angry.
                if self.rng.below(4) != 0 {
                    self.you_feel("guilty about losing your pet like this.");
                    self.hero.god_anger += 1;
                    self.adjust_alignment(-15);
                }
            }
        }
        true
    }

    /// With `paranoid_confirm:trap`, whether the step into a visible gas
    /// cloud or a known trap needs confirming; true stops the move.
    /// C: hack.c:avoid_trap_andor_region()
    fn avoid_trap_or_region(&mut self, at: Coord) -> bool {
        let Coord { x, y } = at;
        let reckless = !self.context.action.no_pickup || self.context.action.run_mode != 0;
        if !self.hero.blind()
            && !self.hero.stunned()
            && !self.hero.confusion()
            && !self.hero.hallucination()
            && reckless
            && let Some(new_region) = self.level.visible_region_at(x, y)
            // From one cloud into another, only a poisonous one matters.
            && self
                .level.visible_region_at(self.hero.position.x, self.hero.position.y)
                .is_none_or(|old_region| self.level.region_damage(new_region) > 0 && self.level.region_damage(old_region) == 0)
        {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
            if self.test_move(hero_x, hero_y, dx, dy, TEST_MOVE) {
                let prompt = format!(
                    "{} into that {} cloud?",
                    self.hero_locomotion("step"),
                    self.level.cloud_kind(new_region)
                );
                let prompt = crate::object::names::grammar::capitalized(prompt);
                if !self.ask_if(crate::flags::PARANOID_CONFIRM, &prompt) {
                    self.set_multi_turn(0);
                    self.context.action.hero_moved = false;
                    return true;
                }
            }
        }
        if !self.hero.stunned()
            && !self.hero.confusion()
            && reckless
            && let Some(trap) = self
                .level
                .trap_at(nethack_data::support::coord::Coord { x, y })
                .filter(|&t| self.level.traps[t].seen)
        {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
            if self.test_move(hero_x, hero_y, dx, dy, TEST_MOVE) {
                return self.declines_to_enter_trap(trap);
            }
        }
        false
    }

    /// C: hack.c:slippery_ice_fumbling()
    fn slippery_ice_fumbling(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let on_ice = !self.hero.levitation() && self.level.is_ice(hero_x, hero_y);
        use crate::hero::attributes::TIMEOUT;
        use crate::monster::traits::Creature;
        use nethack_data::tables::ids::{FROMOUTSIDE, FUMBLING};
        let skater = self.hero.steed.map_or(Creature::Hero, Creature::Monster);
        let t = self.creature_type(skater);
        let sure_footed = || {
            self.hero_extras
                .worn
                .boots
                .is_some_and(|b| self.objects.looks_like(&self.catalog, b, "snow boots"))
                || self.resists_cold(skater)
                || self.flying()
                || t.is_floater()
                || t.is_clinger()
                || t.is_whirly()
        };
        if on_ice && !sure_footed() {
            let cold_resistant = self.hero.has_property(nethack_data::tables::ids::COLD_RES);
            if self.rng.below(if cold_resistant { 3 } else { 2 }) == 0 {
                let fumbling = &mut self.hero.properties[FUMBLING].intrinsic;
                // Slip on next move.
                *fumbling = ((*fumbling | FROMOUTSIDE) & !TIMEOUT) + 1;
            }
        } else {
            self.hero.properties[FUMBLING].intrinsic &= !FROMOUTSIDE;
        }
    }

    /// Whether running stops before a trap, or water or lava when blind.
    /// C: hack.c:avoid_running_into_trap_or_liquid()
    fn avoid_running_into_trap_or_liquid(&mut self, x: i16, y: i16) -> bool {
        let would_stop = self.context.action.run_mode >= 2;
        if self.context.action.run_mode == 0 {
            return false;
        }
        if self.avoid_moving_on_trap(x, y, would_stop)
            || (self.hero.blind() && self.avoid_moving_on_liquid(x, y, would_stop))
        {
            self.set_multi_turn(0);
            if would_stop {
                self.context.action.hero_moved = false;
            }
            return would_stop;
        }
        false
    }

    /// Whether to stop before a known trap at (`x`, `y`), saying so with
    /// `msg`.
    /// C: hack.c:avoid_moving_on_trap()
    fn avoid_moving_on_trap(&mut self, x: i16, y: i16, msg: bool) -> bool {
        let Some(t) = self
            .level
            .trap_at(nethack_data::support::coord::Coord { x, y })
        else {
            return false;
        };
        let trap = &self.level.traps[t];
        if trap.seen && i32::from(trap.kind) != nethack_data::tables::ids::VIBRATING_SQUARE {
            if msg && self.flags.mention_walls {
                let name = self.trap_name(trap.kind, false);
                self.interface.set_message_location(x, y);
                self.you(&format!(
                    "stop in front of {}.",
                    crate::object::names::grammar::an(&name)
                ));
            }
            return true;
        }
        false
    }

    /// Whether to stop before known water or lava at (`x`, `y`).
    /// C: hack.c:avoid_moving_on_liquid()
    fn avoid_moving_on_liquid(&mut self, x: i16, y: i16, msg: bool) -> bool {
        let in_air = self.hero.levitation() || self.flying();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.level.terrain_at(x, y);
        let (pool, lava) = (self.is_pool(x, y), self.level.is_lava(x, y));
        // Not between kinds of terrain, or not dangerous enough to stop for.
        if (terrain == self.level.terrain_at(hero_x, hero_y)
            || (self.context.action.run_mode < 2 && (!lava || in_air))
            || self.context.action.travel)
            && (in_air || self.known_lava_walking() || (pool && self.known_water_walking()))
            && !matches!(terrain, Terrain::Water | Terrain::LavaWall)
        {
            return false;
        }
        let at = nethack_data::support::coord::Coord { x, y };
        if !(pool || lava) || self.level.seen_angles_at(at) == 0 {
            return false;
        }
        if msg && self.flags.mention_walls {
            self.interface.set_message_location(x, y);
            let liquid = self.hero.hallucination_liquid(
                &self.program,
                &mut self.rng,
                if pool { "water" } else { "lava" },
            );
            self.you(&format!("stop at the edge of the {liquid}."));
        }
        true
    }

    /// Whether stepping into water or lava needs refusing.
    /// C: hack.c:swim_move_danger()
    fn swim_move_danger(&mut self, x: i16, y: i16) -> bool {
        let new_terrain = self.hero_simple_floor_type(x, y);
        let liquid_wall = new_terrain == Terrain::Water || new_terrain == Terrain::LavaWall;
        if self.underwater() && (self.is_pool(x, y) || new_terrain == Terrain::Water) {
            return false;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if new_terrain != self.hero_simple_floor_type(hero_x, hero_y)
            && !self.hero.stunned()
            && !self.hero.confusion()
            && self
                .level
                .seen_angles_at(nethack_data::support::coord::Coord { x, y })
                != 0
            && (self.is_pool(x, y) || self.level.is_lava(x, y) || liquid_wall)
            && ((self.is_pool(x, y) && !self.known_water_walking())
                || (self.level.is_lava(x, y)
                    && !self.known_lava_walking()
                    && !self.level.is_lava(hero_x, hero_y))
                || liquid_wall)
        {
            if self.context.action.no_pickup {
                // Moving with the m prefix.
                self.context.action.tips |= 1 << crate::interface::pick_position::TIP_SWIM;
                return false;
            } else if self.flags.is_careful(crate::flags::PARANOID_SWIM) || liquid_wall {
                let step = self.hero_locomotion("step");
                let step = nethack_data::support::util::ing_suffix(step.as_bytes());
                let step = String::from_utf8_lossy(&step).into_owned();
                let what = self.water_body_name(x, y);
                self.you(&format!("avoid {step} into the {what}."));
                self.handle_tip(crate::interface::pick_position::TIP_SWIM);
                return true;
            }
        }
        false
    }

    /// The terrain (`x`, `y`) is to the hero: water, lava, a wall of either,
    /// or floor, which is also what liquid is to a hero in the air.
    /// C: hack.c:u_simple_floortyp()
    fn hero_simple_floor_type(&self, x: i16, y: i16) -> Terrain {
        if self.level.is_water_wall(x, y) {
            return Terrain::Water;
        }
        if self.level.terrain_at(x, y) == Terrain::LavaWall {
            return Terrain::LavaWall;
        }
        let in_air = self.hero.levitation() || self.flying() || !self.grounded_hero();
        if !in_air && self.is_pool(x, y) {
            Terrain::Pool
        } else if !in_air && self.level.is_lava(x, y) {
            Terrain::LavaPool
        } else {
            Terrain::Room
        }
    }

    /// C macro: mondata.h:grounded()
    fn grounded_hero(&self) -> bool {
        self.catalog.monster_types[self.hero.current_species.index()]
            .grounded(self.topology.has_ceiling(self.hero.level))
    }

    /// Looks around while running: stops for interesting things, and
    /// follows corridors.
    /// C: hack.c:lookaround()
    pub(crate) fn look_around(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        // Grid bugs stop trying to move diagonally.
        if self.hero.hero_moves_like_grid_bug() && dx != 0 && dy != 0 {
            self.you("cannot move diagonally.");
            self.set_multi_turn(0);
            return;
        }
        if self.hero.blind() || self.context.action.run_mode == 0 {
            return;
        }
        let run = self.context.action.run_mode;
        let (mut x0, mut y0, mut m0, mut i0) = (0i16, 0i16, 1, 9);
        let (mut boulder_corridors, mut no_turn) = (0, 0);
        let mut stop = false;
        'outer: for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                let in_front = x == hero_x + dx && y == hero_y + dy;
                if !crate::dungeon::level::is_on_map(x, y) || self.hero.hero_at(x, y) {
                    continue;
                }
                // Grid bugs ignore diagonals.
                if self.hero.hero_moves_like_grid_bug() && x != hero_x && y != hero_y {
                    continue;
                }
                let monster = self.level.monster_at_position(x, y);
                // Can we see a monster there?
                if let Some(monster) = monster
                    && !matches!(
                        self.monsters.get(monster).appearance_kind(),
                        crate::monster::creation::APPEARANCE_FURNITURE
                            | crate::monster::creation::APPEARANCE_OBJECT
                    )
                    && self.monsters.monster_visible(&self.hero, monster)
                    // Running movement and not a hostile monster, or it blocks
                    // our move direction and we're not traveling.
                    && ((run != 1 && !self.is_safe_monster(monster))
                        || (in_front && !self.context.action.travel))
                {
                    if self.flags.mention_walls {
                        let name = self.a_monster_name_upper(monster);
                        self.print_message_at(x, y, &format!("{name} blocks your path."));
                    }
                    stop = true;
                    break 'outer;
                }
                let terrain = self.level.terrain_at(x, y);
                // Stone is never interesting.
                if terrain == Terrain::Stone {
                    continue;
                }
                // Ignore the square being left.
                if x == hero_x - dx && y == hero_y - dy {
                    continue;
                }
                let mut at_boulder_corridor = false;
                // Stop for traps, sometimes.
                if self.avoid_moving_on_trap(x, y, in_front && run > 1) {
                    if run == 1 {
                        at_boulder_corridor = true;
                    } else if in_front {
                        stop = true;
                        break 'outer;
                    }
                }
                if !at_boulder_corridor {
                    if terrain.is_obstructed()
                        || terrain == Terrain::Room
                        || matches!(terrain, Terrain::Air | Terrain::Cloud)
                        || terrain == Terrain::Ice
                    {
                        continue;
                    } else if self.level.closed_door(x, y)
                        || monster.is_some_and(|m| self.monsters.looks_like_door(m))
                    {
                        // Ignore it if diagonal.
                        if x != hero_x && y != hero_y {
                            continue;
                        }
                        if run != 1 && !self.context.action.travel {
                            if self.flags.mention_walls {
                                self.interface.set_message_location(x, y);
                                self.you("stop in front of the door.");
                            }
                            stop = true;
                            break 'outer;
                        }
                        // Orthogonal to a closed door, it is a corridor.
                        at_boulder_corridor = true;
                    } else if terrain == Terrain::Corridor {
                        at_boulder_corridor = true;
                    } else if self.is_pool(x, y) || self.level.is_lava(x, y) {
                        if in_front && self.avoid_moving_on_liquid(x, y, true) {
                            stop = true;
                            break 'outer;
                        }
                        continue;
                    } else {
                        // Objects, a trap, stairs and so on.
                        if run == 1 {
                            at_boulder_corridor = true;
                        } else if run == 8
                            || monster.is_some()
                            || (x == hero_x - dx && y != hero_y + dy)
                            || (y == hero_y - dy && x != hero_x + dx)
                        {
                            continue;
                        } else {
                            stop = true;
                            break 'outer;
                        }
                    }
                }
                if at_boulder_corridor {
                    if self.level.terrain_at(hero_x, hero_y) != Terrain::Room {
                        if run == 1 || run == 3 || run == 8 {
                            // Distance to the spot being moved to.
                            let i = nethack_data::support::util::distance_squared(
                                Coord { x, y },
                                Coord {
                                    x: hero_x + dx,
                                    y: hero_y + dy,
                                },
                            );
                            if i > 2 {
                                continue;
                            }
                            if boulder_corridors == 1
                                && nethack_data::support::util::distance_squared(
                                    Coord { x, y },
                                    Coord { x: x0, y: y0 },
                                ) != 1
                            {
                                no_turn = 1;
                            }
                            if i < i0 {
                                i0 = i;
                                x0 = x;
                                y0 = y;
                                m0 = i32::from(monster.is_some());
                            }
                        }
                        boulder_corridors += 1;
                    }
                    continue;
                }
            }
        }
        if !stop && boulder_corridors > 1 && run == 2 {
            if self.flags.mention_walls {
                self.print_message_the("corridor widens here.");
            }
            stop = true;
        }
        if stop {
            self.set_multi_turn(0);
            return;
        }
        if (run == 1 || run == 3 || run == 8)
            && no_turn == 0
            && m0 == 0
            && i0 != 0
            && (boulder_corridors == 1 || (boulder_corridors == 2 && i0 == 1))
        {
            // Make sure not to turn too far.
            let (dx, dy) = (self.hero.dx, self.hero.dy);
            let (hero_x, hero_y) = (i32::from(hero_x), i32::from(hero_y));
            let (x0, y0) = (i32::from(x0), i32::from(y0));
            let i = if i0 == 2 {
                if dx == y0 - hero_y && dy == hero_x - x0 {
                    2 // straight turn right
                } else {
                    -2 // straight turn left
                }
            } else if dx != 0 && dy != 0 {
                if (dx == dy && y0 == hero_y) || (dx != dy && y0 != hero_y) {
                    -1 // half turn left
                } else {
                    1 // half turn right
                }
            } else if (x0 - hero_x == y0 - hero_y && dy == 0)
                || (x0 - hero_x != y0 - hero_y && dy != 0)
            {
                1 // half turn right
            } else {
                -1 // half turn left
            };
            let i = i + self.hero.running_turn;
            if (-2..=2).contains(&i) {
                self.hero.running_turn = i;
                self.hero.dx = x0 - hero_x;
                self.hero.dy = y0 - hero_y;
            }
        }
    }
}

impl MonsterStore {
    /// Whether mimic `monster` poses as a closed door.
    /// C macro: monst.h:is_door_mappear()
    fn looks_like_door(&self, monster: MonsterId) -> bool {
        use nethack_data::tables::ids::{S_hcdoor, S_vcdoor};
        let m = self.get(monster);
        m.appearance_kind() == crate::monster::creation::APPEARANCE_FURNITURE
            && [S_hcdoor as i64, S_vcdoor as i64].contains(&(m.appearance as i64))
    }
}

/// C: WT_ELF
const WT_ELF: i32 = 800;

impl Game {
    /// Attacks (`x`, `y`) where no monster is: with the `F` prefix, or
    /// moving onto a remembered unseen monster. False if neither applies.
    /// C: hack.c:domove_fight_empty()
    fn move_fight_empty(&mut self, x: i16, y: i16) -> bool {
        use nethack_data::tables::ids::{BOULDER, STATUE};
        let off_edge = !crate::dungeon::level::is_on_map(x, y);
        let glyph = if off_edge {
            crate::display::GLYPH_UNEXPLORED
        } else {
            self.glyph_at(x, y)
        };
        let invisible = crate::display::glyph_is_invisible(glyph);
        let remembered = !off_edge && invisible && self.level.monster_at_position(x, y).is_none();
        if !self.context.action.force_fight && !(remembered && !self.context.action.no_pickup) {
            return false;
        }
        let form = self.catalog.monster_types[self.hero.current_species.index()];
        let explosion = form
            .attacks
            .iter()
            .find(|a| a.kind == nethack_data::tables::ids::AT_EXPL)
            .filter(|_| self.hero.hero_polymorphed());
        let mut boulder = None;
        let solid;
        let target;
        if off_edge {
            solid = true;
            target = "an unknown obstacle".to_owned();
        } else {
            solid = !self.level.accessible(x, y) || self.level.terrain_at(x, y).is_furniture();
            let at = |g: &Self, object_type: ObjectTypeId| {
                let head =
                    g.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
                g.objects
                    .next_here_chain(head)
                    .into_iter()
                    .find(|&o| g.objects.get(o).kind == object_type)
            };
            let underwater = self.underwater();
            if !underwater {
                boulder = at(self, BOULDER);
                if crate::command::look::glyph_is_statue(glyph)
                    || (self.hero.hallucination() && crate::display::glyph_is_monster(glyph))
                {
                    boulder = at(self, STATUE);
                }
            }
            // Force fight at a boulder, statue, wall or door while wielding a
            // pick: start digging.
            if !underwater
                && self.context.action.force_fight
                && let Some(tool) = self.hero_extras.worn.weapon
                && self.can_dig_at(tool, x, y)
                && !crate::display::glyph_is_invisible(glyph)
                && !crate::display::glyph_is_monster(glyph)
            {
                self.use_digging_tool(tool);
                return true;
            }
            // The spot is about to be known empty: forget an 'I' there.
            self.unmap_object(x, y);
            if let Some(b) = boulder {
                self.map_object(b, true);
            }
            self.update_location(x, y);
            let terrain = self.level.terrain_at(x, y);
            target = if let Some(b) = boulder {
                self.a_simple_object_name(b)
            } else if underwater && !self.is_pool(x, y) {
                if self.topology.is_water_plane(self.hero.level) && terrain == Terrain::Air {
                    "an air bubble".to_owned()
                } else {
                    "nothing".to_owned()
                }
            } else if solid {
                if self
                    .level
                    .seen_angles_at(nethack_data::support::coord::Coord { x, y })
                    != 0
                    || terrain <= Terrain::DrawbridgeWall
                    || matches!(terrain, Terrain::SecretDoor | Terrain::SecretCorridor)
                {
                    let symbol = crate::display::glyph_map_symbol(self.back_to_glyph(x, y));
                    let name = nethack_data::tables::DEFSYMS[symbol as usize]
                        .explanation
                        .unwrap_or_default();
                    self.catalog.the(&mut self.program, name)
                } else {
                    "an unknown obstacle".to_owned()
                }
            } else {
                "thin air".to_owned()
            };
        }
        let how = match (boulder.is_some() || solid, explosion) {
            (false, _) => "",
            (true, None) => "harmlessly ",
            (true, Some(_)) => "futilely ",
        };
        let attack = if explosion.is_some() {
            "explode at"
        } else {
            "attack"
        };
        self.you(&format!("{how}{attack} {target}."));
        self.set_multi_turn(0);
        if let Some(explosion) = explosion {
            // No monster has been attacked.
            let hero = self.hero.position;
            self.wake_monsters_near(hero.x, hero.y, 7 * 7);
            self.hero_form_explodes(None, explosion);
            self.hero.polymorph_hit_points = -1; // Dead in the current form.
            self.return_to_own_form();
        }
        true
    }
}

impl Hero {
    /// Whether the hero cannot move diagonally.
    /// C macro: hack.h:NODIAG()
    fn hero_moves_like_grid_bug(&self) -> bool {
        self.current_species == nethack_data::tables::ids::PM_GRID_BUG
    }

    /// Whether the hero, stunned or confused, moves just anywhere.
    /// C: hack.c:u_maybe_impaired()
    fn hero_maybe_impaired(&self, rng: &mut GameRng) -> bool {
        self.stunned() || (self.confusion() && rng.below(5) == 0)
    }

    /// Picks a random direction, for an impaired hero.
    /// C: cmd.c:confdir()
    pub(crate) fn confused_direction(&mut self, rng: &mut GameRng, force_impairment: bool) {
        if force_impairment || self.hero_maybe_impaired(rng) {
            let directions = if self.hero_moves_like_grid_bug() {
                4
            } else {
                8
            };
            let k = DIRS_ORD[rng.below(directions) as usize];
            self.dx = i32::from(crate::command::XDIR[k]);
            self.dy = i32::from(crate::command::YDIR[k]);
        }
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from steed.c, cmd.c, trap.c, zap.c and
// dungeon.c. The Git history records each change and its date.
//
// Copyright (c) Kevin Hugo, 1998-1999.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Riding: saddling, mounting and kicking a steed, and getting off it.
//!
//! C: steed.c

use crate::command::{CommandResult, N_DIRS, XDIR, YDIR, direction_from_delta};
use crate::dungeon::level::is_on_map;
use crate::dungeon::teleport::{RLOC_ERR, RLOC_NOMSG};
use crate::dungeon::trap::{HOLD_BEAR_TRAP, HOLD_PIT, HOLD_WEB};
use crate::end_of_game::Killer;
use crate::end_of_game::game_panic;
use crate::game::Catalog;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::hero::movement::{SLT_ENCUMBER, TEST_MOVE};
use crate::hero::teleport::MOVE_ALLOW_DRAG;
use crate::monster::MonsterStore;
use crate::monster::body_parts::LEG;
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::monster::death::DismountReason;
use crate::monster::movement::NO_TRAP_FLAGS;
use crate::monster::names::{
    Article, SUPPRESS_HALLUCINATION, SUPPRESS_INVISIBLE, SUPPRESS_IT, SUPPRESS_SADDLE,
};
use crate::monster::traits::Creature;
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// The classes a saddle fits.
/// C: steeds[]
const STEEDS: [i8; 6] = [
    S_QUADRUPED,
    S_UNICORN,
    S_ANGEL,
    S_CENTAUR,
    S_DRAGON,
    S_JABBERWOCK,
];

/// C: BOTH_SIDES
const BOTH_SIDES: WornSlots = W_RINGL.union(W_RINGR);

/// The step in each direction, by C's direction numbers.
/// C: cmd.c:dirtocoord()
fn step_in(direction: usize) -> (i16, i16) {
    (i16::from(XDIR[direction]), i16::from(YDIR[direction]))
}

impl Game {
    /// Asks before the hero, whose skill does not let them, does something at
    /// the floor.
    /// C: steed.c:rider_cant_reach()
    pub(crate) fn rider_cant_reach(&mut self) {
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name_your(steed);
            self.you(&format!("aren't skilled enough to reach from {name}."));
        }
    }

    /// The hero applies saddle `saddle`.
    /// C: steed.c:use_saddle()
    pub(crate) fn use_saddle(&mut self, saddle: ObjectId) -> CommandResult {
        if !self.hero_has_hands() {
            return CommandResult::OK;
        }
        // Select an animal.
        if self.hero.swallowed || self.underwater() || !self.get_direction(None) {
            self.print_message("Never mind.");
            return CommandResult::CANCEL;
        }
        if self.hero.dx == 0 && self.hero.dy == 0 {
            self.print_message("Saddle yourself?  Very funny...");
            return CommandResult::OK;
        }
        let (x, y) = self.hero.spot_ahead();
        let Some(monster) = Some((x, y))
            .filter(|&(x, y)| is_on_map(x, y))
            .and_then(|(x, y)| self.level.monster_at_position(x, y))
            .filter(|&m| self.can_spot_monster(m))
        else {
            self.print_message("I see nobody there.");
            return CommandResult::TIME;
        };
        // Is this a valid monster?
        if self.monsters.get(monster).worn_mask.contains(W_SADDLE)
            || self
                .monsters
                .which_armor(&self.objects, monster, W_SADDLE)
                .is_some()
        {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} doesn't need another one."));
            return CommandResult::TIME;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.touch_petrifies()
            && self.hero_extras.worn.gloves.is_none()
            && !self.resists_stoning(Creature::Hero)
        {
            let name = self.monster_name(monster);
            self.you(&format!("touch {name}."));
            let cause = format!(
                "attempting to saddle {}",
                an(self.monsters.monster_species_name(&self.catalog, monster))
            );
            if !self.stone_makes_golem() {
                self.petrify_hero(&cause);
            }
        }
        if self.monsters.get(monster).species == PM_AMOROUS_DEMON {
            self.print_message("Shame on you!");
            self.exercise(A_WIS, false);
            return CommandResult::TIME;
        }
        let m = self.monsters.get(monster);
        if m.is_minion || m.is_shopkeeper || m.is_priest || m.is_guard || m.is_wizard {
            let name = self.monster_name(monster);
            self.print_message(&format!("I think {name} would mind."));
            return CommandResult::TIME;
        }
        if !self.monsters.can_saddle(&self.catalog, monster) {
            self.you_cant("saddle such a creature.");
            return CommandResult::TIME;
        }
        let chance = self.saddling_chance(saddle, monster);
        self.wake_possible_steed(monster);
        // Make the attempt.
        if self.rng.below(100) < chance {
            let name = self.monster_name(monster);
            self.you(&format!("put the saddle on {name}."));
            if !self.objects.get(saddle).worn_mask.is_empty() {
                self.remove_worn_item(saddle);
            }
            self.remove_from_inventory(saddle);
            self.put_saddle_on_monster(Some(saddle), monster);
        } else {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} resists!"));
        }
        CommandResult::TIME
    }

    /// The chance, in percent, to put `saddle` on `monster`.
    /// C: steed.c:use_saddle()
    fn saddling_chance(&mut self, saddle: ObjectId, monster: MonsterId) -> i32 {
        let m = self.monsters.get(monster);
        let (tameness, level) = (i32::from(m.tameness), i32::from(m.level));
        let mut chance = i32::from(self.current_attribute(A_DEX))
            + i32::from(self.current_attribute(A_CHA)) / 2
            + 2 * tameness;
        chance += self.hero.experience_level * if tameness != 0 { 20 } else { 5 };
        if tameness == 0 {
            chance -= 10 * level;
        }
        if self.hero_extras.role.species == PM_KNIGHT {
            chance += 20;
        }
        chance += match self.hero.skill_level(P_RIDING) {
            P_BASIC => 0,
            P_SKILLED => 15,
            P_EXPERT => 30,
            _ => -20,
        };
        let w = self.hero_extras.worn;
        if self.hero.confusion() || self.hero.fumbling() || self.hero.glib() {
            chance -= 20;
        } else if w
            .gloves
            .is_some_and(|g| self.objects.looks_like(&self.catalog, g, "riding gloves"))
            || (w
                .boots
                .is_some_and(|b| self.objects.looks_like(&self.catalog, b, "riding boots")))
        {
            // Bonus for wearing "riding" (but not fumbling) gloves or "riding
            // boots".
            chance += 10;
        }
        if self.objects.get(saddle).cursed {
            chance -= 50;
        }
        chance
    }

    /// Whether the hero, in their form, can ride `monster`.
    /// C: steed.c:can_ride()
    pub(crate) fn can_ride(&self, monster: MonsterId) -> bool {
        let t = self.creature_type(Creature::Hero);
        self.monsters.get(monster).tameness != 0
            && t.humanoid()
            && !t.is_very_small()
            && !t.is_big()
            && (!self.underwater()
                || self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .is_swimmer())
    }

    /// The `#ride` command.
    /// C: steed.c:doride()
    pub(crate) fn ride_command(&mut self) -> CommandResult {
        if self.hero.steed.is_some() {
            self.dismount(DismountReason::ByChoice);
            return CommandResult::TIME;
        }
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        let (x, y) = self.hero.spot_ahead();
        if !is_on_map(x, y) {
            return CommandResult::CANCEL;
        }
        let force =
            self.options.wizard_mode && self.ask_yes_or_no("Force the mount to succeed?") == b'y';
        let monster = self.level.monster_at_position(x, y);
        if self.mount_steed(monster, force) {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// What keeps the hero, as they are now, from riding; false if something
    /// does.
    /// C: steed.c:mount_steed()
    fn hero_is_fit_to_ride(&mut self, force: bool) -> bool {
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name(steed);
            self.you(&format!("are already riding {name}."));
            return false;
        }
        // Is the player in the right form?
        if self.hero.hallucination() && !force {
            self.print_message("Maybe you should find a designated driver.");
            return false;
        }
        // While riding Wounded_legs refers to the steed's, not the hero's
        // legs. That opens up a potential abuse where the player can mount a
        // steed, then dismount immediately to heal leg damage, because leg
        // damage is always healed upon dismount (Wounded_legs context switch).
        // By preventing a hero with Wounded_legs from mounting a steed, the
        // potential for abuse is reduced.
        if self.hero.has_property(WOUNDED_LEGS) {
            self.legs_in_no_shape("riding", false);
            if !(force && self.options.wizard_mode) {
                return false;
            }
            // C looks for the sides in the wrong word (UB-050, bug-compatible
            // with C).
            let both = self.hero.properties[WOUNDED_LEGS].intrinsic & BOTH_SIDES.bits()
                == BOTH_SIDES.bits();
            let s = if both { "s" } else { "" };
            if self.ask_yes_or_no(&format!("Heal your leg{s}?")) != b'y' {
                return false;
            }
            self.heal_legs(0);
        }
        let t = self.creature_type(Creature::Hero);
        if self.hero.is_polymorphed()
            && (!t.humanoid() || t.is_very_small() || t.is_big() || t.slithy())
        {
            self.you("won't fit on a saddle.");
            return false;
        }
        if !force && self.near_capacity() > SLT_ENCUMBER {
            self.you_cant("do that while carrying so much stuff.");
            return false;
        }
        true
    }

    /// The hero starts to ride `monster`, if they can, or quietly with
    /// `force`.
    /// C: steed.c:mount_steed()
    fn mount_steed(&mut self, monster: Option<MonsterId>, force: bool) -> bool {
        if !self.hero_is_fit_to_ride(force) {
            return false;
        }
        // Can the player reach and see the monster?
        let reachable = monster.filter(|&monster| {
            let m = self.monsters.get(monster);
            force
                || !((self.hero.blind() && !self.hero.blind_telepathy())
                    || m.undetected
                    || matches!(
                        m.appearance_kind(),
                        APPEARANCE_FURNITURE | APPEARANCE_OBJECT
                    ))
        });
        let Some(monster) = reachable else {
            self.print_message("I see nobody there.");
            return false;
        };
        let m = self.monsters.get(monster);
        let at = m.position;
        if m.species == PM_LONG_WORM && self.hero.spot_ahead() != (at.x, at.y) {
            // As of 3.6.2: test_move(below) is used to check for trying to
            // mount diagonally into or out of a doorway or through a tight
            // squeeze; attempting to mount a tail segment when hero was not
            // adjacent to worm's head could trigger an impossible() in
            // worm_cross() called from test_move().
            let name = self.a_monster_name(monster);
            self.you(&format!("couldn't ride {name}, let alone its tail."));
            return false;
        }
        let hero = self.hero.position;
        let held = self.hero.swallowed || self.hero.stuck_to.is_some() || self.hero.trap_turns != 0;
        let punished = self.hero_extras.worn.ball.is_some();
        if held
            || punished
            || !self.test_move(hero.x, hero.y, at.x - hero.x, at.y - hero.y, TEST_MOVE)
        {
            if punished || !held {
                let leg = self.hero.body_part(&self.catalog, LEG);
                self.you(&format!("are unable to swing your {leg} over."));
            } else {
                self.you("are stuck here for now.");
            }
            return false;
        }
        // Is this a valid monster?
        let Some(saddle) = self.monsters.which_armor(&self.objects, monster, W_SADDLE) else {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} is not saddled."));
            return false;
        };
        if !self.steed_accepts_rider(monster, at, force)
            || !self.hero_gets_on(monster, saddle, force)
        {
            return false;
        }
        // Success.
        self.wake_possible_steed(monster);
        if !force {
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if self.hero.levitation() && !t.is_floater() && !t.is_flyer() {
                // Must have Lev_at_will at this point.
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} magically floats up!"));
            }
            let name = self.monster_name(monster);
            self.you(&format!("mount {name}."));
            if self.flying() {
                let name = self.monster_name(monster);
                self.you(&format!("and {name} take flight together."));
            }
        }
        // Wielding handles polearms differently when you're mounted.
        if self
            .hero_extras
            .worn
            .weapon
            .is_some_and(|w| self.objects.is_polearm(&self.catalog, w))
        {
            self.hero_extras.wielding_non_weapon = false;
        }
        let was_stealthy = self.hero.stealth();
        self.hero.steed = Some(monster);
        self.steed_vs_stealth();
        if was_stealthy && !self.hero.stealth() {
            self.you("aren't stealthy anymore.");
        }
        self.level.take_monster_off_map(at.x, at.y);
        self.teleport_hero_to(at, MOVE_ALLOW_DRAG);
        self.display.state.update_status = true;
        true
    }

    /// Whether `monster` at `at` lets the hero ride it.
    /// C: steed.c:mount_steed()
    fn steed_accepts_rider(&mut self, monster: MonsterId, at: Coord, force: bool) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.touch_petrifies() && !self.resists_stoning(Creature::Hero) {
            let name = self.monster_name(monster);
            self.you(&format!("touch {name}."));
            let name = an(self.monsters.monster_species_name(&self.catalog, monster));
            self.petrify_hero(&format!("attempting to ride {name}"));
        }
        let m = self.monsters.get(monster);
        if m.tameness == 0 || m.is_minion {
            let name = self.monster_name(monster);
            self.print_message(&format!("I think {name} would mind."));
            return false;
        }
        // From a damaged file a monster may be trapped with no trap at its
        // spot, where C reads the trap through a null pointer; it is taken
        // as not trapped.
        if m.trapped
            && let Some(trap) = self.level.trap_at(at)
        {
            let kind = self.level.traps[trap].kind;
            let (name, (he, what)) = self.in_call_order(
                |g| g.monster_name(monster),
                |g| {
                    g.in_call_order(
                        |g| g.monster_he(monster).to_owned(),
                        |g| an(&g.trap_name(kind, false)),
                    )
                },
            );
            self.you_cant(&format!("mount {name} while {he}'s trapped in {what}."));
            return false;
        }
        if !force && self.hero_extras.role.species != PM_KNIGHT {
            let m = self.monsters.get_mut(monster);
            m.tameness -= 1;
            if m.tameness == 0 {
                // No longer tame.
                let leashed = m.leashed;
                self.update_location(at.x, at.y);
                let name = self.monster_name_upper(monster);
                let off = if leashed {
                    " and its leash comes off"
                } else {
                    ""
                };
                self.print_message(&format!("{name} resists{off}!"));
                if leashed {
                    self.unleash_monster(monster, false);
                }
                return false;
            }
        }
        if !force && self.underwater() && !t.is_swimmer() {
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.you_cant(&format!("ride that creature while under {water}."));
            return false;
        }
        if !self.monsters.can_saddle(&self.catalog, monster) || !self.can_ride(monster) {
            self.you_cant("ride such a creature.");
            return false;
        }
        true
    }

    /// Whether the hero manages to get onto `saddle` on `monster`.
    /// C: steed.c:mount_steed()
    fn hero_gets_on(&mut self, monster: MonsterId, saddle: ObjectId, force: bool) -> bool {
        if force {
            return true;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Is the player impaired?
        if !t.is_floater()
            && !t.is_flyer()
            && self.hero.levitation()
            && !self.hero.levitates_at_will()
        {
            let name = self.monster_name(monster);
            self.you(&format!("cannot reach {name}."));
            return false;
        }
        if let Some(armor) = self.hero_extras.worn.body_armor.filter(|&armor| {
            let o = self.objects.get(armor);
            self.objects.is_metallic(&self.catalog, armor) && o.erosion.max(o.corrosion) != 0
        }) {
            let how = if self.objects.get(armor).erosion != 0 {
                "rusty"
            } else {
                "corroded"
            };
            let name = self.monster_name(monster);
            self.your(&format!(
                "{how} armor is too stiff to be able to mount {name}."
            ));
            return false;
        }
        let o = self.objects.get(saddle);
        let slips = self.hero.confusion()
            || self.hero.fumbling()
            || self.hero.glib()
            || self.hero.has_property(WOUNDED_LEGS)
            || o.cursed
            || o.greased
            || self.hero.experience_level + i32::from(self.monsters.get(monster).tameness)
                < self.rng.roll(MAXULEV as i32 / 2 + 5);
        if !slips {
            return true;
        }
        if self.hero.levitation() {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} slips away from you."));
            return false;
        }
        let name = self.monster_name(monster);
        self.you(&format!("slip while trying to get on {name}."));
        let name = self.monster_name_with(
            monster,
            Article::A,
            None,
            SUPPRESS_IT | SUPPRESS_INVISIBLE | SUPPRESS_HALLUCINATION,
            true,
        );
        let damage = self.rng.range(5, 10);
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(
            damage,
            Killer::Plain(&format!("slipped while mounting {name}")),
        );
        false
    }

    /// The hero has ridden for a turn.
    /// C: steed.c:exercise_steed()
    pub(crate) fn exercise_riding(&mut self) {
        if self.hero.steed.is_none() {
            return;
        }
        // It takes many turns of riding to exercise skill.
        self.hero.riding_turns += 1;
        if self.hero.riding_turns >= 100 {
            self.hero.riding_turns = 0;
            self.use_skill(P_RIDING, 1);
        }
    }

    /// The hero kicks or whips their steed.
    /// C: steed.c:kick_steed()
    pub(crate) fn kick_steed(&mut self) {
        let Some(steed) = self.hero.steed else {
            return;
        };
        if self.monsters.get(steed).is_helpless() {
            let he = capitalized(self.monster_he(steed).to_owned());
            let m = self.monsters.get(steed);
            if !((m.can_move || m.frozen_timeout != 0) && self.rng.below(2) == 0) {
                self.print_message(&format!("{he} does not respond."));
                return;
            }
            let m = self.monsters.get_mut(steed);
            if m.can_move {
                m.sleeping = false;
            } else if m.frozen_timeout > 2 {
                m.frozen_timeout -= 2;
            } else {
                m.frozen_timeout = 0;
                m.can_move = true;
            }
            if self.monsters.get(steed).is_helpless() {
                self.print_message(&format!("{he} stirs."));
            } else {
                let what = self.monster_verb_itself(steed, &he, "rouse", None);
                self.print_message(&format!("{what}!"));
            }
            return;
        }
        // Make the steed less tame and check if it resists.
        let m = self.monsters.get_mut(steed);
        if m.tameness != 0 {
            m.tameness -= 1;
        }
        let (tameness, leashed) = (i32::from(m.tameness), m.leashed);
        if tameness == 0 && leashed {
            self.unleash_monster(steed, true);
        }
        if tameness == 0
            || self.hero.experience_level + tameness < self.rng.roll(MAXULEV as i32 / 2 + 5)
        {
            let m = self.monsters.get(steed);
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
            self.dismount(DismountReason::Thrown);
            return;
        }
        let name = self.monster_name_upper(steed);
        self.print_message(&format!("{name} gallops!"));
        self.hero.gallop_turns += i64::from(self.rng.range(20, 30));
    }

    /// Where the hero lands when getting off a steed for `reason`, next to
    /// where they are; with `force`, as near as there is room.
    /// C: steed.c:landing_spot()
    fn landing_spot(&mut self, reason: DismountReason, force: bool) -> Option<Coord> {
        let mut steps: Vec<(i16, i16)> = Vec::with_capacity(N_DIRS);
        let mut tried = [false; N_DIRS];
        let pushed = direction_from_delta(self.hero.dx, self.hero.dy)
            .filter(|_| reason == DismountReason::Knocked);
        if let Some(best) = pushed {
            // We'll check preferred location first; if it will do it'll be
            // picked. The two next best locations are checked second and
            // third.
            let to_the_right = (best + 1) % N_DIRS;
            let to_the_left = (best + N_DIRS - 1) % N_DIRS;
            steps.push((self.hero.dx as i16, self.hero.dy as i16));
            let order = if self.rng.below(2) == 0 {
                [to_the_right, to_the_left]
            } else {
                [to_the_left, to_the_right]
            };
            steps.extend(order.map(step_in));
            for direction in [best, to_the_right, to_the_left] {
                tried[direction] = true;
            }
        }
        // C also means to skip the diagonals for a hero who has become a grid
        // bug, but tests `j % 1` (UB-049, bug-compatible with C).
        steps.extend((0..N_DIRS).filter(|&d| !tried[d]).map(step_in));
        let impaired = self.hero.stunned() || self.hero.confusion() || self.hero.fumbling();
        let first_pass = match reason {
            DismountReason::ByChoice if !impaired => 0,
            DismountReason::ByChoice | DismountReason::Knocked => 1,
            _ => 2,
        };
        let hero = self.hero.position;
        let giant = self.creature_type(Creature::Hero).throws_rocks();
        let mut candidates = 0;
        let mut nearest: Option<i32> = None;
        let mut found = None;
        // Traps avoided on pass 0; boulders avoided on 0 and 1.
        for pass in first_pass..=2 {
            if found.is_some() {
                break;
            }
            for (j, &(dx, dy)) in steps.iter().enumerate() {
                let (x, y) = (hero.x + dx, hero.y + dy);
                if !is_on_map(x, y)
                    || self.hero.is_at(x, y)
                    || !self.level.accessible(x, y)
                    || self.level.monster_at_position(x, y).is_some()
                    || !self.test_move(hero.x, hero.y, dx, dy, TEST_MOVE)
                {
                    continue;
                }
                candidates += 1;
                let distance = self.hero.distance_to(x, y);
                let better = match nearest {
                    None => true,
                    Some(nearest) => {
                        (if pushed.is_none() {
                            distance < nearest
                        } else {
                            j < 3
                        }) || (distance == nearest && self.rng.below(candidates) == 0)
                    }
                };
                if !better {
                    continue;
                }
                let known_trap = pass == 0
                    && self.level.trap_at(Coord { x, y }).is_some_and(|t| {
                        let trap = &self.level.traps[t];
                        trap.seen && i32::from(trap.kind) != VIBRATING_SQUARE
                    });
                let boulder =
                    pass <= 1 && self.level.object_kind_at(&self.objects, BOULDER, x, y) && !giant;
                if !known_trap && !boulder {
                    found = Some(Coord { x, y });
                    nearest = Some(distance);
                    if pushed.is_some() && j < 3 {
                        break;
                    }
                }
            }
        }
        // If we didn't find a good spot, try anywhere near.
        if force && found.is_none() {
            found = self.nearby_position(hero, self.hero.current_species);
        }
        found
    }

    /// The hero gets off, or is thrown off, their steed.
    /// C: steed.c:dismount_steed()
    pub(crate) fn dismount(&mut self, reason: DismountReason) {
        let was_trapped = self.hero.trap_turns != 0;
        let mut heals_legs = self.hero.has_property(WOUNDED_LEGS);
        let mut spot = self.landing_spot(reason, false);
        let Some(steed) = self.hero.steed else {
            return;
        };
        // While riding these refer to the steed's abilities.
        self.hero.steed = None;
        let (flying, levitating) = (self.flying(), self.hero.levitation());
        let falls = self.hero_locomotion("fall");
        self.hero.steed = Some(steed);
        let saddle = self.monsters.which_armor(&self.objects, steed, W_SADDLE);
        match reason {
            DismountReason::Thrown | DismountReason::Knocked | DismountReason::Fell => {
                let how = if reason == DismountReason::Thrown {
                    "are thrown"
                } else {
                    &falls
                };
                let name = self.monster_name(steed);
                self.you(&format!("{how} off of {name}!"));
                if spot.is_none() {
                    spot = self.landing_spot(reason, true);
                }
                if !levitating && !flying {
                    let damage = self.rng.range(10, 10);
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, Killer::An("riding accident"));
                    let already = self.hero.properties[WOUNDED_LEGS].intrinsic as i32;
                    let turns = already + self.rng.range(5, 5);
                    self.set_wounded_legs(BOTH_SIDES, turns);
                    heals_legs = false;
                }
            }
            DismountReason::Polymorph => {
                let name = self.monster_name(steed);
                self.you(&format!("can no longer ride {name}."));
                if spot.is_none() {
                    spot = self.landing_spot(reason, true);
                }
            }
            // The caller displays a message, the hero has just died, or it is
            // just to be so.
            DismountReason::Engulfed | DismountReason::Bones | DismountReason::Generic => {}
            DismountReason::ByChoice => {
                if !self.leaves_saddle_by_choice(steed, saddle, spot.is_some()) {
                    return;
                }
            }
        }
        // While riding, Wounded_legs refers to the steed's legs; after
        // dismounting, it reverts to the hero's legs.
        if heals_legs {
            self.heal_legs(1);
        }
        // Release the steed.
        let was_stealthy = self.hero.stealth();
        self.hero.steed = None;
        self.hero.gallop_turns = 0;
        self.steed_vs_stealth();
        if self.hero.stealth() && !was_stealthy {
            self.you("seem less noisy now.");
        }
        if matches!(self.hero.trap_type, HOLD_BEAR_TRAP | HOLD_PIT | HOLD_WEB) {
            self.monsters.get_mut(steed).trapped = true;
        }
        if !self.monsters.get(steed).is_dead() {
            self.put_steed_down(steed, reason, spot, was_trapped);
            if reason == DismountReason::Bones {
                return;
            }
        }
        // Usually return the hero to the surface.
        if reason != DismountReason::Engulfed && reason != DismountReason::Bones {
            self.context.loop_state.dismounting = true;
            self.float_down(0, W_SADDLE);
            self.context.loop_state.dismounting = false;
            self.display.state.update_status = true;
            self.encumbrance_message();
            self.display.vision.full_recalc = true;
        } else {
            self.display.state.update_status = true;
        }
        // Polearms behave differently when not mounted.
        if self
            .hero_extras
            .worn
            .weapon
            .is_some_and(|w| self.objects.is_polearm(&self.catalog, w))
        {
            self.hero_extras.wielding_non_weapon = true;
        }
    }

    /// Whether the hero can get off `steed`, as they want to.
    /// C: steed.c:dismount_steed()
    fn leaves_saddle_by_choice(
        &mut self,
        steed: MonsterId,
        saddle: Option<ObjectId>,
        has_spot: bool,
    ) -> bool {
        if let Some(saddle) = saddle.filter(|&s| self.objects.get(s).cursed) {
            let seems = if self.objects.get(saddle).buc_known {
                "is"
            } else {
                "seems to be"
            };
            self.you(&format!("can't.  The saddle {seems} cursed."));
            self.objects.get_mut(saddle).buc_known = true;
            return false;
        }
        if !has_spot {
            self.you("can't.  There isn't anywhere for you to stand.");
            return false;
        }
        if self.monsters.monster_has_given_name(steed) {
            let name = self.monster_name(steed);
            self.you(&format!("dismount {name}."));
        } else {
            let name = an(self.monsters.monster_species_name(&self.catalog, steed));
            self.print_message(&format!(
                "You've been through the dungeon on {name} with no name."
            ));
            if self.hero.hallucination() {
                self.print_message("It felt good to get out of the rain.");
            }
        }
        true
    }

    /// `steed`, which the hero no longer rides, goes onto the map, and the hero
    /// to `spot` if there is one.
    /// C: steed.c:dismount_steed()
    fn put_steed_down(
        &mut self,
        steed: MonsterId,
        reason: DismountReason,
        spot: Option<Coord>,
        was_trapped: bool,
    ) {
        // Set hero's and/or steed's positions. Try moving the hero first; if
        // that doesn't work, try moving the steed instead.
        let hero = self.hero.position;
        let species = self.monsters.get(steed).species;
        let mut at = hero;
        if self.level.monster_at_position(hero.x, hero.y).is_some() {
            // Hero's spot has a monster in it; hero must have been plucked
            // from saddle as engulfer moved into his spot -- other dismounts
            // shouldn't run into this situation. Find nearest viable spot.
            at = [species, PM_BAT, PM_GHOST]
                .into_iter()
                .find_map(|kind| self.nearby_position(hero, kind))
                .unwrap_or(hero);
        }
        self.context.loop_state.dismounting = true;
        self.monsters
            .place_monster(&mut self.level, steed, at.x, at.y);
        self.context.loop_state.dismounting = false;
        if reason == DismountReason::Bones {
            // Move the steed to an adjacent square, or elsewhere.
            if let Some(at) = self.nearby_position(hero, species) {
                self.relocate_monster_to(steed, at);
            } else {
                self.relocate_monster_with(steed, RLOC_ERR | RLOC_NOMSG);
            }
            return;
        }
        if let Some(spot) = spot.filter(|_| !self.hero.swallowed && self.hero.stuck_to.is_none()) {
            self.steed_left_in_liquid(steed);
            // No need to move the player if the steed died.
            if !self.monsters.get(steed).is_dead() {
                // Keep steed here, move the player to the spot. Suppress
                // pickup while that happens.
                self.context.loop_state.dismounting = true;
                self.teleport_hero_to(spot, MOVE_ALLOW_DRAG);
                if self
                    .level
                    .object_kind_at(&self.objects, BOULDER, spot.x, spot.y)
                {
                    self.hero.sokoban_guilt(&self.topology);
                }
                self.context.loop_state.dismounting = false;
                // Put your steed in your trap.
                if was_trapped {
                    self.trigger_monster_trap(steed, NO_TRAP_FLAGS);
                }
            }
        } else if let Some(at) = self.nearby_position(hero, species) {
            // Couldn't move hero: keep the player here, move the steed.
            self.relocate_monster_to(steed, at);
        } else if reason == DismountReason::ByChoice {
            // Otherwise, steed goes bye-bye: the hero gets blame for killing
            // the steed.
            self.hero_killed(steed);
            self.adjust_alignment(-1);
        } else {
            self.monster_killed(steed, Some(""), -i32::from(AD_PHYS.0));
        }
    }

    /// `steed`, whose rider got off over water or lava, may fall into it.
    /// C: steed.c:dismount_steed()
    fn steed_left_in_liquid(&mut self, steed: MonsterId) {
        let hero = self.hero.position;
        let t = self.monsters.monster_type_of(&self.catalog, steed);
        if !t.grounded(self.topology.has_ceiling(self.hero.level)) {
            return;
        }
        let survives = if self.is_pool(hero.x, hero.y) {
            if !self.underwater() {
                let name = self.monster_name_upper(steed);
                let water = self.surface(hero.x, hero.y);
                self.print_message(&format!("{name} falls into the {water}!"));
            }
            t.cant_drown()
        } else if self.level.is_lava(hero.x, hero.y) {
            let (name, lava) = self.in_call_order(
                |g| g.monster_name_upper(steed),
                |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "lava"),
            );
            self.print_message(&format!("{name} is pulled into the {lava}!"));
            t.likes_lava()
        } else {
            true
        };
        if !survives {
            self.hero_killed(steed);
            self.adjust_alignment(-1);
        }
    }

    /// When attempting to saddle or mount `monster`, wake it up (if it can).
    /// C: steed.c:maybewakesteed()
    fn wake_possible_steed(&mut self, monster: MonsterId) {
        let was_helpless = self.monsters.get(monster).is_helpless();
        self.monsters.get_mut(monster).sleeping = false;
        let frozen = i32::from(self.monsters.get(monster).frozen_timeout);
        if frozen != 0 {
            let frozen = (frozen + 1) / 2; // Half.
            // Might break out of timed sleep or paralysis.
            let wakes = self.rng.below(frozen) == 0;
            let m = self.monsters.get_mut(monster);
            if wakes {
                m.frozen_timeout = 0;
                m.can_move = true;
            } else {
                // Didn't awake, but remaining duration is halved.
                m.frozen_timeout = frozen as u8;
            }
        }
        if was_helpless && !self.monsters.get(monster).is_helpless() {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} wakes up."));
        }
        // Regardless of waking, terminate any meal in progress.
        self.finish_monster_meal(monster);
    }

    /// The hero's steed `steed` has changed from type `old`: the hero may no
    /// longer fit on it.
    /// C: steed.c:poly_steed()
    pub(super) fn steed_changed_shape(&mut self, steed: MonsterId, old: Species) {
        if !self.monsters.can_saddle(&self.catalog, steed) || !self.can_ride(steed) {
            self.dismount(DismountReason::Fell);
            return;
        }
        let mut name = self.monster_name_with(steed, Article::Your, None, SUPPRESS_SADDLE, false);
        if old != self.monsters.get(steed).species {
            name = name.replacen("your ", "your new ", 1);
        }
        self.you(&format!("adjust yourself in the saddle on {name}."));
        // Riding blocks stealth unless hero+steed fly.
        self.steed_vs_stealth();
    }

    /// The name of `steed`, with no article if it has one of its own, as traps
    /// tell of it.
    pub(crate) fn steed_name(&mut self, steed: MonsterId, adjective: Option<&str>) -> String {
        let article = if self.monsters.monster_has_given_name(steed) && !self.hero.hallucination() {
            Article::None
        } else {
            Article::The
        };
        self.monster_name_with(steed, article, adjective, SUPPRESS_SADDLE, false)
    }

    /// "The poor" `steed`, which the hero leads into a trap.
    pub(crate) fn poor_steed_name(&mut self, steed: MonsterId) -> String {
        self.steed_name(steed, Some("poor"))
    }

    /// Trap `trap`, perhaps with `missile`, affects the hero's steed, if it has
    /// an effect on one: whether it does.
    /// C: trap.c:steedintrap()
    pub(crate) fn trap_affects_steed(&mut self, trap: usize, missile: Option<ObjectId>) -> bool {
        let Some(steed) = self.hero.steed else {
            return false;
        };
        let kind = i32::from(self.level.traps[trap].kind);
        self.monsters.steed_shares_position(&self.hero);
        let killed = match kind {
            ARROW_TRAP => self.missile_hits_monster(8, steed, missile, 0, false),
            DART_TRAP => self.missile_hits_monster(7, steed, missile, 0, false),
            SLP_GAS_TRAP => {
                let creature = Creature::Monster(steed);
                if !self.resists_sleep(creature)
                    && !self
                        .monsters
                        .monster_type_of(&self.catalog, steed)
                        .breathless()
                    && !self.monsters.get(steed).is_helpless()
                {
                    let turns = self.rng.roll(25);
                    if self.put_monster_to_sleep(steed, turns, None) {
                        // You can feel it even if blind.
                        let name = self.monster_name_upper(steed);
                        self.print_message(&format!("{name} suddenly falls asleep!"));
                    }
                }
                false
            }
            LANDMINE => {
                let damage = self.rng.roll(16);
                self.missile_hits_monster(0, steed, None, damage, false)
            }
            PIT | SPIKED_PIT => {
                self.monsters.get(steed).is_dead() || {
                    let damage = self.rng.roll(if kind == PIT { 6 } else { 10 });
                    self.missile_hits_monster(0, steed, None, damage, false)
                }
            }
            POLY_TRAP => {
                if !self.resists_magic(Creature::Monster(steed))
                    && !self.monster_resists(steed, WAND_CLASS, 0, false)
                {
                    // The change probably ends in steed_changed_shape().
                    self.change_shape(steed, None, true, false);
                }
                false
            }
            _ => return false,
        };
        if killed {
            self.dismount(DismountReason::Polymorph);
        }
        true
    }

    /// The steed that a land mine killed left a corpse: its saddle, which the
    /// explosion scattered, goes where that is.
    /// C: trap.c:keep_saddle_with_steedcorpse()
    pub(crate) fn keep_saddle_with_steed_corpse(
        &mut self,
        steed: u32,
        head: Option<ObjectId>,
        saddle: ObjectId,
    ) -> bool {
        for object in self.objects.object_chain(head) {
            let o = self.objects.get(object);
            let contents = o.contents;
            let of_steed = o.kind == CORPSE
                && o.extensions
                    .as_ref()
                    .and_then(|e| e.monster.as_ref())
                    .is_some_and(|m| m.id == steed);
            if of_steed {
                // Move saddle.
                if let Some((x, y)) = self.object_location(object) {
                    self.extract_object(saddle);
                    self.place_object(saddle, x, y);
                    self.stack_object(saddle);
                }
                return true;
            }
            if contents.is_some() && self.keep_saddle_with_steed_corpse(steed, contents, saddle) {
                return true;
            }
        }
        false
    }

    /// Wand or spell `object`, aimed down, hits the hero's steed: whether it
    /// had an effect on it.
    /// C: zap.c:zap_steed()
    pub(crate) fn zap_steed(&mut self, object: ObjectId) -> bool {
        let Some(steed) = self.hero.steed else {
            return false;
        };
        let m = self.monsters.get(steed);
        self.context.projectile_position = m.position;
        self.context.not_on_head = false;
        match self.objects.get(object).kind {
            // Default processing is as for other monsters.
            WAN_PROBING => {
                self.probing_shows_monster(steed);
                self.learn_wand(object);
            }
            WAN_TELEPORTATION | SPE_TELEPORT_AWAY => {
                // You go together.
                self.teleport_hero(None);
                let (x, y) = (self.hero.previous_position.x, self.hero.previous_position.y);
                let controlled = self.hero.has_property(TELEPORT_CONTROL) && !self.hero.stunned();
                if controlled
                    || !self.display.vision.could_see(x, y)
                    || self.hero.distance_to(x, y) >= 16
                {
                    self.learn_wand(object);
                }
            }
            SPE_CURE_SICKNESS | WAN_MAKE_INVISIBLE | WAN_CANCELLATION | SPE_CANCELLATION
            | WAN_POLYMORPH | SPE_POLYMORPH | WAN_STRIKING | SPE_FORCE_BOLT | WAN_SLOW_MONSTER
            | SPE_SLOW_MONSTER | WAN_SPEED_MONSTER | SPE_HEALING | SPE_EXTRA_HEALING
            | SPE_DRAIN_LIFE | WAN_OPENING | SPE_KNOCK => {
                self.zap_hits_monster(steed, object);
            }
            _ => return false,
        }
        true
    }

    /// Whether the saddle the hero sits on is cursed.
    pub(crate) fn saddle_is_cursed(&self) -> bool {
        self.hero
            .steed
            .and_then(|steed| self.monsters.which_armor(&self.objects, steed, W_SADDLE))
            .is_some_and(|saddle| self.objects.get(saddle).cursed)
    }

    /// Whether the hero's steed cannot go on; with `check_eating`, also
    /// because it is eating.
    /// C: steed.c:stucksteed()
    pub(crate) fn steed_is_stuck(&mut self, check_eating: bool) -> bool {
        let Some(steed) = self.hero.steed else {
            return false;
        };
        // Check whether steed can move.
        if self.monsters.get(steed).is_helpless() {
            let name = self.monster_name_your_upper(steed);
            self.print_message(&format!("{name} won't move!"));
            return true;
        }
        // Optionally check whether steed is in the midst of a meal.
        if check_eating && self.monsters.get(steed).eating_timeout != 0 {
            let name = self.monster_name_your_upper(steed);
            self.print_message(&format!("{name} is still eating."));
            return true;
        }
        false
    }

    /// Puts `saddle`, or a new, fully identified one, on monster `monster`, if
    /// it can wear one and has none.
    /// C: steed.c:put_saddle_on_mon()
    pub fn put_saddle_on_monster(
        &mut self,
        saddle: Option<crate::game::ObjectId>,
        monster: MonsterId,
    ) {
        if !self.monsters.can_saddle(&self.catalog, monster)
            || self
                .monsters
                .which_armor(&self.objects, monster, W_SADDLE)
                .is_some()
        {
            // C reports a saddle that would be orphaned with impossible().
            return;
        }
        let saddle = match saddle {
            Some(saddle) => saddle,
            None => {
                let saddle = self.make_object(SADDLE, true, false);
                self.fully_identify_object(saddle);
                saddle
            }
        };
        if self.monster_pick_up(monster, saddle) {
            game_panic("merged saddle?");
        }
        let m_id = self.monster(monster).id;
        self.monster_mut(monster).worn_mask |= W_SADDLE;
        let o = self.objects.get_mut(saddle);
        o.worn_mask = W_SADDLE;
        o.corpse_species = m_id as i32; // C `leashmon`
        self.update_monster_extrinsics(monster, saddle, true, false);
    }
}

impl MonsterStore {
    /// A ridden steed always shares the hero's location.
    /// C: dungeon.c:u_on_newpos()
    pub(crate) fn steed_shares_position(&mut self, hero: &Hero) {
        if let Some(steed) = hero.steed {
            let hero = hero.position;
            let m = self.get_mut(steed);
            m.position.x = hero.x;
            m.position.y = hero.y;
        }
    }

    /// Whether monster `monster` can wear a saddle.
    /// C: steed.c:can_saddle()
    pub fn can_saddle(&self, catalog: &Catalog, monster: MonsterId) -> bool {
        let monster_type = self.monster_type_of(catalog, monster);
        STEEDS.contains(&monster_type.symbol)
            && monster_type.size >= MZ_MEDIUM
            && (!monster_type.humanoid() || monster_type.symbol == S_CENTAUR)
            && !monster_type.amorphous()
            && !monster_type.noncorporeal()
            && !monster_type.is_whirly()
            && !monster_type.unsolid()
    }
}

impl Hero {
    /// Whether the hero rides, but not well enough to reach the floor.
    pub(crate) fn rides_unskilled(&self) -> bool {
        self.steed.is_some() && self.skill_level(P_RIDING) < P_BASIC
    }

    /// The place next to the hero in the direction of the current command.
    fn spot_ahead(&self) -> (i16, i16) {
        let hero = self.position;
        (hero.x + self.dx as i16, hero.y + self.dy as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    /// C's can_saddle() in steed.c: a medium or larger quadruped, unicorn,
    /// angel, centaur, dragon or jabberwock that is solid and not humanoid
    /// (centaurs excepted).
    #[test]
    fn only_some_monsters_take_a_saddle() {
        let catalog = Catalog::default();
        for (species, expected) in [
            (PM_PONY, true),
            (PM_TITANOTHERE, true),
            (PM_KI_RIN, true),
            (PM_ALEAX, false),
            (PM_PLAINS_CENTAUR, true),
            (PM_BABY_RED_DRAGON, true),
            (PM_JABBERWOCK, true),
            (PM_JACKAL, false),
            (PM_AIR_ELEMENTAL, false),
        ] {
            let mut monsters = MonsterStore::default();
            let id = monsters.insert(Monster {
                id: 1,
                species,
                ..Monster::default()
            });
            assert_eq!(monsters.can_saddle(&catalog, id), expected, "{species:?}");
        }
    }
}

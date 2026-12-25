// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from monmove.c, quest.c, trap.c, lock.c and
// artifact.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// Copyright 1991, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! How a monster spends its move (`monmove.c`): noticing the hero, fleeing,
//! choosing where to go, opening doors on the way and picking things up.
//!
//! C: monmove.c

use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{
    COLNO, D_BROKEN, D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED, Level, ROWNO, RoomKind,
    Terrain,
};
use crate::dungeon::teleport::RLOC_MSG;
use crate::game::Catalog;
use crate::game::Context;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::Monster;
use crate::monster::body_parts::{ARM, HEAD};
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::monster::monster_type::NATTK;
use crate::monster::positions::*;
use crate::monster::priest::SpecialMove;
use crate::monster::traits::Creature;
use crate::monster::{MTSZ, MonsterStore};
use crate::object::ObjectStore;
use crate::object::creation::is_container;
use crate::object::names::grammar::{an, capitalized, make_plural};
use nethack_data::support::coord::Coord;
use nethack_data::support::util::{chebyshev_distance, distance_squared, sign_of};
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What weapon a monster wants (`Monster::weapon_check`).
/// C: enum wpn_chk_flags
pub(super) const NO_WEAPON_WANTED: i16 = 0;
pub(crate) const NEED_WEAPON: i16 = 1;
pub(crate) const NEED_RANGED_WEAPON: i16 = 2;
pub(crate) const NEED_HTH_WEAPON: i16 = 3;
pub(super) const NEED_PICK_AXE: i16 = 4;
pub(super) const NEED_AXE: i16 = 5;
pub(super) const NEED_PICK_OR_AXE: i16 = 6;

/// How far (squared) monsters can use polearms.
/// C: MON_POLE_DIST
const MONSTER_POLE_DISTANCE: i32 = 5;

/// In a door's looted bits: the watch has warned the hero.
/// C: D_WARNED
const DOOR_WARNED: u8 = 16;

/// What a monster's move came to.
/// C: MMOVE_NOTHING
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MonsterMove {
    Nothing,
    Moved,
    Died,
    /// It used up all its actions.
    Done,
    /// It has nowhere to go.
    NoMoves,
}

/// What a monster can do to doors and walls, for [`Game::after_monster_move`].
#[derive(Clone, Copy, Debug)]
struct DoorSkills {
    /// What kind of monster it was before it moved.
    /// C: postmov()'s ptr
    species: Species,
    can_tunnel: bool,
    can_unlock: bool,
    can_open: bool,
}

/// Which way a monster goes: C's `appr`.
/// C: m_move()'s appr
const APPROACH_TOWARDS: i32 = 1;
const APPROACH_ANYWHERE: i32 = 0;
const APPROACH_AWAY: i32 = -1;
/// Keep to the range of a weapon that returns when thrown.
const APPROACH_KEEP_RANGE: i32 = -2;

impl Game {
    /// A trapped door explodes in monster `monster`'s face; true if it dies.
    /// C: monmove.c:mb_trapped()
    pub(crate) fn door_explodes_on(&mut self, monster: MonsterId, seen: bool) -> bool {
        if self.flags.verbose {
            if seen && !self.hero.unaware(&self.context) {
                self.print_monster_message(Some(monster), "KABOOM!!  You see a door explode.");
            } else if !self.hero.deaf() {
                let how = if self.monsters.monster_distance_to_hero(&self.hero, monster) > 7 * 7 {
                    "distant"
                } else {
                    "nearby"
                };
                self.you_hear(&format!("a {how} explosion."));
            }
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.wake_monsters_near(x, y, 7 * 7);
        let damage = self.rng.roll(15);
        let m = self.monsters.get_mut(monster);
        m.stunned = true;
        m.hit_points -= damage;
        if m.is_dead() {
            self.monster_dies(monster);
            if self.monsters.get(monster).is_dead() {
                return true;
            }
        }
        self.monsters
            .get_mut(monster)
            .monster_learns_traps(TRAPPED_DOOR);
        false
    }

    /// Monster `monster` yells `shout`, or waves its arms at a deaf hero.
    /// C: monmove.c:mon_yells()
    pub(crate) fn monster_yells(&mut self, monster: MonsterId, shout: &str) {
        if self.hero.deaf() {
            if self.can_spot_monster(monster) {
                // "waves" rather than "gestures": sounds unfriendly.
                let no_limbs = self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .has_no_limbs();
                let name = self.a_monster_name_upper(monster);
                let verb = if no_limbs { "shakes" } else { "waves" };
                let his = self.monster_his(monster);
                let what = if no_limbs {
                    self.monsters
                        .monster_body_part(&self.catalog, monster, HEAD)
                        .to_owned()
                } else {
                    let arm = self.monsters.monster_body_part(&self.catalog, monster, ARM);
                    String::from_utf8_lossy(&make_plural(arm.as_bytes())).into_owned()
                };
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} angrily {verb} {his} {what}!"),
                );
            }
            return;
        }
        if self.can_spot_monster(monster) {
            let name = self.a_monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} yells:"));
        } else {
            self.you_hear("someone yell:");
        }
        self.verbalize(shout);
    }

    /// Monster `monster` breaks the boulder at (`x`, `y`), if it can.
    /// C: monmove.c:m_break_boulder()
    pub(super) fn monster_breaks_boulder(&mut self, monster: MonsterId, x: i16, y: i16) {
        if !self.monsters.can_break_boulder(&self.catalog, monster) {
            return;
        }
        let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) else {
            return;
        };
        if !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_rider()
        {
            if !self.hero.deaf()
                && self.monsters.monster_distance_to_hero(&self.hero, monster) < 4 * 4
            {
                if self.can_spot_monster(monster) {
                    let m = self.monsters.get(monster);
                    let (monster_x, monster_y) = (m.position.x, m.position.y);
                    self.interface.set_message_location(monster_x, monster_y);
                }
                let what = if self.monsters.get(monster).is_priest {
                    "a prayer"
                } else {
                    "an incantation"
                };
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} mutters {what}."));
            }
            let delay = self.rng.range(20, 10);
            self.monsters.get_mut(monster).special_attack_timeout += delay;
        }
        if self.display.vision.can_see_location(x, y) {
            self.interface.set_message_location(x, y);
            self.print_message_the("boulder falls apart.");
        }
        if self.objects.get(boulder).unpaid {
            self.bill_dummy_object(boulder);
        }
        self.fracture_rock(boulder);
    }

    /// Notes whether quest nemesis `monster` is fighting the hero.
    /// C: quest.c:quest_stat_check()
    fn check_quest_status(&mut self, monster: MonsterId) {
        if self.monsters.monster_type_of(&self.catalog, monster).sound == MS_NEMESIS {
            let hero = self.hero.position;
            self.hero_extras.quest_status.in_battle = !self.monsters.get(monster).is_helpless()
                && self.monsters.is_near_monster(monster, hero);
        }
    }

    /// A watchman who sees the hero picking a lock or digging objects.
    /// C: monmove.c:watch_on_duty()
    fn watchman_on_duty(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let ahead = Coord {
            x: self.hero.position.x + self.hero.dx as i16,
            y: self.hero.position.y + self.hero.dy as i16,
        };
        if !(m.peaceful
            && self.level.in_town(ahead)
            && m.can_see
            && self.monster_sees_hero(monster)
            && self.rng.below(3) == 0)
        {
            return;
        }
        if let Some(door) = self.hero.door_being_picked(&self.context)
            && self.level.terrain_at(door.x, door.y) == Terrain::Door
            && self.level.door_flags_at(door.x, door.y) & D_LOCKED != 0
        {
            let m = self.monsters.get(monster);
            if self.display.vision.could_see(m.position.x, m.position.y) {
                let cell = self
                    .level
                    .cell_mut(door)
                    .expect("terrain_at() found a door there, so it is on the map");
                if cell.door_flags & DOOR_WARNED != 0 {
                    self.monster_yells(monster, "Halt, thief!  You're under arrest!");
                    let deaf = self.hero.deaf();
                    self.anger_guards(deaf);
                } else {
                    cell.door_flags |= DOOR_WARNED;
                    self.monster_yells(monster, "Hey, stop picking that lock!");
                }
                self.stop_occupation();
            }
        } else if self.context.is_digging() {
            let at = self.context.action.digging.position;
            self.watchman_sees_digging(Some(monster), at.x, at.y, false);
        }
    }

    /// Gives monster `monster` its move (with `act`), and stops what the hero
    /// is busy with if a threat comes into view; true if it died.
    /// C: monmove.c:dochugw()
    pub(crate) fn monster_acts_watched(&mut self, monster: MonsterId, act: bool) -> bool {
        const NOTICE_LIMIT: i32 = (BOLT_LIM + 1) * (BOLT_LIM + 1);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let busy = self.context.loop_state.occupation.is_some();
        let already_seen = act && busy && self.can_spot_monster(monster);
        let died = act && self.monster_acts(monster);
        // A similar check is in monster_nearby(). Check whether the hero
        // notices the monster and stops the current activity.
        if self.context.loop_state.occupation.is_some() && !died {
            let m = self.monsters.get(monster);
            let (from_x, from_y, can_move, peaceful) =
                (m.position.x, m.position.y, m.can_move, m.peaceful);
            let threatening = self.hero.hallucination()
                || (!peaceful
                    && !self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .has_no_attacks());
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            if threatening
                && self.monsters.monster_distance_to_hero(&self.hero, monster) <= NOTICE_LIMIT
                // And the monster was not already in view and close.
                && (!already_seen
                    || !self.display.vision.could_see(x, y)
                    || self.hero.distance_to(x, y) > NOTICE_LIMIT)
                && self.can_spot_monster(monster)
                && self.display.vision.could_see(from_x, from_y)
                && can_move
                && !self.is_scary_square(hero_x, hero_y, monster)
            {
                self.stop_occupation();
            }
        }
        died
    }

    /// Whether monster `monster` is afraid of (`x`, `y`); (0, 0) asks about
    /// being scared by sound.
    /// C: monmove.c:onscary()
    pub(super) fn is_scary_square(&self, x: i16, y: i16, monster: MonsterId) -> bool {
        self.on_scary_square(x, y, self.monsters.get(monster))
    }

    /// Whether noise wakes sleeping monster `monster`.
    /// C: monmove.c:disturb()
    fn disturb_monster(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        // Nymphs, jabberwocks and leprechauns sleep soundly.
        let sound_sleeper =
            t.symbol == S_NYMPH || m.species == PM_JABBERWOCK || t.symbol == S_LEPRECHAUN;
        let disguised = matches!(
            m.appearance_kind(),
            APPEARANCE_FURNITURE | APPEARANCE_OBJECT
        );
        if self.display.vision.could_see(m.position.x, m.position.y)
            && self.monsters.monster_distance_to_hero(&self.hero, monster) <= 100
            && (!self.hero.stealth() || (m.species == PM_ETTIN && self.rng.below(10) != 0))
            && (!sound_sleeper || self.rng.below(50) == 0)
            && (self.hero.aggravates_monsters()
                || t.symbol == S_DOG
                || t.symbol == S_HUMAN
                || (self.rng.below(7) == 0 && !disguised))
        {
            self.wake_message(monster, !m.peaceful);
            self.monsters.get_mut(monster).sleeping = false;
            return true;
        }
        false
    }

    /// Monster `monster` lets go of the hero.
    /// C: monmove.c:release_hero()
    fn release_hero(&mut self, monster: MonsterId) {
        if self.hero.stuck_to != Some(monster) {
            return;
        }
        if self.hero.swallowed {
            self.expel_hero(monster, true);
        } else if !self.creature_type(Creature::Hero).sticks() {
            self.unstick_monster(monster);
            self.you("get released!");
        }
    }

    /// The first living monster of type `species` on the level.
    /// C: monmove.c:find_pmmonst()
    pub(super) fn find_monster_of_species(&self, species: Species) -> Option<MonsterId> {
        if self.catalog.monster_vitals[species.index()]
            .flags
            .intersects(G_GENOD)
        {
            return None;
        }
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&id| {
                let m = self.monsters.get(id);
                !m.is_dead() && m.species == species
            })
    }

    /// Killer bee `monster` eats royal jelly `jelly` to become a queen, unless
    /// there is one: `Some(true)` if that killed it.
    /// C: monmove.c:bee_eat_jelly()
    pub(super) fn bee_eats_jelly(&mut self, monster: MonsterId, jelly: ObjectId) -> Option<bool> {
        if self.find_monster_of_species(PM_QUEEN_BEE).is_some() {
            return None;
        }
        let o = self.objects.get(jelly);
        let delay = if o.blessed {
            3
        } else if !o.cursed {
            5
        } else {
            7
        };
        let mut jelly = jelly;
        if o.quantity > 1 {
            jelly = self.split_object(jelly, 1);
        }
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            let what = an(&self.object_name(jelly));
            self.print_monster_message(Some(monster), &format!("{name} eats {what}."));
        }
        self.destroy_object(jelly);
        let queen_level = self.catalog.monster_types[PM_QUEEN_BEE.index()].level;
        let m = self.monsters.get_mut(monster);
        if i32::from(m.level) < i32::from(queen_level) - 1 {
            m.level = (queen_level - 1) as u8;
        }
        self.grow_up_monster(monster, None);
        let m = self.monsters.get_mut(monster);
        if m.is_dead() {
            return Some(true);
        }
        m.frozen_timeout = delay;
        m.can_move = false;
        m.timed_sleep = false;
        Some(false)
    }

    /// Gelatinous cube `monster` digests something organic it carries; false
    /// if it has nothing to.
    /// C: monmove.c:gelcube_digests()
    fn cube_digests(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        if m.eating_timeout != 0 {
            return false;
        }
        let Some(meal) = self
            .objects
            .object_chain(m.inventory)
            .into_iter()
            .find(|&o| {
                self.objects.is_organic(&self.catalog, o)
                    && self.objects.get(o).artifact == 0
                    && !self.objects.is_branch_prize(&self.context, o)
            })
        else {
            return false;
        };
        let eating = self.monsters.get(monster).eating_timeout;
        let eating = self.objects.eaten_portion(&self.catalog, eating, meal);
        self.monsters.get_mut(monster).eating_timeout = eating;
        self.extract_from_monster_inventory(monster, meal, true);
        self.monster_consumes(monster, meal);
        true
    }

    /// Gremlins flee the light of Sunsword and gold dragon scales.
    /// C macro: monmove.c:flees_light()
    fn flees_light(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let shines = |o: Option<ObjectId>| {
            o.is_some_and(|o| self.objects.get(o).lit && self.objects.artifact_light(o))
        };
        m.species == PM_GREMLIN
            && (shines(self.hero_extras.worn.weapon) || shines(self.hero_extras.worn.body_armor))
            // Not applicable if the monster can't see or the hero's out of
            // its line of sight.
            && m.can_see
            && self.display.vision.could_see(m.position.x, m.position.y)
    }

    /// Monster `monster` starts to flee for `time` turns, or until it is not
    /// afraid any more for 0. With `first`, a monster already fleeing is left
    /// alone; with `message`, the hero may see it turn.
    /// C: monmove.c:monflee()
    pub(crate) fn monster_flees(
        &mut self,
        monster: MonsterId,
        time: i32,
        first: bool,
        message: bool,
    ) {
        if self.monsters.get(monster).is_dead() {
            return;
        }
        if self.hero.stuck_to == Some(monster) {
            // Expel or unstick the hero.
            self.release_hero(monster);
        }
        let fleeing = self.monsters.get(monster).fleeing;
        if !first || !fleeing {
            let m = self.monsters.get_mut(monster);
            if time == 0 {
                m.flee_timeout = 0;
            } else if !m.fleeing || m.flee_timeout != 0 {
                // Don't lose untimed scare.
                let mut time = time + i32::from(m.flee_timeout);
                // Ensure the monster flees long enough to visibly stop
                // fighting.
                if time == 1 {
                    time += 1;
                }
                m.flee_timeout = time.min(127) as u8;
            }
            let m = self.monsters.get(monster);
            let disguised = matches!(
                m.appearance_kind(),
                APPEARANCE_FURNITURE | APPEARANCE_OBJECT
            );
            if !fleeing && message && self.can_see_monster(monster) && !disguised {
                self.flee_message(monster);
            }
            let m = self.monsters.get(monster);
            if m.species == PM_VROCK && m.special_attack_timeout == 0 {
                let delay = 75 + self.rng.below(25);
                let m = self.monsters.get_mut(monster);
                m.special_attack_timeout = delay;
                let (x, y) = (m.position.x, m.position.y);
                self.create_gas_cloud(x, y, 5, 8);
            }
            self.monsters.get_mut(monster).fleeing = true;
        }
        // Its track is of where it came from, not where it can flee to.
        self.monsters.clear_monster_track(monster);
    }

    fn flee_message(&mut self, monster: MonsterId) {
        // Unfortunately we can't distinguish between temporary sleep and
        // temporary paralysis, so both conditions receive the same alternate
        // message.
        if !self.monsters.get(monster).can_move
            || self.monsters.monster_type_of(&self.catalog, monster).speed == 0
        {
            let name = self.monster_name_with_adjective(monster, "immobile");
            self.print_monster_message(Some(monster), &format!("{name} seems to flinch."));
        } else if self.flees_light(monster) {
            if self.hero.unaware(&self.context) {
                // Tell the player even if the hero is unconscious.
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} is frightened."));
            } else if self.rng.below(10) != 0 || self.hero.deaf() {
                // Via flees_light(), the hero is wielding or wearing a light.
                let source = if let Some(w) = self
                    .hero_extras
                    .worn
                    .weapon
                    .filter(|&w| self.objects.artifact_light(w))
                {
                    self.bare_artifact_name(w)
                } else if let Some(a) = self
                    .hero_extras
                    .worn
                    .body_armor
                    .filter(|&a| self.objects.artifact_light(a))
                {
                    self.your_object_name(a)
                } else {
                    "[its imagination?]".to_owned()
                };
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} flees from the painful light of {source}."),
                );
            } else {
                self.verbalize("Bright light!");
            }
        } else {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} turns to flee."));
        }
    }

    /// Whether the hero seems in range of monster `monster`, next to it, and
    /// scares it, in which case it flees.
    /// C: monmove.c:distfleeck()
    fn check_distance_and_fear(&mut self, monster: MonsterId) -> (bool, bool, bool) {
        let brave_gremlin = self.rng.below(5) == 0;
        let m = self.monsters.get(monster);
        let (believed_x, believed_y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        let in_range = distance_squared(
            m.position,
            Coord {
                x: believed_x,
                y: believed_y,
            },
        ) <= BOLT_LIM * BOLT_LIM;
        let nearby = in_range
            && self.monsters.is_near_monster(
                monster,
                Coord {
                    x: believed_x,
                    y: believed_y,
                },
            );
        // It may be near where it thinks the hero is, but cannot see the
        // sanctuary or engraving where the hero really is.
        let m = self.monsters.get(monster);
        let unseen = !m.can_see
            || (self.hero.invisible()
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .perceives());
        let (x, y) = if unseen {
            (believed_x, believed_y)
        } else {
            (self.hero.position.x, self.hero.position.y)
        };
        let saw_scary = self.is_scary_square(x, y, monster);
        let scared = nearby
            && (saw_scary
                || (self.flees_light(monster) && !brave_gremlin)
                || (!self.monsters.get(monster).peaceful
                    && self.monster_in_hero_sanctuary(monster)));
        if scared {
            let limit = if self.rng.below(7) != 0 { 10 } else { 100 };
            let time = self.rng.roll(limit);
            self.monster_flees(monster, time, true, true);
        }
        (in_range, nearby, scared)
    }

    /// Mind flayer `monster` sends out a wave of psychic energy.
    /// C: monmove.c:mind_blast()
    fn mind_blast(&mut self, monster: MonsterId) {
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} concentrates."));
        }
        if self.monsters.monster_distance_to_hero(&self.hero, monster) > BOLT_LIM * BOLT_LIM {
            self.you("sense a faint wave of psychic energy.");
            return;
        }
        self.print_message("A wave of psychic energy pours over you!");
        if self.monsters.get(monster).peaceful
            && (!self.hero.conflict() || self.resists_conflict(monster))
        {
            self.print_message("It feels quite soothing.");
        } else if !self.hero.invulnerable {
            let senses = self.senses_monster(monster);
            let blind_telepathy = self.hero.blind_telepathy();
            if senses || (blind_telepathy && self.rng.below(2) != 0) || self.rng.below(10) == 0 {
                // The hero has been mimicking or hiding.
                if self.hero.undetected {
                    self.hero.undetected = false;
                    let (x, y) = (self.hero.position.x, self.hero.position.y);
                    self.update_location(x, y);
                }
                let what = if senses {
                    "telepathy"
                } else if blind_telepathy {
                    "latent telepathy"
                } else {
                    "mind"
                };
                self.print_message(&format!("It locks on to your {what}!"));
                let mut damage = self.rng.roll(15);
                if self.hero.has_property(HALF_SPDAM) {
                    damage = (damage + 1) / 2;
                }
                self.lose_hit_points(damage, "psychic blast");
            }
        }
        let mut next = self.level.monsters;
        while let Some(other) = next {
            next = self.monsters.get(other).next;
            let o = self.monsters.get(other);
            if o.is_dead() || o.peaceful == self.monsters.get(monster).peaceful {
                continue;
            }
            let t = self.monsters.monster_type_of(&self.catalog, other);
            if t.mindless() || other == monster {
                continue;
            }
            let blinded = o.blinded_timeout != 0;
            if (t.telepathic() && (self.rng.below(2) != 0 || blinded)) || self.rng.below(10) == 0 {
                // Wake it up first, to bring a hidden monster out of hiding.
                self.wake_up(other, false);
                let o = self.monsters.get(other);
                if self
                    .display
                    .vision
                    .can_see_location(o.position.x, o.position.y)
                {
                    let name = self.monster_name(other);
                    self.print_message(&format!("It locks on to {name}."));
                }
                let damage = self.rng.roll(15);
                let o = self.monsters.get_mut(other);
                o.hit_points -= damage;
                if o.is_dead() {
                    self.monster_killed(other, Some(""), i32::from(AD_DRIN.0));
                }
            }
        }
    }

    /// What creature `creature` does every turn without moving: a fog cloud
    /// leaves vapor.
    /// C: monmove.c:m_everyturn_effect()
    pub(crate) fn monster_every_turn_effect(&mut self, creature: Creature) {
        if self.creature_type(creature).index == i32::from(PM_FOG_CLOUD.0) {
            let (x, y) = self.monsters.creature_position(&self.hero, creature);
            if !self.level.closed_door(x, y) && self.level.visible_region_at(x, y).is_none() {
                self.create_gas_cloud(x, y, 1, 0);
            }
        }
    }

    /// What creature `creature` leaves behind when it moves.
    /// C: monmove.c:m_postmove_effect()
    fn creature_leaves_trail(&mut self, creature: Creature) {
        let (x, y, cancelled) = match creature {
            Creature::Hero => (
                self.hero.previous_position.x,
                self.hero.previous_position.y,
                false,
            ),
            Creature::Monster(id) => {
                let m = self.monsters.get(id);
                (m.position.x, m.position.y, m.cancelled)
            }
        };
        // Hezrous create clouds of stench. This does not cost a move.
        match self.creature_type(creature).species_index_of() {
            PM_HEZROU => self.create_gas_cloud(x, y, 1, 8),
            PM_STEAM_VORTEX if !cancelled => self.create_gas_cloud(x, y, 1, 0),
            _ => {}
        }
    }

    /// Gives monster `monster` its move; true if it died.
    /// C: monmove.c:dochug()
    /// C: monmove.c:m_arrival()
    pub(crate) fn monster_acts(&mut self, monster: MonsterId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Pre-movement adjustments.
        let m = self.monsters.get_mut(monster);
        m.strategy &= !STRAT_ARRIVE;
        // Check for waiting for the hero to come into view.
        if m.strategy.intersects(STRAT_WAITFORU) {
            let hurt = m.hit_points < m.max_hit_points;
            if self.monster_sees_hero(monster) || hurt {
                self.monsters.get_mut(monster).strategy &= !STRAT_WAITFORU;
            }
        }
        // Update the quest status flags.
        self.check_quest_status(monster);

        if self.monster_stays_still(monster) {
            return false;
        }
        if self.monster_recovers_or_teleports(monster, &t) {
            return false;
        }
        // Shriekers and Medusa have irregular abilities which must be
        // checked every turn. These abilities do not cost a turn when used.
        self.monster_responds(monster);
        if self.monsters.get(monster).is_dead() {
            return true;
        }
        // Fleeing monsters might set their courage.
        let m = self.monsters.get(monster);
        if m.fleeing
            && m.flee_timeout == 0
            && m.hit_points == m.max_hit_points
            && self.rng.below(25) == 0
        {
            self.monsters.get_mut(monster).fleeing = false;
        }
        // Cease conflict-induced swallow or grab if conflict has ended.
        let m = self.monsters.get(monster);
        if self.hero.stuck_to == Some(monster) && m.peaceful && !m.confused && !self.hero.conflict()
        {
            self.release_hero(monster);
            return false; // It uses up its turn.
        }
        self.set_believed_hero_position(monster);
        // Must be done after you move and before the monster does. The
        // set_believed_hero_position() call in move_monster() doesn't suffice
        // since the variables in_range and nearby all depend on it.
        if t.is_covetous() {
            // Monsters that want to acquire things may teleport, so do it
            // before they move.
            self.covetous_tactics(monster);
            if self.monsters.get(monster).is_off_map() {
                return false;
            }
            self.set_believed_hero_position(monster);
        }
        // Check distance and scariness of attacks.
        let (mut in_range, mut nearby, mut scared) = self.check_distance_and_fear(monster);

        if let Some(defense) = self.find_defensive_item(monster, false) {
            if self.use_defensive_item(monster, defense) {
                return true;
            }
        } else if let Some(item) = self.find_misc_item(monster)
            && self.use_misc_item(monster, item)
        {
            return true;
        }

        // Demonic blackmail!
        let m = self.monsters.get(monster);
        if nearby
            && t.sound == MS_BRIBE
            && m.peaceful
            && m.tameness == 0
            && !self.hero.swallowed
            && self.demon_blackmails(monster)
        {
            return true;
        }
        // The watch will look around and see if you are up to no good.
        if t.is_watch() {
            self.watchman_on_duty(monster);
        } else if t.is_mind_flayer() && self.rng.below(20) == 0 {
            self.mind_blast(monster);
            self.set_believed_hero_position(monster);
            (in_range, nearby, scared) = self.check_distance_and_fear(monster);
        }

        // If the monster won't attack the hero by itself, and wasn't afraid of
        // them already, look for other things to do. First, wield a weapon.
        let m = self.monsters.get(monster).clone();
        if self.monster_wields_for_melee(monster, &m, &t, in_range, nearby, scared) {
            return false;
        }
        // Killer bees eat royal jelly, and gelatinous cubes what they carry.
        if m.species == PM_KILLER_BEE
            && let Some(jelly) = self.level.object_kind_id_at(
                &self.objects,
                LUMP_OF_ROYAL_JELLY,
                m.position.x,
                m.position.y,
            )
            && let Some(died) = self.bee_eats_jelly(monster, jelly)
        {
            return died;
        }
        if m.species == PM_GELATINOUS_CUBE && self.cube_digests(monster) {
            return false;
        }

        // Now the actual moves.
        let mut status = MonsterMove::Nothing;
        let mut panic_attack = false;
        if self.prefers_to_move(monster, nearby, scared) {
            // Possibly cast an undirected spell if not attacking you. Note
            // that most of the time casters will choose a directed spell.
            let m = self.monsters.get(monster);
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            if m.special_attack_timeout == 0
                && distance_squared(
                    m.position,
                    Coord {
                        x: hero_x,
                        y: hero_y,
                    },
                ) <= 49
            {
                for attack in &t.attacks[..NATTK] {
                    if attack.kind == AT_MAGC
                        && matches!(attack.damage_type, AD_SPEL | AD_CLRC)
                        && self
                            .monster_casts_spell(monster, attack, false, false)
                            .contains(AttackOutcome::HIT)
                    {
                        status = MonsterMove::Done; // Bypass the move.
                        break;
                    }
                }
            }
            if status == MonsterMove::Nothing {
                status = self.move_monster(monster, false);
            }
            if self.monsters.get(monster).is_off_map() {
                return true;
            }
            if status != MonsterMove::Died {
                // Recalculate distance and fear.
                (in_range, nearby, scared) = self.check_distance_and_fear(monster);
            }
            match status {
                MonsterMove::NoMoves | MonsterMove::Nothing | MonsterMove::Done => {
                    if status == MonsterMove::NoMoves && scared {
                        // Cornered: attack in panic.
                        panic_attack = true;
                    }
                    // A vault guard may have left the map or died.
                    let m = self.monsters.get(monster);
                    if m.is_guard && (m.is_dead() || m.position.x == 0) {
                        return true;
                    }
                    if self.hero.hallucination() {
                        let (x, y) = (m.position.x, m.position.y);
                        self.update_location(x, y);
                    }
                }
                MonsterMove::Moved => {
                    if let Some(died) = self.monster_after_moving(monster, &t, nearby) {
                        return died;
                    }
                }
                MonsterMove::Died => return true,
            }
        }

        // Now, attack the player if possible: one attack set per monster per
        // move.
        if self.monster_attacks_if_hostile(monster, &t, status, in_range, scared, panic_attack) {
            return true;
        }
        self.monster_speaks_or_cusses(monster, in_range, nearby);
        status == MonsterMove::Died
    }

    /// Whether monster `monster` stays still this turn: frozen, waiting (the
    /// quest leaders get to speak), or asleep and not woken.
    /// C: monmove.c:dochug()
    fn monster_stays_still(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        if !m.can_move || m.strategy.intersects(STRAT_WAITMASK) {
            let (x, y) = (m.position.x, m.position.y);
            let talks = m.can_move && m.strategy.intersects(STRAT_CLOSE) && !m.sleeping;
            if self.hero.hallucination() {
                self.update_location(x, y);
            }
            let hero = self.hero.position;
            if talks && self.monsters.is_near_monster(monster, hero) {
                // Give the leaders a chance to speak.
                self.quest_monster_talks(monster);
            }
            return true; // Other frozen monsters can't do anything.
        }
        // There is a chance we will wake it.
        if self.monsters.get(monster).sleeping && !self.disturb_monster(monster) {
            if self.hero.hallucination() {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.update_location(x, y);
            }
            return true;
        }
        false
    }

    /// Monster `monster` wipes the dust where it is and may get over confusion
    /// or stunning; true if it teleported away instead of acting.
    /// C: monmove.c:dochug()
    fn monster_recovers_or_teleports(
        &mut self,
        monster: MonsterId,
        t: &nethack_data::tables::MonsterType,
    ) -> bool {
        // Not frozen or sleeping: wipe out texts written in the dust.
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.level.wipe_engraving_at(&mut self.rng, x, y, 1, false);
        // Confused monsters get unconfused with small probability.
        if self.monsters.get(monster).confused && self.rng.below(50) == 0 {
            self.monsters.get_mut(monster).confused = false;
        }
        // Stunned monsters get un-stunned with larger probability.
        if self.monsters.get(monster).stunned && self.rng.below(10) == 0 {
            self.monsters.get_mut(monster).stunned = false;
        }
        // Some monsters teleport.
        if self.monsters.get(monster).fleeing
            && self.rng.below(40) == 0
            && t.can_teleport()
            && !self.monsters.get(monster).is_wizard
            && !self.no_teleport_level(monster)
        {
            if self.relocate_monster_with(monster, RLOC_MSG) {
                self.leprechaun_stashes_gold(monster);
            }
            return true;
        }
        false
    }

    /// Monster `monster` (as it was, `m`), hostile and next to where it thinks
    /// the hero is, wields a melee weapon; true if that took its turn.
    /// C: monmove.c:dochug()
    fn monster_wields_for_melee(
        &mut self,
        monster: MonsterId,
        m: &Monster,
        t: &nethack_data::tables::MonsterType,
        in_range: bool,
        nearby: bool,
        scared: bool,
    ) -> bool {
        if (!m.peaceful || self.hero.conflict())
            && in_range
            && distance_squared(m.position, m.believed_hero_position) <= 8
            && t.has_attack_type(AT_WEAP)
        {
            // The scared check is necessary. Otherwise a monster that is one
            // square near the player but fleeing into a wall would keep
            // switching between pick-axe and weapon.
            let holds_pick = m
                .weapon
                .is_some_and(|w| self.objects.is_pick(&self.catalog, w));
            if !(scared && holds_pick)
                && m.weapon_check == NEED_WEAPON
                && !(m.trapped && !nearby && self.select_ranged_weapon(monster).is_some())
            {
                self.monsters.get_mut(monster).weapon_check = NEED_HTH_WEAPON;
                if self.monster_wields_item(monster) {
                    return true;
                }
            }
        }
        false
    }

    /// What monster `monster` does after moving: lets go of the hero, wakes
    /// buried zombies, and attacks from afar or from inside; `Some` with
    /// whether it died if its turn ends here.
    /// C: monmove.c:dochug()
    fn monster_after_moving(
        &mut self,
        monster: MonsterId,
        t: &nethack_data::tables::MonsterType,
        nearby: bool,
    ) -> Option<bool> {
        // If confused grabber has wandered off, let go.
        if self.hero.stuck_to == Some(monster)
            && !self.monsters.monster_next_to_hero(&self.hero, monster)
        {
            self.unstick_monster(monster);
        }
        let ceiling = self.topology.has_ceiling(self.hero.level);
        if t.grounded(ceiling) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.disturb_buried_zombies(x, y);
        }
        // The monster avoided you; it may have frozen instead.
        if self.monsters.get(monster).is_helpless() {
            return Some(false);
        }
        // Monsters that can attack from afar go on to.
        let ranged = !nearby
            && (self
                .monsters
                .ranged_attack_available(&self.catalog, &mut self.rng, monster)
                || t.has_attack_type(AT_WEAP)
                || self.find_offensive_item(monster).is_some());
        if !ranged {
            // An engulfer/grabber checks.
            if self.hero.is_engulfed_by(monster) {
                return Some(self.monster_attacks_hero(monster));
            }
            return Some(false);
        }
        None
    }

    /// Monster `monster`, if hostile (or in conflict), attacks the hero, and
    /// a long worm with its tail; true if it died.
    /// C: monmove.c:dochug()
    fn monster_attacks_if_hostile(
        &mut self,
        monster: MonsterId,
        t: &nethack_data::tables::MonsterType,
        status: MonsterMove,
        in_range: bool,
        scared: bool,
        panic_attack: bool,
    ) -> bool {
        if status != MonsterMove::Done
            && (!self.monsters.get(monster).peaceful
                || (self.hero.conflict() && !self.resists_conflict(monster)))
        {
            let hit_points = if self.hero.is_polymorphed() {
                self.hero.polymorph_hit_points
            } else {
                self.hero.hit_points
            };
            if ((in_range && !scared) || panic_attack)
                && !t.has_no_attacks()
                // The hero may have been killed and life-saved, say.
                && hit_points > 0
                && self.monster_attacks_hero(monster)
            {
                return true; // The monster died (e.g. exploded).
            }
            if self.monsters.get(monster).worm_number != 0 && self.worm_segments_attack(monster) {
                return true; // The worm died.
            }
        }
        false
    }

    /// Quest monsters next to the hero speak, and those that cuss may.
    /// C: monmove.c:dochug()
    fn monster_speaks_or_cusses(&mut self, monster: MonsterId, in_range: bool, nearby: bool) {
        // Special speeches for quest monsters.
        let m = self.monsters.get(monster);
        if !m.is_helpless() && nearby {
            self.quest_monster_talks(monster);
        }
        // Extra emotional attack for vampires, the Wizard and the like.
        let m = self.monsters.get(monster);
        if in_range
            && self.monsters.monster_type_of(&self.catalog, monster).sound == MS_CUSS
            && !m.peaceful
            && self.display.vision.could_see(m.position.x, m.position.y)
            && !m.invisible
            && self.rng.below(5) == 0
        {
            self.monster_cusses(monster);
        }
    }

    /// Whether monster `monster` moves before it thinks of attacking.
    /// C: monmove.c:dochug()
    fn prefers_to_move(&mut self, monster: MonsterId, nearby: bool, scared: bool) -> bool {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        !nearby
            || m.fleeing
            || scared
            || m.confused
            || m.stunned
            || (m.invisible && self.rng.below(3) == 0)
            || (t.symbol == S_LEPRECHAUN
                && self.objects.gold_in(self.hero_extras.inventory).is_none()
                && (self.objects.gold_in(m.inventory).is_some() || self.rng.below(2) != 0))
            || (t.is_wanderer() && self.rng.below(4) == 0)
            || (self.hero.conflict() && !m.is_wizard)
            || (!m.can_see && self.rng.below(4) == 0)
            || m.peaceful
    }

    /// Whether demon `monster` blackmails the hero, or a displaced image of
    /// the hero; true if it died or left.
    /// C: monmove.c:dochug()
    fn demon_blackmails(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (believed_x, believed_y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        if self.hero.is_at(believed_x, believed_y) {
            return self.demon_talks(monster);
        }
        let who = if self.display.vision.can_see_location(believed_x, believed_y) {
            self.monster_name_upper(monster)
        } else {
            "It".to_owned()
        };
        self.print_message(&format!("{who} whispers at thin air."));
        if self.creature_type(Creature::Hero).is_demon() {
            // "Good hunting, brother"
            if !self.teleport_restricted(monster) {
                self.relocate_monster_with(monster, RLOC_MSG);
            }
        } else {
            let m = self.monsters.get_mut(monster);
            m.invisible = false;
            m.permanently_invisible = false;
            let (x, y) = (m.position.x, m.position.y);
            // Why?  For the same reason in real demon talk.
            if self.can_see_monster(monster) {
                self.interface.set_message_location(x, y);
            }
            let name = self.a_monster_name_upper(monster);
            self.print_message(&format!("{name} gets angry!"));
            self.monsters.get_mut(monster).peaceful = false;
            self.set_malign(monster);
            // Since no way is an image going to pay it off.
        }
        false
    }

    /// Whether monster `monster` wants to pick up `object`.
    /// C: monmove.c:mon_would_take_item()
    pub(super) fn monster_wants_item(&self, monster: MonsterId, object: ObjectId) -> bool {
        const PRACTICAL: [i8; 4] = [WEAPON_CLASS, ARMOR_CLASS, GEM_CLASS, FOOD_CLASS];
        const MAGICAL: [i8; 6] = [
            AMULET_CLASS,
            POTION_CLASS,
            SCROLL_CLASS,
            WAND_CLASS,
            RING_CLASS,
            SPBOOK_CLASS,
        ];
        if Some(object) == self.hero_extras.worn.ball || Some(object) == self.hero_extras.worn.chain
        {
            return false;
        }
        let m = self.monsters.get(monster);
        let t = &self.catalog.monster_types[m.species.index()];
        let o = self.objects.get(object);
        let material = self.catalog.object_types.types[o.kind.index()].material;
        let load = self.monster_load(monster) * 100
            / self.monsters.monster_max_load(&self.catalog, monster);
        // Pets avoid cursed objects, and unicorns take only gems.
        if (m.tameness != 0 && o.cursed) || (t.is_unicorn() && material != GEMSTONE) {
            return false;
        }
        if !t.mindless() && !t.is_animal() && load < 75 && self.seeks_item(monster, object) {
            return true;
        }
        (t.likes_gold() && o.kind == GOLD_PIECE && load < 95)
            || (t.likes_gems() && o.class == GEM_CLASS && material != MINERAL && load < 85)
            || (t.likes_objects() && PRACTICAL.contains(&o.class) && load < 75)
            || (t.likes_magic() && MAGICAL.contains(&o.class) && load < 85)
            || (t.throws_rocks() && o.kind == BOULDER && load < 50 && !self.sokoban_rules())
            // Note: hides corrode, so cubes avoid boulders, iron balls and
            // what petrifies.
            || (m.species == PM_GELATINOUS_CUBE
                && o.class != ROCK_CLASS
                && o.class != BALL_CLASS
                && !(o.kind == CORPSE
                    && self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()))
    }

    /// Whether monster `monster` would eat `object` where it lies.
    /// C: monmove.c:mon_would_consume_item()
    fn monster_would_eat_item(&mut self, monster: MonsterId, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.kind == CORPSE
            && !self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()
            && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .corpse_eater()
        {
            return true;
        }
        let Some(hungry_time) = self
            .monsters
            .tame_pet_memory(monster)
            .map(|p| p.hungry_time)
        else {
            return false;
        };
        let food = self.pet_food_quality(monster, object);
        food < MANFOOD && (food < ACCFOOD || hungry_time <= self.clock.moves)
    }

    /// Whether the hero, polymorphed into something sticky, holds monster
    /// `monster`.
    /// C: monmove.c:itsstuck()
    pub(crate) fn is_stuck_to_hero(&mut self, monster: MonsterId) -> bool {
        if self.creature_type(Creature::Hero).sticks()
            && self.hero.stuck_to == Some(monster)
            && !self.hero.swallowed
        {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} cannot escape from you!"));
            return true;
        }
        false
    }

    /// Whether monster `monster` gets closer to `goal` by pushing
    /// another monster aside than by any other of `positions`.
    /// C: monmove.c:should_displace()
    pub(super) fn should_displace(
        &mut self,
        monster: MonsterId,
        positions: &[MonsterPosition],
        goal: Coord,
    ) -> bool {
        let (mut with, mut without): (Option<i32>, Option<i32>) = (None, None);
        for p in positions {
            let distance = distance_squared(p.at, goal);
            let shortest = if self.level.monster_at_position(p.at.x, p.at.y).is_some()
                && p.info.contains(ALLOW_MDISP)
                && !p.info.contains(ALLOW_M)
                && !self.is_undesirable_displacement(monster, p.at)
            {
                &mut with
            } else {
                &mut without
            };
            *shortest = Some(shortest.map_or(distance, |s| s.min(distance)));
        }
        match (with, without) {
            (Some(with), Some(without)) => with < without,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// Whether monster `monster` takes the turn to wield a tool to dig into
    /// `at`.
    /// C: monmove.c:m_digweapon_check()
    pub(super) fn wields_digging_tool(&mut self, monster: MonsterId, at: Coord) -> bool {
        let Coord { x, y } = at;
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let weapon = self.monsters.get(monster).weapon;
        let rogue_level = self.topology.is_named(self.hero.level, "rogue");
        let door = self.level.closed_door(x, y);
        if rogue_level
            || !t.tunnels()
            || !t.needs_pick()
            || weapon.is_some_and(|w| self.objects.is_welded_to_monster(&self.catalog, w))
            || !(self.level.may_dig(x, y) || door)
        {
            return false;
        }
        let pick = weapon.is_some_and(|w| self.objects.is_pick(&self.catalog, w));
        let axe = weapon.is_some_and(|w| self.objects.is_axe(&self.catalog, w));
        let terrain = self.level.terrain_at(x, y);
        let wanted = if door {
            // C asks for a tool that is both, which none is, so a monster
            // always looks for one; having the same one already costs nothing.
            (!pick || !axe).then_some(NEED_PICK_OR_AXE)
        } else if self.level.is_tree(terrain) {
            (!axe).then_some(NEED_AXE)
        } else if terrain == Terrain::Stone || terrain.is_wall() {
            (!pick).then_some(NEED_PICK_AXE)
        } else {
            None
        };
        if let Some(wanted) = wanted {
            self.monsters.get_mut(monster).weapon_check = wanted;
        }
        self.monsters.get(monster).weapon_check >= NEED_PICK_AXE
            && self.monster_wields_item(monster)
    }

    /// Whether leprechaun `monster` has more gold than the hero, and so keeps
    /// away.
    /// C: monmove.c:leppie_avoidance()
    fn leprechaun_avoids_hero(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let amount = |head| {
            self.objects
                .gold_in(head)
                .map_or(0, |g| self.objects.get(g).quantity)
        };
        m.species == PM_LEPRECHAUN
            && self.objects.gold_in(m.inventory).is_some()
            && amount(m.inventory) > amount(self.hero_extras.inventory)
    }

    /// Leprechaun `monster`, out of sight, may bury its gold.
    /// C: monmove.c:leppie_stash()
    fn leprechaun_stashes_gold(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if m.species != PM_LEPRECHAUN
            || m.is_dead()
            || self.monster_sees_hero(monster)
            || self.level.first_room_at(x, y, RoomKind::Shop) != 0
            || self.level.terrain_at(x, y) != Terrain::Room
            || self.level.trap_at(Coord { x, y }).is_some()
            || self.rng.below(4) == 0
        {
            return;
        }
        let Some(gold) = self.objects.gold_in(self.monsters.get(monster).inventory) else {
            return;
        };
        self.monster_drops(monster, gold, false);
        if let Some(gold) = self.level.gold_at(&self.objects, x, y) {
            self.bury_an_object(gold);
        }
    }

    /// Whether monster `monster` would rather keep its distance from the hero
    /// to shoot, throw or poke: the new approach, and the range to keep.
    /// C: monmove.c:m_balks_at_approaching()
    fn balks_at_approaching(&mut self, approach: i32, monster: MonsterId) -> (i32, i32, i32) {
        let m = self.monsters.get(monster).clone();
        let distance = distance_squared(m.position, m.believed_hero_position);
        // Peaceful, far away, or can't see you.
        if m.peaceful || distance >= 5 * 5 || !self.monster_sees_hero(monster) {
            return (approach, 0, 0);
        }
        // Has ammunition and the right launcher.
        if self.has_launcher_and_ammunition(monster) {
            return (APPROACH_AWAY, 0, 0);
        }
        if let Some(weapon) = m.weapon {
            // Is using a polearm and in range.
            if self.objects.is_polearm(&self.catalog, weapon) && distance <= MONSTER_POLE_DISTANCE {
                return (APPROACH_AWAY, 0, 0);
            }
            // Has a throw-and-return weapon.
            if let Some(returning) = self.objects.returning_weapon(weapon) {
                return (APPROACH_KEEP_RANGE, 2 * 2, returning.range);
            }
        }
        // Can attack from a distance, and is hurt or ready to.
        if self
            .monsters
            .ranged_attack_available(&self.catalog, &mut self.rng, monster)
            && (m.hit_points < (m.max_hit_points + 1) / 3 || m.special_attack_timeout == 0)
        {
            return (APPROACH_AWAY, 0, 0);
        }
        (approach, 0, 0)
    }

    /// Whether a spider may spin a web in Sokoban: only in sight of the way
    /// up.
    /// C: monmove.c:soko_allow_web()
    fn sokoban_allows_web(&self, monster: MonsterId) -> bool {
        if !self.sokoban_rules() {
            return true;
        }
        self.level.stairs.iter().find(|s| s.up).is_some_and(|s| {
            self.monsters
                .monster_sees_location(&self.display, monster, s.position.x, s.position.y)
        })
    }

    /// Spider `monster` may spin a web where it is, sooner between walls and
    /// with few webs about.
    /// C: monmove.c:maybe_spin_web()
    /// C: monmove.c:count_webbing_walls()
    /// C: trap.c:count_traps()
    fn maybe_spin_web(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        if !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .webmaker()
            || m.is_helpless()
            || m.special_attack_timeout != 0
            || self.level.trap_at(Coord { x, y }).is_some()
            || !self.sokoban_allows_web(monster)
        {
            return;
        }
        let walls = [(x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)]
            .into_iter()
            .filter(|&(x, y)| self.level.holds_up_web(x, y))
            .count() as i32;
        let webs = self
            .level
            .traps
            .iter()
            .filter(|t| i32::from(t.kind) == WEB)
            .count() as i32;
        let base = if species == PM_GIANT_SPIDER { 15 } else { 5 };
        let odds = base * (walls + 1) - 3 * webs;
        if self.rng.below(1000) >= odds {
            return;
        }
        let Some(trap) = self.make_trap(Coord { x, y }, WEB) else {
            return;
        };
        let delay = self.rng.dice(4, 4);
        self.monsters.get_mut(monster).special_attack_timeout = delay;
        if self.display.vision.can_see_location(x, y) {
            let name = if self.can_spot_monster(monster) {
                self.monster_name_your(monster)
            } else {
                "something".to_owned()
            };
            let name = capitalized(name);
            self.print_monster_message(Some(monster), &format!("{name} spins a web."));
            self.level.traps[trap].seen = true;
        }
        if self.level.first_room_at(x, y, RoomKind::Shop) != 0 {
            self.add_damage(x, y, 0);
        }
    }

    /// Whether peaceful monster `monster` keeps out of the way of the hero's
    /// kick.
    /// C: monmove.c:m_avoid_kicked_loc()
    pub(super) fn avoids_kicked_location(&self, monster: MonsterId, at: Coord) -> bool {
        let Coord { x, y } = at;
        let m = self.monsters.get(monster);
        let kicked = self.context.loop_state.kicked_location;
        (m.peaceful || m.tameness != 0)
            && m.can_see
            && !m.confused
            && !m.stunned
            && !self.hero.conflict()
            && is_on_map(kicked.x, kicked.y)
            && (x, y) == (kicked.x, kicked.y)
            && self.hero.distance_to(x, y) <= 2
    }

    /// Whether peaceful monster `monster` keeps from behind a boulder the hero
    /// may push in Sokoban.
    /// C: monmove.c:m_avoid_soko_push_loc()
    pub(super) fn avoids_sokoban_push(&self, monster: MonsterId, x: i16, y: i16) -> bool {
        let m = self.monsters.get(monster);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        self.sokoban_rules()
            && (m.peaceful || m.tameness != 0)
            && !m.confused
            && !m.stunned
            && !self.hero.conflict()
            && self.hero.distance_to(x, y) == 4
            && self.level.object_kind_at(
                &self.objects,
                BOULDER,
                x + sign_of(i32::from(hero_x - x)) as i16,
                y + sign_of(i32::from(hero_y - y)) as i16,
            )
    }

    /// Looks near monster `monster` for something to go and pick up or eat,
    /// changing its goal; true if it is already there.
    /// C: monmove.c:m_search_items()
    fn search_for_items(
        &mut self,
        monster: MonsterId,
        goal: &mut Coord,
        approach: &mut i32,
    ) -> bool {
        const SEARCH_RADIUS: i32 = 5;
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let (old_x, old_y) = (m.position.x, m.position.y);
        let hero_distance =
            chebyshev_distance(m.believed_hero_position, Coord { x: old_x, y: old_y });
        let mut radius = SEARCH_RADIUS;
        // Cut down the search radius if it thinks the hero is close.
        if hero_distance < SEARCH_RADIUS && !m.peaceful {
            radius -= 1;
        }
        // Guards shouldn't get too distracted.
        if !m.peaceful && t.is_mercenary() {
            radius = 1;
        }
        let in_shop = self.level.first_room_at(old_x, old_y, RoomKind::Shop) != 0;
        if !(in_shop && (self.rng.below(25) != 0 || m.is_shopkeeper)) {
            let high_x = (COLNO as i32 - 1).min(i32::from(old_x) + radius) as i16;
            let high_y = (ROWNO as i32 - 1).min(i32::from(old_y) + radius) as i16;
            let low_x = 1.max(i32::from(old_x) - radius) as i16;
            let low_y = 0.max(i32::from(old_y) - radius) as i16;
            for x in low_x..=high_x {
                for y in low_y..=high_y {
                    if self.level.objects_at[x as usize * ROWNO + y as usize].is_none()
                        // Skip anything farther than what it found already.
                        || radius < chebyshev_distance(Coord { x: old_x, y: old_y }, Coord { x, y })
                        || !self.could_reach_item(monster, x, y)
                        // Hiders don't go where the hero sees them hide.
                        || (t.hides_under() && self.display.vision.can_see_location(x, y))
                    {
                        continue;
                    }
                    // Don't get stuck circling around an object that's
                    // underneath an immobile or hidden monster; paralysis
                    // victims excluded.
                    if let Some(other) = self.level.monster_at_position(x, y) {
                        let o = self.monsters.get(other);
                        if o.is_helpless()
                            || o.undetected
                            || (o.appearance != 0 && !o.is_wizard)
                            || self.monsters.monster_type_of(&self.catalog, other).speed == 0
                        {
                            continue;
                        }
                    }
                    if self.is_scary_square(x, y, monster) {
                        continue;
                    }
                    if let Some(trap) = self.level.trap_at(Coord { x, y }) {
                        let kind = i32::from(self.level.traps[trap].kind);
                        if m.monster_knows_traps(kind) {
                            if (goal.x, goal.y) == (x, y) {
                                (goal.x, goal.y) =
                                    (m.believed_hero_position.x, m.believed_hero_position.y);
                            }
                            continue;
                        }
                    }
                    if !self
                        .monsters
                        .monster_sees_location(&self.display, monster, x, y)
                    {
                        continue;
                    }
                    let costly = self.is_costly_spot(x, y);
                    let here = self.level.objects_at[x as usize * ROWNO + y as usize];
                    for object in self.objects.next_here_chain(here) {
                        let o = self.objects.get(object);
                        // Monsters may pick rocks up, but won't go out of
                        // their way to grab them.
                        if o.kind == ROCK
                            || self.objects.is_branch_prize(&self.context, object)
                            || (costly && !o.no_charge)
                        {
                            continue;
                        }
                        let wanted = (self.monster_wants_item(monster, object)
                            && self.monster_can_carry(monster, object) > 0)
                            || self.monster_would_eat_item(monster, object);
                        if wanted && self.can_touch_safely(monster, object) {
                            radius =
                                chebyshev_distance(Coord { x: old_x, y: old_y }, Coord { x, y });
                            let o = self.objects.get(object);
                            *goal = o.position;
                            if (goal.x, goal.y) == (old_x, old_y) {
                                return true;
                            }
                            break;
                        }
                    }
                }
            }
        }
        if radius < SEARCH_RADIUS && *approach == APPROACH_AWAY {
            if hero_distance <= 3 {
                *goal = m.believed_hero_position;
            } else {
                *approach = APPROACH_TOWARDS;
            }
        }
        false
    }

    /// The effects of monster `monster` having moved from (`old_x`, `old_y`)
    /// (or stayed, as `moved` says): traps, doors, food and things to pick
    /// up. `seen` says whether it was seen and spotted before.
    /// C: monmove.c:postmov()
    fn after_monster_move(
        &mut self,
        monster: MonsterId,
        old_x: i16,
        old_y: i16,
        moved: MonsterMove,
        seen: (bool, bool),
        skills: DoorSkills,
    ) -> MonsterMove {
        let m = self.monsters.get(monster);
        let mut can_see_it = self
            .display
            .vision
            .can_see_location(m.position.x, m.position.y);
        self.notice_monster(monster);
        let m = self.monsters.get(monster);
        if moved == MonsterMove::Moved {
            let (x, y) = (m.position.x, m.position.y);
            // A vampire in solid form becomes fog to pass under a door.
            let shifter = m.is_vampire_shapeshifter();
            if shifter
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .amorphous()
                && self.level.closed_door(x, y)
                && self.can_turn_to_fog(monster)
            {
                let (was_seen, was_spotted) = seen;
                let noticed = was_seen || was_spotted;
                if noticed {
                    // Put it back to show it changing before it moves.
                    self.level.take_monster_off_map(x, y);
                    self.monsters
                        .place_monster(&mut self.level, monster, old_x, old_y);
                    self.update_location(x, y);
                    self.update_location(old_x, old_y);
                }
                self.shift_vampire(monster, PM_FOG_CLOUD, was_seen);
                if noticed {
                    self.level.take_monster_off_map(old_x, old_y);
                    self.monsters.place_monster(&mut self.level, monster, x, y);
                    self.update_location(old_x, old_y);
                    self.update_location(x, y);
                }
            }
            self.update_location(old_x, old_y);
            match self.trigger_monster_trap(monster, NO_TRAP_FLAGS) {
                TrapResult::Killed | TrapResult::Moved => {
                    let m = self.monsters.get(monster);
                    if m.position.x != 0 {
                        let (x, y) = (m.position.x, m.position.y);
                        self.update_location(x, y);
                    }
                    return MonsterMove::Died;
                }
                _ if self.monsters.get(monster).is_off_map() => return MonsterMove::Done,
                _ => {}
            }
            // Open a door, or crash through it, if it can.
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            let terrain = self.level.terrain_at(x, y);
            if terrain == Terrain::Door && !t.passes_walls() && !skills.can_tunnel {
                if !self.monster_opens_door(monster, &mut can_see_it, skills) {
                    return MonsterMove::Died;
                }
            } else if terrain == Terrain::IronBars {
                let diggable =
                    self.level.door_flags_at(x, y) & crate::dungeon::level::W_NONDIGGABLE == 0;
                if diggable
                    && (t.has_damage_type(AD_RUST)
                        || t.has_damage_type(AD_CORR)
                        || t.metallivorous())
                {
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} eats through the iron bars."),
                        );
                    }
                    self.dissolve_iron_bars(x, y);
                    return MonsterMove::Done;
                } else if self.flags.verbose && self.can_see_monster(monster) {
                    let verb = make_plural(t.locomotion("pass").as_bytes());
                    let verb = String::from_utf8_lossy(&verb);
                    let how = if t.passes_walls() {
                        "through"
                    } else {
                        "between"
                    };
                    let name = self.monster_name_upper(monster);
                    self.message_no_repeat(&format!("{name} {verb} {how} the iron bars."));
                }
            }
            // Possibly dig.
            if skills.can_tunnel && self.level.may_dig(x, y) && self.monster_digs_tunnel(monster) {
                return MonsterMove::Died;
            }
            // Set also in domove(), hack.c.
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if self.hero.is_engulfed_by(monster) && (x, y) != (old_x, old_y) {
                // If the monster moved, then update the hero's position.
                self.hero.previous_position.x = self.hero.position.x;
                self.hero.previous_position.y = self.hero.position.y;
                self.hero_on_new_position(x, y);
                self.swallowed(false);
            } else if x != 0 {
                // Not a vault guard moving to (0, 0).
                self.update_location(x, y);
            }
        }
        let mut moved = moved;
        if matches!(moved, MonsterMove::Moved | MonsterMove::Done) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            // C goes on with the old kind of a pet that changed shape by what it
            // ate without moving.
            let t = if moved == MonsterMove::Moved {
                self.monsters.monster_type_of(&self.catalog, monster)
            } else {
                self.catalog.monster_types[skills.species.index()]
            };
            let objects_here = self.level.objects_at[x as usize * ROWNO + y as usize].is_some();
            if objects_here && m.can_move {
                // Maybe a rock mole just ate some metal object, or a
                // gelatinous cube or ghoul something else.
                if t.metallivorous() && self.monster_eats_metal(monster) == MonsterMeal::Died {
                    return MonsterMove::Died;
                }
                if t.index == i32::from(PM_GELATINOUS_CUBE.0)
                    && self.monster_eats_objects(monster) == MonsterMeal::Died
                {
                    return MonsterMove::Died;
                }
                if t.corpse_eater() && self.monster_eats_corpse(monster) == MonsterMeal::Died {
                    return MonsterMove::Died;
                }
                if self.monster_picks_up(monster) {
                    moved = MonsterMove::Done;
                }
                // We can't condition this on some object having been eaten
                // or picked up, since an invisible monster might have
                // displayed it.
                let m = self.monsters.get(monster);
                if m.invisible {
                    let (x, y, worm) = (m.position.x, m.position.y, m.worm_number != 0);
                    self.update_location(x, y);
                    if worm {
                        self.see_worm_segments(monster);
                    }
                }
            }
            self.maybe_spin_web(monster);
            if t.hides_under() || t.symbol == S_EEL {
                // Always set the hiding state if it was hidden, otherwise
                // usually.
                let m = self.monsters.get(monster);
                let (undetected, helpless) = (m.undetected, m.is_helpless());
                if undetected || (!helpless && self.rng.below(5) != 0) {
                    self.hide_under(monster);
                }
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.update_location(x, y);
            }
            if self.monsters.get(monster).is_shopkeeper {
                self.after_shopkeeper_move(monster);
            }
        }
        moved
    }

    /// Monster `monster` goes through the door where it is, opening or
    /// breaking it; false if a trapped door killed it.
    /// C: monmove.c:postmov()
    fn monster_opens_door(
        &mut self,
        monster: MonsterId,
        can_see_it: &mut bool,
        skills: DoorSkills,
    ) -> bool {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let did_see_it = *can_see_it;
        let mut trapped = self.level.door_flags_at(x, y) & D_TRAPPED != 0;
        // If the monster has the Master Key, disarm a door trap.
        if trapped && self.monsters.monster_has_magic_key(&self.objects, monster) {
            self.level.set_door_flags(x, y, |f| f & !D_TRAPPED);
            trapped = false;
        }
        let flags = self.level.door_flags_at(x, y);
        let closed = flags & (D_LOCKED | D_CLOSED) != 0;
        let (new_flags, verbs) = if closed && t.amorphous() {
            if self.flags.verbose && self.can_see_monster(monster) {
                let verb = if t.index == i32::from(PM_FOG_CLOUD.0) || t.symbol == S_LIGHT {
                    "flows"
                } else {
                    "oozes"
                };
                let name = self.monster_name_your_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} {verb} under the door."),
                );
            }
            return true;
        } else if flags & D_LOCKED != 0 && skills.can_unlock {
            let new = if trapped { D_NODOOR } else { D_ISOPEN };
            (new, ("unlocks and opens a door", "unlock and open"))
        } else if flags == D_CLOSED && skills.can_open {
            let new = if trapped { D_NODOOR } else { D_ISOPEN };
            (new, ("opens a door", "open"))
        } else if closed {
            // mfndpos guarantees this must be a doorbuster.
            let new = if trapped || (flags & D_LOCKED != 0 && self.rng.below(2) == 0) {
                D_NODOOR
            } else {
                D_BROKEN
            };
            (new, ("smashes down a door", "crash open"))
        } else {
            return true;
        };
        let smashed = verbs.1 == "crash open";
        self.level.set_door_flags(x, y, |_| new_flags);
        self.update_location(x, y);
        self.recalculate_block_point(x, y);
        self.recalculate_vision(0);
        // Update can_see_it since the door's opening may have changed it.
        *can_see_it = did_see_it || self.display.vision.can_see_location(x, y);
        if trapped {
            if self.door_explodes_on(monster, *can_see_it) {
                return false;
            }
        } else if self.flags.verbose {
            if *can_see_it && self.can_spot_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} {}.", verbs.0));
            } else if *can_see_it {
                self.you_see(&format!("a door {}.", verbs.1));
            } else if !self.hero.deaf() {
                self.you_hear(&format!("a door {}.", verbs.1));
            }
        }
        // If it's a shop door, schedule repair.
        if smashed {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if self.level.first_room_at(x, y, RoomKind::Shop) != 0 {
                self.add_damage(x, y, 0);
            }
        }
        true
    }

    /// Moves monster `monster`: towards or away from the hero, to something it
    /// wants, or at random; with `after`, a pet following the hero does not
    /// attack.
    /// C: monmove.c:m_move()
    /// C macro: monst.h:is_obj_mappear()
    pub(crate) fn move_monster(&mut self, monster: MonsterId, after: bool) -> MonsterMove {
        let m = self.monsters.get(monster);
        let (old_x, old_y) = (m.position.x, m.position.y);
        if m.trapped {
            match self.trigger_monster_trap(monster, NO_TRAP_FLAGS) {
                TrapResult::Killed => {
                    let m = self.monsters.get(monster);
                    let (x, y) = (m.position.x, m.position.y);
                    self.update_location(x, y);
                    return MonsterMove::Died;
                }
                // Still in the trap, so didn't move.
                TrapResult::Caught => return MonsterMove::Nothing,
                _ => {}
            }
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Not-so-special monster is eating.
        if self.monsters.get(monster).eating_timeout != 0 {
            let m = self.monsters.get_mut(monster);
            m.eating_timeout -= 1;
            if m.eating_timeout <= 0 {
                self.finish_monster_meal(monster);
            }
            return MonsterMove::Done; // Still eating.
        }
        let m = self.monsters.get(monster);
        let here = self.level.objects_at[m.position.x as usize * ROWNO + m.position.y as usize];
        if t.hides_under()
            && here.is_some_and(|o| self.objects.can_hide_under_object(&self.level, o))
            && self.rng.below(10) != 0
        {
            return MonsterMove::Nothing; // Do not leave hiding place.
        }
        // Where the monster was seen and spotted before moving.
        let seen = (
            self.can_see_monster(monster),
            self.can_spot_monster(monster),
        );
        self.set_believed_hero_position(monster);
        let m = self.monsters.get(monster).clone();
        let rogue_level = self.topology.is_named(self.hero.level, "rogue");
        let mut can_tunnel = !rogue_level && t.tunnels();
        let can_open = !(t.has_no_hands() || t.is_very_small());
        let can_unlock = (can_open && self.monsters.monster_has_key(&self.objects, monster, true))
            || m.is_wizard
            || t.is_rider();
        let skills = |can_tunnel| DoorSkills {
            species: Species(t.index as i16),
            can_tunnel,
            can_unlock,
            can_open,
        };
        if m.worm_number == 0
            && let Some(result) =
                self.move_special_kinds(monster, after, (old_x, old_y), seen, skills(can_tunnel))
        {
            return result;
        }

        // Not special: if the hero is engulfed, the others wait.
        let m = self.monsters.get(monster).clone();
        if self.hero.swallowed && !m.fleeing && self.hero.stuck_to != Some(monster) {
            return MonsterMove::Moved;
        }
        let (old_x, old_y) = (m.position.x, m.position.y);
        let mut goal = m.believed_hero_position;
        let mut approach = if m.fleeing {
            APPROACH_AWAY
        } else {
            APPROACH_TOWARDS
        };
        let (mut range_min, mut range_max) = (0, 0);
        if m.confused || self.hero.is_engulfed_by(monster) {
            approach = APPROACH_ANYWHERE;
        } else {
            let lit = |x: i16, y: i16| self.level.cell(Coord { x, y }).is_ok_and(|c| c.lit);
            let should_see = self.display.vision.could_see(old_x, old_y)
                && (lit(goal.x, goal.y) || !lit(old_x, old_y))
                && distance_squared(Coord { x: old_x, y: old_y }, goal) <= 36;
            let (disguise, as_what) = (self.hero.appearance_type, self.hero.appearance);
            let hero_mimics = |kind: ObjectTypeId| {
                disguise == crate::monster::creation::APPEARANCE_OBJECT
                    && as_what as i32 == i32::from(kind.0)
            };
            if !m.can_see
                || (should_see
                    && self.hero.invisible()
                    && !t.perceives()
                    && self.rng.below(11) != 0)
                || hero_mimics(STRANGE_OBJECT)
                || self.hero.undetected
                || (hero_mimics(GOLD_PIECE) && !t.likes_gold())
                || (m.peaceful && !m.is_shopkeeper)
                || ((m.species == PM_STALKER || t.symbol == S_BAT || t.symbol == S_LIGHT)
                    && self.rng.below(3) == 0)
            {
                approach = APPROACH_ANYWHERE;
            }
            if approach == APPROACH_TOWARDS && self.leprechaun_avoids_hero(monster) {
                approach = APPROACH_AWAY;
            }
            // Hostiles with ranged weapon or attack try to stay away.
            (approach, range_min, range_max) = self.balks_at_approaching(approach, monster);
            if !should_see
                && self.hero_extras.can_track(&self.objects, &t)
                && let Some(spot) = self.hero_extras.trail_near(Coord { x: old_x, y: old_y })
            {
                goal = spot;
            }
        }

        if (!m.peaceful || self.rng.below(10) == 0) && !rogue_level {
            let throws = self.creature_type(Creature::Hero).throws_rocks();
            let reach = if throws {
                20
            } else {
                i32::from(self.condensed_strength()) / 2 + 1
            };
            let m = self.monsters.get(monster);
            let distance = chebyshev_distance(m.position, m.believed_hero_position);
            let in_line = self.monster_lined_up(monster) && distance <= reach;
            if approach != APPROACH_TOWARDS || !in_line {
                // Monsters in combat won't pick stuff up, avoiding the
                // situation where you toss arrows at it and it has nothing
                // better to do than pick the arrows up.
                if self.search_for_items(monster, &mut goal, &mut approach) {
                    return self.after_monster_move(
                        monster,
                        old_x,
                        old_y,
                        MonsterMove::Done,
                        seen,
                        skills(can_tunnel),
                    );
                }
            }
        }

        // Don't tunnel if hostile and close enough to prefer a weapon.
        let m = self.monsters.get(monster);
        if can_tunnel
            && t.needs_pick()
            && (!m.peaceful || self.hero.conflict())
            && distance_squared(m.position, m.believed_hero_position) <= 8
        {
            can_tunnel = false;
        }

        let flags = self.monster_allow_flags(monster);
        let positions = self.find_monster_positions(monster, flags);
        if positions.is_empty()
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_unicorn()
        {
            if let Some(defense) = self.find_defensive_item(monster, true)
                && self.use_defensive_item(monster, defense)
            {
                return MonsterMove::Done;
            }
            return MonsterMove::NoMoves;
        }
        let chosen = self.choose_monster_position(
            monster,
            &positions,
            goal,
            approach,
            (range_min, range_max),
        );
        let Some(chosen) = chosen else {
            if t.is_unicorn() && self.rng.below(2) != 0 && !self.teleport_restricted(monster) {
                self.relocate_monster_with(monster, RLOC_MSG);
                return MonsterMove::Moved;
            }
            // For a long worm, shrink its tail if it's stuck.
            if self.monsters.get(monster).worm_number != 0 {
                self.worm_cannot_move(monster);
            }
            return self.after_monster_move(
                monster,
                old_x,
                old_y,
                MonsterMove::Nothing,
                seen,
                skills(can_tunnel),
            );
        };
        let (mut x, mut y) = (chosen.at.x, chosen.at.y);
        if !self.hero.is_at(x, y) && self.is_stuck_to_hero(monster) {
            return MonsterMove::Done;
        }
        if self.wields_digging_tool(monster, Coord { x, y }) {
            return MonsterMove::Done;
        }
        // If ALLOW_U is set, we are assuming that we're moving into a
        // position where the hero appears to be.
        if chosen.info.contains(ALLOW_U) {
            let m = self.monsters.get(monster);
            (x, y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        }
        if self.hero.is_at(x, y) {
            let m = self.monsters.get_mut(monster);
            m.believed_hero_position = Coord { x, y };
            return MonsterMove::Nothing;
        }
        // The monster may attack another based on 1 of 3 conditions: it's
        // confused, it's displacing, or it believes the hero is there.
        let m = self.monsters.get(monster);
        if chosen.info.contains(ALLOW_M)
            || (x, y) == (m.believed_hero_position.x, m.believed_hero_position.y)
        {
            return self.move_monster_aggressively(monster, x, y);
        }
        if chosen.info.contains(ALLOW_MDISP) {
            let other = self
                .level
                .monster_at_position(x, y)
                .expect("move choices allow displacing only where a monster stands");
            let result = self.displace_monster(monster, other, false);
            return if result
                .intersects(AttackOutcome::AGGRESSOR_DIED | AttackOutcome::DEFENDER_DIED)
            {
                MonsterMove::Died
            } else if result.contains(AttackOutcome::HIT) {
                MonsterMove::Moved
            } else {
                MonsterMove::Done
            };
        }
        if !self
            .level
            .monster_crosses_regions(&self.monsters, monster, x, y)
        {
            return MonsterMove::Done;
        }
        if chosen.info.contains(ALLOW_ROCK)
            && self.monsters.can_break_boulder(&self.catalog, monster)
        {
            self.monster_breaks_boulder(monster, x, y);
            return MonsterMove::Done;
        }
        // The monster's previous location is affected.
        self.creature_leaves_trail(Creature::Monster(monster));
        self.level.take_monster_off_map(old_x, old_y);
        self.monsters.place_monster(&mut self.level, monster, x, y);
        self.report_monster_movement(monster, old_x, old_y);
        // Place a segment at the old position.
        if self.monsters.get(monster).worm_number != 0 {
            self.worm_moves(monster);
        }
        self.maybe_unhide_at(x, y);
        self.monsters
            .add_monster_track(monster, Coord { x: old_x, y: old_y });
        self.after_monster_move(
            monster,
            old_x,
            old_y,
            MonsterMove::Moved,
            seen,
            skills(can_tunnel),
        )
    }

    /// Moves monster `monster` if it is a pet, one that wants something, a
    /// shopkeeper, guard or priest, or a tengu that teleports; `None` if it
    /// moves as others do.
    /// C: monmove.c:m_move()
    fn move_special_kinds(
        &mut self,
        monster: MonsterId,
        after: bool,
        old: (i16, i16),
        seen: (bool, bool),
        skills: DoorSkills,
    ) -> Option<MonsterMove> {
        let (old_x, old_y) = old;
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        // Teleport if that lies in our nature, and not a pet.
        if m.tameness != 0 {
            let moved = self.move_pet(monster, after);
            return Some(self.after_monster_move(monster, old_x, old_y, moved, seen, skills));
        }
        // And the acquisitive monsters get special treatment.
        if t.is_covetous() {
            let (x, y) = (m.goal.x, m.goal.y);
            let intruder = if is_on_map(x, y) {
                self.level.monster_at_position(x, y)
            } else {
                None
            };
            // If there's a monster on the object or in possession of it,
            // attack it.
            if let Some(intruder) = intruder
                && intruder != monster
                && distance_squared(m.position, Coord { x, y }) <= 2
            {
                let i = self.monsters.get(intruder);
                let on_head = i.position == (Coord { x, y });
                self.context.projectile_position = Coord { x, y };
                self.context.not_on_head = !on_head;
                let result = self.monster_attacks_monster(monster, intruder);
                if result.contains(AttackOutcome::AGGRESSOR_DIED) {
                    return Some(MonsterMove::Died);
                }
                let moved = MonsterMove::Moved;
                return Some(self.after_monster_move(monster, old_x, old_y, moved, seen, skills));
            }
        }
        // Shopkeepers, guards and priests.
        if m.is_shopkeeper || m.is_guard || m.is_priest {
            let result = if m.is_shopkeeper {
                self.move_shopkeeper(monster)
            } else if m.is_guard {
                self.move_guard(monster)
            } else {
                self.move_priest(monster)
            };
            let moved = match result {
                SpecialMove::Died => return Some(MonsterMove::Died),
                // Shopkeeper or guard left its post: moves normally below.
                SpecialMove::Ordinary => None,
                SpecialMove::Stayed => Some(MonsterMove::Nothing),
                SpecialMove::Moved => Some(MonsterMove::Moved),
            };
            if let Some(moved) = moved {
                return Some(self.after_monster_move(monster, old_x, old_y, moved, seen, skills));
            }
        }
        if m.species == nethack_data::tables::ids::PM_MAIL_DAEMON {
            if !self.hero.deaf() && self.can_see_monster(monster) {
                self.verbalize("I'm late!");
            }
            self.remove_monster(monster);
            return Some(MonsterMove::Died);
        }
        // Teleport if that lies in our nature.
        if m.species == PM_TENGU
            && self.rng.below(5) == 0
            && !m.cancelled
            && !self.teleport_restricted(monster)
        {
            if m.hit_points < 7 || m.peaceful || self.rng.below(2) != 0 {
                self.relocate_monster_with(monster, RLOC_MSG);
            } else {
                self.move_monster_next_to_with(monster, RLOC_MSG);
            }
            let moved = MonsterMove::Moved;
            return Some(self.after_monster_move(monster, old_x, old_y, moved, seen, skills));
        }
        None
    }

    /// The one of `positions` that monster `monster` moves to, given its
    /// `goal` and whether it wants to `approach` it.
    /// C: monmove.c:m_move()
    fn choose_monster_position(
        &mut self,
        monster: MonsterId,
        positions: &[MonsterPosition],
        goal: Coord,
        approach: i32,
        preferred_range: (i32, i32),
    ) -> Option<MonsterPosition> {
        let mut approach = approach;
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let count = positions.len() as i32;
        let track_count = MTSZ.min(positions.len().saturating_sub(1));
        let mut choices = 0;
        let mut nearest = distance_squared(m.position, goal);
        // Allow monsters be shortsighted on some levels for balance.
        if !m.peaceful
            && self.level.short_sighted
            && nearest
                > if self.display.vision.could_see(m.position.x, m.position.y) {
                    144
                } else {
                    36
                }
            && approach == APPROACH_TOWARDS
        {
            approach = APPROACH_ANYWHERE;
        }
        // On noteleport levels, perhaps we cannot avoid the hero.
        let avoid = t.is_unicorn()
            && self.no_teleport_level(monster)
            && positions.iter().any(|p| !p.info.contains(NOTONL));
        let better_with_displacing = self.should_displace(monster, positions, goal);
        let mut chosen: Option<MonsterPosition> = None;
        'positions: for p in positions {
            if avoid && p.info.contains(NOTONL) {
                continue;
            }
            if self.avoids_kicked_location(monster, p.at) {
                continue;
            }
            if self.level.monster_at_position(p.at.x, p.at.y).is_some()
                && p.info.contains(ALLOW_MDISP)
                && !p.info.contains(ALLOW_M)
                && !better_with_displacing
            {
                continue;
            }
            if approach != APPROACH_ANYWHERE {
                // Don't go back where it just came from.
                for (j, spot) in m.track[..track_count].iter().enumerate() {
                    if p.at == *spot && self.rng.below(4 * (count - j as i32)) != 0 {
                        continue 'positions;
                    }
                }
            }
            let distance = distance_squared(p.at, goal);
            let nearer = distance < nearest;
            let wander = approach == APPROACH_ANYWHERE && {
                choices += 1;
                self.rng.below(choices) == 0
            };
            if (approach == APPROACH_TOWARDS && nearer)
                || (approach == APPROACH_AWAY && !nearer)
                || wander
                || (approach == APPROACH_KEEP_RANGE
                    && ((distance <= preferred_range.0 && !nearer)
                        || (distance >= preferred_range.1 && nearer)))
                || chosen.is_none()
            {
                nearest = distance;
                chosen = Some(*p);
            }
        }
        chosen
    }

    /// Monster `monster` attacks what it finds at (`x`, `y`), where it thought
    /// the hero or an enemy was.
    /// C: monmove.c:m_move_aggress()
    pub(super) fn move_monster_aggressively(
        &mut self,
        monster: MonsterId,
        x: i16,
        y: i16,
    ) -> MonsterMove {
        let mut result = AttackOutcome::MISSED;
        let other = self.level.monster_at_position(x, y);
        if let Some(other) = other {
            let o = self.monsters.get(other);
            let on_head = (x, y) == (o.position.x, o.position.y);
            self.context.projectile_position = Coord { x, y };
            self.context.not_on_head = !on_head;
            result = self.monster_attacks_monster(monster, other);
        }
        if result.contains(AttackOutcome::AGGRESSOR_DIED) || self.monsters.get(monster).is_dead() {
            return MonsterMove::Died;
        }
        if let Some(other) = other
            && result & (AttackOutcome::HIT | AttackOutcome::DEFENDER_DIED) == AttackOutcome::HIT
            && self.rng.below(4) != 0
        {
            const NORMAL_SPEED: i16 = crate::game_loop::NORMAL_SPEED as i16;
            let movement = self.monsters.get(other).movement;
            if i32::from(movement) > self.rng.below(i32::from(NORMAL_SPEED)) {
                // The defender strikes back, using up some of its movement.
                self.monsters.get_mut(other).movement = if movement > NORMAL_SPEED {
                    movement - NORMAL_SPEED
                } else {
                    0
                };
                let m = self.monsters.get(monster);
                self.context.projectile_position = m.position;
                self.context.not_on_head = false;
                // Return attack.
                let result = self.monster_attacks_monster(other, monster);
                if result.contains(AttackOutcome::DEFENDER_DIED) {
                    return MonsterMove::Died;
                }
            }
        }
        MonsterMove::Done
    }

    /// Iron bars at (`x`, `y`) are eaten away.
    /// C: monmove.c:dissolve_bars()
    pub(crate) fn dissolve_iron_bars(&mut self, x: i16, y: i16) {
        let special = self.topology.is_special(self.hero.level).is_some()
            || !self.level.in_rooms(x, y, None).is_empty();
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("callers pass the spot of iron bars on the map");
        cell.terrain = if cell.edge {
            Terrain::Door
        } else if special {
            Terrain::Room
        } else {
            Terrain::Corridor
        };
        cell.door_flags = 0;
        self.update_location(x, y);
        if self.hero.is_at(x, y) {
            self.switch_terrain();
        }
    }

    /// Whether monster `monster` should not push what is at `at` aside to
    /// go there.
    /// C: monmove.c:undesirable_disp()
    pub(super) fn is_undesirable_displacement(&mut self, monster: MonsterId, at: Coord) -> bool {
        let Coord { x, y } = at;
        let m = self.monsters.get(monster);
        let is_pet = m.tameness != 0 && !m.is_minion;
        let (monster_x, monster_y) = (m.position.x, m.position.y);
        let trap = self.level.trap_at(Coord { x, y }).map(|t| {
            let t = &self.level.traps[t];
            (t.seen, i32::from(t.kind))
        });
        if is_pet {
            // Pets avoid a trap if you've seen it usually.
            if trap.is_some_and(|(seen, _)| seen) && self.rng.below(40) != 0 {
                return true;
            }
            // Pets avoid cursed locations.
            if self.level.cursed_object_at(&self.objects, x, y) {
                return true;
            }
        } else if let Some((_, kind)) = trap
            && self.rng.below(40) != 0
            && self.monsters.get(monster).monster_knows_traps(kind)
        {
            // Monsters avoid a trap if they've seen that type before.
            return true;
        }
        // Oversimplification: creatures that can swim or fly are dealt with
        // by the caller.
        !self.level.accessible(x, y) && !(self.is_pool(x, y) && self.is_pool(monster_x, monster_y))
    }

    /// Whether `creature` can flow under a door.
    /// C: monmove.c:can_ooze()
    pub(crate) fn can_ooze(&self, creature: Creature) -> bool {
        self.creature_type(creature).amorphous() && !self.belongings_prevent_passage(creature)
    }

    /// Whether the hero, a vampire in another shape, can change form into a
    /// fog.
    /// C: monmove.c:can_fog()
    pub(crate) fn hero_can_turn_to_fog(&self) -> bool {
        !self.catalog.monster_vitals[PM_FOG_CLOUD.index()]
            .flags
            .intersects(G_GENOD)
            && self.hero.is_shifted_vampire(&self.catalog)
            && !self.hero.protected_from_shape_changers()
            && !self.belongings_prevent_passage(Creature::Hero)
    }

    /// Whether creature `creature` carries something that keeps it from
    /// flowing under a door.
    /// C: monmove.c:stuff_prevents_passage()
    fn belongings_prevent_passage(&self, creature: Creature) -> bool {
        self.objects
            .object_chain(
                self.monsters
                    .creature_inventory(&self.hero_extras, creature),
            )
            .into_iter()
            .any(|id| {
                let o = self.objects.get(id);
                let kind = o.kind;
                // Upstream bug UB-028 (docs/upstream-bugs.md): fewer gold
                // pieces fall through to the list below, which does not name
                // gold, so any gold is too big; bug-compatible with C.
                if o.class == COIN_CLASS && o.quantity > 100 {
                    return true;
                }
                let subtype = (o.class == ARMOR_CLASS)
                    .then(|| self.catalog.object_types.types[kind.index()].subtype);
                let small = o.class == GEM_CLASS
                    || (ARROW..=BOOMERANG).contains(&kind)
                    || (DAGGER..=CRYSKNIFE).contains(&kind)
                    || matches!(subtype, Some(ARM_CLOAK | ARM_GLOVES | ARM_SHIRT))
                    || (kind == CORPSE
                        && self.catalog.monster_types[o.corpse_species as usize].is_very_small())
                    || matches!(o.class, AMULET_CLASS | RING_CLASS | VENOM_CLASS)
                    || matches!(
                        kind,
                        SLING
                            | FEDORA
                            | LEATHER_JACKET
                            | CREDIT_CARD
                            | FORTUNE_COOKIE
                            | CANDY_BAR
                            | PANCAKE
                            | LEMBAS_WAFER
                            | LUMP_OF_ROYAL_JELLY
                            | SACK
                            | BAG_OF_HOLDING
                            | BAG_OF_TRICKS
                            | TALLOW_CANDLE
                            | WAX_CANDLE
                            | OILSKIN_SACK
                            | LEASH
                            | STETHOSCOPE
                            | BLINDFOLD
                            | TOWEL
                            | TIN_WHISTLE
                            | MAGIC_WHISTLE
                            | MAGIC_MARKER
                            | TIN_OPENER
                            | SKELETON_KEY
                            | LOCK_PICK
                    );
                !small || (is_container(kind) && o.contents.is_some())
            })
    }

    /// Whether monster `monster` is a vampire that can turn to fog to flow
    /// under a door.
    /// C: monmove.c:can_fog()
    pub(crate) fn can_turn_to_fog(&self, monster: MonsterId) -> bool {
        !self.catalog.monster_vitals[PM_FOG_CLOUD.index()]
            .flags
            .intersects(G_GENOD)
            && self.monsters.get(monster).is_vampire_shapeshifter()
            && !self.hero.protected_from_shape_changers()
            && !self.belongings_prevent_passage(Creature::Monster(monster))
    }

    /// Vampire `monster` takes form `species`, with a message if `message`;
    /// true if it has that form.
    /// C: monmove.c:vamp_shift()
    fn shift_vampire(&mut self, monster: MonsterId, species: Species, message: bool) -> bool {
        let m = self.monsters.get(monster);
        if m.species == species {
            return true;
        }
        if !m.is_vampire_shapeshifter() {
            return false;
        }
        let changed = self.change_shape(monster, Some(species), message, false);
        let messages = self.interface.windows.message;
        self.window.display_window(messages, false);
        changed
    }

    /// Whether monster `monster` is scared away from (`x`, `y`): by a scroll of
    /// scare monster, an altar (vampires) or an engraved Elbereth.
    /// C: monmove.c:onscary()
    pub(crate) fn on_scary_square(&self, x: i16, y: i16, monster: &Monster) -> bool {
        use nethack_data::tables::ids::{PM_ANGEL, PM_MINOTAUR};
        let monster_type = &self.catalog.monster_types[monster.species.index()];
        // Resistant to any scaring: Rodney, lawful minions, Angels, Riders.
        if monster.is_wizard
            || self.catalog.minion_is_lawful(monster)
            || monster.species == PM_ANGEL
            || monster_type.is_rider()
        {
            return false;
        }
        // Resistant to magical scaring: humans and uniques; (0, 0) asks about
        // musical scaring.
        let by_sound = (x, y) == (0, 0);
        if !by_sound && (monster_type.symbol == S_HUMAN || monster_type.unique_corpse_statue()) {
            return false;
        }
        // Shopkeepers in their shops, priests in their temples.
        if (monster.is_shopkeeper && self.level.monster_in_own_shop(&self.hero, monster))
            || (monster.is_priest && self.level.monster_in_own_temple(&self.hero, monster))
        {
            return false;
        }
        if by_sound {
            return true;
        }
        if self.level.terrain_at(x, y) == Terrain::Altar
            && (monster_type.symbol == S_VAMPIRE || monster.is_vampire_shapeshifter())
        {
            return true;
        }
        if self
            .level
            .object_kind_at(&self.objects, SCR_SCARE_MONSTER, x, y)
        {
            return true;
        }
        // An engraved Elbereth, where the hero is or guarding objects; not
        // in Gehennom or the endgame.
        let Some(engraving) = self
            .level
            .engraving_at(x, y)
            .map(|i| &self.level.engravings[i])
        else {
            return false;
        };
        let elbereth = self
            .level
            .engraving_text_at_strict(&self.clock, x, y, "Elbereth");
        let hero_level = self.hero.level;
        // C vobj_at(): any object here.
        let objects_here = self.level.objects_at[x as usize * ROWNO + y as usize].is_some();
        elbereth
            && (self.hero.is_at(x, y) || (engraving.guards_objects && objects_here))
            && !(monster.is_shopkeeper
                || monster.is_guard
                || !monster.can_see
                || monster.peaceful
                || monster.species == PM_MINOTAUR
                || self.topology.in_hell(hero_level)
                || self.topology.in_endgame(hero_level))
    }

    /// Sets where monster `monster` believes the hero is: exactly, unless the
    /// hero is invisible to it, displaced or underwater, when it guesses.
    /// C: monmove.c:set_apparxy()
    pub(crate) fn set_believed_hero_position(&mut self, monster: MonsterId) {
        let hero = self.hero.position;
        let m = self.monsters.get(monster);
        let (old_x, old_y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        // Pet knows your smell; grabber still has hold of you; monsters which
        // know where you are don't suddenly forget, if you haven't moved away.
        if m.tameness != 0
            || self.hero.stuck_to == Some(monster)
            || (old_x, old_y) == (hero.x, hero.y)
        {
            let m = self.monsters.get_mut(monster);
            m.believed_hero_position = Coord {
                x: hero.x,
                y: hero.y,
            };
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let unseen = !m.can_see || (self.hero.invisible() && !t.perceives());
        let displaced = self.hero.displaced()
            && t.index != i32::from(nethack_data::tables::ids::PM_DISPLACER_BEAST.0);
        let spread: i32 = if self.underwater() {
            1
        } else if unseen {
            // Xorns can smell quantities of valuable metal like that in solid
            // gold coins, treat as seen.
            let smells =
                t.index == i32::from(PM_XORN.0) && self.hero_extras.money_count(&self.objects) != 0;
            i32::from(!smells)
        } else if displaced {
            if self.display.vision.could_see(old_x, old_y) {
                2
            } else {
                1
            }
        } else {
            0
        };
        let mut guess = hero;
        // Without something like the following, invisibility and displacement
        // are too powerful.
        let finds = spread == 0
            || if unseen {
                self.rng.below(3) == 0
            } else {
                displaced && self.rng.below(4) == 0
            };
        if !finds {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            for _ in 0..200 {
                let target_x = hero.x - spread as i16 + self.rng.below(2 * spread + 1) as i16;
                let target_y = hero.y - spread as i16 + self.rng.below(2 * spread + 1) as i16;
                let fits = is_on_map(target_x, target_y)
                    && (spread == 2 || (target_x, target_y) != (x, y))
                    && ((target_x, target_y) == (hero.x, hero.y)
                        || t.passes_walls()
                        || self.level.accessible(target_x, target_y)
                        || (self.level.closed_door(target_x, target_y)
                            && (self
                                .can_ooze(crate::monster::traits::Creature::Monster(monster))
                                || self.can_turn_to_fog(monster))))
                    && self.display.vision.could_see(target_x, target_y);
                if fits {
                    guess = Coord {
                        x: target_x,
                        y: target_y,
                    };
                    break;
                } // Else, after 200 tries, it knows.
            }
        }
        let m = self.monsters.get_mut(monster);
        m.believed_hero_position = Coord {
            x: guess.x,
            y: guess.y,
        };
    }
}

impl Hero {
    /// Whose lock the hero is picking.
    /// C: lock.c:picking_lock()
    fn door_being_picked(&self, context: &Context) -> Option<Coord> {
        let picking = context
            .loop_state
            .occupation
            .as_ref()
            .is_some_and(|o| o.action == crate::game_loop::OccupationAction::PickLock);
        picking.then(|| Coord {
            x: self.position.x + self.dx as i16,
            y: self.position.y + self.dy as i16,
        })
    }
}

impl MonsterStore {
    /// Whether monster `monster` can break a boulder in its way.
    /// C: monmove.c:m_can_break_boulder()
    pub(super) fn can_break_boulder(&self, catalog: &Catalog, monster: MonsterId) -> bool {
        let m = self.get(monster);
        let t = self.monster_type_of(catalog, monster);
        t.is_rider()
            || (m.special_attack_timeout == 0
                && (m.is_shopkeeper || m.is_priest || t.sound == MS_LEADER))
    }

    /// Whether monster `monster` carries something that opens locks.
    /// C: monmove.c:monhaskey()
    pub(super) fn monster_has_key(
        &self,
        objects: &ObjectStore,
        monster: MonsterId,
        for_unlocking: bool,
    ) -> bool {
        (for_unlocking
            && self
                .monster_carries(objects, monster, CREDIT_CARD)
                .is_some())
            || self
                .monster_carries(objects, monster, SKELETON_KEY)
                .is_some()
            || self.monster_carries(objects, monster, LOCK_PICK).is_some()
    }

    /// Whether monster `monster` carries the Master Key of Thievery in a state
    /// that disarms traps.
    /// C: artifact.c:has_magic_key()
    /// C: artifact.c:is_magic_key()
    fn monster_has_magic_key(&self, objects: &ObjectStore, monster: MonsterId) -> bool {
        let m = self.get(monster);
        objects.object_chain(m.inventory).into_iter().any(|o| {
            let o = objects.get(o);
            ArtifactNumber(o.artifact as i16) == ART_MASTER_KEY_OF_THIEVERY
                && if m.species == PM_ROGUE {
                    !o.cursed
                } else {
                    o.blessed
                }
        })
    }

    /// Remembers `at` as where monster `monster` has just been.
    /// C: monmove.c:mon_track_add()
    pub(super) fn add_monster_track(&mut self, monster: MonsterId, at: Coord) {
        let m = self.get_mut(monster);
        m.track.copy_within(..MTSZ - 1, 1);
        m.track[0] = at;
    }

    /// C: monmove.c:mon_track_clear()
    pub(super) fn clear_monster_track(&mut self, monster: MonsterId) {
        self.get_mut(monster).track = Default::default();
    }
}

impl Level {
    /// Takes the monster at (`x`, `y`) off the map, but not off the level.
    /// C macro: rm.h:remove_monster()
    pub(crate) fn take_monster_off_map(&mut self, x: i16, y: i16) {
        self.monster_at[x as usize * ROWNO + y as usize] = None;
    }

    /// C: monmove.c:holds_up_web()
    fn holds_up_web(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return true;
        }
        let terrain = self.terrain_at(x, y);
        terrain.is_obstructed()
            || terrain == Terrain::IronBars
            || (matches!(terrain, Terrain::Stairs | Terrain::Ladder)
                && self.stairway_at(x, y).is_some_and(|s| self.stairs[s].up))
    }

    /// Changes the door flags of (`x`, `y`).
    pub(crate) fn set_door_flags(&mut self, x: i16, y: i16, change: impl FnOnce(u8) -> u8) {
        let cell = self
            .cell_mut(Coord { x, y })
            .expect("callers pass a spot on the map");
        cell.door_flags = change(cell.door_flags);
    }
}

/// How good food is to a pet, best first.
/// C: enum dogfood_types
pub(super) const DOGFOOD: i32 = 0;
pub(super) const CADAVER: i32 = 1;
pub(crate) const ACCFOOD: i32 = 2;
pub(super) const MANFOOD: i32 = 3;
pub(super) const APPORT: i32 = 4;
pub(super) const POISON: i32 = 5;
pub(super) const UNDEF: i32 = 6;
pub(super) const TABU: i32 = 7;

/// What came of a monster's finding something to eat.
/// C: the result of meatmetal(), meatobj() and meatcorpse()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MonsterMeal {
    /// C: 0
    Nothing,
    /// C: 1
    Ate,
    /// C: 2
    Died,
}

/// What a trap did to the monster that set it off.
/// C: enum trap_result
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TrapResult {
    Finished,
    Caught,
    Killed,
    /// It is somewhere else now, perhaps on another level.
    Moved,
}

/// C: NO_TRAP_FLAGS
pub(crate) const NO_TRAP_FLAGS: u32 = 0;

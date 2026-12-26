// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dbridge.c and invent.c. The Git history
// records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Raising, lowering and destroying drawbridges, and what that does to who
//! is on or under them.
//!
//! C: dbridge.c

use crate::dungeon::level::D_NODOOR;
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{Level, Terrain, cell_index};
use crate::end_of_game::{Death, Killer};
use crate::game::{Game, Hero, MonsterId};
use crate::hero::teleport::MOVE_QUIETLY;
use crate::level_generation::caves::ICED_MOAT;
use crate::monster::death::{XKILL_GIVEMSG, XKILL_NOCONDUCT, XKILL_NOCORPSE, XKILL_NOMSG};
use crate::monster::traits::Creature;
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterType;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// Which way the portcullis is from the span, in the span's flags.
/// C: DB_NORTH, DB_SOUTH, DB_EAST, DB_WEST, DB_DIR
pub(crate) const DB_NORTH: u8 = 0;
pub(crate) const DB_SOUTH: u8 = 1;
pub(crate) const DB_EAST: u8 = 2;
pub(crate) const DB_WEST: u8 = 3;
pub(crate) const DB_DIR: u8 = 3;
/// What is under the span.
/// C: DB_MOAT, DB_LAVA, DB_ICE, DB_FLOOR, DB_UNDER
pub(crate) const DB_MOAT: u8 = 0;
pub(crate) const DB_LAVA: u8 = 4;
pub(crate) const DB_ICE: u8 = 8;
pub(crate) const DB_FLOOR: u8 = 16;
pub(crate) const DB_UNDER: u8 = 28;

/// Who is on the span or at the portcullis of a drawbridge that moves.
/// C: struct entity
#[derive(Clone, Copy, Debug)]
struct Occupant {
    who: Creature,
    /// A long worm's tail counts as one.
    /// C: edata
    species: MonsterType,
    at: Coord,
}

/// Those on the span and at the portcullis.
/// C: go.occupants[]
type Occupants = [Option<Occupant>; 2];

impl Game {
    /// Who is at `at`, the span or portcullis.
    /// C: dbridge.c:set_entity()
    /// C: dbridge.c:u_to_e()
    /// C: dbridge.c:m_to_e()
    /// C: dbridge.c:e_at()
    fn occupant_at(&self, at: Coord) -> Option<Occupant> {
        if self.hero.is_at(at.x, at.y) {
            return Some(Occupant {
                who: Creature::Hero,
                species: self.creature_type(Creature::Hero),
                at,
            });
        }
        let monster = self.level.monster_at_position(at.x, at.y)?;
        let m = self.monsters.get(monster);
        let tail = m.worm_number != 0 && m.position != (Coord { x: at.x, y: at.y });
        Some(Occupant {
            who: Creature::Monster(monster),
            species: if tail {
                self.catalog.monster_types[PM_LONG_WORM_TAIL.index()]
            } else {
                self.monsters.monster_type_of(&self.catalog, monster)
            },
            at,
        })
    }

    /// Whether the hero sees `occupant`.
    /// C macro: dbridge.c:e_canseemon()
    fn sees_occupant(&self, occupant: &Occupant) -> bool {
        match occupant.who {
            Creature::Hero => true,
            Creature::Monster(monster) => self.can_see_monster(monster),
        }
    }

    /// C: dbridge.c:e_nam()
    fn occupant_name(&mut self, occupant: &Occupant) -> String {
        match occupant.who {
            Creature::Hero => "you".to_owned(),
            Creature::Monster(monster) => self.monster_name(monster),
        }
    }

    /// "You" or the monster, and what they do.
    /// C: dbridge.c:E_phrase()
    fn occupant_phrase(&mut self, occupant: &Occupant, verb: &str) -> String {
        match occupant.who {
            Creature::Hero => format!("You {verb}"),
            Creature::Monster(monster) => {
                let name = self.monster_name_upper(monster);
                let verb = crate::object::names::grammar::verb_tense(None, verb);
                format!("{name} {verb}")
            }
        }
    }

    /// Whether `occupant` can live at `at`.
    /// C: dbridge.c:e_survives_at()
    fn occupant_survives_at(&self, occupant: &Occupant, at: Coord) -> bool {
        let t = &occupant.species;
        let hero = occupant.who.is_hero();
        let Coord { x, y } = at;
        if t.noncorporeal() {
            return true;
        }
        if self.is_pool(x, y) {
            let hero_lives = hero
                && (self.hero.water_walking(&self.topology)
                    || self.hero.amphibious(&self.catalog)
                    || self.hero.breathless(&self.catalog)
                    || self.swimming()
                    || self.flying()
                    || self.hero.levitation());
            return hero_lives || t.is_swimmer() || t.is_flyer() || t.is_floater();
        }
        // Must force call to lava_effects() for the hero.
        if self.level.is_lava(x, y) {
            return (hero && (self.hero.levitation() || self.flying()))
                || t.likes_lava()
                || t.is_flyer();
        }
        !self.level.is_portcullis(x, y) || self.hero.occupant_passes_walls(occupant)
    }

    /// Whether `occupant` is helpless, so that they cannot get out of the way.
    fn occupant_is_helpless(&self, occupant: &Occupant) -> bool {
        match occupant.who {
            Creature::Hero => self.hero.unaware(&self.context),
            Creature::Monster(monster) => self.monsters.get(monster).is_helpless(),
        }
    }

    /// Whether the drawbridge, or with `chunks` its pieces, misses `occupant`.
    /// C: dbridge.c:e_missed()
    fn bridge_misses(&mut self, occupant: &Occupant, chunks: bool) -> bool {
        if self.hero.bridge_passes_through(occupant) {
            return true;
        }
        let t = &occupant.species;
        // Out of 8.
        let mut misses = if t.is_flyer() && !self.occupant_is_helpless(occupant) {
            5 // Flying requires mobility.
        } else if t.is_floater() || (occupant.who.is_hero() && self.hero.levitation()) {
            3 // Doesn't require mobility.
        } else if chunks && self.is_pool(occupant.at.x, occupant.at.y) {
            2 // Sitting ducks.
        } else {
            0
        };
        if self.level.is_portcullis(occupant.at.x, occupant.at.y) {
            misses -= 3; // Less airspace.
        }
        misses >= self.rng.roll(8)
    }

    /// Whether `occupant` can jump from death.
    /// C: dbridge.c:e_jumps()
    fn occupant_jumps(&mut self, occupant: &Occupant) -> bool {
        if self.occupant_is_helpless(occupant) {
            return false;
        }
        let (stuck, confused, stunned) = match occupant.who {
            Creature::Hero => (
                self.hero.fumbling(),
                self.hero.confusion(),
                self.hero.stunned(),
            ),
            Creature::Monster(monster) => {
                let m = self.monsters.get(monster);
                let stuck = occupant.species.speed == 0 || m.worm_number != 0;
                (stuck, m.confused, m.stunned)
            }
        };
        if stuck {
            return false;
        }
        let mut chance = 4; // Out of 10.
        if confused {
            chance -= 2;
        }
        if stunned {
            chance -= 3;
        }
        if self.level.is_portcullis(occupant.at.x, occupant.at.y) {
            chance -= 2; // Less room to maneuver.
        }
        chance >= self.rng.roll(10)
    }

    /// The drawbridge kills occupant `which`, a monster as `flags` (`XKILL_*`)
    /// say and the hero as `how` says, through `killer`.
    /// C: dbridge.c:e_died()
    fn occupant_dies(
        &mut self,
        occupants: &mut Occupants,
        which: usize,
        flags: u32,
        how: Death,
        killer: Killer,
    ) {
        let occupant =
            occupants[which].expect("callers pass the index of an occupant still at the bridge");
        let Creature::Monster(monster) = occupant.who else {
            match how {
                // These know their own killers.
                Death::Drowned => {
                    self.hero_enters_water();
                }
                Death::Burned => {
                    self.lava_burns_hero();
                }
                _ => {
                    self.hero_dies(how, killer);
                    // So, you didn't die.
                    let at = occupant.at;
                    if !self.occupant_survives_at(&occupant, at)
                        && let Some(to) =
                            self.nearby_position(at, Species(occupant.species.index as i16))
                    {
                        let strange = if self.hero.hallucination() {
                            "normal"
                        } else {
                            "strange"
                        };
                        self.print_message(&format!("A {strange} force teleports you away..."));
                        self.teleport_hero_to(to, MOVE_QUIETLY);
                    }
                }
            }
            // We might have crawled out of the moat to survive.
            occupants[which] = Some(Occupant {
                at: self.hero.position,
                ..occupant
            });
            return;
        };
        self.bridge_kills_monster(monster, flags);
        if !self.monsters.get(monster).is_dead() {
            let seen = self.can_spot_monster(monster);
            // The monster was saved: kill it again.
            self.bridge_kills_monster(monster, flags | XKILL_NOMSG | XKILL_NOCONDUCT);
            if self.monsters.get(monster).is_dead() && seen {
                let (name, he) =
                    self.in_call_order(|g| g.monster_name(monster), |g| g.monster_he(monster));
                self.print_message(&format!("Unfortunately for {name}, {he} is still crushed."));
            }
        }
        occupants[which] = None;
        // Dead long worm handling.
        let other = &mut occupants[1 - which];
        if other.is_some_and(|o| o.who == occupant.who) {
            *other = None;
        }
    }

    /// C: dbridge.c:e_died()
    fn bridge_kills_monster(&mut self, monster: MonsterId, flags: u32) {
        // If monsters are moving, one of them caused the destruction.
        if self.context.action.monster_moving {
            // Fake "digested to death" damage-type suppresses corpse. The
            // second time, C passes a message even though none is wanted
            // (UB-051, bug-compatible with C).
            let again = flags & XKILL_NOCONDUCT != 0;
            let message = (again || flags & XKILL_NOMSG == 0).then_some("");
            let how = if flags & XKILL_NOCORPSE != 0 {
                AD_DGST
            } else {
                AD_PHYS
            };
            self.monster_killed(monster, message, i32::from(how.0));
        } else {
            self.hero_kills_monster(monster, flags); // You caused it.
        }
    }

    /// What happens to occupant `which` as the drawbridge moves.
    /// C: dbridge.c:do_entity()
    fn bridge_affects_occupant(&mut self, occupants: &mut Occupants, which: usize) {
        let Some(mut occupant) = occupants[which] else {
            return;
        };
        let hero = occupant.who.is_hero();
        let mut seen = self.sees_occupant(&occupant);
        let old = occupant.at;
        let at_portcullis = self.level.is_portcullis(old.x, old.y);
        let death_flags =
            |seen: bool| XKILL_NOCORPSE | if seen { XKILL_GIVEMSG } else { XKILL_NOMSG };
        if self.hero.bridge_passes_through(&occupant) && self.occupant_survives_at(&occupant, old) {
            if seen && (at_portcullis || self.level.is_drawbridge_span(old.x, old.y)) {
                let what = if at_portcullis {
                    "portcullis"
                } else {
                    "drawbridge"
                };
                let name = self.occupant_name(&occupant);
                self.print_message_the(&format!("{what} passes through {name}!"));
            }
            if hero {
                self.spot_effects(false);
            }
            return;
        }
        let mut must_jump = false;
        let mut relocates = false;
        if self.bridge_misses(&occupant, false) {
            if at_portcullis {
                let name = self.occupant_name(&occupant);
                self.print_message_the(&format!("portcullis misses {name}!"));
            }
            if self.occupant_survives_at(&occupant, old) {
                return;
            }
            if at_portcullis {
                must_jump = true;
            } else {
                relocates = true; // Just ride drawbridge in.
            }
        } else {
            if self.level.terrain_at(old.x, old.y) == Terrain::DrawbridgeDown {
                // No jump, and no corpse.
                let who = self.occupant_phrase(&occupant, "are");
                self.print_message(&format!("{who} crushed underneath the drawbridge."));
                self.occupant_dies(
                    occupants,
                    which,
                    death_flags(seen),
                    Death::Crushed,
                    Killer::Plain("crushed to death underneath a drawbridge"),
                );
                // Note: Beyond this point, we know we're not at an opened
                // drawbridge, since all *missable* creatures survive on the
                // square, and all the unmissed ones die.
                return;
            }
            must_jump = true;
        }
        if must_jump {
            if at_portcullis {
                if self.occupant_jumps(&occupant) {
                    relocates = true;
                } else {
                    if seen {
                        let who = self.occupant_phrase(&occupant, "are");
                        self.print_message(&format!("{who} crushed by the falling portcullis!"));
                    } else if !self.hero.deaf() {
                        self.you_hear("a crushing sound.");
                    }
                    self.occupant_dies(
                        occupants,
                        which,
                        death_flags(seen),
                        Death::Crushed,
                        Killer::An("falling drawbridge"),
                    );
                    return;
                }
            } else {
                // Tries to jump off bridge to original square.
                relocates = !self.occupant_jumps(&occupant);
            }
        }
        // Here's where we try to do relocation. Assumes that the entity is not
        // arriving at the portcullis square while the drawbridge is falling,
        // since this square would be inaccessible (i.e. the entity started on
        // the drawbridge square) or unnecessary (i.e. it started here) in such
        // a situation.
        let span = self.level.drawbridge_span(old.x, old.y).unwrap_or(old);
        let new = if span == old {
            self.level.portcullis_of(old)
        } else {
            span
        };
        let occupied = |occupants: &Occupants| {
            occupants
                .iter()
                .position(|o| o.is_some_and(|o| o.at == new))
        };
        if relocates && let Some(other_index) = occupied(occupants) {
            // Standoff problem: one or both entities must die, and/or both
            // switch places. Avoid infinite recursion by checking first whether
            // the other entity is staying put. Clean up if we happen to move
            // or die in recursion.
            let other = occupants[other_index].expect("position() found this occupant just above");
            if self.occupant_survives_at(&other, new) && self.hero.bridge_passes_through(&other) {
                relocates = false; // "other" won't budge.
            } else {
                while occupied(occupants).is_some_and(|i| i != which) {
                    self.bridge_affects_occupant(occupants, other_index);
                }
                // It may have moved or died in recursion somewhere.
                let at_old = occupants
                    .iter()
                    .position(|o| o.is_some_and(|o| o.at == old));
                if at_old != Some(which) {
                    return;
                }
            }
        }
        if relocates && occupied(occupants).is_none() {
            let tail = occupant.species.index == i32::from(PM_LONG_WORM_TAIL.0);
            match occupant.who {
                // A tail segment can't be moved on its own (the monster is the
                // worm's head, elsewhere); it stays put and the survival check
                // below decides what happens to the worm.
                Creature::Monster(_) if tail => {}
                // Relocating a worm's head brings the tail.
                Creature::Monster(monster) if self.monsters.get(monster).worm_number != 0 => {
                    self.relocate_monster_to(monster, new);
                }
                Creature::Monster(monster) => {
                    self.level.take_monster_off_map(old.x, old.y);
                    self.monsters
                        .place_monster(&mut self.level, monster, new.x, new.y);
                    self.level.update_monster_regions(&self.monsters, monster);
                }
                Creature::Hero => self.hero.position = new,
            }
            if !tail {
                occupant.at = new;
            }
            occupants[which] = Some(occupant);
            seen = self.sees_occupant(&occupant);
        }
        let Coord { x, y } = occupant.at;
        if self.level.is_portcullis(x, y) {
            if seen {
                if hero {
                    self.you("tumble towards the closed portcullis!");
                    if self.hero.bridge_passes_through(&occupant) {
                        self.you("pass through it!");
                    } else {
                        self.print_message_the("drawbridge closes in...");
                    }
                } else {
                    let who = self.occupant_phrase(&occupant, "disappear");
                    self.print_message(&format!("{who} behind the drawbridge."));
                }
            }
            if !self.occupant_survives_at(&occupant, occupant.at) {
                self.occupant_dies(
                    occupants,
                    which,
                    XKILL_NOMSG,
                    Death::Crushed,
                    Killer::An("closing drawbridge"),
                );
            }
            return;
        }
        let (pool, lava) = (self.is_pool(x, y), self.level.is_lava(x, y));
        if pool && !seen && !self.hero.deaf() {
            self.you_hear("a splash.");
        }
        if self.occupant_survives_at(&occupant, occupant.at) {
            if seen && !occupant.species.is_flyer() && !occupant.species.is_floater() {
                let who = self.occupant_phrase(&occupant, "fall");
                self.print_message(&format!("{who} from the bridge."));
            }
            return;
        }
        if (pool || lava) && seen && !hero {
            // Drowning will supply messages if necessary.
            if self.hero.hallucination() {
                let what = if lava { "lava" } else { "moat" };
                let who = self.occupant_phrase(&occupant, "drink");
                self.print_message(&format!("{who} the {what} and disappears."));
            } else {
                let who = self.occupant_phrase(&occupant, "fall");
                let what = if lava {
                    self.hero
                        .hallucination_liquid(&self.program, &mut self.rng, "lava")
                } else {
                    "moat"
                };
                self.print_message(&format!("{who} into the {what}."));
            }
        }
        let how = if pool {
            Death::Drowned
        } else if lava {
            Death::Burned
        } else {
            Death::Crushed // Arbitrary.
        };
        self.occupant_dies(
            occupants,
            which,
            death_flags(seen),
            how,
            Killer::Plain("fell from a drawbridge"),
        );
    }

    /// What happens to who is on the span and at the portcullis.
    fn bridge_affects_occupants(&mut self, span: Coord, portcullis: Coord) {
        let mut occupants = [self.occupant_at(span), self.occupant_at(portcullis)];
        self.bridge_affects_occupant(&mut occupants, 0);
        occupants[1] = self.occupant_at(portcullis); // For worm tails.
        self.bridge_affects_occupant(&mut occupants, 1);
    }

    /// The traps and engravings at the drawbridge go.
    fn clear_bridge(&mut self, span: Coord, portcullis: Coord) {
        for at in [span, portcullis] {
            if let Some(trap) = self.level.trap_at(at) {
                self.delete_trap(trap);
            }
        }
        for at in [span, portcullis] {
            self.level.delete_engraving_at(at.x, at.y);
        }
    }

    /// The drawbridge with span `at` is raised.
    /// C: dbridge.c:close_drawbridge()
    /// C: dbridge.c:nokiller()
    pub(crate) fn close_drawbridge(&mut self, at: Coord) {
        let Coord { x, y } = at;
        if self.level.terrain_at(x, y) != Terrain::DrawbridgeDown {
            return;
        }
        let span = Coord { x, y };
        let portcullis = self.level.portcullis_of(span);
        let Coord { x: x2, y: y2 } = portcullis;
        if self.display.vision.can_see_location(x, y)
            || self.display.vision.can_see_location(x2, y2)
        {
            let hero = self.hero.position;
            let coming = ((hero.x == x || hero.y == y) && !self.underwater())
                || self.hero.distance_to(x2, y2) < self.hero.distance_to(x, y);
            let how = if coming { "coming" } else { "going" };
            self.you_see(&format!("a drawbridge {how} up!"));
        } else {
            // "5 gears turn" for castle drawbridge tune.
            self.you_hear("chains rattling and gears turning.");
        }
        let direction = self.level.door_flags_at(x, y) & DB_DIR;
        self.level
            .cell_mut(span)
            .expect("the span's terrain was checked above, so it is on the map")
            .terrain = Terrain::DrawbridgeUp;
        let cell = self
            .level
            .cell_mut(portcullis)
            .expect("the portcullis is next to the span on the map");
        cell.terrain = Terrain::DrawbridgeWall;
        cell.horizontal = matches!(direction, DB_NORTH | DB_SOUTH);
        cell.door_flags = crate::dungeon::level::W_NONDIGGABLE;
        self.bridge_affects_occupants(span, portcullis);
        if self.level.objects_at[cell_index(x, y)].is_some() && !self.hero.deaf() {
            self.you_hear("smashing and crushing.");
        }
        self.revive_nasty(x, y, None);
        self.revive_nasty(x2, y2, None);
        self.destroy_objects_at(x, y);
        self.destroy_objects_at(x2, y2);
        self.clear_bridge(span, portcullis);
        self.update_location(x, y);
        self.update_location(x2, y2);
        self.display.block_point(x2, y2); // Vision.
    }

    /// The drawbridge with span `at` is lowered.
    /// C: dbridge.c:open_drawbridge()
    pub(crate) fn open_drawbridge(&mut self, at: Coord) {
        let Coord { x, y } = at;
        if self.level.terrain_at(x, y) != Terrain::DrawbridgeUp {
            return;
        }
        let span = Coord { x, y };
        let portcullis = self.level.portcullis_of(span);
        let Coord { x: x2, y: y2 } = portcullis;
        if self.display.vision.can_see_location(x, y)
            || self.display.vision.can_see_location(x2, y2)
        {
            let going = self.hero.distance_to(x2, y2) < self.hero.distance_to(x, y);
            let how = if going { "going" } else { "coming" };
            self.you_see(&format!("a drawbridge {how} down!"));
        } else {
            self.you_hear("gears turning and chains rattling.");
        }
        self.level
            .cell_mut(span)
            .expect("the span's terrain was checked above, so it is on the map")
            .terrain = Terrain::DrawbridgeDown;
        let cell = self
            .level
            .cell_mut(portcullis)
            .expect("the portcullis is next to the span on the map");
        cell.terrain = Terrain::Door;
        cell.door_flags = D_NODOOR;
        self.bridge_affects_occupants(span, portcullis);
        self.revive_nasty(x, y, None);
        self.destroy_objects_at(x, y);
        self.clear_bridge(span, portcullis);
        self.update_location(x, y);
        self.update_location(x2, y2);
        self.display.unblock_point(x2, y2); // Vision.
        if self.topology.is_named(self.hero.level, "castle") {
            self.hero.events.opened_drawbridge = true;
        }
    }

    /// The drawbridge with span `at` is destroyed.
    /// C: dbridge.c:destroy_drawbridge()
    pub(crate) fn destroy_drawbridge(&mut self, at: Coord) {
        let Coord { x, y } = at;
        if !self.level.is_drawbridge_span(x, y) {
            return;
        }
        let span = Coord { x, y };
        let portcullis = self.level.portcullis_of(span);
        let Coord { x: x2, y: y2 } = portcullis;
        let under = self.level.door_flags_at(x, y) & DB_UNDER;
        let raised = self.level.terrain_at(x, y) == Terrain::DrawbridgeUp;
        if under == DB_MOAT || under == DB_LAVA {
            let lava = under == DB_LAVA;
            let (near, what) = if raised {
                (portcullis, "portcullis of the drawbridge falls")
            } else {
                (span, "drawbridge collapses")
            };
            if self.display.vision.can_see_location(near.x, near.y)
                || self.hero.is_at(near.x, near.y)
            {
                let liquid = if lava {
                    self.hero
                        .hallucination_liquid(&self.program, &mut self.rng, "lava")
                } else {
                    "moat"
                };
                self.print_message_the(&format!("{what} into the {liquid}!"));
            } else {
                self.you_hear("a loud *SPLASH*!");
            }
            let cell = self
                .level
                .cell_mut(span)
                .expect("the span's terrain was checked above, so it is on the map");
            cell.terrain = if lava {
                Terrain::LavaPool
            } else {
                Terrain::Moat
            };
            cell.door_flags = 0;
            if let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
                self.extract_object(boulder);
                self.floor_effects_with(boulder, x, y, "fall");
            }
        } else {
            // No moat beneath.
            if self.display.vision.can_see_location(x, y) || self.hero.is_at(x, y) {
                self.print_message_the("drawbridge disintegrates!");
            } else {
                self.you_hear("a loud *CRASH*!");
            }
            let cell = self
                .level
                .cell_mut(span)
                .expect("the span's terrain was checked above, so it is on the map");
            let ice = cell.door_flags & DB_ICE != 0;
            cell.terrain = if ice { Terrain::Ice } else { Terrain::Room };
            cell.door_flags = if ice { ICED_MOAT } else { 0 };
        }
        self.wake_monsters_near(x, y, 500);
        let cell = self
            .level
            .cell_mut(portcullis)
            .expect("the portcullis is next to the span on the map");
        cell.terrain = Terrain::Door;
        cell.door_flags = D_NODOOR;
        self.clear_bridge(span, portcullis);
        for _ in 0..self.rng.below(6) {
            // Scatter some debris.
            let (debris_x, debris_y) = self.in_call_order(
                |g| if g.rng.below(2) != 0 { x } else { x2 },
                |g| if g.rng.below(2) != 0 { y } else { y2 },
            );
            let chain = self.make_object_at(IRON_CHAIN, debris_x, debris_y, true, false);
            self.scatter(debris_x, debris_y, 1, Some(chain), false);
        }
        self.update_location(x, y);
        self.update_location(x2, y2);
        if self.does_block(x2, y2) == 0 {
            self.display.unblock_point(x2, y2); // Vision.
        }
        self.recalculate_vision(0);
        let castle = self.topology.is_named(self.hero.level, "castle");
        if castle {
            self.hero.events.opened_drawbridge = true;
        }
        self.bridge_debris_hits(span, portcullis);
        if castle {
            self.hero.events.heard_tune = 3; // Bridge is gone so tune is now useless.
        }
    }

    /// The pieces of a destroyed drawbridge hit who was on or under it.
    /// C: dbridge.c:destroy_drawbridge()
    fn bridge_debris_hits(&mut self, span: Coord, portcullis: Coord) {
        let death_flags =
            |seen: bool| XKILL_NOCORPSE | if seen { XKILL_GIVEMSG } else { XKILL_NOMSG };
        // Only those whom nothing hits can be at the portcullis of a raised
        // bridge.
        let mut occupants = [None, self.occupant_at(portcullis)];
        if let Some(occupant) = occupants[1]
            && !self.hero.bridge_passes_through(&occupant)
        {
            let seen = self.sees_occupant(&occupant);
            if seen {
                let who = self.occupant_phrase(&occupant, "are");
                self.print_message(&format!("{who} blown apart by flying debris."));
            }
            // Nothing which is vulnerable can survive this.
            self.occupant_dies(
                &mut occupants,
                1,
                death_flags(seen),
                Death::Crushed,
                Killer::An("exploding drawbridge"),
            );
        }
        occupants[0] = self.occupant_at(span);
        let Some(occupant) = occupants[0] else {
            return;
        };
        let seen = self.sees_occupant(&occupant);
        if self.bridge_misses(&occupant, true) {
            // If there is water or lava here, fall in now.
            match occupant.who {
                Creature::Hero => self.spot_effects(false),
                Creature::Monster(monster) => {
                    self.monster_in_liquid(monster);
                }
            }
            return;
        }
        let hero = occupant.who.is_hero();
        if seen {
            let text = if !hero && self.hero.hallucination() {
                let who = self.occupant_phrase(&occupant, "get");
                format!("{who} into some heavy metal!")
            } else {
                let who = self.occupant_phrase(&occupant, "are");
                format!("{who} hit by a huge chunk of metal!")
            };
            self.print_message(&text);
        } else if !self.hero.deaf() && !hero && !self.is_pool(span.x, span.y) {
            self.you_hear("a crushing sound.");
        }
        self.occupant_dies(
            &mut occupants,
            0,
            death_flags(seen),
            Death::Crushed,
            Killer::An("collapsing drawbridge"),
        );
        // A dead occupant's place stays known to C, but then there is nobody
        // to be affected.
        if occupants[0].is_some_and(|o| self.level.terrain_at(o.at.x, o.at.y) == Terrain::Moat) {
            self.bridge_affects_occupant(&mut occupants, 0);
        }
    }

    /// The drawbridge destroys all that lies at (`x`, `y`).
    /// C: invent.c:delallobj()
    fn destroy_objects_at(&mut self, x: i16, y: i16) {
        let pile = self.level.objects_at[cell_index(x, y)];
        for object in self.objects.next_here_chain(pile) {
            if !self.objects.contains(object) {
                continue; // The chain, gone with the ball.
            }
            if Some(object) == self.hero_extras.worn.ball {
                self.unpunish();
            }
            if Some(object) != self.hero_extras.worn.chain {
                self.destroy_object(object);
            }
        }
    }
}

impl Hero {
    fn occupant_passes_walls(&self, occupant: &Occupant) -> bool {
        if occupant.who.is_hero() {
            self.passes_walls()
        } else {
            occupant.species.passes_walls()
        }
    }

    /// Whether nothing of a drawbridge can hit `occupant`.
    /// C: dbridge.c:automiss()
    fn bridge_passes_through(&self, occupant: &Occupant) -> bool {
        self.occupant_passes_walls(occupant) || occupant.species.noncorporeal()
    }
}

impl Level {
    /// Whether (`x`, `y`) is a raised drawbridge's portcullis.
    /// C: dbridge.c:is_db_wall()
    pub(crate) fn is_portcullis(&self, x: i16, y: i16) -> bool {
        self.terrain_at(x, y) == Terrain::DrawbridgeWall
    }

    /// Whether (`x`, `y`) is the span of a drawbridge.
    /// C macro: rm.h:IS_DRAWBRIDGE()
    fn is_drawbridge_span(&self, x: i16, y: i16) -> bool {
        matches!(
            self.terrain_at(x, y),
            Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
        )
    }

    /// The span of the drawbridge that (`x`, `y`) is part of, if any.
    /// C: dbridge.c:find_drawbridge()
    pub(crate) fn drawbridge_span(&self, x: i16, y: i16) -> Option<Coord> {
        if self.is_drawbridge_span(x, y) {
            return Some(Coord { x, y });
        }
        if !self.is_drawbridge_wall(x, y) {
            return None;
        }
        [
            (1, 0, DB_WEST),
            (-1, 0, DB_EAST),
            (0, -1, DB_SOUTH),
            (0, 1, DB_NORTH),
        ]
        .into_iter()
        .map(|(dx, dy, direction)| (x + dx, y + dy, direction))
        .find(|&(x, y, direction)| {
            is_on_map(x, y)
                && self.is_drawbridge_span(x, y)
                && self.door_flags_at(x, y) & DB_DIR == direction
        })
        .map(|(x, y, _)| Coord { x, y })
    }

    /// Where the portcullis of the drawbridge with span `span` is.
    /// C: dbridge.c:get_wall_for_db()
    pub(crate) fn portcullis_of(&self, span: Coord) -> Coord {
        let Coord { x, y } = span;
        match self.door_flags_at(x, y) & DB_DIR {
            DB_NORTH => Coord { x, y: y - 1 },
            DB_SOUTH => Coord { x, y: y + 1 },
            DB_EAST => Coord { x: x + 1, y },
            _ => Coord { x: x - 1, y },
        }
    }

    /// Whether (`x`, `y`) is the wall or portcullis end of a drawbridge.
    /// C: dbridge.c:is_drawbridge_wall()
    pub(crate) fn is_drawbridge_wall(&self, x: i16, y: i16) -> bool {
        // Where the span is, and the direction it is then raised in.
        const SPANS: [(i16, i16, u8); 4] = [(1, 0, 3), (-1, 0, 2), (0, -1, 1), (0, 1, 0)];
        if !is_on_map(x, y)
            || !matches!(
                self.terrain_at(x, y),
                Terrain::Door | Terrain::DrawbridgeWall
            )
        {
            return false;
        }
        SPANS.into_iter().any(|(dx, dy, direction)| {
            let (x, y) = (x + dx, y + dy);
            is_on_map(x, y)
                && matches!(
                    self.terrain_at(x, y),
                    Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
                )
                && self.door_flags_at(x, y) & DB_DIR == direction
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's is_drawbridge_wall(), find_drawbridge() and get_wall_for_db() in
    /// dbridge.c: a door or drawbridge wall is a portcullis when the span
    /// beside it points back at it with its direction bits, whatever lies
    /// under the span; from either end one finds the span, and from the
    /// span its portcullis.
    #[test]
    fn a_drawbridge_span_and_its_portcullis_find_each_other() {
        let span = Coord { x: 10, y: 5 };
        let cases = [
            (DB_NORTH, Coord { x: 10, y: 4 }),
            (DB_SOUTH, Coord { x: 10, y: 6 }),
            (DB_EAST, Coord { x: 11, y: 5 }),
            (DB_WEST | DB_ICE, Coord { x: 9, y: 5 }),
        ];
        for (flags, portcullis) in cases {
            for (bridge, wall) in [
                (Terrain::DrawbridgeUp, Terrain::DrawbridgeWall),
                (Terrain::DrawbridgeDown, Terrain::Door),
            ] {
                let mut level = Level::default();
                let cell = level.cell_mut(span).expect("on the map");
                cell.terrain = bridge;
                cell.door_flags = flags;
                level.cell_mut(portcullis).expect("on the map").terrain = wall;
                assert_eq!(level.portcullis_of(span), portcullis, "{flags:#x}");
                assert!(
                    level.is_drawbridge_wall(portcullis.x, portcullis.y),
                    "{flags:#x}"
                );
                assert_eq!(
                    level.drawbridge_span(portcullis.x, portcullis.y),
                    Some(span)
                );
                assert_eq!(level.drawbridge_span(span.x, span.y), Some(span));
                assert_eq!(
                    level.is_portcullis(portcullis.x, portcullis.y),
                    wall == Terrain::DrawbridgeWall
                );
                // The wall on the other side is not this bridge's.
                let opposite = Coord {
                    x: 2 * span.x - portcullis.x,
                    y: 2 * span.y - portcullis.y,
                };
                level.cell_mut(opposite).expect("on the map").terrain = wall;
                assert!(
                    !level.is_drawbridge_wall(opposite.x, opposite.y),
                    "{flags:#x}"
                );
                assert_eq!(level.drawbridge_span(opposite.x, opposite.y), None);
            }
        }
        // Only a door or a drawbridge wall can be a portcullis.
        let mut level = Level::default();
        let cell = level.cell_mut(span).expect("on the map");
        cell.terrain = Terrain::DrawbridgeUp;
        cell.door_flags = DB_WEST;
        level
            .cell_mut(Coord { x: 9, y: 5 })
            .expect("on the map")
            .terrain = Terrain::Room;
        assert!(!level.is_drawbridge_wall(9, 5));
        assert_eq!(level.drawbridge_span(9, 5), None);
    }
}

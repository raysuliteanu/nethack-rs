// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c and teleport.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Monsters and traps (`trap.c`): setting them off, being held by them and
//! getting free, and what each kind of trap does to a monster (the monsters'
//! half of `trap.c`'s `trapeffect_*()`).
//!
//! C: trap.c
//! C: teleport.c

use crate::dungeon::DungeonTopology;
use crate::dungeon::level::Level;
use crate::dungeon::trap::Launch;
use crate::dungeon::trap::TOWER_OF_FLAME;
use crate::dungeon::trap::{is_floor_triggered, is_hole, is_pit};
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::{ARM, FOOT, HEAD};
use crate::monster::movement::TrapResult;
use crate::monster::traits::Creature;
use crate::object::names::grammar::an;
use crate::object::names::grammar::possessive;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// C: FORCETRAP, in the flags of [`Game::trigger_monster_trap`].
pub(crate) const FORCETRAP: u32 = 0x01;
/// C: FORCEBUNGLE
pub(crate) const FORCEBUNGLE: u32 = 0x04;
/// C: RECURSIVETRAP
pub(crate) const RECURSIVETRAP: u32 = 0x08;
/// A web says nothing.
pub(crate) const NOWEBMSG: u32 = 0x02;
/// C: TOOKPLUNGE
pub(crate) const TOOKPLUNGE: u32 = 0x10;
/// C: VIASITTING
pub(crate) const VIASITTING: u32 = 0x20;
/// C: FAILEDUNTRAP
pub(crate) const FAILEDUNTRAP: u32 = 0x40;
/// C: HURTLING
pub(crate) const HURTLING: u32 = 0x80;

impl Game {
    /// Monster `monster` has come to a position, or tries to leave the trap
    /// that holds it there.
    /// C: trap.c:mintrap()
    pub(crate) fn trigger_monster_trap(&mut self, monster: MonsterId, flags: u32) -> TrapResult {
        let m = self.monsters.get(monster);
        let (x, y, trapped) = (m.position.x, m.position.y, m.trapped);
        let Some(trap) = self.level.trap_at(Coord { x, y }) else {
            // Perhaps teleported?
            self.monsters.get_mut(monster).trapped = false;
            return TrapResult::Finished;
        };
        if trapped {
            return self.monster_struggles(monster, trap);
        }
        let kind = i32::from(self.level.traps[trap].kind);
        let by_hero = self.level.traps[trap].made_by_hero;
        let mut flags = flags;
        let mut forced = flags & FORCETRAP != 0;
        // Monster has seen such a trap before.
        let m = self.monsters.get(monster);
        let knows = m.monster_knows_traps(kind)
            || (kind == HOLE
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .mindless());
        if self.level.is_fixed_teleport_trap(trap) {
            flags |= FORCETRAP;
            forced = true;
        }
        // True when called from dotrap, inescapable is not an option.
        let inescapable = self.hero.steed == Some(monster)
            || (self.sokoban_rules() && (is_pit(kind) || is_hole(kind)) && !by_hero);
        if !inescapable && !forced {
            if is_floor_triggered(kind) && self.monsters.is_over_trap(&self.catalog, monster, flags)
            {
                return TrapResult::Finished;
            }
            if knows && self.rng.below(4) != 0 && flags & FORCEBUNGLE == 0 {
                return TrapResult::Finished;
            }
        }
        self.monsters.get_mut(monster).monster_learns_traps(kind);
        // Other monsters that see it learn too.
        self.monsters_see_trap(trap);
        // Monster is aggravated by being trapped by you. Recognizing who made
        // the trap isn't completely unreasonable; everybody has their own
        // style.
        if by_hero {
            let luck = self.luck();
            if self.rng.luck_adjusted(5, luck) != 0 {
                self.make_monster_angry(monster, false);
            }
        }
        let result = self.trap_affects_monster(monster, trap, flags);
        let m = self.monsters.get(monster);
        if !m.is_dead() && m.trapped {
            let (x, y) = (m.position.x, m.position.y);
            let spotted = self.can_spot_monster(monster);
            self.maybe_unhide_at(x, y);
            if !spotted && self.can_see_monster(monster) {
                let name = self.a_monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} appears."));
            }
        }
        result
    }

    /// Monster `monster`, held by trap `trap`, tries to get free.
    /// C: trap.c:mintrap()
    fn monster_struggles(&mut self, monster: MonsterId, trap: usize) -> TrapResult {
        let kind = i32::from(self.level.traps[trap].kind);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if !self.level.traps[trap].seen
            && self.display.vision.can_see_location(x, y)
            && self.can_see_monster(monster)
            && (is_pit(kind) || matches!(kind, BEAR_TRAP | HOLE | WEB))
        {
            // If you come upon an obviously trapped monster, then you must be
            // able to see the trap it's in too.
            self.see_trap(trap);
        }
        let easily = self.monsters.escapes_pits_easily(&self.catalog, monster);
        if self.rng.below(40) == 0 || (is_pit(kind) && easily) {
            if self.level.object_kind_at(&self.objects, BOULDER, x, y) && is_pit(kind) {
                if self.rng.below(2) == 0 {
                    self.monsters.get_mut(monster).trapped = false;
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(Some(monster), &format!("{name} pulls free..."));
                    }
                    self.fill_pit(x, y);
                }
            } else {
                if self.can_see_monster(monster) {
                    self.interface.set_message_location(x, y);
                    if is_pit(kind) {
                        let name = self.monster_name_upper(monster);
                        let how = if easily { "easily " } else { "" };
                        self.print_message(&format!("{name} climbs {how}out of the pit."));
                    } else if matches!(kind, BEAR_TRAP | WEB) {
                        let (name, what) = self.in_call_order(
                            |g| g.monster_name_upper(monster),
                            |g| g.trap_name(kind as u8, false),
                        );
                        self.print_message(&format!("{name} pulls free of the {what}."));
                    }
                }
                self.monsters.get_mut(monster).trapped = false;
            }
        } else if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .metallivorous()
        {
            let seen = self.can_see_monster(monster);
            if kind == BEAR_TRAP {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} eats a bear trap!"));
                }
                self.delete_trap(trap);
                let m = self.monsters.get_mut(monster);
                m.eating_timeout = 5;
                m.trapped = false;
            } else if kind == SPIKED_PIT {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(
                        Some(monster),
                        &format!("{name} munches on some spikes!"),
                    );
                }
                self.level.traps[trap].kind = PIT as u8;
                self.monsters.get_mut(monster).eating_timeout = 5;
            }
        }
        if self.monsters.get(monster).trapped {
            TrapResult::Caught
        } else {
            TrapResult::Finished
        }
    }
}

impl MonsterStore {
    /// Whether monster `monster` is in the air over a trap.
    /// C: trap.c:check_in_air(), for a monster
    fn is_over_trap(&self, catalog: &Catalog, monster: MonsterId, flags: u32) -> bool {
        let t = self.monster_type_of(catalog, monster);
        let plunged = flags & (TOOKPLUNGE | VIASITTING) != 0;
        flags & HURTLING != 0 || t.is_floater() || (t.is_flyer() && !plunged)
    }

    /// Whether monster `monster` gets out of pits with ease.
    /// C: trap.c:m_easy_escape_pit()
    fn escapes_pits_easily(&self, catalog: &Catalog, monster: MonsterId) -> bool {
        let t = self.monster_type_of(catalog, monster);
        t.index == i32::from(PM_PIT_FIEND.0) || t.size >= MZ_HUGE
    }
}

impl Level {
    /// Cuts pit `trap` off from the pits that it is joined to.
    /// C: trap.c:clear_conjoined_pits()
    /// C macro: hack.h:DIR_180()
    pub(crate) fn separate_joined_pits(&mut self, trap: usize) {
        let at = self.traps[trap].position;
        let joined = std::mem::take(&mut self.traps[trap].launch_info[0]);
        for direction in 0..8 {
            if joined & (1 << direction) == 0 {
                continue;
            }
            let x = at.x + i16::from(crate::command::XDIR[direction]);
            let y = at.y + i16::from(crate::command::YDIR[direction]);
            if let Some(other) = self.trap_at(Coord { x, y })
                && is_pit(i32::from(self.traps[other].kind))
            {
                self.traps[other].launch_info[0] &= !(1 << ((direction + 4) % 8));
            }
        }
    }
}

/// The notes of squeaky boards.
/// C: tnnames[]
const NOTES: [&str; 12] = [
    "C note", "D flat", "D note", "E flat", "E note", "F note", "F sharp", "G note", "G sharp",
    "A note", "B flat", "B note",
];

/// C: A_gush_of_water_hits
pub(crate) const GUSH_OF_WATER: &str = "A gush of water hits";

/// The note that squeaky board `trap` plays, with its article.
/// C: trap.c:trapnote()
pub(crate) fn squeak(trap: &crate::dungeon::trap::Trap) -> String {
    an(NOTES[trap.launch_info[0] as usize])
}

impl Game {
    /// Trap `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_selector()
    pub(super) fn trap_affects_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
        flags: u32,
    ) -> TrapResult {
        let kind = i32::from(self.level.traps[trap].kind);
        match kind {
            ARROW_TRAP => self.missile_trap_hits_monster(monster, trap, ARROW, 8),
            DART_TRAP => self.missile_trap_hits_monster(monster, trap, DART, 7),
            ROCKTRAP => self.missile_trap_hits_monster(monster, trap, ROCK, 0),
            SQKY_BOARD => self.board_squeaks_under_monster(monster, trap),
            BEAR_TRAP => self.bear_trap_catches_monster(monster, trap, flags),
            SLP_GAS_TRAP => self.gas_trap_affects_monster(monster, trap),
            RUST_TRAP => self.rust_trap_hits_monster(monster, trap),
            PIT | SPIKED_PIT => self.monster_falls_into_pit(monster, trap, flags),
            WEB => self.web_catches_monster(monster, trap, flags),
            STATUE_TRAP => TrapResult::Finished,
            // Monsters are usually immune.
            MAGIC_TRAP if self.rng.below(21) != 0 => TrapResult::Finished,
            MAGIC_TRAP | FIRE_TRAP => self.fire_trap_burns_monster(monster, trap),
            LANDMINE => self.mine_explodes_under_monster(monster, trap, flags),
            ROLLING_BOULDER_TRAP => self.boulder_rolls_at_monster(monster, trap),
            ANTI_MAGIC => self.anti_magic_field_affects_monster(monster, trap),
            VIBRATING_SQUARE => {
                self.square_vibrates_under_monster(monster, trap);
                TrapResult::Finished
            }
            TELEP_TRAP => {
                self.teleport_trap_moves_monster(monster, trap);
                TrapResult::Moved
            }
            HOLE | TRAPDOOR => self.monster_falls_down_hole(monster, trap, flags),
            LEVEL_TELEP | MAGIC_PORTAL => {
                self.level_teleporter_moves_monster(monster, trap, flags & FORCETRAP != 0)
            }
            POLY_TRAP => {
                self.polymorph_trap_changes_monster(monster, trap);
                TrapResult::Finished
            }
            _ => unreachable!(
                "a trap that goes off under a monster is of one of these kinds, not {kind}"
            ),
        }
    }

    /// Polymorph trap `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_poly_trap(), for a monster
    fn polymorph_trap_changes_monster(&mut self, monster: MonsterId, trap: usize) {
        let in_sight = self.sees_monster_in_trap(monster);
        let iron_shoes = self
            .monsters
            .which_armor(&self.objects, monster, W_ARMF)
            .filter(|&b| self.objects.material(&self.catalog, b) == IRON);
        if let Some(shoes) = iron_shoes {
            // Remove and readd the shoes to forcibly unwear them.
            self.extract_from_monster_inventory(monster, shoes, true);
            assert!(!self.monster_pick_up(monster, shoes), "shoes never merge");
            let kind = if self.objects.get(shoes).kind == IRON_SHOES {
                KICKING_BOOTS
            } else {
                IRON_SHOES
            };
            // Now equip them again.
            if let Some(shoes) = self.polymorph_object(shoes, kind) {
                self.monsters.get_mut(monster).worn_mask |= W_ARMF;
                self.objects.get_mut(shoes).worn_mask = W_ARMF;
                self.update_monster_extrinsics(monster, shoes, true, true);
            }
        } else if self.resists_magic(Creature::Monster(monster)) {
            self.shield_monster(monster);
        } else if !self.monster_resists(monster, WAND_CLASS, 0, false) {
            self.change_shape(monster, None, true, false);
            if in_sight {
                self.see_trap(trap);
            }
        }
    }

    /// Whether the hero sees monster `monster` set a trap off.
    fn sees_monster_in_trap(&self, monster: MonsterId) -> bool {
        self.can_see_monster(monster) || self.hero.steed == Some(monster)
    }

    /// Whether `monster` wears iron shoes.
    /// C: trap.c:wearing_iron_shoes()
    fn wears_iron_shoes(&self, monster: MonsterId) -> bool {
        self.monsters
            .which_armor(&self.objects, monster, W_ARMF)
            .is_some_and(|boots| self.objects.material(&self.catalog, boots) == IRON)
    }

    /// An arrow, dart or rock trap, whose missile `kind` hits as if from level
    /// `level`.
    /// C: trap.c:trapeffect_arrow_trap()
    /// C: trap.c:trapeffect_dart_trap()
    /// C: trap.c:trapeffect_rocktrap()
    fn missile_trap_hits_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
        kind: ObjectTypeId,
        level: i32,
    ) -> TrapResult {
        let in_sight = self.sees_monster_in_trap(monster);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let t = &self.level.traps[trap];
        if t.once && t.seen && self.rng.below(15) == 0 {
            if in_sight && self.display.vision.can_see_location(x, y) {
                let line = if kind == ROCK {
                    let name = self.monster_name(monster);
                    format!("A trap door above {name} opens, but nothing falls out!")
                } else {
                    let name = self.monster_name_upper(monster);
                    format!("{name} triggers a trap but nothing happens.")
                };
                self.print_monster_message(Some(monster), &line);
            }
            self.delete_trap(trap);
            self.update_location(x, y);
            return TrapResult::Finished;
        }
        self.level.traps[trap].once = true;
        let missile = self.trap_missile(kind, trap);
        if kind == DART && self.rng.below(6) == 0 {
            self.objects.get_mut(missile).set_poisoned(true);
        }
        if in_sight {
            self.see_trap(trap);
        }
        let damage = if kind == ROCK { self.rng.dice(2, 6) } else { 0 };
        let killed = self.missile_hits_monster(level, monster, Some(missile), damage, false);
        self.monsters.trap_result(monster, killed)
    }

    /// One missile of `kind` from trap `trap`.
    /// C: trap.c:t_missile()
    pub(crate) fn trap_missile(&mut self, kind: ObjectTypeId, trap: usize) -> ObjectId {
        let missile = self.make_object(kind, true, false);
        let (x, y) = (
            self.level.traps[trap].position.x,
            self.level.traps[trap].position.y,
        );
        self.objects.get_mut(missile).quantity = 1;
        let weight = self.objects.weight(&self.catalog, missile) as u32;
        let o = self.objects.get_mut(missile);
        o.weight = weight;
        o.set_poisoned(false);
        o.position = Coord { x, y };
        missile
    }

    /// `missile`, if any, comes at monster `monster`, or it takes `damage`
    /// for certain; true if it dies. `burnt_up` leaves no corpse.
    /// C: trap.c:thitm()
    pub(crate) fn missile_hits_monster(
        &mut self,
        level: i32,
        monster: MonsterId,
        missile: Option<ObjectId>,
        damage: i32,
        burnt_up: bool,
    ) -> bool {
        let mut strike = damage != 0 || {
            let enchantment =
                missile.map_or(0, |missile| i32::from(self.objects.get(missile).special));
            // Upstream bug UB-031 (docs/upstream-bugs.md): bug-compatible with C,
            // whose test is the one for a miss.
            self.monster_armor_class(monster) + level + enchantment <= self.rng.roll(20)
        };
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let seen = self.display.vision.can_see_location(x, y);
        let mut killed = false;
        if !strike {
            if let Some(missile) = missile.filter(|_| seen) {
                let name = self.monster_name_upper(monster);
                let what = self.full_object_name(missile);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} is almost hit by {what}!"),
                );
            }
        } else {
            let harmless = missile.is_some_and(|missile| {
                matches!(
                    self.objects.material(&self.catalog, missile),
                    GEMSTONE | MINERAL
                ) && self.objects.get(missile).class != RING_CLASS
            }) && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .passes_rocks();
            if let Some(missile) = missile.filter(|_| seen) {
                let name = self.monster_name_upper(monster);
                let what = self.full_object_name(missile);
                let end = if harmless { " but is not harmed." } else { "!" };
                self.print_monster_message(Some(monster), &format!("{name} is hit by {what}{end}"));
            }
            let loss = match missile {
                _ if damage != 0 => damage,
                Some(missile) => self
                    .weapon_damage(missile, Creature::Monster(monster))
                    .max(1),
                None => 1,
            };
            if harmless {
                strike = false; // Don't use up the missile.
            } else {
                let m = self.monsters.get_mut(monster);
                m.hit_points -= loss;
                if m.hit_points <= 0 {
                    let how = if burnt_up {
                        -i32::from(AD_RBRE.0)
                    } else {
                        i32::from(AD_PHYS.0)
                    };
                    self.monster_killed(monster, Some(""), how);
                    if self.monsters.get(monster).is_dead() {
                        self.update_location(x, y);
                        killed = true;
                    }
                }
            }
        }
        if let Some(missile) = missile {
            if !strike || damage != 0 {
                self.place_object(missile, x, y);
                self.stack_object(missile);
            } else {
                self.free_object(missile);
            }
        }
        killed
    }

    /// C: trap.c:trapeffect_sqky_board()
    fn board_squeaks_under_monster(&mut self, monster: MonsterId, trap: usize) -> TrapResult {
        if self.monster_in_air(self.monsters.get(monster)) {
            return TrapResult::Finished;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let note = squeak(&self.level.traps[trap]);
        if self.sees_monster_in_trap(monster) {
            if !self.hero.deaf() {
                let name = self.monster_name(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("A board beneath {name} squeaks {note} loudly."),
                );
                self.see_trap(trap);
            } else if !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .mindless()
            {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} stops momentarily and appears to cringe."),
                );
            }
        } else {
            // Same near/far threshold as mzapmsg().
            /// C: BOLT_LIM
            const BOLT_RANGE: i32 = 8;
            let range = if self.display.vision.could_see(x, y) {
                BOLT_RANGE + 1
            } else {
                BOLT_RANGE - 3
            };
            let place =
                if self.monsters.monster_distance_to_hero(&self.hero, monster) <= range * range {
                    "nearby"
                } else {
                    "in the distance"
                };
            self.you_hear(&format!("{note} squeak {place}."));
        }
        // Wake up nearby monsters.
        self.wake_monsters_near(x, y, 40);
        TrapResult::Finished
    }

    /// C: trap.c:trapeffect_bear_trap()
    fn bear_trap_catches_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
        flags: u32,
    ) -> TrapResult {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let in_sight = self.sees_monster_in_trap(monster);
        let forced = flags & (FORCETRAP | FAILEDUNTRAP) != 0;
        if t.size > MZ_SMALL
            && !t.amorphous()
            && !self.monster_in_air(self.monsters.get(monster))
            && !t.is_whirly()
            && !t.unsolid()
        {
            self.monsters.get_mut(monster).trapped = true;
            if in_sight {
                let name = self.monster_name_upper(monster);
                let whose = self.level.whose_trap(trap);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} is caught in {whose} bear trap!"),
                );
                self.see_trap(trap);
            } else if matches!(Species(t.index as i16), PM_OWLBEAR | PM_BUGBEAR) {
                self.you_hear("the roaring of an angry bear!");
            }
        } else if forced && in_sight {
            let name = self.monster_name_upper(monster);
            let whose = self.level.whose_trap(trap);
            self.print_monster_message(Some(monster), &format!("{name} evades {whose} bear trap!"));
            self.see_trap(trap);
        }
        let killed = self.monsters.get(monster).trapped && !self.wears_iron_shoes(monster) && {
            let damage = self.rng.dice(2, 4);
            self.missile_hits_monster(0, monster, None, damage, false)
        };
        self.monsters.trap_result(monster, killed)
    }

    /// C: trap.c:trapeffect_slp_gas_trap()
    fn gas_trap_affects_monster(&mut self, monster: MonsterId, trap: usize) -> TrapResult {
        let in_sight = self.sees_monster_in_trap(monster);
        if !self.resists_sleep(Creature::Monster(monster))
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .breathless()
            && !self.monsters.get(monster).is_helpless()
        {
            let turns = self.rng.roll(25);
            if self.put_monster_to_sleep(monster, turns, None) && in_sight {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} suddenly falls asleep!"),
                );
                self.see_trap(trap);
            }
        }
        TrapResult::Finished
    }

    /// C: trap.c:trapeffect_rust_trap()
    fn rust_trap_hits_monster(&mut self, monster: MonsterId, trap: usize) -> TrapResult {
        let in_sight = self.sees_monster_in_trap(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if in_sight {
            self.see_trap(trap);
        }
        let place = self.rng.below(5);
        if in_sight {
            let name = self.monster_name(monster);
            let line = match place {
                0 => {
                    let head = self
                        .monsters
                        .monster_body_part(&self.catalog, monster, HEAD);
                    format!("{GUSH_OF_WATER} {name} on the {head}!")
                }
                1 | 2 => {
                    let side = if place == 1 { "left" } else { "right" };
                    let arm = self.monsters.monster_body_part(&self.catalog, monster, ARM);
                    format!("{GUSH_OF_WATER} {name}'s {side} {arm}!")
                }
                _ => format!("{GUSH_OF_WATER} {name}!"),
            };
            // C gives the last of them without the monster's place.
            if place <= 2 {
                self.print_monster_message(Some(monster), &line);
            } else {
                self.print_message(&line);
            }
        }
        match place {
            0 => {
                self.water_damages_armor(monster, W_ARMH);
            }
            1 => {
                if !self.water_damages_armor(monster, W_ARMS) {
                    let weapon = self.monsters.get(monster).weapon;
                    if let Some(weapon) =
                        weapon.filter(|&w| self.objects.bimanual(&self.catalog, w))
                    {
                        self.water_damage(weapon, true);
                    }
                    self.water_damages_armor(monster, W_ARMG);
                }
            }
            2 => {
                if let Some(weapon) = self.monsters.get(monster).weapon {
                    self.water_damage(weapon, true);
                }
                self.water_damages_armor(monster, W_ARMG);
            }
            _ => {
                let inventory = self.monsters.get(monster).inventory;
                for object in self.objects.object_chain(inventory) {
                    let o = self.objects.get(object);
                    if o.lit && !o.worn_mask.intersects(W_WEP | W_SWAPWEP) {
                        self.splash_lit(object);
                    }
                }
                if let Some(slot) = [W_ARMC, W_ARM, W_ARMU].into_iter().find(|&slot| {
                    self.monsters
                        .which_armor(&self.objects, monster, slot)
                        .is_some()
                }) {
                    self.water_damages_armor(monster, slot);
                }
            }
        }
        let mut killed = false;
        if t.completely_rusts() {
            if in_sight {
                let name = self.monster_name_upper(monster);
                let how = if self.monster_life_saver(monster).is_none() {
                    "falls"
                } else {
                    "starts to fall"
                };
                self.print_monster_message(Some(monster), &format!("{name} {how} to pieces!"));
            }
            self.monster_killed(monster, None, i32::from(AD_RUST.0));
            killed = self.monsters.get(monster).is_dead();
        } else if t.index == i32::from(PM_GREMLIN.0) && self.rng.below(3) != 0 {
            self.split_monster(Creature::Monster(monster), None);
        }
        self.monsters.trap_result(monster, killed)
    }

    /// Water hits what monster `monster` wears in `slot`; true if that had an
    /// effect.
    fn water_damages_armor(&mut self, monster: MonsterId, slot: WornSlots) -> bool {
        self.monsters
            .which_armor(&self.objects, monster, slot)
            .is_some_and(|armor| {
                let name = self.armor_simple_name(armor);
                self.water_damage_called(armor, Some(&name), true)
                    != crate::object::erosion::ErosionOutcome::Nothing
            })
    }

    /// C: trap.c:trapeffect_pit()
    fn monster_falls_into_pit(
        &mut self,
        monster: MonsterId,
        trap: usize,
        flags: u32,
    ) -> TrapResult {
        let in_sight = self.sees_monster_in_trap(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let forced = flags & FORCETRAP != 0;
        let sokoban = self.sokoban_rules();
        let inescapable = forced || (sokoban && !self.level.traps[trap].made_by_hero);
        let mut how = "falls";
        if self.is_not_grounded(monster) {
            if forced && !sokoban {
                // Openings from deliberately triggering a trap, or Sokoban.
                if in_sight {
                    self.see_trap(trap);
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(
                        Some(monster),
                        &format!("{name} doesn't fall into the pit."),
                    );
                }
                return TrapResult::Finished;
            }
            if !inescapable {
                return TrapResult::Finished; // Avoids trap.
            }
            how = "is dragged"; // Sokoban pit.
        }
        if !t.passes_walls() {
            self.monsters.get_mut(monster).trapped = true;
        }
        if in_sight {
            let name = self.monster_name_upper(monster);
            let whose = self.level.whose_trap(trap);
            self.print_monster_message(Some(monster), &format!("{name} {how} into {whose} pit!"));
            if matches!(Species(t.index as i16), PM_PIT_VIPER | PM_PIT_FIEND) {
                self.print_message("How pitiful.  Isn't that the pits?");
            }
            self.see_trap(trap);
        }
        self.monster_self_touch(monster, Some("Falling, "), false);
        let spikes =
            i32::from(self.level.traps[trap].kind) == SPIKED_PIT && !self.wears_iron_shoes(monster);
        let killed = self.monsters.get(monster).is_dead() || {
            let damage = self.rng.roll(if spikes { 10 } else { 6 });
            self.missile_hits_monster(0, monster, None, damage, false)
        };
        self.monsters.trap_result(monster, killed)
    }

    /// Whether monster `monster` doesn't fall: it flies, floats, clings to the
    /// ceiling or is too long a worm.
    fn is_not_grounded(&self, monster: MonsterId) -> bool {
        !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .grounded(self.topology.has_ceiling(self.hero.level))
            || (self.monsters.get(monster).worm_number != 0
                && self.monsters.count_worm_segments(&self.level, monster) > 5)
    }

    /// C: trap.c:trapeffect_hole()
    fn monster_falls_down_hole(
        &mut self,
        monster: MonsterId,
        trap: usize,
        flags: u32,
    ) -> TrapResult {
        let hole = i32::from(self.level.traps[trap].kind) == HOLE;
        if !self.level.can_fall_through(&self.topology, self.hero.level) {
            let what = self.trap_name(self.level.traps[trap].kind, true);
            self.impossible(&format!("mintrap: {what}s cannot exist on this level."));
            return TrapResult::Finished;
        }
        let in_sight = self.sees_monster_in_trap(monster);
        let forced = flags & FORCETRAP != 0;
        let sokoban = self.sokoban_rules();
        if self.is_not_grounded(monster)
            || self.monsters.monster_type_of(&self.catalog, monster).size >= MZ_HUGE
        {
            if forced && !sokoban {
                if in_sight {
                    self.see_trap(trap);
                    let line = if hole {
                        let name = self.monster_name_upper(monster);
                        format!("{name} doesn't fall through the hole.")
                    } else {
                        let name = self.monster_name(monster);
                        format!("A trap door opens, but {name} doesn't fall through.")
                    };
                    self.print_monster_message(Some(monster), &line);
                }
                return TrapResult::Finished;
            }
            if !(forced || (sokoban && !self.level.traps[trap].made_by_hero)) {
                return TrapResult::Finished;
            }
            if in_sight {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} seems to be yanked down!"),
                );
                self.see_trap(trap);
            }
        }
        self.level_teleporter_moves_monster(monster, trap, forced)
    }

    /// Whether a trap can teleport monster `monster`, which comes off its
    /// leash.
    /// C: teleport.c:teleport_pet()
    pub(crate) fn teleport_frees_pet(&mut self, monster: MonsterId) -> bool {
        if self.hero.steed == Some(monster) {
            return false;
        }
        if !self.monsters.get(monster).leashed {
            return true;
        }
        let id = self.monsters.get(monster).id;
        let cursed = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .map(|o| self.objects.get(o))
            .any(|o| o.kind == LEASH && o.corpse_species == id as i32 && o.cursed);
        if cursed {
            self.pet_yelps(monster);
            return false;
        }
        self.your("leash goes slack.");
        self.unleash_monster(monster, false);
        true
    }

    /// C: teleport.c:mtele_trap()
    /// C: teleport.c:mvault_tele()
    fn teleport_trap_moves_monster(&mut self, monster: MonsterId, trap: usize) {
        let in_sight = self.sees_monster_in_trap(monster);
        if self.no_teleport_level(monster) || !self.teleport_frees_pet(monster) {
            return;
        }
        // Save the name with pre-movement visibility.
        let name = self.monster_name_upper(monster);
        let t = &self.level.traps[trap];
        let (once, fixed) = (t.once, t.launch);
        if once {
            let vault = self
                .level
                .search_special(Some(crate::dungeon::level::RoomKind::Vault));
            let spot = vault.and_then(|room| {
                self.level
                    .random_room_free_spot_by_index(room, &mut self.rng)
            });
            let good = spot.filter(|at| {
                let m = self.monsters.get(monster).clone();
                self.good_position(at.x, at.y, Some(&m), NO_MM_FLAGS)
            });
            if let Some(at) = good {
                self.relocate_monster_to(monster, at);
            } else {
                self.relocate_monster(monster);
            }
        } else if crate::dungeon::level::is_on_map(fixed.x, fixed.y) {
            // It just doesn't work onto the hero's or another monster's spot.
            if self.level.monster_at_position(fixed.x, fixed.y).is_none()
                && !self.hero.is_at(fixed.x, fixed.y)
            {
                self.relocate_monster_to_with(monster, fixed, crate::dungeon::teleport::RLOC_MSG);
            }
        } else {
            self.relocate_monster(monster);
        }
        if in_sight {
            let how = if self.can_see_monster(monster) {
                "seems disoriented."
            } else {
                "suddenly disappears!"
            };
            self.print_message(&format!("{name} {how}"));
            self.see_trap(trap);
        }
    }

    /// A hole, portal or level teleporter takes monster `monster` elsewhere.
    /// C: teleport.c:mlevel_tele_trap()
    fn level_teleporter_moves_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
        _forced: bool,
    ) -> TrapResult {
        if self.hero.stuck_to == Some(monster) || !self.teleport_frees_pet(monster) {
            return TrapResult::Finished;
        }
        let in_sight = self.sees_monster_in_trap(monster);
        let here = self.hero.level;
        let kind = i32::from(self.level.traps[trap].kind);
        let mut arrival = crate::monster::items::MIGR_RANDOM;
        let destination = match kind {
            HOLE | TRAPDOOR => {
                if self.topology.is_named(here, "castle") {
                    self.topology
                        .named_level("valley")
                        .expect("a game's dungeon names the Valley")
                } else if self.topology.is_bottom_level(here) {
                    if in_sight && self.level.traps[trap].seen {
                        let name = self.monster_name_upper(monster);
                        let what = if kind == HOLE { "hole" } else { "trap" };
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} avoids the {what}."),
                        );
                    }
                    return TrapResult::Finished;
                } else {
                    self.topology
                        .limit_fall_destination(&self.hero, self.level.traps[trap].destination)
                }
            }
            MAGIC_PORTAL => {
                if self.topology.in_endgame(here)
                    && (self.monsters.monster_has_amulet(&self.objects, monster)
                        || self.hero.is_home_elemental(
                            &self.topology,
                            &self.monsters.monster_type_of(&self.catalog, monster),
                        )
                        || self.rng.below(7) != 0)
                {
                    if in_sight
                        && self.monsters.monster_type_of(&self.catalog, monster).symbol
                            != S_ELEMENTAL
                    {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} seems to shimmer for a moment."),
                        );
                        self.see_trap(trap);
                    }
                    return TrapResult::Finished;
                }
                arrival = crate::monster::items::MIGR_PORTAL;
                let destination = self.level.traps[trap].destination;
                if destination.dungeon < 0 {
                    // UB-066: a portal that a wizard wished for leads nowhere.
                    return TrapResult::Finished;
                }
                destination
            }
            _ => {
                if self.monsters.monster_has_amulet(&self.objects, monster)
                    || self.topology.in_endgame(here)
                {
                    if in_sight {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} seems very disoriented for a moment."),
                        );
                    }
                    return TrapResult::Finished;
                }
                let depth = self
                    .hero
                    .random_teleport_level(&self.topology, &mut self.rng);
                if depth == self.topology.depth(here) {
                    if in_sight {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} shudders for a moment."),
                        );
                    }
                    return TrapResult::Finished;
                }
                self.topology.get_level(here, depth)
            }
        };
        if in_sight {
            let name = self.monster_name(monster);
            let how = match kind {
                HOLE => "falls into a hole",
                TRAPDOOR => "falls through a trap door",
                _ => "disappears out of sight",
            };
            self.print_monster_message(Some(monster), &format!("Suddenly, {name} {how}."));
            self.see_trap(trap);
        }
        if matches!(kind, MAGIC_PORTAL | LEVEL_TELEP)
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .control_teleport()
        {
            self.monsters.get_mut(monster).confused = true;
        }
        self.migrate_to_level(monster, destination, arrival as _);
        TrapResult::Moved // No longer on this level.
    }

    /// C: trap.c:trapeffect_web()
    fn web_catches_monster(&mut self, monster: MonsterId, trap: usize, flags: u32) -> TrapResult {
        let in_sight = self.sees_monster_in_trap(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.webmaker() || self.web_destroyed_by_monster(monster, trap, in_sight) {
            return TrapResult::Finished;
        }
        let whose = self.level.whose_trap(trap);
        let species = Species(t.index as i16);
        let mut tears = matches!(
            species,
            PM_TITANOTHERE
                | PM_BALUCHITHERIUM
                | PM_PURPLE_WORM
                | PM_JABBERWOCK
                | PM_IRON_GOLEM
                | PM_BALROG
                | PM_KRAKEN
                | PM_MASTODON
                | PM_ORION
                | PM_NORN
                | PM_CYCLOPS
                | PM_LORD_SURTUR
        );
        if tears {
            // Not caught.
        } else if matches!(species, PM_OWLBEAR | PM_BUGBEAR) && !in_sight {
            self.you_hear("the roaring of a confused bear!");
            self.monsters.get_mut(monster).trapped = true;
        } else {
            tears = t.symbol == S_GIANT
                || (t.symbol == S_DRAGON && t.extra_nasty())
                || (self.monsters.get(monster).worm_number != 0
                    && self.monsters.count_worm_segments(&self.level, monster) > 5);
            if !tears && in_sight {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} is caught in {whose} spider web."),
                );
                self.see_trap(trap);
            }
            self.monsters.get_mut(monster).trapped = !tears;
        }
        if tears {
            if in_sight {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} tears through {whose} spider web!"),
                );
            }
            self.delete_trap(trap);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
        } else if flags & FORCETRAP != 0 && !self.monsters.get(monster).trapped && in_sight {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} avoids {whose} spider web!"),
            );
            self.see_trap(trap);
        }
        self.monsters.trap_result(monster, false)
    }

    /// Whether monster `monster` goes through web `trap`, which it may burn or
    /// dissolve.
    /// C: trap.c:mu_maybe_destroy_web()
    fn web_destroyed_by_monster(&mut self, monster: MonsterId, trap: usize, message: bool) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !(t.amorphous()
            || t.is_whirly()
            || t.flaming()
            || t.unsolid()
            || t.index == i32::from(PM_GELATINOUS_CUBE.0))
        {
            return false;
        }
        let whose = self.level.whose_trap(trap);
        let name = self.monster_name_upper(monster);
        if t.flaming() || t.acidic() {
            let (x, y) = (
                self.level.traps[trap].position.x,
                self.level.traps[trap].position.y,
            );
            if message {
                let how = if t.flaming() { "burns" } else { "dissolves" };
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} {how} {whose} spider web!"),
                );
            }
            self.delete_trap(trap);
            self.update_location(x, y);
        } else if message {
            self.print_monster_message(
                Some(monster),
                &format!("{name} flows through {whose} spider web."),
            );
            self.see_trap(trap);
        }
        true
    }

    /// C: trap.c:trapeffect_anti_magic()
    fn anti_magic_field_affects_monster(&mut self, monster: MonsterId, trap: usize) -> TrapResult {
        if self.wears_iron_shoes(monster)
            && let Some(shoes) = self.monsters.which_armor(&self.objects, monster, W_ARMF)
            && self.objects.get(shoes).special > 0
        {
            // The trap drains the enchantment rather than the wearer. No
            // message: it isn't visible enough.
            self.objects.get_mut(shoes).special -= 1;
            self.update_inventory();
            return TrapResult::Finished;
        }
        let in_sight = self.sees_monster_in_trap(monster);
        let m = self.monsters.get(monster);
        let (x, y, weapon, inventory) = (m.position.x, m.position.y, m.weapon, m.inventory);
        let see_it = self.display.vision.can_see_location(x, y);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !self.resists_magic(Creature::Monster(monster)) {
            // Lose spell energy.
            if !self.monsters.get(monster).cancelled
                && (t.has_attack_type(AT_MAGC) || t.has_attack_type(AT_BREA))
            {
                let turns = self.rng.dice(2, 6);
                self.monsters.get_mut(monster).special_attack_timeout += turns;
                if in_sight {
                    self.see_trap(trap);
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} seems lethargic."));
                }
            }
            return self.monsters.trap_result(monster, false);
        }
        // Take some damage.
        let mut damage = self.rng.roll(4);
        if weapon
            .is_some_and(|w| ArtifactNumber(self.objects.get(w).artifact as i16) == ART_MAGICBANE)
        {
            damage += self.rng.roll(4);
        }
        let carries_resistance = self.objects.object_chain(inventory).into_iter().any(|o| {
            self.objects.get(o).artifact != 0
                && self.objects.defends_when_carried(&self.catalog, AD_MAGM, o)
        });
        if carries_resistance {
            damage += self.rng.roll(4);
        }
        if t.passes_walls() {
            damage = (damage + 3) / 4;
        }
        if in_sight {
            self.see_trap(trap);
        }
        let m = self.monsters.get_mut(monster);
        m.hit_points -= damage;
        if m.is_dead() {
            let how = in_sight.then_some("compression from an anti-magic field");
            self.monster_killed(monster, how, -i32::from(AD_MAGM.0));
        }
        let killed = self.monsters.get(monster).is_dead();
        if see_it {
            self.update_location(x, y);
        }
        self.monsters.trap_result(monster, killed)
    }

    /// C: trap.c:trapeffect_vibrating_square()
    fn square_vibrates_under_monster(&mut self, monster: MonsterId, trap: usize) {
        let in_sight = self.sees_monster_in_trap(monster);
        let m = self.monsters.get(monster);
        if !self
            .display
            .vision
            .can_see_location(m.position.x, m.position.y)
            || self.hero.blind()
        {
            return;
        }
        self.see_trap(trap); // Before messages.
        if in_sight {
            let name = self.monster_name(monster);
            let what = if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .has_no_limbs()
                || self.monster_in_air(self.monsters.get(monster))
            {
                name // Just "beneath <mon>".
            } else {
                // Avoid "beneath 'rear paws'" or 'rear hooves'.
                let foot = self
                    .monsters
                    .monster_body_part(&self.catalog, monster, FOOT);
                let feet = crate::object::names::grammar::make_plural(foot.as_bytes());
                let feet = String::from_utf8_lossy(&feet).replacen("rear ", "", 1);
                format!("{} {feet}", possessive(&name))
            };
            self.you_see(&format!("a strange vibration beneath {what}."));
        } else {
            // Notice something (hearing uses a larger threshold for 'nearby').
            let place = if self.monsters.monster_distance_to_hero(&self.hero, monster) <= 2 * 2 {
                "nearby"
            } else {
                "in the distance"
            };
            self.you_see(&format!("the ground vibrate {place}."));
        }
    }

    /// Land mine `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_landmine(), for a monster
    pub(crate) fn mine_explodes_under_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
        flags: u32,
    ) -> TrapResult {
        /// C: MINE_TRIGGER_WT
        const TRIGGER_WEIGHT: i32 = 800 / 2;
        let damage = self.mine_damage(Creature::Monster(monster));
        let t = &self.level.traps[trap];
        let (at, seen, own) = (t.position, t.seen, t.made_by_hero);
        let whose = if own { "your" } else { "a" };
        let in_sight = self.can_see_monster(monster);
        // Heavier monsters are more likely to set off a land mine; on the
        // other hand, any monster lighter than the trigger weight is immune.
        let weight = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .corpse_weight as i32;
        if self.rng.below(weight + 1) < TRIGGER_WEIGHT {
            return TrapResult::Finished;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if self.monster_in_air(self.monsters.get(monster)) {
            if in_sight && !seen {
                let name = self.monster_name(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("A trigger appears in a pile of soil below {name}."),
                );
                self.see_trap(trap);
            }
            if self.rng.below(3) != 0 {
                return TrapResult::Finished;
            }
            if in_sight {
                self.update_location(x, y);
                let what = if seen { "a land mine" } else { "it" };
                self.print_message_the(&format!("air currents set {what} off!"));
            }
        } else if in_sight {
            self.update_location(x, y);
            let noise = if self.hero.deaf() {
                ""
            } else {
                "KAABLAMM!!!  "
            };
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{noise}{name} triggers {whose} land mine!"),
            );
        }
        if !in_sight && !self.hero.deaf() {
            self.print_message("Kaablamm!  You hear an explosion in the distance!");
        }
        self.blow_up_mine(trap);
        // Explosion might have killed the monster already.
        let mut killed = self.monsters.get(monster).is_dead()
            || self.missile_hits_monster(0, monster, None, damage, false);
        if !killed {
            // Monsters recursively fall into new pit.
            killed = self.trigger_monster_trap(monster, flags | FORCETRAP) == TrapResult::Killed;
        }
        // A boulder may fill the new pit, crushing monster.
        self.fill_pit(at.x, at.y);
        killed |= self.monsters.get(monster).is_dead();
        if self.hero.unconscious(&self.context) {
            self.context.multi_turn = -1;
            self.context.loop_state.can_move_message =
                Some("The explosion awakens you!".to_owned());
        }
        self.monsters.trap_result(monster, killed)
    }

    /// Rolling boulder trap `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_rolling_boulder_trap(), for a monster
    pub(crate) fn boulder_rolls_at_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
    ) -> TrapResult {
        if self.monster_in_air(self.monsters.get(monster)) {
            return TrapResult::Finished;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let in_sight = self.display.vision.can_see_location(x, y) && self.can_spot_monster(monster);
        self.update_location(x, y);
        if in_sight {
            let click = if self.hero.deaf() { "" } else { "Click!  " };
            let name = self.monster_name_upper(monster);
            let what = if self.level.traps[trap].seen {
                "a rolling boulder trap"
            } else {
                "something"
            };
            self.print_monster_message(Some(monster), &format!("{click}{name} triggers {what}."));
        }
        let launch = if in_sight {
            Launch::Plain
        } else {
            Launch::Unseen
        };
        let mut killed = false;
        let at = self.level.traps[trap].position;
        if self.launch_boulder(trap, launch) {
            // The boulder may have set off other traps.
            if in_sight && let Some(trap) = self.level.trap_at(at) {
                self.level.traps[trap].seen = true;
            }
            killed = self.monsters.get(monster).is_dead();
        }
        self.monsters.trap_result(monster, killed)
    }

    /// Fire trap `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_fire_trap(), for a monster
    pub(crate) fn fire_trap_burns_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
    ) -> TrapResult {
        let at = self.level.traps[trap].position;
        let in_sight = self.can_see_monster(monster);
        let sees = self.display.vision.can_see_location(at.x, at.y);
        let first = self.rng.dice(2, 4);
        let m = self.monsters.get(monster);
        let (x, y, species, most) = (m.position.x, m.position.y, m.species, m.max_hit_points);
        let mut killed = false;
        let surface = self.surface(x, y);
        if in_sight {
            let name = self.monster_name(monster);
            self.print_monster_message(
                Some(monster),
                &format!("A {TOWER_OF_FLAME} erupts from the {surface} under {name}!"),
            );
        } else if sees {
            // Evidently the monster is invisible.
            self.interface.set_message_location(x, y);
            self.you_see(&format!("a {TOWER_OF_FLAME} erupt from the {surface}!"));
        }
        if self.resists_fire(Creature::Monster(monster)) {
            if in_sight {
                self.shield_effect(x, y);
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} is uninjured."));
            }
        } else {
            // Paper burns very fast, assume straw is tightly packed and burns
            // a bit slower.
            let (burns, immolates) = match species {
                PM_PAPER_GOLEM => (most, true),
                PM_STRAW_GOLEM => (most / 2, false),
                PM_WOOD_GOLEM => (most / 4, false),
                PM_LEATHER_GOLEM => (most / 8, false),
                _ => (0, false),
            };
            let damage = first.max(burns);
            if self.missile_hits_monster(0, monster, None, damage, immolates) {
                killed = true;
            } else {
                let loss = self.rng.below(damage + 1);
                let m = self.monsters.get_mut(monster);
                m.max_hit_points -= loss;
                m.hit_points = m.hit_points.min(m.max_hit_points);
            }
        }
        if self.burn_armor(Creature::Monster(monster)) || self.rng.below(3) != 0 {
            let more = self.destroy_monster_items(monster, AD_FIRE, first);
            let goods = self.monsters.get(monster).inventory;
            self.ignite_items(goods);
            if !self.monsters.get(monster).is_dead() {
                self.monsters.get_mut(monster).hit_points -= more;
                if self.monsters.get(monster).is_dead() {
                    self.monster_killed(monster, Some(""), i32::from(AD_FIRE.0));
                    killed = true;
                }
            }
        }
        if self.burn_floor_objects(at, sees, false)
            && !sees
            && self.hero.distance_to(at.x, at.y) <= 3 * 3
        {
            self.you("smell smoke.");
        }
        if self.level.is_ice(at.x, at.y) {
            self.melt_ice(at, None);
        }
        killed |= self.monsters.get(monster).is_dead();
        if sees && let Some(trap) = self.level.trap_at(at) {
            self.see_trap(trap);
        }
        self.monsters.trap_result(monster, killed)
    }
}

impl Hero {
    /// The depth that a level teleporter leads to.
    /// C: teleport.c:random_teleport_level()
    pub(crate) fn random_teleport_level(
        &self,
        topology: &DungeonTopology,
        rng: &mut GameRng,
    ) -> i32 {
        let here = self.level;
        let current = topology.depth(here);
        if rng.below(5) == 0 || topology.is_named(here, "knox") || topology.in_endgame(here) {
            return current;
        }
        // What I really want to do is as follows: in the quest, stay in it, and
        // above its locate level until that has been reached; elsewhere, can't
        // reach the Sanctum if the invocation hasn't been performed.
        let start = topology
            .dungeon(here)
            .depth_start
            .expect("init_dungeons() and restore give every dungeon its depth");
        let in_quest = topology.in_quest(here);
        let minimum = if in_quest { start } else { 1 };
        let maximum = i32::from(topology.fall_limit(self, here)) + (start - 1);
        // Range is 1 to current+3, current not counting.
        let mut depth = rng.below(current + 3 - minimum) + minimum;
        if depth >= current {
            depth += 1;
        }
        if depth > maximum {
            depth = maximum;
            // Teleport up if already on bottom.
            if topology.is_bottom_level(here) {
                depth -= rng.roll(3);
            }
        }
        if depth < minimum {
            depth = minimum;
            if depth == current {
                depth = (depth + rng.roll(3)).min(maximum);
            }
        }
        depth
    }
}

impl MonsterStore {
    pub(crate) fn trap_result(&self, monster: MonsterId, killed: bool) -> TrapResult {
        if killed {
            TrapResult::Killed
        } else if self.get(monster).trapped {
            TrapResult::Caught
        } else {
            TrapResult::Finished
        }
    }
}

impl Level {
    /// Whether trap `trap` is the hero's: "your" or "a".
    /// C: a_your[]
    fn whose_trap(&self, trap: usize) -> &'static str {
        if self.traps[trap].made_by_hero {
            "your"
        } else {
            "a"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::LevelAddress;
    use crate::dungeon::trap::Trap;
    use nethack_data::support::coord::Coord;

    /// C's trapnote() in trap.c, with the article just_an() in objnam.c
    /// gives a note's single letter ("an F note", "a G sharp").
    #[test]
    fn squeaky_boards_play_their_note() {
        for (note, expected) in [
            (0, "a C note"),
            (1, "a D flat"),
            (3, "an E flat"),
            (4, "an E note"),
            (5, "an F note"),
            (6, "an F sharp"),
            (8, "a G sharp"),
            (9, "an A note"),
            (10, "a B flat"),
            (11, "a B note"),
        ] {
            let trap = Trap {
                position: Coord { x: 1, y: 1 },
                destination: LevelAddress {
                    dungeon: -1,
                    level: -1,
                },
                launch: Coord { x: -1, y: -1 },
                kind: SQKY_BOARD as u8,
                seen: false,
                once: false,
                made_by_hero: false,
                launch_info: [note, 0, 0, 0],
            };
            assert_eq!(squeak(&trap), expected);
        }
    }
}

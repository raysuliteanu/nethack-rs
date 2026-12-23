// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from makemon.c, hacklib.c, questpgr.c,
// steed.c, steal.c, priest.c, worn.c, do_wear.c, sp_lev.c, teleport.c, mon.c,
// muse.c, invent.c and light.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// Copyright 1991, M. Stephenson
// Copyright (c) Kevin Hugo, 1998-1999.
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (C) 1990 by Ken Arromdee
// Copyright (c) Dean Luick, 1994
// NetHack may be freely redistributed.  See license for details.

//! Monster creation (`makemon.c`): choosing monster types for the level, and
//! making monsters with their inventory.
//!
//! C: makemon.c

use crate::game::{Game, MonsterId};
use crate::tables::MonsterType;
use crate::tables::ids::*;

mod making;
pub(crate) mod species_choice;
mod starting_inventory;

/// C: A_NEUTRAL
const A_NEUTRAL: i8 = 0;
/// Alignment masks.
/// C: AM_LAWFUL, AM_NEUTRAL, AM_CHAOTIC
const AM_LAWFUL: i32 = 4;
const AM_NEUTRAL: i32 = 2;
const AM_CHAOTIC: i32 = 1;

/// C: hacklib.c:sgn()
fn sign(n: i32) -> i32 {
    n.signum()
}

/// How many of a monster type can be born, by default.
/// C: MAXMONNO
pub(super) const MAXMONNO: i32 = 120;
/// C: A_LAWFUL
const A_LAWFUL: i32 = 1;
/// What a mimic looks like.
/// C: M_AP_NOTHING
pub(crate) const APPEARANCE_NOTHING: u8 = 0;
/// C: M_AP_FURNITURE
pub(crate) const APPEARANCE_FURNITURE: u8 = 1;
/// C: M_AP_OBJECT
pub(crate) const APPEARANCE_OBJECT: u8 = 2;
/// C: M_AP_MONSTER
pub(crate) const APPEARANCE_MONSTER: u8 = 3;
/// Added to a kind when the hero has seen the mimicked object up close.
/// C: M_AP_F_DKNOWN
pub(crate) const APPEARANCE_SEEN_CLOSE: u8 = 8;

/// A golem type's fixed hit points.
/// C: makemon.c:golemhp()
pub(crate) fn golem_hit_points(type_: i16) -> i32 {
    match type_ {
        PM_STRAW_GOLEM | PM_PAPER_GOLEM => 20,
        PM_ROPE_GOLEM => 30,
        PM_LEATHER_GOLEM | PM_FLESH_GOLEM => 40,
        PM_GOLD_GOLEM => 60,
        PM_WOOD_GOLEM => 50,
        PM_CLAY_GOLEM => 70,
        PM_STONE_GOLEM => 100,
        PM_GLASS_GOLEM => 80,
        PM_IRON_GOLEM => 120,
        _ => 0,
    }
}

/// How many of monster type `species` can be born.
/// C: makemon.c:mbirth_limit()
pub(super) fn birth_limit(species: i16) -> i32 {
    match species {
        PM_NAZGUL => 9,
        PM_ERINYS => 3,
        _ => MAXMONNO,
    }
}

impl Game {
    fn monster(&self, id: crate::game::MonsterId) -> &crate::monster::Monster {
        self.monsters.get(id)
    }

    fn monster_mut(&mut self, id: crate::game::MonsterId) -> &mut crate::monster::Monster {
        self.monsters.get_mut(id)
    }

    pub(crate) fn monster_type_of(&self, id: crate::game::MonsterId) -> MonsterType {
        self.monster_types[self.monster(id).species as usize]
    }

    /// Counts a birth of monster type `species` (with `tally`) and makes it
    /// extinct when it reaches its limit or is unique; true if one may be
    /// made.
    /// C: makemon.c:propagate()
    pub(crate) fn propagate(&mut self, species: i16, tally: bool, ghostly: bool) -> bool {
        let limit = birth_limit(species);
        let i = species as usize;
        let gone = u16::from(self.monster_vitals[i].flags) & G_GONE != 0;
        let result = i32::from(self.monster_vitals[i].born) < limit && !gone;
        let generation_flags = self.monster_types[i].generation_flags;
        if generation_flags & G_UNIQ != 0 && species != PM_HIGH_CLERIC {
            self.monster_vitals[i].flags |= G_EXTINCT as u8;
        }
        if self.monster_vitals[i].born < 255 && tally && (!ghostly || result) {
            self.monster_vitals[i].born += 1;
        }
        if i32::from(self.monster_vitals[i].born) >= limit
            && generation_flags & G_NOGEN == 0
            && u16::from(self.monster_vitals[i].flags) & G_EXTINCT == 0
        {
            self.monster_vitals[i].flags |= G_EXTINCT as u8;
        }
        result
    }

    /// Sets a new monster's level and hit points for type `species`.
    /// C: makemon.c:newmonhp()
    pub(super) fn new_monster_hit_points(&mut self, monster: crate::game::MonsterId, species: i16) {
        let monster_type = self.monster_types[species as usize];
        let level = self.adjusted_level(&monster_type);
        let mut base_hit_points = 0;
        let mut level = level;
        let mut hit_points;
        if monster_type.is_golem() {
            hit_points = golem_hit_points(species);
        } else if monster_type.is_rider() {
            base_hit_points = 10;
            hit_points = self.rng.dice(base_hit_points, 8);
        } else if monster_type.level > 49 {
            hit_points = 2 * (i32::from(monster_type.level) - 6);
            level = hit_points / 4;
        } else if monster_type.symbol == S_DRAGON && species >= PM_GRAY_DRAGON {
            base_hit_points = level;
            hit_points = if self.topology.in_endgame(self.hero.level) {
                8 * base_hit_points
            } else {
                4 * base_hit_points + self.rng.dice(base_hit_points, 4)
            };
        } else if level == 0 {
            base_hit_points = 1;
            hit_points = self.rng.roll(4);
        } else {
            base_hit_points = level;
            hit_points = self.rng.dice(base_hit_points, 8);
            if self.is_home_elemental(&monster_type) {
                hit_points *= 3;
            }
        }
        let m = self.monster_mut(monster);
        m.level = level as u8;
        m.hit_points = hit_points;
        m.max_hit_points = hit_points;
        if m.max_hit_points == base_hit_points {
            m.max_hit_points += 1;
            m.hit_points = m.max_hit_points;
        }
    }

    /// C macro: makemon.c:quest_mon_represents_role()
    fn quest_monster_represents_role(&self, monster_type: &MonsterType, role_species: i16) -> bool {
        monster_type.symbol == S_HUMAN
            && self.role.species == role_species
            && (monster_type.sound == MS_LEADER || monster_type.sound == MS_NEMESIS)
    }

    /// The quest artifact (0) or the role's leader, nemesis or guardian
    /// monster type (`MS_*`).
    /// C: questpgr.c:quest_info()
    pub(crate) fn quest_info(&self, kind: u8) -> i16 {
        match kind {
            0 => self.role.quest_artifact,
            MS_LEADER => self.role.leader_species,
            MS_NEMESIS => self.role.nemesis_species,
            MS_GUARDIAN => self.role.guard_species,
            _ => 0,
        }
    }

    /// Whether monster type `monster_type` would be peaceful toward the hero.
    /// C: makemon.c:peace_minded()
    pub(super) fn peace_minded(&mut self, monster_type: &MonsterType) -> bool {
        let alignment = i32::from(monster_type.alignment);
        let hero_alignment = i32::from(self.hero.alignment.kind);
        if monster_type.always_peaceful() {
            return true;
        }
        if monster_type.always_hostile() {
            return false;
        }
        if monster_type.sound == MS_LEADER || monster_type.sound == MS_GUARDIAN {
            return true;
        }
        if monster_type.sound == MS_NEMESIS {
            return false;
        }
        if monster_type.index == i32::from(PM_ERINYS) {
            return self.hero.alignment.abuse == 0;
        }
        if monster_type.race_peaceful(self.race.love_mask) {
            return true;
        }
        if monster_type.race_hostile(self.race.hate_mask) {
            return false;
        }
        if sign(alignment) != sign(hero_alignment) {
            return false;
        }
        if alignment < i32::from(A_NEUTRAL) && self.hero.special_items.amulet {
            return false;
        }
        if monster_type.is_minion() {
            return self.hero.alignment.record >= 0;
        }
        let record = self.hero.alignment.record.max(-15);
        self.rng.below(16 + record) != 0 && self.rng.below(2 + alignment.abs()) != 0
    }

    /// Sets how killing monster `monster` changes the hero's alignment record.
    /// C: makemon.c:set_malign()
    pub(crate) fn set_malign(&mut self, monster: crate::game::MonsterId) {
        let m = self.monster(monster);
        let monster_type = self.monster_types[m.species as usize];
        let mut alignment = i32::from(monster_type.alignment);
        if m.is_priest || m.is_minion {
            // Some monsters have individual alignments.
            let extra = m.extensions.as_ref();
            if m.is_priest
                && let Some(priest_info) = extra.and_then(|x| x.priest)
            {
                alignment = i32::from(priest_info.shrine_alignment);
            } else if m.is_minion
                && let Some(minion_info) = extra.and_then(|x| x.minion)
            {
                alignment = i32::from(minion_info.alignment);
            }
            // Unless the alignment is none, -5, 0 or 5.
            if alignment != i32::from(crate::object::artifact::A_NONE) {
                alignment *= 5;
            }
        }
        let coaligned = sign(alignment) == sign(i32::from(self.hero.alignment.kind));
        let peaceful = m.peaceful;
        let alignment_strength = alignment.abs();
        let malign = if monster_type.sound == MS_LEADER {
            -20
        } else if alignment == i32::from(crate::object::artifact::A_NONE) {
            if peaceful { 0 } else { 20 }
        } else if monster_type.always_peaceful() {
            if peaceful {
                -3 * alignment_strength.max(5)
            } else {
                3 * alignment_strength.max(5)
            }
        } else if monster_type.always_hostile() {
            if coaligned {
                0
            } else {
                alignment_strength.max(5)
            }
        } else if coaligned {
            if peaceful {
                -3 * alignment_strength.max(3)
            } else {
                alignment_strength.max(3)
            }
        } else {
            alignment_strength
        };
        self.monster_mut(monster).alignment = malign as i8;
    }

    /// Puts monster `monster` at (`x`, `y`) on the map.
    ///
    /// C reports a bad position or an occupied one with impossible().
    /// C: steed.c:place_monster()
    pub(crate) fn place_monster(&mut self, monster: crate::game::MonsterId, x: i16, y: i16) {
        let m = self.monster_mut(monster);
        m.x = x;
        m.y = y;
        m.state = crate::monster::MON_FLOOR;
        self.level.monster_at[x as usize * crate::dungeon::level::ROWNO + y as usize] =
            Some(monster);
    }

    /// Gives free object `object` to monster `monster`; true if it merged into a
    /// stack (and `object` is gone).
    /// C: steal.c:mpickobj()
    pub(crate) fn monster_pick_up(
        &mut self,
        monster: crate::game::MonsterId,
        object: crate::game::ObjectId,
    ) -> bool {
        // The throwing code shouldn't continue to track and place it.
        if self.loop_state.thrown_object == Some(object) {
            self.loop_state.thrown_object = None;
        }
        // An unpaid item can be on the floor; if a monster picks it up, take
        // it off the shop bill.
        let o = self.objects.get(object);
        if (o.unpaid || self.count_unpaid(o.contents) != 0)
            && let Some(shopkeeper) = self.owner_of(object, o.x, o.y)
        {
            self.take_off_bill(object, shopkeeper);
        }
        // Don't want hidden light source inside the monster.
        let snuffs =
            self.objects.get(object).lit && self.monster_type_of(monster).has_attack_type(AT_ENGL);
        if snuffs && self.is_engulfing_hero(monster) && !self.blind() {
            let name = self.the_object_with_verb(object, Some("go"));
            self.print_message(&format!("{name} out."));
        }
        // For a hero-owned object on a shop's floor, the monster is taking
        // possession, and if it's eventually dropped in a shop, the shopkeeper
        // will claim it.
        self.objects.get_mut(object).no_charge = false;
        // Some object handling is only done if the monster isn't a pet.
        if self.monster(monster).tameness == 0 {
            // If the monster is unseen, some info the hero knows about this
            // object becomes lost.
            if !self.can_see_monster(monster) && self.hero.stuck_to != Some(monster) {
                self.unknow_object(object);
            }
            let o = self.objects.get_mut(object);
            const LOST_THROWN: u8 = 1;
            const LOST_DROPPED: u8 = 2;
            const LOST_STOLEN: u8 = 3;
            if o.how_lost == LOST_THROWN {
                o.how_lost = LOST_STOLEN;
            } else if o.how_lost == LOST_DROPPED {
                o.how_lost = 0;
            }
        }
        self.carry_object_effects(object);
        let merged = self.add_to_monster_inventory(monster, object);
        // This waits until the object is in the monster's inventory.
        if snuffs {
            let m = self.monster(monster);
            let (x, y) = (m.x, m.y);
            self.snuff_light_source(x, y);
        }
        merged
    }

    /// Gives monster `monster` a new object of type `object_type`, suited to it; the
    /// object, unless it merged into one it had.
    /// C: makemon.c:mongets()
    pub(crate) fn give_monster_object(
        &mut self,
        monster: crate::game::MonsterId,
        object_type: i16,
    ) -> Option<crate::game::ObjectId> {
        if object_type == 0 {
            return None;
        }
        let object = self.make_object(object_type, true, false);
        let monster_type = self.monster_type_of(monster);
        let lawful_minion =
            monster_type.is_minion() && self.monster_alignment_type(monster) == A_LAWFUL as i8;
        if monster_type.symbol == S_DEMON {
            if self.objects.get(object).blessed {
                self.curse(object);
            }
        } else if lawful_minion {
            let o = self.objects.get_mut(object);
            o.cursed = false;
            if o.special < 0 {
                o.special = 0;
            }
            o.erosion_proof = true;
            o.erosion = 0;
            o.corrosion = 0;
        } else if monster_type.is_player_monster() && self.is_sword(object) {
            let special = 3 + self.rng.below(4);
            self.objects.get_mut(object).special = special as i8;
        }
        let o = self.objects.get_mut(object);
        match o.kind {
            CANDELABRUM_OF_INVOCATION => {
                o.special = 0;
                o.age = 0;
                o.lit = false;
                o.blessed = false;
                o.cursed = false;
            }
            BELL_OF_OPENING => {
                o.blessed = false;
                o.cursed = false;
            }
            SPE_BOOK_OF_THE_DEAD => {
                o.blessed = false;
                o.cursed = true;
            }
            _ => {}
        }
        if monster_type.is_prince() {
            if o.class == WEAPON_CLASS && o.special < 1 {
                o.special = 1;
            } else if o.class == ARMOR_CLASS && o.special < 0 {
                o.special = 0;
            }
        }
        if self.monster_pick_up(monster, object) {
            None
        } else {
            Some(object)
        }
    }

    /// A monster's alignment, its minion alignment if it is one.
    /// C: priest.c:mon_aligntyp()
    pub(crate) fn monster_alignment_type(&self, monster: crate::game::MonsterId) -> i8 {
        let m = self.monster(monster);
        let extra = m.extensions.as_ref();
        let alignment = if m.is_priest {
            extra
                .and_then(|x| x.priest)
                .expect("a priest has EPRI")
                .shrine_alignment
        } else if m.is_minion {
            extra
                .and_then(|x| x.minion)
                .expect("a minion has EMIN")
                .alignment
        } else {
            self.monster_types[m.species as usize].alignment
        };
        if alignment == crate::object::artifact::A_NONE {
            crate::object::artifact::A_NONE
        } else {
            alignment.signum()
        }
    }

    /// Gives monster `monster` a stack of `object_type` to throw, 3 to `old_quantity` + 2.
    /// C: makemon.c:m_initthrow()
    fn give_monster_missiles(
        &mut self,
        monster: crate::game::MonsterId,
        object_type: i16,
        old_quantity: i32,
    ) {
        let object = self.make_object(object_type, true, false);
        let quantity = i64::from(self.rng.range(old_quantity, 3));
        self.objects.get_mut(object).quantity = quantity;
        self.objects.get_mut(object).weight = self.weight(object) as u32;
        if object_type == ORCISH_ARROW {
            self.objects.get_mut(object).trapped = true;
        }
        self.monster_pick_up(monster, object);
    }

    /// Gives monster `monster` `amount` gold.
    /// C: makemon.c:mkmonmoney()
    pub(crate) fn give_monster_gold(&mut self, monster: crate::game::MonsterId, amount: i64) {
        if amount > 0 {
            let gold = self.make_object(GOLD_PIECE, false, false);
            self.objects.get_mut(gold).quantity = amount;
            self.objects.get_mut(gold).weight = self.weight(gold) as u32;
            self.add_to_monster_inventory(monster, gold);
        }
    }

    /// The first object of monster `monster` worn in slot `flag` (`W_*`).
    /// C: worn.c:which_armor()
    pub fn which_armor(
        &self,
        monster: crate::game::MonsterId,
        flag: i64,
    ) -> Option<crate::game::ObjectId> {
        self.objects
            .object_chain(self.monster(monster).inventory)
            .into_iter()
            .find(|&o| self.objects.get(o).worn_mask & flag != 0)
    }

    /// C: do_wear.c:hard_helmet()
    pub(crate) fn hard_helmet(&self, object: Option<crate::game::ObjectId>) -> bool {
        let Some(object) = object else { return false };
        let o = self.objects.get(object);
        let class = &self.object_types.types[o.kind as usize];
        let is_helmet = o.class == ARMOR_CLASS && class.subtype == ARM_HELM;
        is_helmet && ((IRON..=MITHRIL).contains(&class.material) || self.is_crackable(object))
    }

    /// A minion of `alignment` roaming the level, as the Astral Plane's and
    /// Sanctum's priests and angels are.
    /// C: priest.c:mk_roamer()
    pub(crate) fn make_roamer(
        &mut self,
        monster_type: Option<i16>,
        alignment: i8,
        x: i16,
        y: i16,
        peaceful: bool,
    ) -> Option<crate::game::MonsterId> {
        use crate::tables::ids::{MM_ADJACENTOK, MM_EMIN, MM_NOMSG};
        let coaligned = self.hero.alignment.kind == alignment;
        if let Some(m) = self.monster_at_position(x, y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let roamer = self.make_monster(monster_type, x, y, MM_ADJACENTOK | MM_EMIN | MM_NOMSG)?;
        let m = self.monsters.get_mut(roamer);
        let minion_info = m
            .extensions
            .as_mut()
            .and_then(|x| x.minion.as_mut())
            .expect("MM_EMIN made EMIN");
        minion_info.alignment = alignment;
        minion_info.renegade = coaligned && !peaceful;
        m.is_priest = false;
        m.is_minion = true;
        m.monster_learns_traps(crate::tables::ids::ALL_TRAPS);
        m.peaceful = peaceful;
        m.sleeping = false;
        // Peaceful may have changed.
        self.set_malign(roamer);
        Some(roamer)
    }

    /// A random alignment other than `alignment`.
    /// C: sp_lev.c:noncoalignment()
    pub(crate) fn non_coaligned(&mut self, alignment: i8) -> i8 {
        let k = self.rng.below(2) != 0;
        if alignment == 0 {
            if k { -1 } else { 1 }
        } else if k {
            -alignment
        } else {
            0
        }
    }

    /// Whether monster `monster` cannot teleport on this level.
    /// C: teleport.c:noteleport_level()
    /// C: teleport.c:m_blocks_teleporting()
    /// C: mon.c:get_iter_mons()
    pub(crate) fn no_teleport_level(&self, monster: crate::game::MonsterId) -> bool {
        self.no_teleport_level_for(&self.monster_type_of(monster))
    }

    /// Whether a creature of type `monster_type` cannot teleport on this
    /// level.
    /// C: teleport.c:noteleport_level()
    pub(crate) fn no_teleport_level_for(&self, monster_type: &MonsterType) -> bool {
        // The demon court in Gehennom keeps others from teleporting.
        if self.hero_in_gehennom()
            && !(monster_type.is_demon_lord() || monster_type.is_demon_prince())
        {
            let blocked = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .any(|id| {
                    let m = self.monsters.get(id);
                    // C DEADMONSTER() and mon_offmap()
                    let on_floor = m.hit_points >= 1 && m.state == 0;
                    on_floor
                        && (self.monster_types[m.species as usize].is_demon_lord()
                            || self.monster_types[m.species as usize].is_demon_prince())
                });
            if blocked {
                return true;
            }
        }
        (self.level.no_teleport && !monster_type.is_covetous())
            || self.level.stasis_until >= self.moves
    }

    /// The shared refusal of the three functions that choose an item for a
    /// monster.
    fn monster_uses_items(&self, monster_type: &MonsterType) -> bool {
        !(monster_type.is_animal()
            || monster_type.has_attack_type(AT_EXPL)
            || monster_type.mindless()
            || monster_type.symbol == S_GHOST
            || monster_type.symbol == S_KOP)
    }

    /// A random defensive item for monster `monster`, or 0.
    /// C: muse.c:rnd_defensive_item()
    pub(super) fn random_defensive_item(&mut self, monster: crate::game::MonsterId) -> i16 {
        let monster_type = self.monster_type_of(monster);
        let difficulty = i32::from(self.monster_types[monster_type.index as usize].difficulty);
        if !self.monster_uses_items(&monster_type) {
            return 0;
        }
        let mut tries = 0;
        loop {
            let roll = self.rng.below(
                8 + i32::from(difficulty > 3)
                    + i32::from(difficulty > 6)
                    + i32::from(difficulty > 8),
            );
            match roll {
                6 | 9 => {
                    if self.no_teleport_level(monster) && {
                        tries += 1;
                        tries < 2
                    } {
                        continue;
                    }
                    if self.rng.below(3) == 0 {
                        return WAN_TELEPORTATION;
                    }
                    return SCR_TELEPORTATION;
                }
                0 | 1 => return SCR_TELEPORTATION,
                8 | 10 => {
                    if self.rng.below(3) == 0 {
                        return WAN_CREATE_MONSTER;
                    }
                    return SCR_CREATE_MONSTER;
                }
                2 => return SCR_CREATE_MONSTER,
                3 => return POT_HEALING,
                4 => return POT_EXTRA_HEALING,
                5 => {
                    return if monster_type.index != i32::from(PM_PESTILENCE) {
                        POT_FULL_HEALING
                    } else {
                        POT_SICKNESS
                    };
                }
                7 => {
                    if self.topology.in_sokoban(self.hero.level) && self.rng.below(4) != 0 {
                        continue;
                    }
                    let m = self.monster(monster);
                    if monster_type.is_floater() || m.is_shopkeeper || m.is_guard || m.is_priest {
                        return 0;
                    }
                    return WAN_DIGGING;
                }
                _ => return 0,
            }
        }
    }

    /// A random offensive item for monster `monster`, or 0.
    /// C: muse.c:rnd_offensive_item()
    pub(super) fn random_offensive_item(&mut self, monster: crate::game::MonsterId) -> i16 {
        let monster_type = self.monster_type_of(monster);
        let difficulty = i32::from(self.monster_types[monster_type.index as usize].difficulty);
        if !self.monster_uses_items(&monster_type) {
            return 0;
        }
        if difficulty > 7 && self.rng.below(35) == 0 {
            return WAN_DEATH;
        }
        match self
            .rng
            .below(9 - i32::from(difficulty < 4) + 4 * i32::from(difficulty > 6))
        {
            0 => {
                let helmet = self.which_armor(monster, W_ARMH);
                if self.hard_helmet(helmet)
                    || monster_type.amorphous()
                    || monster_type.passes_walls()
                    || monster_type.noncorporeal()
                    || monster_type.unsolid()
                {
                    SCR_EARTH
                } else {
                    WAN_STRIKING
                }
            }
            1 => WAN_STRIKING,
            2 => POT_ACID,
            3 => POT_CONFUSION,
            4 => POT_BLINDNESS,
            5 => POT_SLEEPING,
            6 => POT_PARALYSIS,
            7 | 8 => WAN_MAGIC_MISSILE,
            9 => WAN_SLEEP,
            10 => WAN_FIRE,
            11 => WAN_COLD,
            12 => WAN_LIGHTNING,
            _ => 0,
        }
    }

    /// A random miscellaneous item for monster `monster`, or 0.
    /// C: muse.c:rnd_misc_item()
    pub(super) fn random_misc_item(&mut self, monster: crate::game::MonsterId) -> i16 {
        let monster_type = self.monster_type_of(monster);
        let difficulty = i32::from(self.monster_types[monster_type.index as usize].difficulty);
        if !self.monster_uses_items(&monster_type) {
            return 0;
        }
        if difficulty < 6 && self.rng.below(30) == 0 {
            return if self.rng.below(6) != 0 {
                POT_POLYMORPH
            } else {
                WAN_POLYMORPH
            };
        }
        let m = self.monster(monster);
        let vampshifter = matches!(
            m.shapeshifter_species,
            PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER
        );
        let (is_guard, peaceful) = (m.is_guard, m.peaceful);
        if self.rng.below(40) == 0 && !monster_type.nonliving() && !vampshifter {
            return AMULET_OF_LIFE_SAVING;
        }
        let see_invisible = self.has_property(SEE_INVIS);
        match self.rng.below(3) {
            0 => {
                if is_guard {
                    return 0;
                }
                if self.rng.below(6) != 0 {
                    POT_SPEED
                } else {
                    WAN_SPEED_MONSTER
                }
            }
            1 => {
                if peaceful && !see_invisible {
                    return 0;
                }
                if self.rng.below(6) != 0 {
                    POT_INVISIBILITY
                } else {
                    WAN_MAKE_INVISIBLE
                }
            }
            2 => POT_GAIN_LEVEL,
            _ => 0,
        }
    }
}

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

impl Game {
    /// Whether monster `monster` can wear a saddle.
    /// C: steed.c:can_saddle()
    pub fn can_saddle(&self, monster: MonsterId) -> bool {
        let monster_type = self.monster_type_of(monster);
        STEEDS.contains(&monster_type.symbol)
            && monster_type.size >= MZ_MEDIUM
            && (!monster_type.humanoid() || monster_type.symbol == S_CENTAUR)
            && !monster_type.amorphous()
            && !monster_type.noncorporeal()
            && !monster_type.is_whirly()
            && !monster_type.unsolid()
    }

    /// Puts `saddle`, or a new, fully identified one, on monster `monster`, if
    /// it can wear one and has none.
    /// C: steed.c:put_saddle_on_mon()
    pub fn put_saddle_on_monster(
        &mut self,
        saddle: Option<crate::game::ObjectId>,
        monster: MonsterId,
    ) {
        if !self.can_saddle(monster) || self.which_armor(monster, W_SADDLE).is_some() {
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
        assert!(!self.monster_pick_up(monster, saddle), "merged saddle?");
        let m_id = self.monster(monster).id;
        self.monster_mut(monster).worn_mask |= W_SADDLE;
        let o = self.objects.get_mut(saddle);
        o.worn_mask = W_SADDLE;
        o.corpse_species = m_id as i32; // C `leashmon`
        self.update_monster_extrinsics(monster, saddle, true, false);
    }

    /// The hero knows all about `object` itself.
    /// C: invent.c:set_cknown_lknown()
    pub(crate) fn mark_as_identified(&mut self, object: crate::game::ObjectId) {
        let o = self.objects.get_mut(object);
        o.description_known = true;
        o.known = true;
        o.buc_known = true;
        o.erosion_proof_known = true;
        if (LARGE_BOX..=BAG_OF_TRICKS).contains(&o.kind) || o.kind == STATUE {
            o.contents_known = true;
            o.lock_known = true;
        } else if o.kind == TIN {
            o.contents_known = true;
        }
    }

    /// The hero learns everything about object `object`.
    /// C: invent.c:fully_identify_obj()
    pub(crate) fn fully_identify_object(&mut self, object: crate::game::ObjectId) {
        let object_type = self.objects.get(object).kind;
        self.make_known(object_type);
        let o = self.objects.get(object);
        let artifact = i16::from(o.artifact);
        if artifact != 0 {
            self.discover_artifact(artifact);
        }
        let o = self.objects.get(object);
        let egg =
            (o.kind == EGG && o.corpse_species != i32::from(NON_PM)).then_some(o.corpse_species);
        self.observe_object(object);
        // A hallucinating hero doesn't see what it looks like.
        let seen = self.objects.get(object).description_known;
        self.mark_as_identified(object);
        self.objects.get_mut(object).description_known = seen;
        if let Some(species) = egg {
            self.learn_egg_type(species);
        }
    }

    /// The light radius of lit candles `object`.
    /// C: light.c:candle_light_range()
    pub(crate) fn candle_light_range(&self, object: crate::game::ObjectId) -> i16 {
        let o = self.objects.get(object);
        if o.kind == CANDELABRUM_OF_INVOCATION {
            if o.special < 4 {
                2
            } else if o.special < 7 {
                3
            } else {
                4
            }
        } else if o.kind == TALLOW_CANDLE || o.kind == WAX_CANDLE {
            let n = o.quantity;
            let mut radius: i16 = 1;
            while i64::from(radius) * i64::from(radius) <= n
                && radius < crate::display::light::MAX_RADIUS
            {
                radius += 1;
            }
            radius
        } else {
            3
        }
    }
}

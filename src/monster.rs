// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from monst.h, mextra.h, shknam.c, makemon.c,
// mon.c and dog.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Monsters: C `struct monst` with every field at its C width, its
//! extensions, and the id-keyed store that holds them
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).
//! C: monst.h
//! C: mextra.h

pub(crate) mod body_parts;
pub(crate) mod creation;
pub(crate) mod death;
mod eating;
pub(crate) mod genocide;
mod growth;
pub(crate) mod items;
mod level_followers;
pub(crate) mod lycanthropy;
mod minions;
pub mod monster_type;
mod mood;
pub(crate) mod movement;
pub(crate) mod names;
pub mod pet;
mod pet_attitude;
mod pet_movement;
mod player_monster;
pub(crate) mod positions;
pub(crate) mod priest;
pub(crate) mod revival;
pub(crate) mod shapechange;
mod slime_cures;
mod sounds;
mod speech;
mod spells;
mod steed;
pub(crate) mod traits;
pub(crate) mod trap_effects;
mod turn;
pub mod vault;
mod weapons;
mod wizard_of_yendor;
pub(crate) mod worm;

use std::collections::HashMap;

use crate::game::{MonsterId, ObjectId};
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterStrategy;
use nethack_data::tables::MonsterType;
use nethack_data::tables::Species;

/// The size of `struct monst` on the 64-bit lanes; the oracle tests record
/// every field's offset for the save codec.
pub const MONST_C_SIZE: usize = 192;

/// The length of a monster's track.
/// C: MTSZ
const MTSZ: usize = 4;

/// Where a monster is.
/// C: MON_FLOOR and the other `MON_*`
#[expect(dead_code, reason = "no bit: C clears the others instead")]
const MON_FLOOR: i64 = 0x00;
pub(crate) const MON_OFFMAP: i64 = 0x01;
pub(crate) const MON_DETACH: i64 = 0x02;
pub(crate) const MON_MIGRATING: i64 = 0x04;
pub(crate) const MON_LIMBO: i64 = 0x08;
const MON_BUBBLEMOVE: i64 = 0x10;
const MON_ENDGAME_FREE: i64 = 0x20;
pub(crate) const MON_ENDGAME_MIGRATING: i64 = 0x40;
/// A vault guard waiting at 0,0 for its corridor to go.
/// C: MON_PARKED
pub const MON_PARKED: i64 = 0x200;
/// The states that keep a monster off the map.
/// C: MON_OFF_MAP_BITS
pub(crate) const MON_OFF_MAP_BITS: i64 = MON_OFFMAP
    | MON_DETACH
    | MON_LIMBO
    | MON_MIGRATING
    | MON_ENDGAME_FREE
    | MON_ENDGAME_MIGRATING
    | MON_BUBBLEMOVE
    | MON_PARKED;
/// The terrain effects still to come, C's `enum pending_terrain_effects`.
/// C: TERRAIN_FALLOUT_MASK
pub const TERRAIN_FALLOUT_MASK: i64 = 0x7000_0000;
/// A monster in liquid that neither flies nor floats.
/// C: nonflyer_vs_liquid
pub const NONFLYER_VS_LIQUID: i64 = 0x1000_0000;
/// A monster in liquid that can drown.
/// C: candrown_vs_liquid
pub const CANDROWN_VS_LIQUID: i64 = 0x2000_0000;

/// A minion's extension.
/// C: struct emin
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MinionInfo {
    /// C: parentmid
    pub owner_id: u32,
    /// C: min_align
    pub alignment: i8,
    pub renegade: bool,
}

/// The size of `struct epri` on the 64-bit lanes. The C layout:
/// parentmid 0, shralign 4, shroom 5, shrpos 6, shrlevel 10,
/// cheapskate_count 16, then four longs from 24 (14..16 and 20..24 are
/// padding).
pub const EPRI_C_SIZE: usize = 56;

/// A temple priest's extension.
/// C: struct epri
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PriestInfo {
    /// C: parentmid
    pub owner_id: u32,
    /// The shrine's alignment.
    /// C: shralign
    pub shrine_alignment: i8,
    /// The shrine's room, as a C `roomno`.
    /// C: shroom
    pub shrine_room: i8,
    /// C: shrpos
    pub shrine_position: Coord,
    /// C: shrlevel
    pub shrine_level: crate::dungeon::LevelAddress,
    pub cheapskate_count: u32,
    pub intone_time: i64,
    pub enter_time: i64,
    pub hostile_time: i64,
    pub peaceful_time: i64,
}

/// The most unpaid items a shopkeeper tracks.
/// C: BILLSZ
pub const BILLSZ: usize = 200;
/// Bo_id 0, useup 4, price 8, bquan 16.
/// C: sizeof(struct bill_x)
pub const BILL_X_C_SIZE: usize = 24;
/// The size of `struct eshk` on the 64-bit lanes. The C layout:
/// parentmid 0, robbed 8, credit 16, debit 24, loan 32,
/// shoptype 40, shoproom 44, unused 45, following 46, surcharge 47,
/// dismiss_kops 48, shk 50, shd 54, shoplevel 58, billct 64, bill 72,
/// bill_p 4872, break_seq 4880, seq_peaceful 4888, visitct 4892, customer
/// 4896, shknam 4928.
pub const ESHK_C_SIZE: usize = 4960;

/// One entry of a shopkeeper's bill.
/// C: struct bill_x
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BillEntry {
    /// C: bo_id
    pub object_id: u32,
    /// C: useup
    pub used_up: bool,
    pub price: i64,
    /// C: bquan
    pub quantity: i64,
}

/// Whether a shopkeeper keeps a bill for the hero.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BillState {
    /// C: a null `bill_p`
    #[default]
    None,
    Active,
    /// The hero came in while the shopkeeper was away.
    /// C: a `bill_p` of -1000
    Away,
}

/// A shopkeeper's extension. C's `bill_p` points at `bill` or is one of two
/// marks; `bill_state` says which.
/// C: struct eshk
#[derive(Clone, Debug, PartialEq)]
pub struct ShopkeeperInfo {
    /// C: parentmid
    pub owner_id: u32,
    pub robbed: i64,
    pub credit: i64,
    pub debit: i64,
    pub loan: i64,
    /// C: shoptype
    pub shop_type: i32,
    /// The shop's room, as a C `roomno`.
    /// C: shoproom
    pub shop_room: i8,
    pub following: bool,
    pub surcharge: bool,
    pub dismiss_kops: bool,
    /// Where the shopkeeper usually stands.
    /// C: shk
    pub usual_position: Coord,
    /// The shop door.
    /// C: shd
    pub door: Coord,
    /// C: shoplevel
    pub shop_level: crate::dungeon::LevelAddress,
    /// C: billct
    pub bill_count: i32,
    pub bill: Box<[BillEntry; BILLSZ]>,
    /// C: bill_p
    pub bill_state: BillState,
    /// C: break_seq
    pub break_turn: i64,
    /// C: seq_peaceful
    pub peaceful_at_break: bool,
    /// C: visitct
    pub visit_count: i32,
    pub customer: String,
    /// C: shknam
    pub name: String,
}

impl Default for ShopkeeperInfo {
    /// All zero.
    /// C: shknam.c:neweshk()
    fn default() -> Self {
        Self {
            owner_id: 0,
            robbed: 0,
            credit: 0,
            debit: 0,
            loan: 0,
            shop_type: 0,
            shop_room: 0,
            following: false,
            surcharge: false,
            dismiss_kops: false,
            usual_position: Coord::default(),
            door: Coord::default(),
            shop_level: crate::dungeon::LevelAddress::default(),
            bill_count: 0,
            bill: Box::new([BillEntry::default(); BILLSZ]),
            bill_state: BillState::None,
            break_turn: 0,
            peaceful_at_break: false,
            visit_count: 0,
            customer: String::new(),
            name: String::new(),
        }
    }
}

/// What a pet remembers.
/// C: struct edog
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PetMemory {
    /// C: parentmid
    pub owner_id: u32,
    /// C: droptime
    pub drop_time: i64,
    /// C: dropdist
    pub drop_distance: u32,
    /// C: apport
    pub training: i32,
    /// C: whistletime
    pub whistle_time: i64,
    /// C: hungrytime
    pub hungry_time: i64,
    /// C: ogoal
    pub previous_goal: Coord,
    pub abuse: i32,
    pub revivals: i32,
    /// C: mhpmax_penalty
    pub max_hit_points_penalty: i32,
    /// C: killed_by_u
    pub killed_by_hero: bool,
}

/// What the remnant of a dead hero (a ghost, or the undead they became) keeps
/// of them.
/// C: struct ebones
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RemnantInfo {
    /// C: parentmid
    pub(crate) owner_id: u32,
    /// An index into `ROLES`.
    pub(crate) role: u8,
    /// An index into `RACES`.
    pub(crate) race: u8,
    /// C: oldalign
    pub(crate) alignment: crate::game::HeroAlignment,
    /// C: deathlevel
    pub(crate) death_level: u8,
    pub(crate) luck: i8,
    /// The role's monster type.
    /// C: mnum
    pub(crate) species: Species,
    pub(crate) female: bool,
    pub(crate) demigod: bool,
    pub(crate) crowned: bool,
}

/// A monster's extensions.
/// C: struct mextra
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterExtensions {
    /// C: mgivenname
    pub given_name: Option<String>,
    /// C: egd
    pub guard: Option<crate::monster::vault::GuardInfo>,
    /// C: emin
    pub minion: Option<MinionInfo>,
    /// C: epri
    pub priest: Option<PriestInfo>,
    /// C: eshk
    pub shopkeeper: Option<ShopkeeperInfo>,
    /// C: edog
    pub pet: Option<PetMemory>,
    /// C: ebones
    pub remnant: Option<RemnantInfo>,
    /// What a mimic poses as (`NON_PM` when unset). An `int` in C, kept at
    /// that width as the save holds it, so not a [`nethack_data::tables::Species`]
    /// nor an `Option` of one; wrapped as one where it is read.
    /// C: mcorpsenm
    pub corpse_species: i32,
}

impl Default for MonsterExtensions {
    /// C: makemon.c:init_mextra()
    fn default() -> Self {
        Self {
            given_name: None,
            guard: None,
            minion: None,
            priest: None,
            shopkeeper: None,
            pet: None,
            remnant: None,
            corpse_species: -1,
        }
    }
}

/// One monster. Each field names the C field it ports. C's `data` pointer
/// is kept as `species`, an index into `Game::monsters`.
/// C: struct monst
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monster {
    /// C: nmon
    pub next: Option<MonsterId>,
    /// The current form, an index into `mons[]`. C keeps a pointer.
    /// C: data
    pub species: Species,
    /// C: m_id
    pub id: u32,
    /// The monster index C saves for `data`.
    /// C: mnum
    pub species_index: Species,
    /// `NON_PM` if none: not an `Option`, as callers order it against `LOW_PM`.
    /// C: cham
    pub shapeshifter_species: Species,
    pub movement: i16,
    /// C: m_lev
    pub level: u8,
    /// C: malign
    pub alignment: i8,
    /// C: mx, my
    pub position: Coord,
    /// Where the monster believes the hero is.
    /// C: mux, muy
    pub believed_hero_position: Coord,
    /// C: mtrack
    pub track: [Coord; MTSZ],
    /// C: mhp
    pub hit_points: i32,
    /// C: mhpmax
    pub max_hit_points: i32,
    /// C: mappearance
    pub appearance: u32,
    /// C: m_ap_type
    pub appearance_type: u8,
    /// C: mtame
    pub tameness: i8,
    /// C: mintrinsics
    pub intrinsics: u16,
    /// C: mextrinsics
    pub extrinsics: u16,
    /// C: seen_resistance
    pub seen_resistances: u64,
    /// C: mspec_used
    pub special_attack_timeout: i32,
    pub female: bool,
    /// C: minvis
    pub invisible: bool,
    /// C: invis_blkd
    pub invisibility_blocked: bool,
    /// C: perminvis
    pub permanently_invisible: bool,
    /// C: mcan
    pub cancelled: bool,
    /// C: mburied
    pub buried: bool,
    /// C: mundetected
    pub undetected: bool,
    /// C: mcansee
    pub can_see: bool,
    /// 2-bit fields.
    /// C: mspeed
    pub speed: u8,
    /// C: permspeed
    pub permanent_speed: u8,
    /// C: mrevived
    pub revived: bool,
    /// C: mcloned
    pub cloned: bool,
    /// C: mavenge
    pub deserves_retaliation: bool,
    /// C: mflee
    pub fleeing: bool,
    /// A 7-bit field.
    /// C: mfleetim
    pub flee_timeout: u8,
    /// C: msleeping
    pub sleeping: bool,
    /// A 7-bit field.
    /// C: mblinded
    pub blinded_timeout: u8,
    /// C: mstun
    pub stunned: bool,
    /// A 7-bit field.
    /// C: mfrozen
    pub frozen_timeout: u8,
    /// C: mcanmove
    pub can_move: bool,
    /// C: mconf
    pub confused: bool,
    /// C: mpeaceful
    pub peaceful: bool,
    /// C: mtrapped
    pub trapped: bool,
    /// C: mleashed
    pub leashed: bool,
    /// C: isshk
    pub is_shopkeeper: bool,
    /// C: isminion
    pub is_minion: bool,
    /// C: isgd
    pub is_guard: bool,
    /// C: ispriest
    pub is_priest: bool,
    /// C: iswiz
    pub is_wizard: bool,
    /// A 5-bit field.
    /// C: wormno
    pub worm_number: u8,
    /// C: mtemplit
    pub temporarily_lit: bool,
    /// C: meverseen
    pub ever_seen: bool,
    /// C: mspotted
    pub spotted: bool,
    /// C: mwandexp
    pub wand_experienced: bool,
    /// C: mgenmklev
    pub made_by_level_generation: bool,
    /// The monster's freeze is a timed sleep; meaningful only while
    /// `frozen_timeout` is non-zero and `can_move` is clear.
    /// C: mtimed_sleep
    pub timed_sleep: bool,
    /// C: mstrategy
    pub strategy: MonsterStrategy,
    /// C: mgoal
    pub goal: Coord,
    /// A `long` in C.
    /// C: mtrapseen
    pub traps_seen: i64,
    /// C: mlstmv
    pub last_move: i64,
    /// C: mstate
    pub state: i64,
    /// C: migflags
    pub migration_flags: i64,
    /// C: mspare1
    pub spare1: i64,
    /// The first object carried.
    /// C: minvent
    pub inventory: Option<ObjectId>,
    /// The wielded weapon.
    /// C: mw
    pub weapon: Option<ObjectId>,
    /// C: misc_worn_check
    pub worn_mask: nethack_data::tables::WornSlots,
    pub weapon_check: i16,
    /// C: meating
    pub eating_timeout: i32,
    /// C: mextra
    pub extensions: Option<Box<MonsterExtensions>>,
}

impl Monster {
    /// The monster's id.
    pub(crate) fn id(&self) -> MonsterId {
        MonsterId(self.id)
    }

    /// C macro: monst.h:DEADMONSTER()
    pub fn is_dead(&self) -> bool {
        self.hit_points < 1
    }
}

/// Every monster of the game, by id; looked up by id, never iterated for
/// game logic. Lists are kept by `next` and the list heads.
#[derive(Clone, Debug, Default)]
pub struct MonsterStore {
    monsters: HashMap<MonsterId, Monster>,
}

impl MonsterStore {
    /// Adds `monster`, which must have an id not in use.
    pub(crate) fn insert(&mut self, monster: Monster) -> MonsterId {
        let id = monster.id();
        let previous = self.monsters.insert(id, monster);
        assert!(previous.is_none(), "monster id {} is already in use", id.0);
        id
    }

    /// Removes and returns the monster `id`.
    pub(crate) fn remove(&mut self, id: MonsterId) -> Monster {
        self.monsters
            .remove(&id)
            .unwrap_or_else(|| panic!("no monster {}", id.0))
    }

    pub fn get(&self, id: MonsterId) -> &Monster {
        self.monsters
            .get(&id)
            .unwrap_or_else(|| panic!("no monster {}", id.0))
    }

    pub(crate) fn get_mut(&mut self, id: MonsterId) -> &mut Monster {
        self.monsters
            .get_mut(&id)
            .unwrap_or_else(|| panic!("no monster {}", id.0))
    }

    pub(crate) fn contains(&self, id: MonsterId) -> bool {
        self.monsters.contains_key(&id)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.monsters.len()
    }

    /// The ids of an `next` chain from `head`, in list order.
    pub fn monster_chain(&self, head: Option<MonsterId>) -> Vec<MonsterId> {
        std::iter::successors(head, |&id| self.get(id).next).collect()
    }
}

impl crate::game::Game {
    /// Removes a monster from the active level and frees it, with its
    /// inventory (but not the special objects that must stay in the game).
    /// C: mon.c:mongone()
    pub(crate) fn remove_monster(&mut self, id: crate::game::MonsterId) {
        // Dead now, which skips some inventory bookkeeping.
        self.monsters.get_mut(id).hit_points = 0;
        if self.monsters.get(id).is_guard && !self.guard_dies(id) {
            return;
        }
        self.unstick_monster(id);
        self.monster_drop_special_objects(id);
        self.discard_monster_inventory(id, false);
        let monster = self.monsters.get(id);
        let (next, species) = (monster.next, monster.species);
        if self.off_level_lists.migrating_monsters == Some(id) {
            self.off_level_lists.migrating_monsters = next;
        }
        if self.off_level_lists.following_pets == Some(id) {
            self.off_level_lists.following_pets = next;
        }
        let kind = self.catalog.monster_types[species.index()];
        self.detach_monster(id, &kind, false);
    }

    /// Takes monster `id` off the map, which C does for every monster
    /// leaving the level; its position stays as it was. It no longer holds
    /// the hero.
    /// C: mon.c:mon_leaving_level()
    fn monster_leaving_level(&mut self, id: crate::game::MonsterId) {
        let monster = self.monsters.get(id);
        let (x, y) = (monster.position.x, monster.position.y);
        // To prevent an infinite relobj-flooreffects-hmon-killed loop.
        self.monsters.get_mut(id).trapped = false;
        self.unstick_monster(id);
        let index = crate::dungeon::level::cell_index(x, y);
        let on_map =
            crate::dungeon::level::is_on_map(x, y) && self.level.monster_at[index] == Some(id);
        // A vault guard might be at (0, 0).
        if self.level.monster_at[0] == Some(id) {
            self.level.monster_at[0] = None;
        }
        if on_map {
            if self.monsters.get(id).worm_number != 0 {
                self.remove_worm(id);
            } else {
                self.level.monster_at[index] = None;
            }
            let monster = self.monsters.get_mut(id);
            monster.undetected = false; // For migration; doesn't matter for death.
            // Unhide mimic in case its shape has been blocking line of sight or
            // it is accompanying the hero to another level.
            if !matches!(
                monster.appearance_kind(),
                crate::monster::creation::APPEARANCE_NOTHING
                    | crate::monster::creation::APPEARANCE_MONSTER
            ) {
                self.reveal_mimic(id);
            }
            // If it is pinned by a boulder, removing it lets boulder drop.
            self.fill_pit(x, y);
            self.update_location(x, y);
        }
        // If it is a remembered target, forget it since it isn't here anymore.
        if self.context.action.polearm.hit_monster == Some(id) {
            self.context.action.polearm.hit_monster = None;
        }
    }

    /// Gets monster `id` ready to leave the level: its inventory is no
    /// longer anyone's free goods. Returns its tail's length, for a long worm.
    /// C: dog.c:mon_leave()
    fn monster_leave(&mut self, id: crate::game::MonsterId) -> u8 {
        let m = self.monsters.get(id);
        let (x, y, worm) = (m.position.x, m.position.y, m.worm_number != 0);
        for object in self.objects.object_chain(m.inventory) {
            if self.objects.get(object).contents.is_some() {
                self.picked_container(object);
            }
            self.objects.get_mut(object).no_charge = false;
        }
        if !worm {
            return 0;
        }
        // The worm number holds the tail's length during migration, so a very
        // long worm gets truncated.
        let segments = self
            .count_worm_segments(id)
            .min(crate::monster::worm::MAX_NUM_WORMS as i32 - 1);
        self.worm_gone(id);
        // Put the head back, if it was on the map.
        if x != 0 {
            self.place_monster(id, x, y);
        }
        segments as u8
    }

    /// Takes monster `id` off the level and its monster list.
    /// C: mon.c:relmon()
    fn release_monster(&mut self, id: crate::game::MonsterId) {
        self.monster_leaving_level(id);
        let next = self.monsters.get(id).next;
        if self.level.monsters == Some(id) {
            self.level.monsters = next;
        } else {
            let previous = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&m| self.monsters.get(m).next == Some(id))
                .expect("relmon: mon not in list");
            self.monsters.get_mut(previous).next = next;
        }
        self.monsters.get_mut(id).next = None;
    }

    /// Takes monster `id` off the level, onto the migrating monsters.
    fn release_monster_to_migrating(&mut self, id: crate::game::MonsterId) {
        self.release_monster(id);
        self.monsters.get_mut(id).next = self.off_level_lists.migrating_monsters;
        self.off_level_lists.migrating_monsters = Some(id);
    }

    /// Sends monster `id` to level `to_level`, to arrive at a place of kind
    /// `arrival_kind` (C `MIGR_*`). C also unleashes a leashed pet and flags
    /// a monster leaving from inside the Wizard's Tower, neither of
    /// which happens while a level is made.
    /// C: dog.c:migrate_to_level()
    pub(crate) fn migrate_to_level(
        &mut self,
        id: crate::game::MonsterId,
        to_level: crate::dungeon::LevelAddress,
        arrival_kind: i16,
    ) {
        self.migrate_to_place(id, to_level, arrival_kind, None);
    }

    /// Sends monster `id` to arrive near `place` on level `to_level`.
    /// C: dog.c:migrate_to_level(), with `cc`
    pub(crate) fn migrate_to_level_near(
        &mut self,
        id: crate::game::MonsterId,
        to_level: crate::dungeon::LevelAddress,
        place: Coord,
    ) {
        self.migrate_to_place(
            id,
            to_level,
            crate::monster::items::MIGR_APPROX_XY,
            Some(place),
        );
    }

    /// C: dog.c:migrate_to_level()
    fn migrate_to_place(
        &mut self,
        id: crate::game::MonsterId,
        to_level: crate::dungeon::LevelAddress,
        arrival_kind: i16,
        place: Option<Coord>,
    ) {
        const MON_MIGRATING: i64 = 0x04;
        let hero_level = self.hero.level;
        let to_level = self.topology.existing_level(to_level);
        let (monster_x, monster_y) = (
            self.monsters.get(id).position.x,
            self.monsters.get(id).position.y,
        );
        if self.monsters.get(id).leashed {
            self.monsters.get_mut(id).tameness -= 1;
            self.unleash_monster(id, true);
        }
        let num_segs = self.monster_leave(id);
        self.monsters.get_mut(id).state &= !TERRAIN_FALLOUT_MASK;
        self.release_monster_to_migrating(id);
        // Up or down; the destination is coded in mtrack[] and mux, muy.
        let mut position_flags =
            i16::from(self.topology.depth(to_level) < self.topology.depth(hero_level));
        if self.in_wizards_tower(Coord {
            x: monster_x,
            y: monster_y,
        }) {
            position_flags |= 2;
        }
        let moves = self.clock.moves;
        let m = self.monsters.get_mut(id);
        m.state |= MON_MIGRATING;
        m.worm_number = num_segs;
        m.last_move = moves;
        m.track[2] = nethack_data::support::coord::Coord {
            x: hero_level.dungeon,
            y: hero_level.level,
        };
        m.track[1] = nethack_data::support::coord::Coord {
            x: place.map_or(monster_x, |p| p.x),
            y: place.map_or(monster_y, |p| p.y),
        };
        m.track[0] = nethack_data::support::coord::Coord {
            x: arrival_kind,
            y: position_flags,
        };
        m.believed_hero_position.x = to_level.dungeon;
        m.believed_hero_position.y = to_level.level;
        // mx == 0 means migrating.
        m.position = Coord { x: 0, y: 0 };
        if self.monster_type_of(id).emits_light() != 0 {
            self.recalculate_vision(0);
        }
    }

    /// Removes the dead monsters (other than vault guards, which C keeps
    /// until they leave) from the level's monster list and frees them.
    /// C: mon.c:dmonsfree()
    pub(crate) fn free_dead_monsters(&mut self) {
        let mut count = 0;
        let mut previous: Option<MonsterId> = None;
        let mut next = self.level.monsters;
        while let Some(id) = next {
            let monster = self.monsters.get(id);
            next = monster.next;
            if monster.is_dead() && !monster.is_guard {
                match previous {
                    None => self.level.monsters = next,
                    Some(previous) => self.monsters.get_mut(previous).next = next,
                }
                self.monsters.remove(id);
                // Upstream bug UB-078 (docs/upstream-bugs.md): squares may
                // still name it. C then uses freed memory; not reproduced,
                // since it is undefined.
                for square in &mut self.level.monster_at {
                    if *square == Some(id) {
                        *square = None;
                    }
                }
                count += 1;
            } else {
                previous = Some(id);
            }
        }
        let pending = self.options.instance_flags.monsters_to_purge;
        if count != pending {
            let place = self.level_description(self.hero.level, true);
            self.impossible(&format!(
                "dmonsfree: {count} removed doesn't match {pending} pending on {place}"
            ));
        }
        self.options.instance_flags.monsters_to_purge = 0;
    }

    pub(crate) fn monster_type_of(&self, id: crate::game::MonsterId) -> MonsterType {
        self.catalog.monster_types[self.monster(id).species.index()]
    }

    pub(crate) fn monster(&self, id: crate::game::MonsterId) -> &crate::monster::Monster {
        self.monsters.get(id)
    }

    fn monster_mut(&mut self, id: crate::game::MonsterId) -> &mut crate::monster::Monster {
        self.monsters.get_mut(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;

    #[test]
    fn freeing_a_dead_monster_clears_its_squares() {
        let mut game = Game::new(1, 1);
        game.monsters.insert(Monster {
            id: 2,
            ..Monster::default()
        });
        game.level.monsters = Some(MonsterId(2));
        game.options.instance_flags.monsters_to_purge = 1;
        let square = crate::dungeon::level::cell_index(18, 15);
        game.level.monster_at[square] = Some(MonsterId(2));
        game.free_dead_monsters();
        assert_eq!(game.level.monster_at[square], None);
    }

    #[test]
    fn freeing_dead_monsters_spares_guards() {
        let mut game = Game::new(1, 1);
        // fmon: 5 (dead) -> 4 (alive) -> 3 (dead guard) -> 2 (dead)
        let mut next = None;
        for (m_id, points, guard) in [(2, 0, false), (3, -1, true), (4, 7, false), (5, 0, false)] {
            game.monsters.insert(Monster {
                id: m_id,
                hit_points: points,
                is_guard: guard,
                next,
                ..Monster::default()
            });
            next = Some(MonsterId(m_id));
        }
        game.level.monsters = next;
        game.options.instance_flags.monsters_to_purge = 2;
        game.free_dead_monsters();
        assert_eq!(
            game.monsters.monster_chain(game.level.monsters),
            [MonsterId(4), MonsterId(3)]
        );
        assert_eq!(game.monsters.len(), 2);
        assert_eq!(game.options.instance_flags.monsters_to_purge, 0);
    }
}

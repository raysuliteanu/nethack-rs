//! Monsters: C `struct monst` with every field at its C width, its
//! extensions, and the id-keyed store that holds them
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).

use std::collections::HashMap;

use crate::Coordxy;
use crate::game::{MonsterId, ObjectId};
use crate::level::Coord;

/// C `sizeof(struct monst)` on the 64-bit lanes; the oracle tests record
/// every field's offset for the save codecs (Phase 10).
pub const MONST_C_SIZE: usize = 192;

/// C `MTSZ`: the length of a monster's track.
pub const MTSZ: usize = 4;

/// C `mstate` values (`MON_*`): where a monster is.
pub const MON_FLOOR: i64 = 0x00;
pub const MON_OFFMAP: i64 = 0x01;
pub const MON_DETACH: i64 = 0x02;
pub const MON_MIGRATING: i64 = 0x04;
pub const MON_LIMBO: i64 = 0x08;
pub const MON_ENDGAME_FREE: i64 = 0x20;

/// A minion's extension; the original C type is `struct emin`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MinionInfo {
    /// C: parentmid
    pub owner_id: u32,
    /// C `aligntyp`.
    /// C: min_align
    pub alignment: i8,
    pub renegade: bool,
}

/// C `sizeof(struct epri)` on the 64-bit lanes. The C layout is recorded
/// for Phase 10: parentmid 0, shralign 4, shroom 5, shrpos 6, shrlevel 10,
/// cheapskate_count 16, then four longs from 24 (14..16 and 20..24 are
/// padding).
pub const EPRI_C_SIZE: usize = 56;

/// A temple priest's extension; the original C type is `struct epri`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PriestInfo {
    /// C: parentmid
    pub owner_id: u32,
    /// C `aligntyp`: the shrine's alignment.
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

/// C `BILLSZ`: the most unpaid items a shopkeeper tracks.
pub const BILLSZ: usize = 200;
/// C `sizeof(struct bill_x)`: bo_id 0, useup 4, price 8, bquan 16.
pub const BILL_X_C_SIZE: usize = 24;
/// C `sizeof(struct eshk)` on the 64-bit lanes. The C layout is recorded for
/// Phase 10: parentmid 0, robbed 8, credit 16, debit 24, loan 32,
/// shoptype 40, shoproom 44, unused 45, following 46, surcharge 47,
/// dismiss_kops 48, shk 50, shd 54, shoplevel 58, billct 64, bill 72,
/// bill_p 4872, break_seq 4880, seq_peaceful 4888, visitct 4892,
/// customer 4896, shknam 4928.
pub const ESHK_C_SIZE: usize = 4960;

/// One entry of a shopkeeper's bill; the original C type is `struct bill_x`.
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

/// A shopkeeper's extension; the original C type is `struct eshk`. C's
/// `bill_p` points at `bill` or is one of two marks; `bill_state` says which.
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
    /// C `neweshk()`: all zero.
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

/// What a pet remembers; the original C type is `struct edog`.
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

/// A monster's extensions; the original C type is `struct mextra`. The
/// bones extension (`ebones`) comes with the code that creates it.
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterExtensions {
    /// C: mgivenname
    pub given_name: Option<String>,
    /// C: egd
    pub guard: Option<crate::vault::GuardInfo>,
    /// C: emin
    pub minion: Option<MinionInfo>,
    /// C: epri
    pub priest: Option<PriestInfo>,
    /// C: eshk
    pub shopkeeper: Option<ShopkeeperInfo>,
    /// C: edog
    pub pet: Option<PetMemory>,
    /// What a mimic poses as (`NON_PM` when unset).
    /// C: mcorpsenm
    pub corpse_species: i32,
}

impl Default for MonsterExtensions {
    /// C `init_mextra()`.
    fn default() -> Self {
        Self {
            given_name: None,
            guard: None,
            minion: None,
            priest: None,
            shopkeeper: None,
            pet: None,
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
    pub species: i16,
    /// C: m_id
    pub id: u32,
    /// The monster index C saves for `data`.
    /// C: mnum
    pub species_index: i16,
    /// C: cham
    pub shapeshifter_species: i16,
    pub movement: i16,
    /// C: m_lev
    pub level: u8,
    /// C `aligntyp`.
    /// C: malign
    pub alignment: i8,
    /// C: mx
    pub x: Coordxy,
    /// C: my
    pub y: Coordxy,
    /// C: mux
    pub believed_hero_x: Coordxy,
    /// C: muy
    pub believed_hero_y: Coordxy,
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
    /// C `unsigned long`.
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
    /// C `unsigned long`.
    /// C: mstrategy
    pub strategy: u64,
    /// C: mgoal
    pub goal: Coord,
    /// C `long` fields.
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
    /// C `long`.
    /// C: misc_worn_check
    pub worn_mask: i64,
    pub weapon_check: i16,
    /// C: meating
    pub eating_timeout: i32,
    /// C: mextra
    pub extensions: Option<Box<MonsterExtensions>>,
}

impl Monster {
    /// The monster's id.
    pub fn id(&self) -> MonsterId {
        MonsterId(self.id)
    }

    /// C `DEADMONSTER()`.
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
    pub fn insert(&mut self, monster: Monster) -> MonsterId {
        let id = monster.id();
        let previous = self.monsters.insert(id, monster);
        assert!(previous.is_none(), "monster id {} is already in use", id.0);
        id
    }

    /// Removes and returns the monster `id`.
    pub fn remove(&mut self, id: MonsterId) -> Monster {
        self.monsters
            .remove(&id)
            .unwrap_or_else(|| panic!("no monster {}", id.0))
    }

    pub fn get(&self, id: MonsterId) -> &Monster {
        self.monsters
            .get(&id)
            .unwrap_or_else(|| panic!("no monster {}", id.0))
    }

    pub fn get_mut(&mut self, id: MonsterId) -> &mut Monster {
        self.monsters
            .get_mut(&id)
            .unwrap_or_else(|| panic!("no monster {}", id.0))
    }

    pub fn contains(&self, id: MonsterId) -> bool {
        self.monsters.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.monsters.len()
    }

    pub fn is_empty(&self) -> bool {
        self.monsters.is_empty()
    }

    /// The ids of an `next` chain from `head`, in list order.
    pub fn monster_chain(&self, head: Option<MonsterId>) -> Vec<MonsterId> {
        std::iter::successors(head, |&id| self.get(id).next).collect()
    }
}

impl crate::game::Game {
    /// Removes a monster from the active level and frees it, with its
    /// inventory (but not the special objects that must stay in the game).
    /// C also releases a monster stuck to the hero, which cannot happen
    /// while a level is made.
    /// C: mon.c:mongone()
    pub fn remove_monster(&mut self, id: crate::game::MonsterId) {
        // Dead now, which skips some inventory bookkeeping.
        self.monsters.get_mut(id).hit_points = 0;
        if self.monsters.get(id).is_guard && !self.guard_dies(id) {
            return;
        }
        self.monster_drop_special_objects(id);
        self.discard_monster_inventory(id, false);
        let monster = self.monsters.get(id);
        let (next, x) = (monster.next, monster.x);
        // C: mon.c:m_detach()
        if x > 0 && self.monster_types[monster.species as usize].emits_light() != 0 {
            self.del_light_source(crate::light::LS_MONSTER, crate::light::LightId::Monster(id));
        }
        self.monster_leaving_level(id);
        if self.migrating_monsters == Some(id) {
            self.migrating_monsters = next;
        }
        if self.following_pets == Some(id) {
            self.following_pets = next;
        }
        // C: mon.c:m_detach()
        if self.monsters.get(id).worm_number != 0 {
            self.worm_gone(id);
        }
        let monster = self.monsters.get_mut(id);
        monster.hit_points = 0;
        monster.state = 2; // MSTATE_DEAD; dmonsfree() unlinks it later.
    }

    /// Takes monster `id` off the map, which C does for every monster
    /// leaving the level; its position stays as it was. It no longer holds
    /// the hero.
    /// C: mon.c:mon_leaving_level()
    pub(crate) fn monster_leaving_level(&mut self, id: crate::game::MonsterId) {
        let monster = self.monsters.get(id);
        let (x, y) = (monster.x, monster.y);
        // To prevent an infinite relobj-flooreffects-hmon-killed loop.
        self.monsters.get_mut(id).trapped = false;
        self.unstick_monster(id);
        let index = crate::level::cell_index(x, y);
        let on_map = crate::teleport::is_on_map(x, y) && self.level.monster_at[index] == Some(id);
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
                crate::monster_creation::APPEARANCE_NOTHING
                    | crate::monster_creation::APPEARANCE_MONSTER
            ) {
                self.reveal_mimic(id);
            }
            // If it is pinned by a boulder, removing it lets boulder drop.
            self.fill_pit(x, y);
            self.update_location(x, y);
        }
        // If it is a remembered target, forget it since it isn't here anymore.
        if self.action_context.polearm.hit_monster == Some(id) {
            self.action_context.polearm.hit_monster = None;
        }
    }

    /// Gets monster `id` ready to leave the level: its inventory is no
    /// longer anyone's free goods. Returns its tail's length, for a long worm.
    /// C: dog.c:mon_leave()
    pub(crate) fn monster_leave(&mut self, id: crate::game::MonsterId) -> u8 {
        let m = self.monsters.get(id);
        let (x, y, worm) = (m.x, m.y, m.worm_number != 0);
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
            .min(crate::worm::MAX_NUM_WORMS as i32 - 1);
        self.worm_gone(id);
        // Put the head back, if it was on the map.
        if x != 0 {
            self.place_monster(id, x, y);
        }
        segments as u8
    }

    /// Takes monster `id` off the level and its monster list.
    /// C: mon.c:relmon()
    pub(crate) fn release_monster(&mut self, id: crate::game::MonsterId) {
        self.monster_leaving_level(id);
        let next = self.monsters.get(id).next;
        if self.level.monsters == Some(id) {
            self.level.monsters = next;
        } else {
            let prev = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&m| self.monsters.get(m).next == Some(id))
                .expect("relmon: mon not in list");
            self.monsters.get_mut(prev).next = next;
        }
        self.monsters.get_mut(id).next = None;
    }

    /// Takes monster `id` off the level, onto the migrating monsters.
    fn release_monster_to_migrating(&mut self, id: crate::game::MonsterId) {
        self.release_monster(id);
        self.monsters.get_mut(id).next = self.migrating_monsters;
        self.migrating_monsters = Some(id);
    }

    /// Sends monster `id` to level `tolev`, to arrive at a place of kind
    /// `xyloc` (C `MIGR_*`). C also unleashes a leashed pet and flags
    /// a monster leaving from inside the Wizard's Tower, neither of
    /// which happens while a level is made.
    /// C: dog.c:migrate_to_level()
    pub(crate) fn migrate_to_level(
        &mut self,
        id: crate::game::MonsterId,
        tolev: crate::dungeon::LevelAddress,
        xyloc: i16,
    ) {
        self.migrate_to_place(id, tolev, xyloc, None);
    }

    /// Sends monster `id` to arrive near `place` on level `tolev`.
    /// C: dog.c:migrate_to_level(), with `cc`
    pub(crate) fn migrate_to_level_near(
        &mut self,
        id: crate::game::MonsterId,
        tolev: crate::dungeon::LevelAddress,
        place: Coord,
    ) {
        self.migrate_to_place(id, tolev, crate::monster_items::MIGR_APPROX_XY, Some(place));
    }

    /// C: dog.c:migrate_to_level()
    fn migrate_to_place(
        &mut self,
        id: crate::game::MonsterId,
        tolev: crate::dungeon::LevelAddress,
        xyloc: i16,
        place: Option<Coord>,
    ) {
        const MON_MIGRATING: i64 = 0x04;
        let uz = self.hero.level;
        assert!(
            !["wizard1", "wizard2", "wizard3"]
                .iter()
                .any(|n| self.topology.is_named(uz, n)),
            "migrating from the Wizard's Tower is not ported yet"
        );
        let (monster_x, monster_y) = (self.monsters.get(id).x, self.monsters.get(id).y);
        let num_segs = self.monster_leave(id);
        self.release_monster_to_migrating(id);
        // Up or down; the destination is coded in mtrack[] and mux, muy.
        let xyflags = i16::from(self.topology.depth(tolev) < self.topology.depth(uz));
        let moves = self.moves;
        let m = self.monsters.get_mut(id);
        m.state |= MON_MIGRATING;
        m.worm_number = num_segs;
        m.last_move = moves;
        m.track[2] = crate::level::Coord {
            x: uz.dungeon,
            y: uz.level,
        };
        m.track[1] = crate::level::Coord {
            x: place.map_or(monster_x, |p| p.x),
            y: place.map_or(monster_y, |p| p.y),
        };
        m.track[0] = crate::level::Coord {
            x: xyloc,
            y: xyflags,
        };
        m.believed_hero_x = tolev.dungeon;
        m.believed_hero_y = tolev.level;
        // mx == 0 means migrating.
        (m.x, m.y) = (0, 0);
    }

    /// Removes the dead monsters (other than vault guards, which C keeps
    /// until they leave) from the level's monster list and frees them.
    ///
    /// C reports a count that differs from `iflags.purge_monsters` with
    /// impossible(), which the port does not have yet.
    /// C: mon.c:dmonsfree()
    pub fn free_dead_monsters(&mut self) {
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
            } else {
                previous = Some(id);
            }
        }
        self.instance_flags.monsters_to_purge = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;

    #[test]
    fn dmonsfree_unlinks_only_dead_monsters_other_than_guards() {
        let mut game = Game::new(1, 1);
        // fmon: 5 (dead) -> 4 (alive) -> 3 (dead guard) -> 2 (dead)
        let mut next = None;
        for (m_id, mhp, isgd) in [(2, 0, false), (3, -1, true), (4, 7, false), (5, 0, false)] {
            game.monsters.insert(Monster {
                id: m_id,
                hit_points: mhp,
                is_guard: isgd,
                next,
                ..Monster::default()
            });
            next = Some(MonsterId(m_id));
        }
        game.level.monsters = next;
        game.instance_flags.monsters_to_purge = 2;
        game.free_dead_monsters();
        assert_eq!(
            game.monsters.monster_chain(game.level.monsters),
            [MonsterId(4), MonsterId(3)]
        );
        assert_eq!(game.monsters.len(), 2);
        assert_eq!(game.instance_flags.monsters_to_purge, 0);
    }
}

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

/// A minion's extension; the original C type is `struct emin`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MinionInfo {
    pub parentmid: u32,
    /// C `aligntyp`.
    pub min_align: i8,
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
    pub parentmid: u32,
    /// C `aligntyp`: the shrine's alignment.
    pub shralign: i8,
    /// The shrine's room, as a C `roomno`.
    pub shroom: i8,
    pub shrpos: Coord,
    pub shrlevel: crate::dungeon::LevelAddress,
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
    pub bo_id: u32,
    pub useup: bool,
    pub price: i64,
    pub bquan: i64,
}

/// A shopkeeper's extension; the original C type is `struct eshk`. C's
/// `bill_p` points at `bill` or is null; `bill_active` says which.
#[derive(Clone, Debug, PartialEq)]
pub struct ShopkeeperInfo {
    pub parentmid: u32,
    pub robbed: i64,
    pub credit: i64,
    pub debit: i64,
    pub loan: i64,
    pub shoptype: i32,
    /// The shop's room, as a C `roomno`.
    pub shoproom: i8,
    pub following: bool,
    pub surcharge: bool,
    pub dismiss_kops: bool,
    /// Where the shopkeeper usually stands.
    pub shk: Coord,
    /// The shop door.
    pub shd: Coord,
    pub shoplevel: crate::dungeon::LevelAddress,
    pub billct: i32,
    pub bill: Box<[BillEntry; BILLSZ]>,
    pub bill_active: bool,
    pub break_seq: i64,
    pub seq_peaceful: bool,
    pub visitct: i32,
    pub customer: String,
    pub shknam: String,
}

impl Default for ShopkeeperInfo {
    /// C `neweshk()`: all zero.
    fn default() -> Self {
        Self {
            parentmid: 0,
            robbed: 0,
            credit: 0,
            debit: 0,
            loan: 0,
            shoptype: 0,
            shoproom: 0,
            following: false,
            surcharge: false,
            dismiss_kops: false,
            shk: Coord::default(),
            shd: Coord::default(),
            shoplevel: crate::dungeon::LevelAddress::default(),
            billct: 0,
            bill: Box::new([BillEntry::default(); BILLSZ]),
            bill_active: false,
            break_seq: 0,
            seq_peaceful: false,
            visitct: 0,
            customer: String::new(),
            shknam: String::new(),
        }
    }
}

/// What a pet remembers; the original C type is `struct edog`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PetMemory {
    pub parentmid: u32,
    pub droptime: i64,
    pub dropdist: u32,
    pub apport: i32,
    pub whistletime: i64,
    pub hungrytime: i64,
    pub ogoal: Coord,
    pub abuse: i32,
    pub revivals: i32,
    pub mhpmax_penalty: i32,
    pub killed_by_u: bool,
}

/// A monster's extensions; the original C type is `struct mextra`. The
/// guard and bones extensions (`egd`, `ebones`) come with the code that
/// creates them.
#[derive(Clone, Debug, PartialEq)]
pub struct MonsterExtensions {
    /// C `mgivenname`.
    pub mgivenname: Option<String>,
    pub emin: Option<MinionInfo>,
    pub epri: Option<PriestInfo>,
    pub eshk: Option<ShopkeeperInfo>,
    pub edog: Option<PetMemory>,
    /// C `mcorpsenm`: what a mimic poses as (`NON_PM` when unset).
    pub mcorpsenm: i32,
}

impl Default for MonsterExtensions {
    /// C `init_mextra()`.
    fn default() -> Self {
        Self {
            mgivenname: None,
            emin: None,
            epri: None,
            eshk: None,
            edog: None,
            mcorpsenm: -1,
        }
    }
}

/// One monster; the original C type is `struct monst`. Field names are
/// C's. C's `data` pointer is the index `mnum` names after `set_mon_data()`,
/// kept here as `data` (an index into `Game::monsters`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monster {
    pub nmon: Option<MonsterId>,
    /// C `data`: the current form, an index into `mons[]`.
    pub data: i16,
    pub m_id: u32,
    /// The permanent monster index.
    pub mnum: i16,
    pub cham: i16,
    pub movement: i16,
    pub m_lev: u8,
    /// C `aligntyp`.
    pub malign: i8,
    pub mx: Coordxy,
    pub my: Coordxy,
    pub mux: Coordxy,
    pub muy: Coordxy,
    pub mtrack: [Coord; MTSZ],
    pub mhp: i32,
    pub mhpmax: i32,
    pub mappearance: u32,
    pub m_ap_type: u8,
    pub mtame: i8,
    pub mintrinsics: u16,
    pub mextrinsics: u16,
    /// C `unsigned long`.
    pub seen_resistance: u64,
    pub mspec_used: i32,
    pub female: bool,
    pub minvis: bool,
    pub invis_blkd: bool,
    pub perminvis: bool,
    pub mcan: bool,
    pub mburied: bool,
    pub mundetected: bool,
    pub mcansee: bool,
    /// 2-bit fields.
    pub mspeed: u8,
    pub permspeed: u8,
    pub mrevived: bool,
    pub mcloned: bool,
    pub mavenge: bool,
    pub mflee: bool,
    /// A 7-bit field.
    pub mfleetim: u8,
    pub msleeping: bool,
    /// A 7-bit field.
    pub mblinded: u8,
    pub mstun: bool,
    /// A 7-bit field.
    pub mfrozen: u8,
    pub mcanmove: bool,
    pub mconf: bool,
    pub mpeaceful: bool,
    pub mtrapped: bool,
    pub mleashed: bool,
    pub isshk: bool,
    pub isminion: bool,
    pub isgd: bool,
    pub ispriest: bool,
    pub iswiz: bool,
    /// A 5-bit field.
    pub wormno: u8,
    pub mtemplit: bool,
    pub meverseen: bool,
    pub mspotted: bool,
    pub mwandexp: bool,
    pub mgenmklev: bool,
    /// C `unsigned long`.
    pub mstrategy: u64,
    pub mgoal: Coord,
    /// C `long` fields.
    pub mtrapseen: i64,
    pub mlstmv: i64,
    pub mstate: i64,
    pub migflags: i64,
    pub mspare1: i64,
    /// C `minvent`: the first object carried.
    pub minvent: Option<ObjectId>,
    /// C `mw`: the wielded weapon.
    pub mw: Option<ObjectId>,
    /// C `long`.
    pub misc_worn_check: i64,
    pub weapon_check: i16,
    pub meating: i32,
    pub mextra: Option<Box<MonsterExtensions>>,
}

impl Monster {
    /// The monster's id.
    pub fn id(&self) -> MonsterId {
        MonsterId(self.m_id)
    }

    /// C `DEADMONSTER()`.
    pub fn is_dead(&self) -> bool {
        self.mhp < 1
    }
}

/// Every monster of the game, by id; looked up by id, never iterated for
/// game logic. Lists are kept by `nmon` and the list heads.
#[derive(Clone, Debug, Default)]
pub struct MonsterStore {
    monsters: HashMap<MonsterId, Monster>,
}

impl MonsterStore {
    /// Adds `mon`, which must have an id not in use.
    pub fn insert(&mut self, mon: Monster) -> MonsterId {
        let id = mon.id();
        let previous = self.monsters.insert(id, mon);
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

    /// The ids of an `nmon` chain from `head`, in list order.
    pub fn nmon_chain(&self, head: Option<MonsterId>) -> Vec<MonsterId> {
        std::iter::successors(head, |&id| self.get(id).nmon).collect()
    }
}

impl crate::game::Game {
    /// Removes a monster from the active level and frees it, with its
    /// inventory (but not the special objects that must stay in the game).
    /// C also releases a monster stuck to the hero, which cannot happen
    /// while a level is made.
    /// C: mon.c:mongone()
    pub fn mongone(&mut self, id: crate::game::MonsterId) {
        // Dead now, which skips some inventory bookkeeping.
        self.monsts.get_mut(id).mhp = 0;
        assert!(
            !self.monsts.get(id).isgd,
            "dismissing vault guards (grddead()) is not ported yet"
        );
        self.mdrop_special_objs(id);
        self.discard_minvent(id, false);
        let monster = self.monsts.get(id);
        let (next, x) = (monster.nmon, monster.mx);
        // C: mon.c:m_detach()
        if x > 0 && self.monsters[monster.data as usize].emits_light() != 0 {
            self.del_light_source(crate::light::LS_MONSTER, crate::light::LightId::Monster(id));
        }
        self.mon_leaving_level(id);
        if self.migrating_mons == Some(id) {
            self.migrating_mons = next;
        }
        if self.mydogs == Some(id) {
            self.mydogs = next;
        }
        // C: mon.c:m_detach()
        if self.monsts.get(id).wormno != 0 {
            self.wormgone(id);
        }
        let monster = self.monsts.get_mut(id);
        monster.mhp = 0;
        monster.mstate = 2; // MSTATE_DEAD; dmonsfree() unlinks it later.
    }

    /// Takes monster `id` off the map, which C does for every monster
    /// leaving the level; its `mx`, `my` stay as they were. C also
    /// releases a monster stuck to the hero and a remembered polearm
    /// target, neither of which exists while a level is made.
    /// C: mon.c:mon_leaving_level()
    pub(crate) fn mon_leaving_level(&mut self, id: crate::game::MonsterId) {
        let monster = self.monsts.get(id);
        let (x, y) = (monster.mx, monster.my);
        self.monsts.get_mut(id).mtrapped = false;
        let index = x as usize * crate::level::ROWNO + y as usize;
        let onmap = crate::teleport::isok(x, y) && self.level.mon_at[index] == Some(id);
        if onmap {
            if self.monsts.get(id).wormno != 0 {
                self.remove_worm(id);
            } else {
                self.level.mon_at[index] = None;
            }
            let monster = self.monsts.get_mut(id);
            monster.mundetected = false;
            // C: display.c:seemimic(); vision is not ported.
            const M_AP_NOTHING: u8 = 0;
            const M_AP_MONSTER: u8 = 3;
            if monster.m_ap_type != M_AP_NOTHING && monster.m_ap_type != M_AP_MONSTER {
                // C: mon.c:freemcorpsenm()
                if let Some(x) = monster.mextra.as_mut() {
                    x.mcorpsenm = i32::from(crate::tables::ids::NON_PM);
                }
                monster.m_ap_type = M_AP_NOTHING;
                monster.mappearance = 0;
            }
            // C's fill_pit() drops a boulder into a pit the monster held up.
            let pit = self.t_at(crate::level::Coord { x, y }).is_some_and(|t| {
                matches!(
                    i32::from(self.level.traps[t].ttyp),
                    crate::tables::ids::PIT | crate::tables::ids::SPIKED_PIT
                )
            });
            assert!(
                !(pit && self.sobj_at(crate::tables::ids::BOULDER, x, y)),
                "fill_pit() is not ported yet"
            );
        }
    }

    /// Gets monster `id` ready to leave the level: its inventory is no
    /// longer anyone's free goods. Returns its tail's length (C counts
    /// a long worm's segments, which nothing migrates yet).
    /// C: dog.c:mon_leave()
    fn mon_leave(&mut self, id: crate::game::MonsterId) -> u8 {
        let m = self.monsts.get(id);
        assert!(
            !m.isshk,
            "migrating shopkeepers (set_residency()) is not ported yet"
        );
        assert!(m.wormno == 0, "migrating long worms is not ported yet");
        for obj in self.objs.nobj_chain(m.minvent) {
            assert!(
                self.objs.get(obj).cobj.is_none(),
                "picked_container() is not ported yet"
            );
            self.objs.get_mut(obj).no_charge = false;
        }
        0
    }

    /// Takes monster `id` off the level and its monster list, onto the
    /// migrating monsters.
    /// C: mon.c:relmon()
    fn relmon_to_migrating(&mut self, id: crate::game::MonsterId) {
        self.mon_leaving_level(id);
        let next = self.monsts.get(id).nmon;
        if self.level.monlist == Some(id) {
            self.level.monlist = next;
        } else {
            let prev = self
                .monsts
                .nmon_chain(self.level.monlist)
                .into_iter()
                .find(|&m| self.monsts.get(m).nmon == Some(id))
                .expect("relmon: mon not in list");
            self.monsts.get_mut(prev).nmon = next;
        }
        self.monsts.get_mut(id).nmon = self.migrating_mons;
        self.migrating_mons = Some(id);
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
        const MON_MIGRATING: i64 = 0x04;
        let uz = self.hero.level;
        assert!(
            !["wizard1", "wizard2", "wizard3"]
                .iter()
                .any(|n| self.topology.is_named(uz, n)),
            "migrating from the Wizard's Tower is not ported yet"
        );
        let (mx, my) = (self.monsts.get(id).mx, self.monsts.get(id).my);
        let num_segs = self.mon_leave(id);
        self.relmon_to_migrating(id);
        // Up or down; the destination is coded in mtrack[] and mux, muy.
        let xyflags = i16::from(self.topology.depth(tolev) < self.topology.depth(uz));
        let moves = self.moves;
        let m = self.monsts.get_mut(id);
        m.mstate |= MON_MIGRATING;
        m.wormno = num_segs;
        m.mlstmv = moves;
        m.mtrack[2] = crate::level::Coord {
            x: uz.dungeon,
            y: uz.level,
        };
        m.mtrack[1] = crate::level::Coord { x: mx, y: my };
        m.mtrack[0] = crate::level::Coord {
            x: xyloc,
            y: xyflags,
        };
        m.mux = tolev.dungeon;
        m.muy = tolev.level;
        // mx == 0 means migrating.
        (m.mx, m.my) = (0, 0);
    }

    /// Removes the dead monsters (other than vault guards, which C keeps
    /// until they leave) from the level's monster list and frees them.
    ///
    /// C reports a count that differs from `iflags.purge_monsters` with
    /// impossible(), which the port does not have yet.
    /// C: mon.c:dmonsfree()
    pub fn dmonsfree(&mut self) {
        let mut previous: Option<MonsterId> = None;
        let mut next = self.level.monlist;
        while let Some(id) = next {
            let mon = self.monsts.get(id);
            next = mon.nmon;
            if mon.is_dead() && !mon.isgd {
                match previous {
                    None => self.level.monlist = next,
                    Some(previous) => self.monsts.get_mut(previous).nmon = next,
                }
                self.monsts.remove(id);
            } else {
                previous = Some(id);
            }
        }
        self.iflags.purge_monsters = 0;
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
            game.monsts.insert(Monster {
                m_id,
                mhp,
                isgd,
                nmon: next,
                ..Monster::default()
            });
            next = Some(MonsterId(m_id));
        }
        game.level.monlist = next;
        game.iflags.purge_monsters = 2;
        game.dmonsfree();
        assert_eq!(
            game.monsts.nmon_chain(game.level.monlist),
            [MonsterId(4), MonsterId(3)]
        );
        assert_eq!(game.monsts.len(), 2);
        assert_eq!(game.iflags.purge_monsters, 0);
    }
}

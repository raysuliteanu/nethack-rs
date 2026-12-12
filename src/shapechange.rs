//! Shapechangers taking a new form (`mon.c`), as far as making a monster
//! needs it: a new chameleon, doppelganger, sandestin or vampire picks its
//! first shape.
//!
//! C: mon.c

use crate::game::{Game, MonsterId};
use crate::tables::MonsterType;
use crate::tables::ids::*;

/// C `I_SPECIAL` (`prop.h`): in `misc_worn_check`, the monster should
/// recheck its gear on its next turn.
const I_SPECIAL: i64 = 0x2000_0000;

/// C `nasties[]` (`wizard.c`).
const NASTIES: [i16; 44] = [
    PM_COCKATRICE,
    PM_ETTIN,
    PM_STALKER,
    PM_MINOTAUR,
    PM_OWLBEAR,
    PM_PURPLE_WORM,
    PM_XAN,
    PM_UMBER_HULK,
    PM_XORN,
    PM_ZRUTY,
    PM_LEOCROTTA,
    PM_BALUCHITHERIUM,
    PM_CARNIVOROUS_APE,
    PM_FIRE_ELEMENTAL,
    PM_JABBERWOCK,
    PM_IRON_GOLEM,
    PM_OCHRE_JELLY,
    PM_GREEN_SLIME,
    PM_DISPLACER_BEAST,
    PM_GENETIC_ENGINEER,
    PM_BLACK_DRAGON,
    PM_RED_DRAGON,
    PM_ARCH_LICH,
    PM_VAMPIRE_LEADER,
    PM_MASTER_MIND_FLAYER,
    PM_DISENCHANTER,
    PM_WINGED_GARGOYLE,
    PM_STORM_GIANT,
    PM_OLOG_HAI,
    PM_ELF_NOBLE,
    PM_ELVEN_MONARCH,
    PM_OGRE_TYRANT,
    PM_CAPTAIN,
    PM_GREMLIN,
    PM_SILVER_DRAGON,
    PM_ORANGE_DRAGON,
    PM_GREEN_DRAGON,
    PM_YELLOW_DRAGON,
    PM_GUARDIAN_NAGA,
    PM_FIRE_GIANT,
    PM_ALEAX,
    PM_COUATL,
    PM_HORNED_DEVIL,
    PM_BARBED_DEVIL,
];

/// The shapechanger type monster type `mndx` changes as, or `NON_PM`.
/// C: mon.c:pm_to_cham()
pub fn pm_to_cham(mndx: i16) -> i16 {
    if (0..NUMMONS).contains(&mndx) && crate::tables::MONSTERS[mndx as usize].is_shapeshifter() {
        mndx
    } else {
        NON_PM
    }
}

fn monsym_upper(ptr: &MonsterType) -> bool {
    (crate::tables::DEF_MONSYMS[ptr.symbol as usize].sym as u8).is_ascii_uppercase()
}

impl Game {
    fn rogue_level(&self) -> bool {
        self.topology.is_named(self.hero.level, "rogue")
    }

    fn genocided(&self, mndx: i16) -> bool {
        u16::from(self.mvitals[mndx as usize].mvflags) & G_GENOD != 0
    }

    /// A random nasty monster type, below difficulty `difcap` if possible.
    /// C: wizard.c:pick_nasty()
    pub fn pick_nasty(&mut self, difcap: i32) -> i16 {
        let mut res = NASTIES[self.rng.rn2(NASTIES.len() as i32) as usize];
        if self.rogue_level() && !monsym_upper(&self.monsters[res as usize]) {
            res = NASTIES[self.rng.rn2(NASTIES.len() as i32) as usize];
        }
        let m = &self.monsters[res as usize];
        let wrong_place = m.geno & if self.inhell() { G_NOHELL } else { G_HELL } != 0;
        let alt = if self.genocided(res)
            || (difcap > 0 && i32::from(m.difficulty) >= difcap)
            || wrong_place
        {
            crate::monster_type::big_to_little(i32::from(res)) as i16
        } else {
            res
        };
        if alt != res && !self.genocided(alt) {
            let name = self.monsters[alt as usize].names[2].unwrap_or_default();
            let last = name.rsplit_once(' ').map(|(_, l)| l);
            if !name.starts_with("baby ") && !matches!(last, Some("hatchling" | "pup" | "cub")) {
                res = alt;
            }
        }
        res
    }

    /// A random animal type.
    /// C: mon.c:pick_animal()
    /// C: mon.c:mon_animal_list()
    pub fn pick_animal(&mut self) -> i16 {
        let animals: Vec<i16> = (LOW_PM..SPECIAL_PM)
            .filter(|&i| self.monsters[i as usize].is_animal())
            .collect();
        let mut res = animals[self.rng.rn2(animals.len() as i32) as usize];
        if self.rogue_level() && !monsym_upper(&self.monsters[res as usize]) {
            res = animals[self.rng.rn2(animals.len() as i32) as usize];
        }
        res
    }

    /// Whether monster `mon` carries an item of the endgame quest.
    /// C: wizard.c:mon_has_special()
    pub fn mon_has_special(&self, mon: MonsterId) -> bool {
        self.objs
            .nobj_chain(self.monsts.get(mon).minvent)
            .into_iter()
            .any(|o| {
                let o = self.objs.get(o);
                matches!(
                    o.otyp,
                    AMULET_OF_YENDOR
                        | BELL_OF_OPENING
                        | CANDELABRUM_OF_INVOCATION
                        | SPE_BOOK_OF_THE_DEAD
                ) || i16::from(o.oartifact) >= ART_ORB_OF_DETECTION
            })
    }

    /// A doppelganger's role form: a random player-monster type. C takes
    /// one from the high-score list 12 times in 13; that file is not
    /// ported yet, so the list is empty, as for C without a record file.
    /// C: topten.c:tt_doppel()
    fn tt_doppel(&mut self) -> i16 {
        let _ = self.rng.rn2(13);
        self.rng.rn1(
            i32::from(PM_WIZARD - PM_ARCHEOLOGIST) + 1,
            i32::from(PM_ARCHEOLOGIST),
        ) as i16
    }

    /// A vampire's next shape: a bat, a fog cloud, a wolf (for lords and
    /// Vlad), or its own.
    /// C: mon.c:pickvampshape()
    fn pickvampshape(&mut self, mon: MonsterId) -> i16 {
        let m = self.monsts.get(mon);
        let cham = m.cham;
        let in_own_form = m.data == cham;
        let (mx, my) = (m.mx, m.my);
        let uppercase_only = self.rogue_level();
        let mut wolfchance = 10;
        let mut mndx = cham;
        let mut stage = cham;
        if stage == PM_VLAD_THE_IMPALER {
            if self.mon_has_special(mon) {
                stage = NON_PM;
            } else {
                wolfchance = 3;
                stage = PM_VAMPIRE_LEADER;
            }
        }
        if stage == PM_VAMPIRE_LEADER {
            if self.rng.rn2(wolfchance) == 0
                && !uppercase_only
                && !(self.is_pool(mx, my) || self.is_lava(mx, my))
            {
                mndx = PM_WOLF;
                stage = NON_PM;
            } else {
                stage = PM_VAMPIRE;
            }
        }
        if stage == PM_VAMPIRE {
            mndx = if self.rng.rn2(4) == 0 && !uppercase_only {
                PM_FOG_CLOUD
            } else {
                PM_VAMPIRE_BAT
            };
        }
        if self.genocided(mndx) || (!in_own_form && self.rng.rn2(4) == 0) {
            return cham;
        }
        mndx
    }

    /// C: mon.c:isspecmon()
    fn isspecmon(&self, mon: MonsterId) -> bool {
        let m = self.monsts.get(mon);
        m.isshk || m.ispriest || m.isgd || m.m_id == self.quest_status.leader_m_id
    }

    /// C: mon.c:validspecmon()
    fn validspecmon(&self, mon: MonsterId, mndx: i16) -> bool {
        if mndx == NON_PM {
            return true;
        }
        if self.accept_newcham_form(mon, mndx).is_none() {
            return false;
        }
        if self.isspecmon(mon) {
            let ptr = &self.monsters[mndx as usize];
            if ptr.notake() || !ptr.has_head() {
                return false;
            }
        }
        true
    }

    /// The form shapechanger `mon` takes next, or `NON_PM`.
    ///
    /// C lets a wizard-mode player choose the form; that is not ported.
    /// C: mon.c:select_newcham_form()
    pub fn select_newcham_form(&mut self, mon: MonsterId) -> i16 {
        let mut mndx = NON_PM;
        match self.monsts.get(mon).cham {
            PM_SANDESTIN => {
                if self.rng.rn2(7) != 0 {
                    let cap = i32::from(self.monsters[PM_ARCHON as usize].difficulty) - 1;
                    mndx = self.pick_nasty(cap);
                }
            }
            PM_DOPPELGANGER => {
                if self.rng.rn2(7) == 0 {
                    let cap = i32::from(self.monsters[PM_JABBERWOCK as usize].difficulty) - 1;
                    mndx = self.pick_nasty(cap);
                } else if self.rng.rn2(3) != 0 {
                    mndx = self.tt_doppel();
                } else if self.rng.rn2(3) == 0 {
                    mndx = self.rng.rn1(
                        i32::from(PM_APPRENTICE - PM_STUDENT) + 1,
                        i32::from(PM_STUDENT),
                    ) as i16;
                    if mndx == self.urole.guardnum {
                        mndx = NON_PM;
                    }
                } else {
                    let mut tryct = 5;
                    loop {
                        mndx = self
                            .rng
                            .rn1(i32::from(SPECIAL_PM - LOW_PM), i32::from(LOW_PM))
                            as i16;
                        let m = &self.monsters[mndx as usize];
                        if m.humanoid() && m.polyok() {
                            break;
                        }
                        tryct -= 1;
                        if tryct == 0 {
                            break;
                        }
                    }
                    if tryct == 0 {
                        mndx = NON_PM;
                    }
                }
            }
            PM_CHAMELEON => {
                if self.rng.rn2(3) == 0 {
                    mndx = self.pick_animal();
                }
            }
            PM_VLAD_THE_IMPALER | PM_VAMPIRE_LEADER | PM_VAMPIRE => {
                mndx = self.pickvampshape(mon);
            }
            NON_PM => {
                assert!(
                    self.which_armor(mon, W_ARM).is_none(),
                    "dragon armor forms are not ported yet"
                );
            }
            _ => {}
        }
        if mndx == NON_PM {
            let mut tryct = 50;
            loop {
                mndx = self
                    .rng
                    .rn1(i32::from(SPECIAL_PM - LOW_PM), i32::from(LOW_PM))
                    as i16;
                tryct -= 1;
                let retry = tryct > 0
                    && !self.validspecmon(mon, mndx)
                    && (tryct > 40
                        && self.rogue_level()
                        && !monsym_upper(&self.monsters[mndx as usize]));
                if !retry {
                    break;
                }
            }
        }
        mndx
    }

    /// Monster type `mndx` if shapechanger `mon` may take that form.
    /// C: mon.c:accept_newcham_form()
    fn accept_newcham_form(&self, mon: MonsterId, mndx: i16) -> Option<i16> {
        if mndx == NON_PM || self.genocided(mndx) {
            return None;
        }
        let mdat = &self.monsters[mndx as usize];
        if mdat.is_placeholder() {
            return None;
        }
        if mdat.is_mplayer() {
            return Some(mndx);
        }
        let cham = self.monsts.get(mon).cham;
        if mdat.is_shapeshifter() && (0..NUMMONS).contains(&cham) && cham == mndx {
            return Some(mndx);
        }
        mdat.polyok().then_some(mndx)
    }

    /// Changes monster `mon`'s gender to suit form `mdat`, or sometimes at
    /// random.
    /// C: mon.c:mgender_from_permonst()
    fn mgender_from_permonst(&mut self, mon: MonsterId, mdat: i16) {
        let ptr = self.monsters[mdat as usize];
        let cham = self.monsts.get(mon).cham;
        let vampshifter = matches!(cham, PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER);
        if ptr.is_male() {
            self.monsts.get_mut(mon).female = false;
        } else if ptr.is_female() {
            self.monsts.get_mut(mon).female = true;
        } else if !ptr.is_neuter() && self.rng.rn2(10) == 0 && !(ptr.is_vampire() || vampshifter) {
            let m = self.monsts.get_mut(mon);
            m.female = !m.female;
        }
    }

    /// Gives shapechanger `mon` form `mdat`, or a new random form for
    /// `None`; true if it changed.
    ///
    /// C also handles monsters that are not shapechangers, with messages
    /// and the effects on gear and on the hero; this is the part a new
    /// monster, without gear, needs.
    /// C: mon.c:newcham()
    pub fn newcham(&mut self, mon: MonsterId, mdat: Option<i16>) -> bool {
        let m = self.monsts.get(mon);
        assert!(
            m.minvent.is_none() && m.wormno == 0 && m.m_ap_type == 0 && !m.mleashed,
            "changing the form of a monster with gear, a tail or a disguise is not ported yet"
        );
        assert!(
            m.cham != NON_PM,
            "polymorphing non-shapechangers is not ported yet"
        );
        let olddata = m.data;
        let mdat = match mdat {
            None => {
                let mut mdat = None;
                let rogue = self.rogue_level();
                for tryct in (1..=20).rev() {
                    let mndx = self.select_newcham_form(mon);
                    mdat = self.accept_newcham_form(mon, mndx);
                    if tryct > 15
                        && rogue
                        && mdat.is_some_and(|d| !monsym_upper(&self.monsters[d as usize]))
                    {
                        mdat = None;
                    }
                    if mdat.is_some() {
                        break;
                    }
                }
                let Some(mdat) = mdat else { return false };
                mdat
            }
            Some(mdat) => {
                if u16::from(self.mvitals[mdat as usize].mvflags) & crate::tables::ids::G_GENOD != 0
                {
                    return false;
                }
                mdat
            }
        };
        if mdat == olddata {
            return false;
        }
        self.mgender_from_permonst(mon, mdat);
        let m = self.monsts.get(mon);
        let (hpn, hpd) = (m.mhp, m.mhpmax);
        self.newmonhp(mon, mdat);
        let m = self.monsts.get_mut(mon);
        m.mhp = (i64::from(hpn) * i64::from(m.mhp) / i64::from(hpd)) as i32;
        if m.mhp < 0 || m.mhp > m.mhpmax {
            m.mhp = m.mhpmax;
        }
        if m.mhp == 0 {
            m.mhp = 1;
        }
        m.set_mon_data(&self.monsters, mdat);
        let old_light = self.monsters[olddata as usize].emits_light();
        let new_light = self.monsters[mdat as usize].emits_light();
        if old_light != new_light {
            // It used to give light and now doesn't, or the other way
            // round, or its range changed.
            use crate::light::{LS_MONSTER, LightId};
            if old_light != 0 {
                self.del_light_source(LS_MONSTER, LightId::Monster(mon));
            }
            if new_light != 0 {
                let m = self.monsts.get(mon);
                let (x, y) = (m.mx, m.my);
                self.new_light_source(x, y, new_light as i16, LS_MONSTER, LightId::Monster(mon));
            }
        }
        let new_invisible = self.monsters[mdat as usize].pm_invisible();
        let old_invisible = self.monsters[olddata as usize].pm_invisible();
        let m = self.monsts.get_mut(mon);
        if !m.perminvis || old_invisible {
            m.perminvis = new_invisible;
        }
        m.minvis = if m.invis_blkd { false } else { m.perminvis };
        if m.mundetected {
            self.hideunder(mon);
        }
        if mdat == PM_LONG_WORM {
            let wormno = self.get_wormno();
            self.monsts.get_mut(mon).wormno = wormno;
            if wormno != 0 {
                let segs = self.rng.rn2(5);
                self.initworm(mon, segs);
                let m = self.monsts.get(mon);
                let (mx, my) = (m.mx, m.my);
                self.place_worm_tail_randomly(mon, mx, my);
            }
        }
        let m = self.monsts.get_mut(mon);
        m.meverseen = false;
        if m.cham == NON_PM && self.monsters[mdat as usize].symbol == S_VAMPIRE {
            m.cham = pm_to_cham(mdat);
        }
        // possibly_unwield(), mon_break_armor() and mselftouch() have
        // nothing to act on for a monster without gear.
        self.monsts.get_mut(mon).misc_worn_check |= I_SPECIAL;
        true
    }
}

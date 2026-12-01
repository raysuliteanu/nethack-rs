//! Monster creation (`makemon.c`): choosing monster types for the level, and
//! making monsters with their inventory.

use std::sync::OnceLock;

use crate::game::Game;
use crate::tables::ids::*;
use crate::tables::{MONSTERS, MonsterType};

/// C `ALIGNWEIGHT`: how strongly a dungeon's alignment favors monsters.
const ALIGNWEIGHT: i32 = 4;
/// C `A_NEUTRAL`.
const A_NEUTRAL: i8 = 0;
/// C `AM_*` alignment masks.
const AM_LAWFUL: i32 = 4;
const AM_NEUTRAL: i32 = 2;
const AM_CHAOTIC: i32 = 1;
/// C `MAXMCLASSES`: the number of monster classes.
const MAXMCLASSES: usize = crate::tables::ids::MAXMCLASSES as usize;

/// C `monmax_difficulty()`.
fn monmax_difficulty(levdif: i32, ulevel: i32) -> i32 {
    (levdif + ulevel) / 2
}

/// C `monmin_difficulty()`.
fn monmin_difficulty(levdif: i32) -> i32 {
    levdif / 6
}

/// C `sgn()`.
fn sgn(n: i32) -> i32 {
    n.signum()
}

/// C `init_mongen_order()`'s statics: the monsters before `SPECIAL_PM`
/// sorted by class and then difficulty, and each class's highest
/// frequency. They depend only on the compiled table, so they are computed
/// once per process, as C does.
struct MongenOrder {
    order: Vec<i32>,
    mclass_maxf: [i8; MAXMCLASSES],
}

/// C `sizeof(int)`: the element size of C's `mongen_order[]`.
const C_INT_SIZE: usize = 4;

/// C: makemon.c:init_mongen_order()
/// C: makemon.c:cmp_init_mongen_order()
fn mongen_order() -> &'static MongenOrder {
    static ORDER: OnceLock<MongenOrder> = OnceLock::new();
    ORDER.get_or_init(|| {
        let mut order: Vec<i32> = (0..i32::from(NUMMONS)).collect();
        let mut mclass_maxf = [0i8; MAXMCLASSES];
        for m in &MONSTERS[..NUMMONS as usize] {
            let freq = (m.geno & G_FREQ) as i8;
            let class = m.symbol as usize;
            if freq > mclass_maxf[class] {
                mclass_maxf[class] = freq;
            }
        }
        let key = |i: &i32| {
            let m = &MONSTERS[*i as usize];
            i32::from(m.difficulty) | (i32::from(m.symbol) << 8)
        };
        crate::c_qsort::c_qsort(&mut order[..SPECIAL_PM as usize], C_INT_SIZE, |a, b| {
            key(a) - key(b)
        });
        MongenOrder { order, mclass_maxf }
    })
}

impl MonsterType {
    /// C `montooweak()`.
    fn montooweak(&self, lev: i32) -> bool {
        i32::from(self.difficulty) < lev
    }

    /// C `montoostrong()`.
    fn montoostrong(&self, lev: i32) -> bool {
        i32::from(self.difficulty) > lev
    }
}

impl Game {
    /// C `Inhell`: whether the hero is in Gehennom.
    pub fn inhell(&self) -> bool {
        self.topology.in_hell(self.hero.level)
    }

    /// Whether monster type `ptr` is the elemental native to the hero's
    /// elemental plane.
    /// C: makemon.c:is_home_elemental()
    pub fn is_home_elemental(&self, ptr: &MonsterType) -> bool {
        if ptr.symbol != S_ELEMENTAL {
            return false;
        }
        let uz = self.hero.level;
        let plane = match ptr.monsndx() {
            PM_AIR_ELEMENTAL => "air",
            PM_FIRE_ELEMENTAL => "fire",
            PM_EARTH_ELEMENTAL => "earth",
            PM_WATER_ELEMENTAL => "water",
            _ => return false,
        };
        self.topology.is_named(uz, plane)
    }

    /// Whether monster type `ptr` cannot live on the hero's elemental
    /// plane.
    /// C: makemon.c:wrong_elem_type()
    fn wrong_elem_type(&self, ptr: &MonsterType) -> bool {
        let uz = self.hero.level;
        let topology = &self.topology;
        if ptr.symbol == S_ELEMENTAL {
            !self.is_home_elemental(ptr)
        } else if topology.is_named(uz, "earth") {
            false
        } else if topology.is_named(uz, "water") {
            !ptr.is_swimmer()
        } else if topology.is_named(uz, "fire") {
            !ptr.pm_resistance(MR_FIRE)
        } else if topology.is_named(uz, "air") {
            !(ptr.is_flyer() && ptr.symbol != S_TRAPPER)
                && !ptr.is_floater()
                && !ptr.amorphous()
                && !ptr.noncorporeal()
                && !ptr.is_whirly()
        } else {
            false
        }
    }

    /// Whether monster type `mndx` is too rare for random generation here.
    /// C: makemon.c:uncommon()
    fn uncommon(&self, mndx: usize) -> bool {
        let m = &self.monsters[mndx];
        if m.geno & (G_NOGEN | G_UNIQ) != 0 {
            return true;
        }
        if u16::from(self.mvitals[mndx].mvflags) & G_GONE != 0 {
            return true;
        }
        if self.inhell() {
            m.alignment > A_NEUTRAL
        } else {
            m.geno & G_HELL != 0
        }
    }

    /// How much the level's alignment favors monster type `ptr` (0-5).
    /// C caches the special-level lookup by turn in statics, which the port
    /// keeps in `align_shift_cache`. The cache ignores the level, which is
    /// upstream bug UB-008; this is bug-compatible with C.
    /// C: makemon.c:align_shift()
    fn align_shift(&mut self, ptr: &MonsterType) -> i32 {
        let uz = self.hero.level;
        let lev = match self.align_shift_cache {
            Some((moves, lev)) if moves == self.moves => lev,
            _ => {
                let lev = self.topology.is_special(uz).map(|level| level.address);
                self.align_shift_cache = Some((self.moves, lev));
                lev
            }
        };
        let align = match lev {
            Some(lev) => self.topology.generation_alignment(lev),
            None => crate::dungeon_init::alignment_mask(
                self.topology.dungeons[uz.dungeon as usize]
                    .definition
                    .flags
                    .alignment,
            ),
        };
        let maligntyp = i32::from(ptr.alignment);
        match align {
            AM_LAWFUL => (maligntyp + 20) / (2 * ALIGNWEIGHT),
            AM_NEUTRAL => (20 - maligntyp.abs()) / ALIGNWEIGHT,
            AM_CHAOTIC => (-(maligntyp - 20)) / (2 * ALIGNWEIGHT),
            _ => 0,
        }
    }

    /// 3 if monster type `ptr` resists the level's heat or cold, else 0.
    /// C: makemon.c:temperature_shift()
    fn temperature_shift(&self, ptr: &MonsterType) -> i32 {
        let temperature = self.level.temperature;
        if temperature != 0 && ptr.pm_resistance(if temperature > 0 { MR_FIRE } else { MR_COLD }) {
            3
        } else {
            0
        }
    }

    /// C: makemon.c:rndmonst()
    pub fn rndmonst(&mut self) -> Option<i16> {
        self.rndmonst_adj(0, 0)
    }

    /// A random monster type suitable for the hero's level, with the
    /// difficulty range shifted by `minadj` and `maxadj`, or `None` if no
    /// common type fits.
    /// C: makemon.c:rndmonst_adj()
    pub fn rndmonst_adj(&mut self, minadj: i32, maxadj: i32) -> Option<i16> {
        let uz = self.hero.level;
        if uz.dungeon == self.topology.special_dungeons.quest
            && self.rng.rn2(7) != 0
            && let Some(ptr) = self.qt_montype()
        {
            return Some(ptr);
        }
        let zlevel = self.level_difficulty();
        let minmlev = monmin_difficulty(zlevel) + minadj;
        let maxmlev = monmax_difficulty(zlevel, self.hero.ulevel) + maxadj;
        let upper = self.topology.is_named(uz, "rogue");
        let elemlevel = self.topology.in_endgame(uz) && !self.topology.is_named(uz, "astral");
        let inhell = self.inhell();

        let mut totalweight = 0;
        let mut selected = None;
        for mndx in LOW_PM as usize..SPECIAL_PM as usize {
            let ptr = self.monsters[mndx];
            if ptr.montooweak(minmlev) || ptr.montoostrong(maxmlev) {
                continue;
            }
            let monsym = crate::tables::DEF_MONSYMS[ptr.symbol as usize].sym as u8;
            if upper && !monsym.is_ascii_uppercase() {
                continue;
            }
            if elemlevel && self.wrong_elem_type(&ptr) {
                continue;
            }
            if self.uncommon(mndx) {
                continue;
            }
            if inhell && ptr.geno & G_NOHELL != 0 {
                continue;
            }
            let mut weight = i32::from(ptr.geno & G_FREQ) + self.align_shift(&ptr);
            weight += self.temperature_shift(&ptr);
            if !(0..=127).contains(&weight) {
                // C reports this with impossible().
                weight = 0;
            }
            if weight > 0 {
                totalweight += weight;
                if self.rng.rn2(totalweight) < weight {
                    selected = Some(mndx);
                }
            }
        }
        match selected {
            Some(mndx) if !self.uncommon(mndx) => Some(mndx as i16),
            _ => None,
        }
    }

    /// A monster type of class `class` for the level; see
    /// [`Game::mkclass_aligned`].
    /// C: makemon.c:mkclass()
    pub fn mkclass(&mut self, class: i8, spc: u16) -> Option<i16> {
        self.mkclass_aligned(class, spc, crate::artifact::A_NONE)
    }

    /// A random monster type of class `class` (of alignment `atyp` unless
    /// `A_NONE`), favoring weaker ones; `spc` holds `mons[].geno` bits to
    /// allow anyway, and `G_IGNORE` to allow genocided types.
    ///
    /// C reports a bad class or an empty one with impossible().
    /// C: makemon.c:mkclass_aligned()
    pub fn mkclass_aligned(&mut self, class: i8, spc: u16, atyp: i8) -> Option<i16> {
        let maxmlev = self.level_difficulty() >> 1;
        let gehennom = self.inhell();
        if class < 1 || class as usize >= MAXMCLASSES {
            return None;
        }
        let mongen = mongen_order();
        let monsi = |i: usize| mongen.order[i] as usize;
        let zero_freq_for_entire_class = mongen.mclass_maxf[class as usize] == 0;
        let special = SPECIAL_PM as usize;
        let mut first = LOW_PM as usize;
        while first < special && self.monsters[monsi(first)].symbol != class {
            first += 1;
        }
        if first == special {
            return None;
        }
        let mut mv_mask = G_GONE;
        let mut spc = spc;
        if spc & G_IGNORE != 0 {
            mv_mask = 0;
            spc &= !G_IGNORE;
        }

        let mut nums = vec![0i32; special + 1];
        let mut num = 0;
        let mut last = first;
        while last < special && self.monsters[monsi(last)].symbol == class {
            let m = monsi(last);
            if atyp != crate::artifact::A_NONE
                && sgn(i32::from(self.monsters[m].alignment)) != sgn(i32::from(atyp))
            {
                last += 1;
                continue;
            }
            let mut gn_mask = G_NOGEN | G_UNIQ;
            if self.rng.rn2(9) != 0 || class == S_LICH {
                gn_mask |= if gehennom { G_NOHELL } else { G_HELL };
            }
            gn_mask &= !spc;
            if self.mk_gen_ok(m, mv_mask, gn_mask) {
                if num != 0
                    && self.monsters[m].montoostrong(maxmlev)
                    && self.monsters[m].difficulty > self.monsters[monsi(last - 1)].difficulty
                    && self.rng.rn2(2) != 0
                {
                    break;
                }
                let mut k = i32::from(self.monsters[m].geno & G_FREQ);
                if k == 0 && zero_freq_for_entire_class {
                    k = 1;
                }
                if k > 0 {
                    let ptr = self.monsters[m];
                    nums[m] = k + 1 - i32::from(self.adj_lev(&ptr) > self.hero.ulevel * 2);
                    num += nums[m];
                }
            }
            last += 1;
        }
        if num == 0 {
            return None;
        }
        let mut num = self.rng.rnd(num);
        while first < last {
            num -= nums[monsi(first)];
            if num <= 0 {
                break;
            }
            first += 1;
        }
        (nums[monsi(first)] != 0).then_some(monsi(first) as i16)
    }

    /// Whether `mkclass()` may pick monster type `mndx`.
    /// C: makemon.c:mk_gen_ok()
    fn mk_gen_ok(&self, mndx: usize, mvflagsmask: u16, genomask: u16) -> bool {
        let ptr = &self.monsters[mndx];
        u16::from(self.mvitals[mndx].mvflags) & mvflagsmask == 0
            && ptr.geno & genomask == 0
            && !ptr.is_placeholder()
            && ptr.index != i32::from(PM_MAIL_DAEMON)
    }

    /// Monster type `ptr`'s level, adjusted for the level's difficulty and
    /// the hero's experience level.
    /// C: makemon.c:adj_lev()
    pub fn adj_lev(&self, ptr: &MonsterType) -> i32 {
        let mlevel = i32::from(ptr.level);
        if ptr.index == i32::from(PM_WIZARD_OF_YENDOR) {
            let died = i32::from(self.mvitals[PM_WIZARD_OF_YENDOR as usize].died);
            return (mlevel + died).min(49);
        }
        if mlevel > 49 {
            return 50;
        }
        let mut tmp = mlevel;
        let tmp2 = self.level_difficulty() - mlevel;
        if tmp2 < 0 {
            tmp -= 1;
        } else {
            tmp += tmp2 / 5;
        }
        let tmp2 = self.hero.ulevel - mlevel;
        if tmp2 > 0 {
            tmp += tmp2 / 4;
        }
        let limit = ((3 * mlevel) / 2).min(49);
        if tmp > limit { limit } else { tmp.max(0) }
    }

    /// A random quest enemy type for the hero's role.
    /// C: questpgr.c:qt_montype()
    pub fn qt_montype(&mut self) -> Option<i16> {
        let (num, sym) = if self.rng.rn2(5) != 0 {
            (self.urole.enemy1num, self.urole.enemy1sym)
        } else {
            (self.urole.enemy2num, self.urole.enemy2sym)
        };
        if num != NON_PM
            && self.rng.rn2(5) != 0
            && u16::from(self.mvitals[num as usize].mvflags) & G_GENOD == 0
        {
            return Some(num);
        }
        self.mkclass(sym, 0)
    }
}

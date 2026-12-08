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
            // Upstream bug UB-016: bug-compatible with C, whose dungeon
            // alignment is always none here.
            None => self.topology.dungeon_flags_align(uz),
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

/// C `MAXMONNO`: how many of a monster type can be born, by default.
const MAXMONNO: i32 = 120;
/// C `A_LAWFUL`.
const A_LAWFUL: i32 = 1;
/// C `M_AP_*`: what a mimic looks like.
pub const M_AP_NOTHING: u8 = 0;
pub const M_AP_FURNITURE: u8 = 1;
pub const M_AP_OBJECT: u8 = 2;
/// C `M_SEEN_NOTHING`.
const M_SEEN_NOTHING: u64 = 0;
/// C `C(MAXOCLASSES)` pseudo-class entries of `syms[]`: mimic furniture.
const MAXOCLASSES_SYM: i8 = MAXOCLASSES;

/// C `syms[]` (`makemon.c`): what a mimic outside a shop pretends to be.
const MIMIC_SYMS: [i8; 17] = [
    MAXOCLASSES_SYM,
    MAXOCLASSES_SYM,
    RING_CLASS,
    WAND_CLASS,
    WEAPON_CLASS,
    FOOD_CLASS,
    COIN_CLASS,
    SCROLL_CLASS,
    POTION_CLASS,
    ARMOR_CLASS,
    AMULET_CLASS,
    TOOL_CLASS,
    ROCK_CLASS,
    GEM_CLASS,
    SPBOOK_CLASS,
    S_MIMIC_DEF,
    S_MIMIC_DEF,
];

/// C `ghostnames[]` (`do_name.c`).
const GHOSTNAMES: [&str; 34] = [
    "Adri",
    "Andries",
    "Andreas",
    "Bert",
    "David",
    "Dirk",
    "Emile",
    "Frans",
    "Fred",
    "Greg",
    "Hether",
    "Jay",
    "John",
    "Jon",
    "Karnov",
    "Kay",
    "Kenny",
    "Kevin",
    "Maud",
    "Michiel",
    "Mike",
    "Peter",
    "Robert",
    "Ron",
    "Tom",
    "Wilmar",
    "Nick Danger",
    "Phoenix",
    "Jiro",
    "Mizue",
    "Stephan",
    "Lance Braccus",
    "Shadowhawk",
    "Murphy",
];

/// C `golemhp()`: a golem type's fixed hit points.
/// C: makemon.c:golemhp()
pub fn golemhp(type_: i16) -> i32 {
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

/// How many of monster type `mndx` can be born.
/// C: makemon.c:mbirth_limit()
pub fn mbirth_limit(mndx: i16) -> i32 {
    match mndx {
        PM_NAZGUL => 9,
        PM_ERINYS => 3,
        _ => MAXMONNO,
    }
}

impl Game {
    fn mon(&self, id: crate::game::MonsterId) -> &crate::monst::Monst {
        self.monsts.get(id)
    }

    fn mon_mut(&mut self, id: crate::game::MonsterId) -> &mut crate::monst::Monst {
        self.monsts.get_mut(id)
    }

    pub(crate) fn mon_data(&self, id: crate::game::MonsterId) -> MonsterType {
        self.monsters[self.mon(id).data as usize]
    }

    /// Counts a birth of monster type `mndx` (with `tally`) and makes it
    /// extinct when it reaches its limit or is unique; true if one may be
    /// made.
    /// C: makemon.c:propagate()
    pub fn propagate(&mut self, mndx: i16, tally: bool, ghostly: bool) -> bool {
        let lim = mbirth_limit(mndx);
        let i = mndx as usize;
        let gone = u16::from(self.mvitals[i].mvflags) & G_GONE != 0;
        let result = i32::from(self.mvitals[i].born) < lim && !gone;
        let geno = self.monsters[i].geno;
        if geno & G_UNIQ != 0 && mndx != PM_HIGH_CLERIC {
            self.mvitals[i].mvflags |= G_EXTINCT as u8;
        }
        if self.mvitals[i].born < 255 && tally && (!ghostly || result) {
            self.mvitals[i].born += 1;
        }
        if i32::from(self.mvitals[i].born) >= lim
            && geno & G_NOGEN == 0
            && u16::from(self.mvitals[i].mvflags) & G_EXTINCT == 0
        {
            self.mvitals[i].mvflags |= G_EXTINCT as u8;
        }
        result
    }

    /// Sets a new monster's level and hit points for type `mndx`.
    /// C: makemon.c:newmonhp()
    pub fn newmonhp(&mut self, mon: crate::game::MonsterId, mndx: i16) {
        let ptr = self.monsters[mndx as usize];
        let m_lev = self.adj_lev(&ptr);
        let mut basehp = 0;
        let mut m_lev = m_lev;
        let mut hp;
        if ptr.is_golem() {
            hp = golemhp(mndx);
        } else if ptr.is_rider() {
            basehp = 10;
            hp = self.rng.d(basehp, 8);
        } else if ptr.level > 49 {
            hp = 2 * (i32::from(ptr.level) - 6);
            m_lev = hp / 4;
        } else if ptr.symbol == S_DRAGON && mndx >= PM_GRAY_DRAGON {
            basehp = m_lev;
            hp = if self.topology.in_endgame(self.hero.level) {
                8 * basehp
            } else {
                4 * basehp + self.rng.d(basehp, 4)
            };
        } else if m_lev == 0 {
            basehp = 1;
            hp = self.rng.rnd(4);
        } else {
            basehp = m_lev;
            hp = self.rng.d(basehp, 8);
            if self.is_home_elemental(&ptr) {
                hp *= 3;
            }
        }
        let m = self.mon_mut(mon);
        m.m_lev = m_lev as u8;
        m.mhp = hp;
        m.mhpmax = hp;
        if m.mhpmax == basehp {
            m.mhpmax += 1;
            m.mhp = m.mhpmax;
        }
    }

    /// C `quest_mon_represents_role()`.
    fn quest_mon_represents_role(&self, ptr: &MonsterType, role_pm: i16) -> bool {
        ptr.symbol == S_HUMAN
            && self.urole.mnum == role_pm
            && (ptr.sound == MS_LEADER || ptr.sound == MS_NEMESIS)
    }

    /// The quest artifact (0) or the role's leader, nemesis or guardian
    /// monster type (`MS_*`).
    /// C: questpgr.c:quest_info()
    pub fn quest_info(&self, typ: u8) -> i16 {
        match typ {
            0 => self.urole.questarti,
            MS_LEADER => self.urole.ldrnum,
            MS_NEMESIS => self.urole.neminum,
            MS_GUARDIAN => self.urole.guardnum,
            _ => 0,
        }
    }

    /// Whether monster type `ptr` would be peaceful toward the hero.
    /// C: makemon.c:peace_minded()
    pub fn peace_minded(&mut self, ptr: &MonsterType) -> bool {
        let mal = i32::from(ptr.alignment);
        let ual = i32::from(self.hero.ualign.type_);
        if ptr.always_peaceful() {
            return true;
        }
        if ptr.always_hostile() {
            return false;
        }
        if ptr.sound == MS_LEADER || ptr.sound == MS_GUARDIAN {
            return true;
        }
        if ptr.sound == MS_NEMESIS {
            return false;
        }
        if ptr.index == i32::from(PM_ERINYS) {
            return self.hero.ualign.abuse == 0;
        }
        if ptr.race_peaceful(self.urace.lovemask) {
            return true;
        }
        if ptr.race_hostile(self.urace.hatemask) {
            return false;
        }
        if sgn(mal) != sgn(ual) {
            return false;
        }
        if mal < i32::from(A_NEUTRAL) && self.hero.uhave.amulet {
            return false;
        }
        if ptr.is_minion() {
            return self.hero.ualign.record >= 0;
        }
        let record = self.hero.ualign.record.max(-15);
        self.rng.rn2(16 + record) != 0 && self.rng.rn2(2 + mal.abs()) != 0
    }

    /// Sets how killing monster `mon` changes the hero's alignment record.
    /// C: makemon.c:set_malign()
    pub fn set_malign(&mut self, mon: crate::game::MonsterId) {
        let m = self.mon(mon);
        let ptr = self.monsters[m.data as usize];
        let mut mal = i32::from(ptr.alignment);
        if m.ispriest || m.isminion {
            // Some monsters have individual alignments.
            let extra = m.mextra.as_ref();
            if m.ispriest
                && let Some(epri) = extra.and_then(|x| x.epri)
            {
                mal = i32::from(epri.shralign);
            } else if m.isminion
                && let Some(emin) = extra.and_then(|x| x.emin)
            {
                mal = i32::from(emin.min_align);
            }
            // Unless the alignment is none, -5, 0 or 5.
            if mal != i32::from(crate::artifact::A_NONE) {
                mal *= 5;
            }
        }
        let coaligned = sgn(mal) == sgn(i32::from(self.hero.ualign.type_));
        let peaceful = m.mpeaceful;
        let absmal = mal.abs();
        let malign = if ptr.sound == MS_LEADER {
            -20
        } else if mal == i32::from(crate::artifact::A_NONE) {
            if peaceful { 0 } else { 20 }
        } else if ptr.always_peaceful() {
            if peaceful {
                -3 * absmal.max(5)
            } else {
                3 * absmal.max(5)
            }
        } else if ptr.always_hostile() {
            if coaligned { 0 } else { absmal.max(5) }
        } else if coaligned {
            if peaceful {
                -3 * absmal.max(3)
            } else {
                absmal.max(3)
            }
        } else {
            absmal
        };
        self.mon_mut(mon).malign = malign as i8;
    }

    /// Puts monster `mon` at (`x`, `y`) on the map.
    ///
    /// C reports a bad position or an occupied one with impossible().
    /// C: steed.c:place_monster()
    pub fn place_monster(&mut self, mon: crate::game::MonsterId, x: i16, y: i16) {
        let m = self.mon_mut(mon);
        m.mx = x;
        m.my = y;
        m.mstate = crate::monst::MON_FLOOR;
        self.level.mon_at[x as usize * crate::level::ROWNO + y as usize] = Some(mon);
    }

    /// Gives free object `obj` to monster `mon`; true if it merged into a
    /// stack (and `obj` is gone).
    ///
    /// C also handles thrown, kicked, unpaid and lit objects, and makes an
    /// unseen monster's new object unknown; the monsters made so far are
    /// all unseen (vision is not ported yet) and their objects new.
    /// C: steal.c:mpickobj()
    pub fn mpickobj(&mut self, mon: crate::game::MonsterId, obj: crate::game::ObjectId) -> bool {
        let o = self.objs.get(obj);
        assert!(
            !o.unpaid && !o.lamplit,
            "picking up unpaid or lit objects is not ported yet"
        );
        self.objs.get_mut(obj).no_charge = false;
        if self.mon(mon).mtame == 0 {
            self.unknow_object(obj);
            let o = self.objs.get_mut(obj);
            const LOST_THROWN: u8 = 1;
            const LOST_DROPPED: u8 = 2;
            const LOST_STOLEN: u8 = 3;
            if o.how_lost == LOST_THROWN {
                o.how_lost = LOST_STOLEN;
            } else if o.how_lost == LOST_DROPPED {
                o.how_lost = 0;
            }
        }
        self.add_to_minv(mon, obj)
    }

    /// Gives monster `mon` a new object of type `otyp`, suited to it; the
    /// object, unless it merged into one it had.
    /// C: makemon.c:mongets()
    pub fn mongets(
        &mut self,
        mon: crate::game::MonsterId,
        otyp: i16,
    ) -> Option<crate::game::ObjectId> {
        if otyp == 0 {
            return None;
        }
        let obj = self.mksobj(otyp, true, false);
        let ptr = self.mon_data(mon);
        let lminion = ptr.is_minion() && self.mon_aligntyp(mon) == A_LAWFUL as i8;
        if ptr.symbol == S_DEMON {
            if self.objs.get(obj).blessed {
                self.curse(obj);
            }
        } else if lminion {
            let o = self.objs.get_mut(obj);
            o.cursed = false;
            if o.spe < 0 {
                o.spe = 0;
            }
            o.oerodeproof = true;
            o.oeroded = 0;
            o.oeroded2 = 0;
        } else if ptr.is_mplayer() && self.is_sword(obj) {
            let spe = 3 + self.rng.rn2(4);
            self.objs.get_mut(obj).spe = spe as i8;
        }
        let o = self.objs.get_mut(obj);
        match o.otyp {
            CANDELABRUM_OF_INVOCATION => {
                o.spe = 0;
                o.age = 0;
                o.lamplit = false;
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
        if ptr.is_prince() {
            if o.oclass == WEAPON_CLASS && o.spe < 1 {
                o.spe = 1;
            } else if o.oclass == ARMOR_CLASS && o.spe < 0 {
                o.spe = 0;
            }
        }
        if self.mpickobj(mon, obj) {
            None
        } else {
            Some(obj)
        }
    }

    /// C `mon_aligntyp()`: a monster's alignment, its minion alignment if
    /// it is one.
    pub fn mon_aligntyp(&self, mon: crate::game::MonsterId) -> i8 {
        let m = self.mon(mon);
        let extra = m.mextra.as_ref();
        let algn = if m.ispriest {
            extra
                .and_then(|x| x.epri)
                .expect("a priest has EPRI")
                .shralign
        } else if m.isminion {
            extra
                .and_then(|x| x.emin)
                .expect("a minion has EMIN")
                .min_align
        } else {
            self.monsters[m.data as usize].alignment
        };
        if algn == crate::artifact::A_NONE {
            crate::artifact::A_NONE
        } else {
            algn.signum()
        }
    }

    /// C macro: obj.h:is_sword()
    fn is_sword(&self, obj: crate::game::ObjectId) -> bool {
        let o = self.objs.get(obj);
        let skill = self.objects.classes[o.otyp as usize].subtyp;
        o.oclass == WEAPON_CLASS && (P_SHORT_SWORD..=P_SABER).contains(&skill)
    }

    /// Gives monster `mon` a stack of `otyp` to throw, 3 to `oquan` + 2.
    /// C: makemon.c:m_initthrow()
    fn m_initthrow(&mut self, mon: crate::game::MonsterId, otyp: i16, oquan: i32) {
        let obj = self.mksobj(otyp, true, false);
        let quan = i64::from(self.rng.rn1(oquan, 3));
        self.objs.get_mut(obj).quan = quan;
        self.objs.get_mut(obj).owt = self.weight(obj) as u32;
        if otyp == ORCISH_ARROW {
            self.objs.get_mut(obj).otrapped = true;
        }
        self.mpickobj(mon, obj);
    }

    /// Gives monster `mon` `amount` gold.
    /// C: makemon.c:mkmonmoney()
    pub fn mkmonmoney(&mut self, mon: crate::game::MonsterId, amount: i64) {
        if amount > 0 {
            let gold = self.mksobj(GOLD_PIECE, false, false);
            self.objs.get_mut(gold).quan = amount;
            self.objs.get_mut(gold).owt = self.weight(gold) as u32;
            self.add_to_minv(mon, gold);
        }
    }

    /// The first object of monster `mon` worn in slot `flag` (`W_*`).
    /// C: worn.c:which_armor()
    pub fn which_armor(
        &self,
        mon: crate::game::MonsterId,
        flag: i64,
    ) -> Option<crate::game::ObjectId> {
        self.objs
            .nobj_chain(self.mon(mon).minvent)
            .into_iter()
            .find(|&o| self.objs.get(o).owornmask & flag != 0)
    }

    /// C: do_wear.c:hard_helmet()
    fn hard_helmet(&self, obj: Option<crate::game::ObjectId>) -> bool {
        let Some(obj) = obj else { return false };
        let o = self.objs.get(obj);
        let class = &self.objects.classes[o.otyp as usize];
        let is_helmet = o.oclass == ARMOR_CLASS && class.subtyp == ARM_HELM;
        is_helmet && ((IRON..=MITHRIL).contains(&class.material) || self.is_crackable(obj))
    }

    /// A minion of `alignment` roaming the level, as the Astral Plane's and
    /// Sanctum's priests and angels are.
    /// C: priest.c:mk_roamer()
    pub(crate) fn mk_roamer(
        &mut self,
        ptr: Option<i16>,
        alignment: i8,
        x: i16,
        y: i16,
        peaceful: bool,
    ) -> Option<crate::game::MonsterId> {
        use crate::tables::ids::{MM_ADJACENTOK, MM_EMIN, MM_NOMSG};
        let coaligned = self.hero.ualign.type_ == alignment;
        if let Some(m) = self.m_at(x, y) {
            // Insurance.
            self.rloc(m);
        }
        let roamer = self.makemon(ptr, x, y, MM_ADJACENTOK | MM_EMIN | MM_NOMSG)?;
        let m = self.monsts.get_mut(roamer);
        let emin = m
            .mextra
            .as_mut()
            .and_then(|x| x.emin.as_mut())
            .expect("MM_EMIN made EMIN");
        emin.min_align = alignment;
        emin.renegade = coaligned && !peaceful;
        m.ispriest = false;
        m.isminion = true;
        m.mon_learns_traps(crate::tables::ids::ALL_TRAPS);
        m.mpeaceful = peaceful;
        m.msleeping = false;
        // Peaceful may have changed.
        self.set_malign(roamer);
        Some(roamer)
    }

    /// A random alignment other than `alignment`.
    /// C: sp_lev.c:noncoalignment()
    pub(crate) fn noncoalignment(&mut self, alignment: i8) -> i8 {
        let k = self.rng.rn2(2) != 0;
        if alignment == 0 {
            if k { -1 } else { 1 }
        } else if k {
            -alignment
        } else {
            0
        }
    }

    /// Whether monster `mon` cannot teleport on this level.
    /// C: teleport.c:noteleport_level()
    /// C: teleport.c:m_blocks_teleporting()
    /// C: mon.c:get_iter_mons()
    fn noteleport_level(&self, mon: crate::game::MonsterId) -> bool {
        let ptr = self.mon_data(mon);
        // The demon court in Gehennom keeps others from teleporting.
        if self.inhell() && !(ptr.is_dlord() || ptr.is_dprince()) {
            let blocked = self
                .monsts
                .nmon_chain(self.level.monlist)
                .into_iter()
                .any(|id| {
                    let m = self.monsts.get(id);
                    // C DEADMONSTER() and mon_offmap()
                    let on_floor = m.mhp >= 1 && m.mstate == 0;
                    on_floor
                        && (self.monsters[m.data as usize].is_dlord()
                            || self.monsters[m.data as usize].is_dprince())
                });
            if blocked {
                return true;
            }
        }
        (self.level.noteleport && !ptr.is_covetous()) || self.level.stasis_until >= self.moves
    }

    /// C `rnd_item_ok`: the shared refusal of the three `rnd_*_item()`.
    fn monster_uses_items(&self, ptr: &MonsterType) -> bool {
        !(ptr.is_animal()
            || ptr.attacktype(AT_EXPL)
            || ptr.mindless()
            || ptr.symbol == S_GHOST
            || ptr.symbol == S_KOP)
    }

    /// A random defensive item for monster `mon`, or 0.
    /// C: muse.c:rnd_defensive_item()
    pub fn rnd_defensive_item(&mut self, mon: crate::game::MonsterId) -> i16 {
        let ptr = self.mon_data(mon);
        let difficulty = i32::from(self.monsters[ptr.index as usize].difficulty);
        if !self.monster_uses_items(&ptr) {
            return 0;
        }
        let mut trycnt = 0;
        loop {
            let roll = self.rng.rn2(
                8 + i32::from(difficulty > 3)
                    + i32::from(difficulty > 6)
                    + i32::from(difficulty > 8),
            );
            match roll {
                6 | 9 => {
                    if self.noteleport_level(mon) && {
                        trycnt += 1;
                        trycnt < 2
                    } {
                        continue;
                    }
                    if self.rng.rn2(3) == 0 {
                        return WAN_TELEPORTATION;
                    }
                    return SCR_TELEPORTATION;
                }
                0 | 1 => return SCR_TELEPORTATION,
                8 | 10 => {
                    if self.rng.rn2(3) == 0 {
                        return WAN_CREATE_MONSTER;
                    }
                    return SCR_CREATE_MONSTER;
                }
                2 => return SCR_CREATE_MONSTER,
                3 => return POT_HEALING,
                4 => return POT_EXTRA_HEALING,
                5 => {
                    return if ptr.index != i32::from(PM_PESTILENCE) {
                        POT_FULL_HEALING
                    } else {
                        POT_SICKNESS
                    };
                }
                7 => {
                    if self.topology.in_sokoban(self.hero.level) && self.rng.rn2(4) != 0 {
                        continue;
                    }
                    let m = self.mon(mon);
                    if ptr.is_floater() || m.isshk || m.isgd || m.ispriest {
                        return 0;
                    }
                    return WAN_DIGGING;
                }
                _ => return 0,
            }
        }
    }

    /// A random offensive item for monster `mon`, or 0.
    /// C: muse.c:rnd_offensive_item()
    pub fn rnd_offensive_item(&mut self, mon: crate::game::MonsterId) -> i16 {
        let ptr = self.mon_data(mon);
        let difficulty = i32::from(self.monsters[ptr.index as usize].difficulty);
        if !self.monster_uses_items(&ptr) {
            return 0;
        }
        if difficulty > 7 && self.rng.rn2(35) == 0 {
            return WAN_DEATH;
        }
        match self
            .rng
            .rn2(9 - i32::from(difficulty < 4) + 4 * i32::from(difficulty > 6))
        {
            0 => {
                let helmet = self.which_armor(mon, W_ARMH);
                if self.hard_helmet(helmet)
                    || ptr.amorphous()
                    || ptr.passes_walls()
                    || ptr.noncorporeal()
                    || ptr.unsolid()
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

    /// A random miscellaneous item for monster `mon`, or 0.
    ///
    /// C checks the hero's `See_invisible`; the hero's intrinsics are not
    /// ported yet, so the hero cannot see invisible.
    /// C: muse.c:rnd_misc_item()
    pub fn rnd_misc_item(&mut self, mon: crate::game::MonsterId) -> i16 {
        let ptr = self.mon_data(mon);
        let difficulty = i32::from(self.monsters[ptr.index as usize].difficulty);
        if !self.monster_uses_items(&ptr) {
            return 0;
        }
        if difficulty < 6 && self.rng.rn2(30) == 0 {
            return if self.rng.rn2(6) != 0 {
                POT_POLYMORPH
            } else {
                WAN_POLYMORPH
            };
        }
        let m = self.mon(mon);
        let vampshifter = matches!(m.cham, PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER);
        let (isgd, peaceful) = (m.isgd, m.mpeaceful);
        if self.rng.rn2(40) == 0 && !ptr.nonliving() && !vampshifter {
            return AMULET_OF_LIFE_SAVING;
        }
        let see_invisible = false;
        match self.rng.rn2(3) {
            0 => {
                if isgd {
                    return 0;
                }
                if self.rng.rn2(6) != 0 {
                    POT_SPEED
                } else {
                    WAN_SPEED_MONSTER
                }
            }
            1 => {
                if peaceful && !see_invisible {
                    return 0;
                }
                if self.rng.rn2(6) != 0 {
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

type MonId = crate::game::MonsterId;

impl Game {
    /// Gives an armed monster its weapons (and some its armor).
    /// C: makemon.c:m_initweap()
    fn m_initweap(&mut self, mon: MonId) {
        let ptr = self.mon_data(mon);
        let mm = ptr.monsndx();
        if self.topology.is_named(self.hero.level, "rogue") {
            return;
        }
        let mut handled = true;
        match ptr.symbol {
            S_GIANT => {
                if self.rng.rn2(2) != 0 {
                    self.mongets(mon, if mm != PM_ETTIN { BOULDER } else { CLUB });
                }
                if mm != PM_ETTIN && self.rng.rn2(5) == 0 {
                    let otyp = if self.rng.rn2(2) != 0 {
                        TWO_HANDED_SWORD
                    } else {
                        BATTLE_AXE
                    };
                    self.mongets(mon, otyp);
                }
            }
            S_HUMAN => self.m_initweap_human(mon, &ptr, mm),
            S_ANGEL => {
                if ptr.humanoid() {
                    let typ = if self.rng.rn2(3) != 0 {
                        LONG_SWORD
                    } else {
                        SILVER_MACE
                    };
                    let nam = if typ == LONG_SWORD {
                        "Sunsword"
                    } else {
                        "Demonbane"
                    };
                    let mut otmp = self.mksobj(typ, false, false);
                    let m = self.mon(mon);
                    let mal = if m.isminion {
                        m.mextra
                            .as_ref()
                            .and_then(|x| x.emin)
                            .map_or(0, |e| e.min_align)
                    } else {
                        ptr.alignment
                    };
                    if (self.rng.rn2(20) == 0 || ptr.is_lord()) && sgn(i32::from(mal)) == A_LAWFUL {
                        otmp = self.oname(otmp, nam, ONAME_RANDOM);
                    }
                    self.bless(otmp);
                    let spe = self.rng.rn2(4) + if typ == SILVER_MACE { 3 } else { 0 };
                    let o = self.objs.get_mut(otmp);
                    o.oerodeproof = true;
                    o.spe = spe as i8;
                    self.mpickobj(mon, otmp);
                    let shield = if self.rng.rn2(4) == 0 || ptr.is_lord() {
                        SHIELD_OF_REFLECTION
                    } else {
                        LARGE_SHIELD
                    };
                    let otmp = self.mksobj(shield, false, false);
                    let o = self.objs.get_mut(otmp);
                    o.oerodeproof = true;
                    o.spe = 0;
                    self.mpickobj(mon, otmp);
                }
            }
            S_HUMANOID => {
                if mm == PM_HOBBIT {
                    match self.rng.rn2(3) {
                        0 => {
                            self.mongets(mon, DAGGER);
                        }
                        1 => {
                            self.mongets(mon, ELVEN_DAGGER);
                        }
                        _ => {
                            self.mongets(mon, SLING);
                            let otyp = if self.rng.rn2(4) == 0 { FLINT } else { ROCK };
                            self.m_initthrow(mon, otyp, 6);
                        }
                    }
                    if self.rng.rn2(10) == 0 {
                        self.mongets(mon, ELVEN_MITHRIL_COAT);
                    }
                    if self.rng.rn2(10) == 0 {
                        self.mongets(mon, DWARVISH_CLOAK);
                    }
                } else if ptr.is_dwarf() {
                    if self.rng.rn2(7) != 0 {
                        self.mongets(mon, DWARVISH_CLOAK);
                    }
                    if self.rng.rn2(7) != 0 {
                        self.mongets(mon, IRON_SHOES);
                    }
                    if self.rng.rn2(4) == 0 {
                        self.mongets(mon, DWARVISH_SHORT_SWORD);
                        if self.rng.rn2(2) != 0 {
                            self.mongets(mon, DWARVISH_MATTOCK);
                        } else {
                            let otyp = if self.rng.rn2(2) != 0 {
                                AXE
                            } else {
                                DWARVISH_SPEAR
                            };
                            self.mongets(mon, otyp);
                            self.mongets(mon, DWARVISH_ROUNDSHIELD);
                        }
                        self.mongets(mon, DWARVISH_IRON_HELM);
                        if self.rng.rn2(3) == 0 {
                            self.mongets(mon, DWARVISH_MITHRIL_COAT);
                        }
                    } else {
                        let otyp = if self.rng.rn2(3) == 0 {
                            PICK_AXE
                        } else {
                            DAGGER
                        };
                        self.mongets(mon, otyp);
                    }
                }
            }
            S_KOP => {
                if self.rng.rn2(4) == 0 {
                    self.m_initthrow(mon, CREAM_PIE, 2);
                }
                if self.rng.rn2(3) == 0 {
                    let otyp = if self.rng.rn2(2) != 0 {
                        CLUB
                    } else {
                        RUBBER_HOSE
                    };
                    self.mongets(mon, otyp);
                }
            }
            S_ORC => {
                if self.rng.rn2(2) != 0 {
                    self.mongets(mon, ORCISH_HELM);
                }
                let kind = if mm != PM_ORC_CAPTAIN {
                    mm
                } else if self.rng.rn2(2) != 0 {
                    PM_MORDOR_ORC
                } else {
                    PM_URUK_HAI
                };
                match kind {
                    PM_MORDOR_ORC => {
                        for otyp in [SCIMITAR, ORCISH_SHIELD, KNIFE, ORCISH_CHAIN_MAIL] {
                            if self.rng.rn2(3) == 0 {
                                self.mongets(mon, otyp);
                            }
                        }
                    }
                    PM_URUK_HAI => {
                        for otyp in [ORCISH_CLOAK, ORCISH_SHORT_SWORD, IRON_SHOES] {
                            if self.rng.rn2(3) == 0 {
                                self.mongets(mon, otyp);
                            }
                        }
                        if self.rng.rn2(3) == 0 {
                            self.mongets(mon, ORCISH_BOW);
                            self.m_initthrow(mon, ORCISH_ARROW, 12);
                        }
                        if self.rng.rn2(3) == 0 {
                            self.mongets(mon, URUK_HAI_SHIELD);
                        }
                    }
                    _ => {
                        if mm != PM_ORC_SHAMAN && self.rng.rn2(2) != 0 {
                            let otyp = if mm == PM_GOBLIN || self.rng.rn2(2) == 0 {
                                ORCISH_DAGGER
                            } else {
                                SCIMITAR
                            };
                            self.mongets(mon, otyp);
                        }
                    }
                }
            }
            S_OGRE => {
                let chance = match mm {
                    PM_OGRE_TYRANT => 3,
                    PM_OGRE_LEADER => 6,
                    _ => 12,
                };
                let otyp = if self.rng.rn2(chance) == 0 {
                    BATTLE_AXE
                } else {
                    CLUB
                };
                self.mongets(mon, otyp);
            }
            S_TROLL => {
                if self.rng.rn2(2) == 0 {
                    let otyp = [RANSEUR, PARTISAN, GLAIVE, SPETUM][self.rng.rn2(4) as usize];
                    self.mongets(mon, otyp);
                }
            }
            S_KOBOLD => {
                if self.rng.rn2(4) == 0 {
                    self.m_initthrow(mon, DART, 12);
                }
            }
            S_CENTAUR => {
                if self.rng.rn2(2) != 0 {
                    if mm == PM_FOREST_CENTAUR {
                        self.mongets(mon, BOW);
                        self.m_initthrow(mon, ARROW, 12);
                    } else {
                        self.mongets(mon, CROSSBOW);
                        self.m_initthrow(mon, CROSSBOW_BOLT, 12);
                    }
                }
            }
            S_WRAITH => {
                self.mongets(mon, KNIFE);
                self.mongets(mon, LONG_SWORD);
            }
            S_ZOMBIE => {
                if self.rng.rn2(4) == 0 {
                    self.mongets(mon, LEATHER_ARMOR);
                }
                if self.rng.rn2(4) == 0 {
                    let otyp = if self.rng.rn2(3) != 0 {
                        KNIFE
                    } else {
                        SHORT_SWORD
                    };
                    self.mongets(mon, otyp);
                }
            }
            S_LIZARD => {
                if mm == PM_SALAMANDER {
                    let otyp = if self.rng.rn2(7) != 0 {
                        SPEAR
                    } else if self.rng.rn2(3) != 0 {
                        TRIDENT
                    } else {
                        STILETTO
                    };
                    self.mongets(mon, otyp);
                }
            }
            S_DEMON => {
                match mm {
                    PM_BALROG => {
                        self.mongets(mon, BULLWHIP);
                        self.mongets(mon, BROADSWORD);
                    }
                    PM_ORCUS => {
                        self.mongets(mon, WAN_DEATH);
                    }
                    PM_HORNED_DEVIL => {
                        let otyp = if self.rng.rn2(4) != 0 {
                            TRIDENT
                        } else {
                            BULLWHIP
                        };
                        self.mongets(mon, otyp);
                    }
                    PM_DISPATER => {
                        self.mongets(mon, WAN_STRIKING);
                    }
                    PM_YEENOGHU => {
                        self.mongets(mon, FLAIL);
                    }
                    _ => {}
                }
                // Djinn and mail daemons get nothing more; real demons go
                // on to the general case.
                handled = !ptr.is_demon();
            }
            _ => handled = false,
        }
        if !handled {
            let bias = i32::from(ptr.is_lord())
                + i32::from(ptr.is_prince()) * 2
                + i32::from(ptr.extra_nasty());
            let strong = ptr.strongmonst();
            match self.rng.rnd(14 - 2 * bias) {
                1 => {
                    if strong {
                        self.mongets(mon, BATTLE_AXE);
                    } else {
                        self.m_initthrow(mon, DART, 12);
                    }
                }
                2 => {
                    if strong {
                        self.mongets(mon, TWO_HANDED_SWORD);
                    } else {
                        self.mongets(mon, CROSSBOW);
                        self.m_initthrow(mon, CROSSBOW_BOLT, 12);
                    }
                }
                3 => {
                    self.mongets(mon, BOW);
                    self.m_initthrow(mon, ARROW, 12);
                }
                4 => {
                    if strong {
                        self.mongets(mon, LONG_SWORD);
                    } else {
                        self.m_initthrow(mon, DAGGER, 3);
                    }
                }
                5 => {
                    let otyp = if strong { LUCERN_HAMMER } else { AKLYS };
                    self.mongets(mon, otyp);
                }
                _ => {}
            }
        }
        if i32::from(self.mon(mon).m_lev) > self.rng.rn2(75) {
            let otyp = self.rnd_offensive_item(mon);
            self.mongets(mon, otyp);
        }
    }

    /// The human part of [`Game::m_initweap`].
    fn m_initweap_human(&mut self, mon: MonId, ptr: &MonsterType, mm: i16) {
        if ptr.is_mercenary() {
            let (mut w1, mut w2) = (0, 0);
            match mm {
                PM_WATCHMAN | PM_SOLDIER => {
                    if self.rng.rn2(3) == 0 {
                        loop {
                            w1 = self
                                .rng
                                .rn1(i32::from(BEC_DE_CORBIN - PARTISAN) + 1, i32::from(PARTISAN))
                                as i16;
                            if self.objects.classes[w1 as usize].subtyp == P_POLEARMS {
                                break;
                            }
                        }
                        w2 = if self.rng.rn2(2) != 0 { DAGGER } else { KNIFE };
                    } else {
                        w1 = if self.rng.rn2(2) != 0 {
                            SPEAR
                        } else {
                            SHORT_SWORD
                        };
                    }
                }
                PM_SERGEANT => w1 = if self.rng.rn2(2) != 0 { FLAIL } else { MACE },
                PM_LIEUTENANT => {
                    w1 = if self.rng.rn2(2) != 0 {
                        BROADSWORD
                    } else {
                        LONG_SWORD
                    }
                }
                PM_CAPTAIN | PM_WATCH_CAPTAIN => {
                    w1 = if self.rng.rn2(2) != 0 {
                        LONG_SWORD
                    } else {
                        SILVER_SABER
                    };
                }
                _ => {
                    if self.rng.rn2(4) == 0 {
                        w1 = DAGGER;
                    }
                    if self.rng.rn2(7) == 0 {
                        w2 = SPEAR;
                    }
                }
            }
            if w1 != 0 {
                self.mongets(mon, w1);
            }
            if w2 == 0 && w1 != DAGGER && self.rng.rn2(4) == 0 {
                w2 = KNIFE;
            }
            if w2 != 0 {
                self.mongets(mon, w2);
            }
        } else if ptr.is_elf() {
            if self.rng.rn2(2) != 0 {
                let otyp = if self.rng.rn2(2) != 0 {
                    ELVEN_MITHRIL_COAT
                } else {
                    ELVEN_CLOAK
                };
                self.mongets(mon, otyp);
            }
            if self.rng.rn2(2) != 0 {
                self.mongets(mon, ELVEN_LEATHER_HELM);
            } else if self.rng.rn2(4) == 0 {
                self.mongets(mon, ELVEN_BOOTS);
            }
            if self.rng.rn2(2) != 0 {
                self.mongets(mon, ELVEN_DAGGER);
            }
            match self.rng.rn2(3) {
                0 => {
                    if self.rng.rn2(4) == 0 {
                        self.mongets(mon, ELVEN_SHIELD);
                    }
                    if self.rng.rn2(3) != 0 {
                        self.mongets(mon, ELVEN_SHORT_SWORD);
                    }
                    self.mongets(mon, ELVEN_BOW);
                    self.m_initthrow(mon, ELVEN_ARROW, 12);
                }
                1 => {
                    self.mongets(mon, ELVEN_BROADSWORD);
                    if self.rng.rn2(2) != 0 {
                        self.mongets(mon, ELVEN_SHIELD);
                    }
                }
                _ => {
                    if self.rng.rn2(2) != 0 {
                        self.mongets(mon, ELVEN_SPEAR);
                        self.mongets(mon, ELVEN_SHIELD);
                    }
                }
            }
            if mm == PM_ELVEN_MONARCH {
                if self.rng.rn2(3) != 0
                    || (self.in_mklev && self.topology.is_named(self.hero.level, "earth"))
                {
                    self.mongets(mon, PICK_AXE);
                }
                if self.rng.rn2(50) == 0 {
                    self.mongets(mon, CRYSTAL_BALL);
                }
            }
        } else if ptr.sound == MS_PRIEST || self.quest_mon_represents_role(ptr, PM_CLERIC) {
            let otmp = self.mksobj(MACE, false, false);
            let spe = self.rng.rnd(3);
            self.objs.get_mut(otmp).spe = spe as i8;
            if self.rng.rn2(2) == 0 {
                self.curse(otmp);
            }
            self.mpickobj(mon, otmp);
        } else if mm == PM_NINJA {
            let otyp = if self.rng.rn2(4) != 0 { SHURIKEN } else { DART };
            self.mongets(mon, otyp);
            let otyp = if self.rng.rn2(4) != 0 {
                SHORT_SWORD
            } else {
                AXE
            };
            self.mongets(mon, otyp);
        } else if ptr.sound == MS_GUARDIAN {
            match mm {
                PM_STUDENT | PM_ATTENDANT | PM_ABBOT | PM_ACOLYTE | PM_GUIDE | PM_APPRENTICE => {
                    if self.rng.rn2(2) != 0 {
                        let otyp = if self.rng.rn2(3) != 0 { DAGGER } else { KNIFE };
                        self.mongets(mon, otyp);
                    }
                    if self.rng.rn2(5) != 0 {
                        let otyp = if self.rng.rn2(3) != 0 {
                            LEATHER_JACKET
                        } else {
                            LEATHER_CLOAK
                        };
                        self.mongets(mon, otyp);
                    }
                    if self.rng.rn2(3) != 0 {
                        let otyp = if self.rng.rn2(3) != 0 {
                            LOW_BOOTS
                        } else {
                            HIGH_BOOTS
                        };
                        self.mongets(mon, otyp);
                    }
                    if self.rng.rn2(3) != 0 {
                        self.mongets(mon, POT_HEALING);
                    }
                }
                PM_CHIEFTAIN | PM_PAGE | PM_ROSHI | PM_WARRIOR => {
                    let otyp = if self.rng.rn2(3) != 0 {
                        LONG_SWORD
                    } else {
                        SHORT_SWORD
                    };
                    self.mongets(mon, otyp);
                    let otyp = if self.rng.rn2(3) != 0 {
                        CHAIN_MAIL
                    } else {
                        LEATHER_ARMOR
                    };
                    self.mongets(mon, otyp);
                    if self.rng.rn2(2) != 0 {
                        let otyp = if self.rng.rn2(2) != 0 {
                            LOW_BOOTS
                        } else {
                            HIGH_BOOTS
                        };
                        self.mongets(mon, otyp);
                    }
                    if self.rng.rn2(3) == 0 {
                        self.mongets(mon, LEATHER_CLOAK);
                    }
                    if self.rng.rn2(3) == 0 {
                        self.mongets(mon, BOW);
                        self.m_initthrow(mon, ARROW, 12);
                    }
                }
                PM_HUNTER => {
                    let otyp = if self.rng.rn2(3) != 0 {
                        SHORT_SWORD
                    } else {
                        DAGGER
                    };
                    self.mongets(mon, otyp);
                    if self.rng.rn2(2) != 0 {
                        let otyp = if self.rng.rn2(2) != 0 {
                            LEATHER_JACKET
                        } else {
                            LEATHER_ARMOR
                        };
                        self.mongets(mon, otyp);
                    }
                    self.mongets(mon, BOW);
                    self.m_initthrow(mon, ARROW, 12);
                }
                PM_THUG => {
                    self.mongets(mon, CLUB);
                    let otyp = if self.rng.rn2(3) != 0 { DAGGER } else { KNIFE };
                    self.mongets(mon, otyp);
                    if self.rng.rn2(2) != 0 {
                        self.mongets(mon, LEATHER_GLOVES);
                    }
                    let otyp = if self.rng.rn2(2) != 0 {
                        LEATHER_JACKET
                    } else {
                        LEATHER_ARMOR
                    };
                    self.mongets(mon, otyp);
                }
                PM_NEANDERTHAL => {
                    self.mongets(mon, CLUB);
                    self.mongets(mon, LEATHER_ARMOR);
                }
                _ => {}
            }
        }
    }

    /// C `ARM_BONUS()`: what a piece of armor adds to armor class.
    pub(crate) fn arm_bonus(&self, obj: crate::game::ObjectId) -> i32 {
        let o = self.objs.get(obj);
        let a_ac = i32::from(self.objects.classes[o.otyp as usize].oc1);
        a_ac + i32::from(o.spe) - i32::from(o.oeroded.max(o.oeroded2)).min(a_ac)
    }

    /// Gives a new monster its other starting items.
    /// C: makemon.c:m_initinv()
    fn m_initinv(&mut self, mon: MonId) {
        let ptr = self.mon_data(mon);
        let mm = ptr.monsndx();
        if self.topology.is_named(self.hero.level, "rogue") {
            return;
        }
        match ptr.symbol {
            S_HUMAN => {
                if ptr.is_mercenary() {
                    let mut mac = match mm {
                        PM_GUARD => -1,
                        PM_SOLDIER => 3,
                        PM_SERGEANT => 0,
                        PM_LIEUTENANT => -2,
                        PM_CAPTAIN => -3,
                        PM_WATCHMAN => 3,
                        PM_WATCH_CAPTAIN => -2,
                        _ => 0,
                    };
                    let otmp = if mac < -1 && self.rng.rn2(5) != 0 {
                        let otyp = if self.rng.rn2(5) != 0 {
                            PLATE_MAIL
                        } else {
                            CRYSTAL_PLATE_MAIL
                        };
                        self.mongets(mon, otyp)
                    } else if mac < 3 && self.rng.rn2(5) != 0 {
                        let otyp = if self.rng.rn2(3) != 0 {
                            SPLINT_MAIL
                        } else {
                            BANDED_MAIL
                        };
                        self.mongets(mon, otyp)
                    } else if self.rng.rn2(5) != 0 {
                        let otyp = if self.rng.rn2(3) != 0 {
                            RING_MAIL
                        } else {
                            STUDDED_LEATHER_ARMOR
                        };
                        self.mongets(mon, otyp)
                    } else {
                        self.mongets(mon, LEATHER_ARMOR)
                    };
                    if let Some(otmp) = otmp {
                        mac += self.arm_bonus(otmp);
                    }
                    for (first, second) in [
                        (HELMET, DENTED_POT),
                        (SMALL_SHIELD, LARGE_SHIELD),
                        (LOW_BOOTS, HIGH_BOOTS),
                        (LEATHER_GLOVES, LEATHER_CLOAK),
                    ] {
                        let otmp = if mac < 10 && self.rng.rn2(3) != 0 {
                            self.mongets(mon, first)
                        } else if mac < 10 && self.rng.rn2(2) != 0 {
                            self.mongets(mon, second)
                        } else {
                            None
                        };
                        if let Some(otmp) = otmp {
                            mac += self.arm_bonus(otmp);
                        }
                    }
                    if mm == PM_WATCH_CAPTAIN {
                    } else if mm == PM_WATCHMAN {
                        if self.rng.rn2(3) != 0 {
                            self.mongets(mon, TIN_WHISTLE);
                        }
                    } else if mm == PM_GUARD {
                        let otmp = self.mksobj(TIN_WHISTLE, true, false);
                        self.curse(otmp);
                        self.mpickobj(mon, otmp);
                    } else {
                        if self.rng.rn2(3) == 0 {
                            self.mongets(mon, K_RATION);
                        }
                        if self.rng.rn2(2) == 0 {
                            self.mongets(mon, C_RATION);
                        }
                        if mm != PM_SOLDIER && self.rng.rn2(3) == 0 {
                            self.mongets(mon, BUGLE);
                        }
                    }
                } else if mm == PM_SHOPKEEPER {
                    self.mongets(mon, SKELETON_KEY);
                    let start = self.rng.rn2(4);
                    let items = [
                        WAN_MAGIC_MISSILE,
                        POT_EXTRA_HEALING,
                        POT_HEALING,
                        WAN_STRIKING,
                    ];
                    for &otyp in &items[start as usize..] {
                        self.mongets(mon, otyp);
                    }
                } else if ptr.sound == MS_PRIEST || self.quest_mon_represents_role(&ptr, PM_CLERIC)
                {
                    let otyp = if self.rng.rn2(7) != 0 {
                        ROBE
                    } else if self.rng.rn2(3) != 0 {
                        CLOAK_OF_PROTECTION
                    } else {
                        CLOAK_OF_MAGIC_RESISTANCE
                    };
                    self.mongets(mon, otyp);
                    self.mongets(mon, SMALL_SHIELD);
                    let amount = i64::from(self.rng.rn1(10, 20));
                    self.mkmonmoney(mon, amount);
                } else if self.quest_mon_represents_role(&ptr, PM_MONK) {
                    let otyp = if self.rng.rn2(11) != 0 {
                        ROBE
                    } else {
                        CLOAK_OF_MAGIC_RESISTANCE
                    };
                    self.mongets(mon, otyp);
                }
            }
            S_NYMPH => {
                if self.rng.rn2(2) == 0 {
                    self.mongets(mon, MIRROR);
                }
                if self.rng.rn2(2) == 0 {
                    self.mongets(mon, POT_OBJECT_DETECTION);
                }
            }
            S_GIANT => {
                if mm == PM_MINOTAUR {
                    if self.rng.rn2(8) == 0
                        || (self.in_mklev && self.topology.is_named(self.hero.level, "earth"))
                    {
                        self.mongets(mon, WAN_DIGGING);
                    }
                } else if ptr.is_giant() {
                    let mut cnt = self.rng.rn2(i32::from(self.mon(mon).m_lev / 2));
                    while cnt > 0 {
                        let otyp = self.rnd_class(DILITHIUM_CRYSTAL, LUCKSTONE - 1);
                        let otmp = self.mksobj(otyp, false, false);
                        let quan = i64::from(self.rng.rn1(2, 3));
                        self.objs.get_mut(otmp).quan = quan;
                        self.objs.get_mut(otmp).owt = self.weight(otmp) as u32;
                        self.mpickobj(mon, otmp);
                        cnt -= 1;
                    }
                }
            }
            S_WRAITH => {
                if mm == PM_NAZGUL {
                    let otmp = self.mksobj(RIN_INVISIBILITY, false, false);
                    self.curse(otmp);
                    self.mpickobj(mon, otmp);
                }
            }
            S_LICH => {
                if mm == PM_MASTER_LICH && self.rng.rn2(13) == 0 {
                    let otyp = if self.rng.rn2(7) != 0 {
                        ATHAME
                    } else {
                        WAN_NOTHING
                    };
                    self.mongets(mon, otyp);
                } else if mm == PM_ARCH_LICH && self.rng.rn2(3) == 0 {
                    // Upstream bug UB-022: bug-compatible with C, whose
                    // mksobj() arguments draw in the lane's order.
                    let draw_otyp = |game: &mut Game| {
                        if game.rng.rn2(3) != 0 {
                            ATHAME
                        } else {
                            QUARTERSTAFF
                        }
                    };
                    let (otyp, artif) = if crate::rng::C_ARGS_RIGHT_TO_LEFT {
                        let artif = self.rng.rn2(13) == 0;
                        (draw_otyp(self), artif)
                    } else {
                        let otyp = draw_otyp(self);
                        (otyp, self.rng.rn2(13) == 0)
                    };
                    let otmp = self.mksobj(otyp, true, artif);
                    if self.objs.get(otmp).spe < 2 {
                        let spe = self.rng.rnd(3);
                        self.objs.get_mut(otmp).spe = spe as i8;
                    }
                    if self.rng.rn2(4) == 0 {
                        self.objs.get_mut(otmp).oerodeproof = true;
                    }
                    self.mpickobj(mon, otmp);
                }
            }
            S_MUMMY => {
                if self.rng.rn2(7) != 0 {
                    self.mongets(mon, MUMMY_WRAPPING);
                }
            }
            S_QUANTMECH => {
                if self.rng.rn2(20) == 0 && mm == PM_QUANTUM_MECHANIC {
                    let otmp = self.mksobj(LARGE_BOX, false, false);
                    let catcorpse = self.mksobj(CORPSE, true, false);
                    self.objs.get_mut(otmp).spe = 1;
                    self.set_corpsenm(catcorpse, i32::from(PM_HOUSECAT));
                    self.stop_timer(
                        crate::timeout::ROT_CORPSE,
                        crate::timeout::TimerArg::Object(catcorpse),
                    );
                    self.add_to_container(otmp, catcorpse);
                    self.objs.get_mut(otmp).owt = self.weight(otmp) as u32;
                    self.mpickobj(mon, otmp);
                }
            }
            S_LEPRECHAUN => {
                let difficulty = self.level_difficulty();
                let amount = i64::from(self.rng.d(difficulty, 30));
                self.mkmonmoney(mon, amount);
            }
            S_DEMON => {
                if mm == PM_ICE_DEVIL && self.rng.rn2(4) == 0 {
                    self.mongets(mon, SPEAR);
                } else if mm == PM_ASMODEUS {
                    self.mongets(mon, WAN_COLD);
                    self.mongets(mon, WAN_FIRE);
                }
            }
            S_GNOME => {
                let chance = if self.topology.in_mines(self.hero.level) && self.in_mklev {
                    20
                } else {
                    60
                };
                if self.rng.rn2(chance) == 0 {
                    let otyp = if self.rng.rn2(4) != 0 {
                        TALLOW_CANDLE
                    } else {
                        WAX_CANDLE
                    };
                    let otmp = self.mksobj(otyp, true, false);
                    self.objs.get_mut(otmp).quan = 1;
                    self.objs.get_mut(otmp).owt = self.weight(otmp) as u32;
                    let m = self.mon(mon);
                    let lit = self
                        .level
                        .cell(crate::level::Coord { x: m.mx, y: m.my })
                        .is_ok_and(|c| c.lit);
                    if !self.mpickobj(mon, otmp) && !lit {
                        self.begin_burn(otmp);
                    }
                }
            }
            _ => {}
        }
        if mm == PM_SOLDIER && self.rng.rn2(13) != 0 {
            return;
        }
        if i32::from(self.mon(mon).m_lev) > self.rng.rn2(50) {
            let otyp = self.rnd_defensive_item(mon);
            self.mongets(mon, otyp);
        }
        if i32::from(self.mon(mon).m_lev) > self.rng.rn2(100) {
            let otyp = self.rnd_misc_item(mon);
            self.mongets(mon, otyp);
        }
        let minvent = self.mon(mon).minvent;
        let has_gold = self
            .objs
            .nobj_chain(minvent)
            .into_iter()
            .any(|o| self.objs.get(o).otyp == GOLD_PIECE);
        if ptr.likes_gold() && !has_gold && self.rng.rn2(5) == 0 {
            let difficulty = self.level_difficulty();
            let amount = i64::from(
                self.rng
                    .d(difficulty, if minvent.is_some() { 5 } else { 10 }),
            );
            self.mkmonmoney(mon, amount);
        }
    }

    /// Makes a group of up to `n` more monsters like `mon` around
    /// (`x`, `y`).
    /// C: makemon.c:m_initgrp()
    fn m_initgrp(&mut self, mon: MonId, x: i16, y: i16, n: i32, mmflags: u32) {
        let mut cnt = self.rng.rnd(n);
        let ulevel = self.hero.ulevel;
        cnt /= if ulevel < 3 {
            4
        } else if ulevel < 5 {
            2
        } else {
            1
        };
        if cnt == 0 {
            cnt += 1;
        }
        let data = self.mon(mon).data;
        let ptr = self.monsters[data as usize];
        let (mut mx, mut my) = (x, y);
        while cnt > 0 {
            cnt -= 1;
            if self.peace_minded(&ptr) {
                continue;
            }
            if let Some(cc) = self.enexto_gpflags(mx, my, data, mmflags) {
                mx = cc.x;
                my = cc.y;
                if let Some(new) = self.makemon(Some(data), mx, my, mmflags | MM_NOGRP) {
                    let m = self.mon_mut(new);
                    m.mpeaceful = false;
                    m.mavenge = false;
                    self.set_malign(new);
                }
            }
        }
    }

    /// Makes mimic `mon` look like an object or furniture suiting its
    /// place.
    ///
    /// C also blocks vision at a spot the mimic now hides; vision is not
    /// ported yet.
    /// C: makemon.c:set_mimic_sym()
    pub fn set_mimic_sym(&mut self, mon: MonId) {
        let m = self.mon(mon);
        let (mx, my) = (m.mx, m.my);
        let cell = self
            .level
            .cell(crate::level::Coord { x: mx, y: my })
            .copied()
            .expect("mimic on the map");
        let typ = cell.terrain;
        let roomno = i32::from(cell.room_no) - i32::from(crate::level::ROOM_OFFSET);
        let rt = if roomno >= 0 {
            self.level
                .room_by_c_index(roomno as usize)
                .map_or(0, |room| i32::from(room.kind as u8))
        } else {
            0
        };
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let index = mx as usize * crate::level::ROWNO + my as usize;
        let obj_here = self.level.obj_at[index];
        let is_wall =
            typ != crate::level::Terrain::Stone && typ <= crate::level::Terrain::DrawbridgeWall;
        use crate::level::Terrain as T;
        let (ap_type, appear): (u8, u32);
        let mut s_sym: Option<i8> = None;
        if let Some(obj) = obj_here {
            ap_type = M_AP_OBJECT;
            appear = self.objs.get(obj).otyp as u32;
        } else if typ == T::Door || is_wall || typ == T::SecretDoor || typ == T::SecretCorridor {
            ap_type = M_AP_FURNITURE;
            let left = if mx != 0 {
                self.level
                    .cell(crate::level::Coord { x: mx - 1, y: my })
                    .map_or(T::Stone, |c| c.terrain)
            } else {
                T::Stone
            };
            let horizontal = mx != 0
                && matches!(
                    left,
                    T::HorizontalWall
                        | T::TopLeftCorner
                        | T::TRightWall
                        | T::BottomLeftCorner
                        | T::TDownWall
                        | T::CrossWall
                        | T::TUpWall
                );
            appear = match (horizontal, rogue) {
                (true, true) => S_hwall,
                (true, false) => S_hcdoor,
                (false, true) => S_vwall,
                (false, false) => S_vcdoor,
            };
        } else if self.level.is_maze_lev
            && !(self.topology.in_mines(self.hero.level) && self.in_town_hero())
            && !self.topology.in_sokoban(self.hero.level)
            && self.rng.rn2(2) != 0
        {
            ap_type = M_AP_OBJECT;
            appear = STATUE as u32;
        } else if roomno < 0 && self.t_at(crate::level::Coord { x: mx, y: my }).is_none() {
            ap_type = M_AP_OBJECT;
            appear = BOULDER as u32;
        } else if rt == crate::tables::ids::ZOO || rt == crate::tables::ids::VAULT {
            ap_type = M_AP_OBJECT;
            appear = GOLD_PIECE as u32;
        } else if rt == crate::tables::ids::DELPHI {
            if self.rng.rn2(2) != 0 {
                ap_type = M_AP_OBJECT;
                appear = STATUE as u32;
            } else {
                ap_type = M_AP_FURNITURE;
                appear = crate::tables::ids::S_fountain;
            }
        } else if rt == crate::tables::ids::TEMPLE {
            ap_type = M_AP_FURNITURE;
            appear = crate::tables::ids::S_altar;
        // Not for beehives, morgues, barracks or throne rooms, which should
        // not hold many mimics.
        } else if rt >= crate::tables::ids::SHOPBASE {
            ap_type = 0;
            appear = 0;
            if self.rng.rn2(10) >= self.topology.depth(self.hero.level) {
                s_sym = Some(S_MIMIC_DEF);
            } else {
                let item = self.get_shop_item((rt - crate::tables::ids::SHOPBASE) as usize);
                if item < 0 {
                    return self.finish_mimic_sym(mon, M_AP_OBJECT, (-item) as u32);
                } else if rt == crate::tables::ids::FODDERSHOP && item > i32::from(MAXOCLASSES) {
                    // A health food store's VEGETARIAN_CLASS: not worth
                    // choosing among every vegetarian food.
                    let appear = if self.rng.rn2(2) != 0 {
                        crate::tables::ids::LUMP_OF_ROYAL_JELLY
                    } else {
                        crate::tables::ids::SLIME_MOLD
                    };
                    return self.finish_mimic_sym(mon, M_AP_OBJECT, appear as u32);
                } else {
                    let mut sym = item as i8;
                    if item == i32::from(RANDOM_CLASS) || item >= i32::from(MAXOCLASSES) {
                        sym = MIMIC_SYMS[self.rng.rn2(MIMIC_SYMS.len() as i32 - 2) as usize + 2];
                    }
                    s_sym = Some(sym);
                }
            }
        } else {
            s_sym = Some(MIMIC_SYMS[self.rng.rn2(MIMIC_SYMS.len() as i32) as usize]);
            ap_type = 0;
            appear = 0;
        }
        let (ap_type, appear) = match s_sym {
            None => (ap_type, appear),
            Some(MAXOCLASSES_SYM) => {
                const FURNSYMS: [u32; 8] = [
                    S_upstair, S_upstair, S_dnstair, S_dnstair, S_altar, S_grave, S_throne, S_sink,
                ];
                (M_AP_FURNITURE, FURNSYMS[self.rng.rn2(8) as usize])
            }
            Some(S_MIMIC_DEF) => (M_AP_OBJECT, STRANGE_OBJECT as u32),
            Some(COIN_CLASS) => (M_AP_OBJECT, GOLD_PIECE as u32),
            Some(class) => {
                let otmp = self.mkobj(class, false);
                let otyp = self.objs.get(otmp).otyp;
                self.obfree_tree(otmp);
                (M_AP_OBJECT, otyp as u32)
            }
        };
        self.finish_mimic_sym(mon, ap_type, appear);
    }

    /// The end of `set_mimic_sym()`: sets the disguise, and for one based
    /// on a monster type or the fruit, which one.
    /// C: makemon.c:set_mimic_sym()
    fn finish_mimic_sym(&mut self, mon: MonId, ap_type: u8, appear: u32) {
        let m = self.mon_mut(mon);
        m.m_ap_type = ap_type;
        m.mappearance = appear;
        let appear16 = appear as i16;
        if ap_type == M_AP_OBJECT && matches!(appear16, STATUE | FIGURINE | CORPSE | EGG | TIN) {
            let mut mndx = self.rndmonnum();
            let nocorpse = u16::from(self.mvitals[mndx as usize].mvflags) & G_NOCORPSE != 0;
            if appear16 == CORPSE && nocorpse {
                mndx = self.rng.rn1(
                    i32::from(PM_WIZARD - PM_ARCHEOLOGIST) + 1,
                    i32::from(PM_ARCHEOLOGIST),
                );
            // Upstream bug UB-013 (docs/upstream-bugs.md): bug-compatible
            // with C, whose !can_be_hatched() is only true for monster 0.
            } else if (appear16 == EGG && self.can_be_hatched(mndx) == 0)
                || (appear16 == TIN && nocorpse)
            {
                mndx = i32::from(NON_PM);
            }
            self.newmcorpsenm(mon).mcorpsenm = mndx;
        } else if ap_type == M_AP_OBJECT && appear16 == SLIME_MOLD {
            let fruit = self.context.current_fruit;
            self.newmcorpsenm(mon).mcorpsenm = fruit;
            self.flags.made_fruit = true;
        } else if ap_type == M_AP_FURNITURE && appear == S_altar {
            let algn = self.rng.rn2(3) - 1;
            let mask = if self.inhell() && self.rng.rn2(3) != 0 {
                0
            } else {
                match algn {
                    -1 => AM_CHAOTIC,
                    0 => AM_NEUTRAL,
                    _ => AM_LAWFUL,
                }
            };
            self.newmcorpsenm(mon).mcorpsenm = mask;
        } else if let Some(x) = self.mon_mut(mon).mextra.as_mut() {
            x.mcorpsenm = i32::from(NON_PM);
        }
    }

    /// C `in_town()` at the hero's position.
    fn in_town_hero(&self) -> bool {
        self.level.in_town(self.hero.position)
    }

    /// Gives monster `mon` an extension holding `mcorpsenm` (unset).
    /// C: makemon.c:newmcorpsenm()
    fn newmcorpsenm(&mut self, mon: MonId) -> &mut crate::monst::MExtra {
        let x = self
            .mon_mut(mon)
            .mextra
            .get_or_insert_with(Default::default);
        x.mcorpsenm = i32::from(NON_PM);
        x
    }

    /// Frees everything in container `obj`.
    /// C: shk.c:delete_contents()
    pub fn delete_contents(&mut self, obj: crate::game::ObjectId) {
        while let Some(content) = self.objs.get(obj).cobj {
            self.obj_extract_self(content);
            self.obfree_tree(content);
        }
    }

    /// Frees free object `obj` and everything in it (C `obfree()` with
    /// `delete_contents()`).
    pub(crate) fn obfree_tree(&mut self, obj: crate::game::ObjectId) {
        while let Some(content) = self.objs.get(obj).cobj {
            self.obj_extract_self(content);
            self.obfree_tree(content);
        }
        if self.objs.get(obj).timed != 0 {
            self.obj_stop_timers(obj);
        }
        self.obfree(obj, None);
    }

    /// Hides monster `mon` under an object or in water where it is, if it
    /// can; true if hidden.
    ///
    /// C also lets the hero hide this way and reports a monster seen
    /// hiding; neither happens during level creation.
    /// C: mon.c:hideunder()
    pub fn hideunder(&mut self, mon: MonId) -> bool {
        let m = self.mon(mon).clone();
        let ptr = self.monsters[m.data as usize];
        let (x, y) = (m.mx, m.my);
        let mut undetected = false;
        // No hiding while trapped, or on any trap but a pit.
        let on_trap = self.t_at(crate::level::Coord { x, y }).is_some_and(|t| {
            !matches!(
                i32::from(self.level.traps[t].ttyp),
                crate::tables::ids::PIT | crate::tables::ids::SPIKED_PIT
            )
        });
        if m.mtrapped || on_trap {
        } else if ptr.symbol == S_EEL {
            undetected = self.is_pool(x, y) && !self.topology.is_named(self.hero.level, "water");
        } else if ptr.hides_under() {
            let index = x as usize * crate::level::ROWNO + y as usize;
            if let Some(top) = self.level.obj_at[index]
                && self.can_hide_under_obj(top)
                && (m.mtame == 0 || !self.cursed_object_at(x, y))
                && !(self.is_pool(x, y) || self.is_lava(x, y))
            {
                assert!(
                    m.minvent.is_none(),
                    "resists_ston() with items is not ported yet"
                );
                // C mon_resistancebits(), with no worn items yet.
                let resists_ston = (u16::from(ptr.resists) | m.mextrinsics | m.mintrinsics)
                    & u16::from(MR_STONE)
                    != 0;
                let mut otmp = Some(top);
                if !resists_ston {
                    while let Some(o) = otmp
                        && self.objs.get(o).otyp == CORPSE
                        && self.monsters[self.objs.get(o).corpsenm as usize].touch_petrifies()
                    {
                        otmp = self.objs.get(o).nexthere;
                    }
                }
                undetected = otmp.is_some();
            }
        }
        self.mon_mut(mon).mundetected = undetected;
        undetected
    }

    /// C: monmove.c:can_hide_under_obj()
    fn can_hide_under_obj(&self, obj: crate::game::ObjectId) -> bool {
        let o = self.objs.get(obj);
        if o.where_ != crate::obj::OBJ_FLOOR {
            return false;
        }
        if o.oclass == COIN_CLASS {
            let mut coinquan = 0;
            let mut cur = Some(obj);
            loop {
                let Some(c) = cur else { return false };
                let o = self.objs.get(c);
                if o.oclass != COIN_CLASS {
                    break;
                }
                coinquan += o.quan;
                if coinquan >= 10 {
                    break;
                }
                cur = o.nexthere;
                if cur.is_none() {
                    return false;
                }
            }
        }
        true
    }

    /// C: dogmove.c:cursed_object_at()
    fn cursed_object_at(&self, x: i16, y: i16) -> bool {
        let head = self.level.obj_at[x as usize * crate::level::ROWNO + y as usize];
        self.objs
            .nexthere_chain(head)
            .into_iter()
            .any(|o| self.objs.get(o).cursed)
    }

    /// Names monster `mon` `name` (cut to `PL_PSIZ - 1` bytes).
    /// C: do_name.c:christen_monst()
    pub fn christen_monst(&mut self, mon: MonId, name: &str) {
        let name = if name.len() + 1 > crate::artifact::PL_PSIZ {
            &name[..crate::artifact::PL_PSIZ - 1]
        } else {
            name
        };
        let x = self
            .mon_mut(mon)
            .mextra
            .get_or_insert_with(Default::default);
        x.mgivenname = (!name.is_empty()).then(|| name.to_owned());
    }

    /// A random ghost name, or the player's.
    /// C: do_name.c:rndghostname()
    pub fn rndghostname(&mut self) -> String {
        if self.rng.rn2(7) != 0 {
            GHOSTNAMES[self.rng.rn2(GHOSTNAMES.len() as i32) as usize].to_owned()
        } else {
            self.plname.clone()
        }
    }

    /// A random good position on the map for a new monster (of `mon`'s type,
    /// or for anything with `None`).
    ///
    /// C prefers positions the hero cannot see outside level creation;
    /// vision is not ported yet, so the hero sees nothing.
    /// C: makemon.c:makemon_rnd_goodpos()
    fn makemon_rnd_goodpos(
        &mut self,
        mon: Option<&crate::monst::Monst>,
        gpflags: u32,
    ) -> Option<crate::level::Coord> {
        let mut gpflags = gpflags | GP_AVOID_MONPOS;
        let (mut nx, mut ny);
        let mut tryct = 0;
        loop {
            nx = self.rng.rn1(crate::level::COLNO as i32 - 3, 2) as i16;
            ny = self.rng.rn2(crate::level::ROWNO as i32) as i16;
            let good = self.goodpos(nx, ny, mon, gpflags);
            tryct += 1;
            if good {
                return Some(crate::level::Coord { x: nx, y: ny });
            }
            if tryct >= 50 {
                break;
            }
        }
        let (xofs, yofs) = (i32::from(nx), i32::from(ny));
        let bl_start = if self.in_mklev { 1 } else { 0 };
        for bl in bl_start..2 {
            if bl == 0 {
                gpflags &= !GP_CHECKSCARY;
            }
            for dx in 0..crate::level::COLNO as i32 {
                for dy in 0..crate::level::ROWNO as i32 {
                    let x = ((dx + xofs) % (crate::level::COLNO as i32 - 1)) + 1;
                    let y = ((dy + yofs) % (crate::level::ROWNO as i32 - 1)) + 1;
                    if self.goodpos(x as i16, y as i16, mon, gpflags) {
                        return Some(crate::level::Coord {
                            x: x as i16,
                            y: y as i16,
                        });
                    }
                }
            }
            if bl == 0 && mon.is_none_or(|m| self.monsters[m.data as usize].speed != 0) {
                let uz = self.hero.level;
                for stair in self.level.stairs.clone() {
                    if stair.destination.dungeon == uz.dungeon && self.rng.rn2(2) == 0 {
                        nx = stair.position.x;
                        ny = stair.position.y;
                        break;
                    }
                }
                if self.goodpos(nx, ny, mon, gpflags) {
                    return Some(crate::level::Coord { x: nx, y: ny });
                }
            }
        }
        None
    }

    /// Makes a monster of type `ptr` (a random one for the level with
    /// `None`) at (`x`, `y`) (anywhere with (0, 0)), with `MM_*` flags.
    ///
    /// Not ported yet, and asserted: shapechangers, long worm tails, vault
    /// guards, priests, shopkeepers and pets (their `MM_E*` extensions),
    /// saddles, objects waiting to migrate to the monster, and making a
    /// monster next to the hero outside level creation. Messages and
    /// display updates come with the display.
    /// C: makemon.c:makemon()
    pub fn makemon(&mut self, ptr: Option<i16>, x: i16, y: i16, mmflags: u32) -> Option<MonId> {
        let anymon = ptr.is_none();
        let byyou = self.u_at(x, y);
        let mut allow_minvent = mmflags & NO_MINVENT == 0;
        let countbirth = mmflags & MM_NOCOUNTBIRTH == 0;
        let gpflags = (mmflags & MM_IGNOREWATER) | GP_CHECKSCARY | GP_AVOID_MONPOS;
        assert!(
            mmflags & MM_EGD == 0,
            "the guard extension is not ported yet"
        );
        if self.iflags.debug_mongen || (!self.level.rndmongen && ptr.is_none()) {
            return None;
        }
        let (mut x, mut y) = (x, y);
        if x == 0 && y == 0 {
            let mut fakemon = crate::monst::Monst {
                data: -1,
                ..Default::default()
            };
            let fake = ptr.map(|p| {
                fakemon.set_mon_data(&self.monsters, p);
                fakemon.clone()
            });
            let cc = self.makemon_rnd_goodpos(fake.as_ref(), gpflags)?;
            x = cc.x;
            y = cc.y;
        } else if byyou && !self.in_mklev {
            let pm = ptr.unwrap_or(0);
            let cc = match self.enexto_core(self.hero.position.x, self.hero.position.y, pm, gpflags)
            {
                Some(cc) => cc,
                None => self.enexto_core(
                    self.hero.position.x,
                    self.hero.position.y,
                    pm,
                    gpflags & !GP_CHECKSCARY,
                )?,
            };
            x = cc.x;
            y = cc.y;
        }
        if !crate::teleport::isok(x, y) {
            return None;
        }
        if self.m_at(x, y).is_some() {
            if mmflags & MM_ADJACENTOK == 0 {
                return None;
            }
            let cc = self.enexto_core(x, y, ptr.unwrap_or(0), gpflags)?;
            x = cc.x;
            y = cc.y;
        }
        let (ptr, mndx) = match ptr {
            Some(p) => {
                if u16::from(self.mvitals[p as usize].mvflags) & G_GENOD != 0 {
                    return None;
                }
                (p, p)
            }
            None => {
                let mut tryct = 0;
                let mut p;
                loop {
                    p = self.rndmonst()?;
                    let mut fakemon = crate::monst::Monst {
                        data: -1,
                        ..Default::default()
                    };
                    fakemon.set_mon_data(&self.monsters, p);
                    tryct += 1;
                    let pm = self.monsters[p as usize];
                    let retry = tryct <= 50
                        && ((tryct == 1
                            && pm.throws_rocks()
                            && self.topology.in_sokoban(self.hero.level))
                            || !self.goodpos(x, y, Some(&fakemon), gpflags));
                    if !retry {
                        break;
                    }
                }
                (p, p)
            }
        };
        let pm = self.monsters[ptr as usize];
        self.propagate(mndx, countbirth, false);

        let m_id = self.next_ident();
        let mut monst = crate::monst::Monst {
            m_id,
            data: -1,
            nmon: self.level.monlist,
            ..Default::default()
        };
        // C calls newepri(), neweshk(), newemin() and newedog() before the
        // monster has its id, so parentmid stays 0: upstream bug UB-009,
        // kept bug-compatible.
        if mmflags & (MM_EPRI | MM_ESHK | MM_EMIN | MM_EDOG) != 0 {
            monst.mextra = Some(Box::new(crate::monst::MExtra {
                epri: (mmflags & MM_EPRI != 0).then(crate::monst::EPri::default),
                eshk: (mmflags & MM_ESHK != 0).then(crate::monst::EShk::default),
                emin: (mmflags & MM_EMIN != 0).then(crate::monst::EMin::default),
                edog: (mmflags & MM_EDOG != 0).then(crate::monst::EDog::default),
                ..Default::default()
            }));
        }
        if mmflags & MM_ASLEEP != 0 {
            monst.msleeping = true;
        }
        monst.set_mon_data(&self.monsters, ptr);
        let mon = self.monsts.insert(monst);
        self.level.monlist = Some(mon);
        if pm.sound == MS_LEADER && self.quest_info(MS_LEADER) == mndx {
            self.quest_status.leader_m_id = m_id;
        }
        self.mon_mut(mon).mnum = mndx;
        self.newmonhp(mon, mndx);

        let femaleok = !pm.is_male() && !pm.is_neuter();
        let maleok = !pm.is_female() && !pm.is_neuter();
        let female = if pm.is_female() || (mmflags & MM_FEMALE != 0 && femaleok) {
            true
        } else if pm.is_male() || (mmflags & MM_MALE != 0 && maleok) {
            false
        } else if pm.sound == MS_LEADER && self.quest_info(MS_LEADER) == mndx {
            self.quest_status.ldrgend != 0
        } else if pm.sound == MS_NEMESIS && self.quest_info(MS_NEMESIS) == mndx {
            self.quest_status.nemgend != 0
        } else {
            femaleok && self.rng.rn2(2) != 0
        };
        self.mon_mut(mon).female = female;

        let uz = self.hero.level;
        if self.topology.in_sokoban(uz) && !pm.mindless() {
            self.mon_mut(mon).mon_learns_traps(PIT);
            self.mon_mut(mon).mon_learns_traps(HOLE);
        }
        if self.topology.is_named(uz, "castle") && !pm.mindless() {
            self.mon_mut(mon).mon_learns_traps(TRAPDOOR);
        }
        if pm.sound == MS_LEADER || pm.sound == MS_NEMESIS {
            self.mon_mut(mon).mon_learns_traps(ALL_TRAPS);
        }
        if self.topology.is_named(uz, "castle")
            || self.topology.is_named(uz, "knox")
            || self.topology.in_endgame(uz)
            || self.topology.in_hell(uz)
            || self.topology.in_v_tower(uz)
            || self.topology.in_quest(uz)
        {
            self.mon_mut(mon).mwandexp = true;
        }

        self.place_monster(mon, x, y);
        let in_mklev = self.in_mklev;
        let m = self.mon_mut(mon);
        m.mcansee = true;
        m.mcanmove = true;
        m.mgenmklev = in_mklev;
        m.seen_resistance = M_SEEN_NOTHING;
        let peaceful = if mmflags & MM_ANGRY != 0 {
            false
        } else {
            self.peace_minded(&pm)
        };
        self.mon_mut(mon).mpeaceful = peaceful;
        if mmflags & MM_MINVIS != 0 {
            let m = self.mon_mut(mon);
            m.perminvis = true;
            if !m.invis_blkd {
                m.minvis = true;
            }
        }

        match pm.symbol {
            S_MIMIC => self.set_mimic_sym(mon),
            S_SPIDER | S_SNAKE => {
                if self.in_mklev {
                    if x != 0 && y != 0 {
                        self.mkobj_at(crate::mkobj::RANDOM_CLASS, x, y, true);
                    }
                    self.hideunder(mon);
                }
            }
            S_LIGHT | S_ELEMENTAL => {
                if mndx == PM_STALKER || mndx == PM_BLACK_LIGHT {
                    let m = self.mon_mut(mon);
                    m.perminvis = true;
                    m.minvis = true;
                }
            }
            S_EEL => {
                if self.in_mklev {
                    self.hideunder(mon);
                }
            }
            S_LEPRECHAUN => self.mon_mut(mon).msleeping = true,
            S_JABBERWOCK | S_NYMPH => {
                if self.rng.rn2(5) != 0 && !self.hero.uhave.amulet {
                    self.mon_mut(mon).msleeping = true;
                }
            }
            S_ORC => {
                if self.urace.mnum == PM_ELF {
                    self.mon_mut(mon).mpeaceful = false;
                }
            }
            S_UNICORN => {
                if pm.is_unicorn()
                    && sgn(i32::from(self.hero.ualign.type_)) == sgn(i32::from(pm.alignment))
                {
                    self.mon_mut(mon).mpeaceful = true;
                }
            }
            S_BAT if self.inhell() && pm.is_bat() => {
                self.mon_adjust_speed(mon, 2);
            }
            _ => {}
        }
        let ct = self.monsters[self.mon(mon).data as usize].emits_light();
        if ct > 0 {
            let m = self.mon(mon);
            let (mx, my) = (m.mx, m.my);
            self.new_light_source(
                mx,
                my,
                ct as i16,
                crate::light::LS_MONSTER,
                crate::light::LightId::Monster(mon),
            );
        }
        let mut mitem = STRANGE_OBJECT;
        if mndx == PM_VLAD_THE_IMPALER {
            mitem = CANDELABRUM_OF_INVOCATION;
        }
        self.mon_mut(mon).cham = NON_PM;
        // C also checks the hero's Protection_from_shape_changers; the
        // hero's intrinsics are not ported yet, so the hero has none.
        let mcham = crate::newcham::pm_to_cham(mndx);
        if mcham != NON_PM {
            self.mon_mut(mon).cham = mcham;
            if mndx != PM_VLAD_THE_IMPALER && self.newcham(mon, None) {
                allow_minvent = false;
            }
        } else if mndx == PM_WIZARD_OF_YENDOR {
            self.mon_mut(mon).iswiz = true;
            self.context.no_of_wizards += 1;
            if self.context.no_of_wizards == 1 && self.topology.is_named(uz, "earth") {
                mitem = SPE_DIG;
            }
        } else if mndx == PM_GHOST && mmflags & MM_NONAME == 0 {
            let name = self.rndghostname();
            self.christen_monst(mon, &name);
        } else if mndx == PM_CROESUS {
            mitem = TWO_HANDED_SWORD;
        } else if pm.sound == MS_NEMESIS {
            mitem = BELL_OF_OPENING;
        } else if mndx == PM_PESTILENCE {
            mitem = POT_SICKNESS;
        }
        if mitem != STRANGE_OBJECT && allow_minvent {
            self.mongets(mon, mitem);
        }

        if self.in_mklev {
            if (pm.is_ndemon() || mndx == PM_WUMPUS || mndx == PM_LONG_WORM || mndx == PM_GIANT_EEL)
                && !self.hero.uhave.amulet
                && self.rng.rn2(5) != 0
            {
                self.mon_mut(mon).msleeping = true;
            }
        } else if byyou {
            let (mx, my) = (self.mon(mon).mx, self.mon(mon).my);
            self.newsym(mx, my);
            self.set_apparxy(mon);
        }
        if pm.is_dprince() && pm.sound == MS_BRIBE {
            let m = self.mon_mut(mon);
            m.mpeaceful = true;
            m.minvis = true;
            m.perminvis = true;
            m.mavenge = false;
        }
        if mndx == PM_LONG_WORM {
            let wormno = self.get_wormno();
            self.mon_mut(mon).wormno = wormno;
            if wormno != 0 {
                let segs = if mmflags & MM_NOTAIL == 0 {
                    self.rng.rn2(5)
                } else {
                    0
                };
                self.initworm(mon, segs);
                if self.count_wsegs(mon) != 0 {
                    self.place_worm_tail_randomly(mon, x, y);
                }
            }
        }
        let make_emin = if mndx == PM_ALIGNED_CLERIC || mndx == PM_HIGH_CLERIC {
            mmflags & (MM_EPRI | MM_EMIN) == 0
        } else {
            mndx == PM_ANGEL && mmflags & MM_EMIN == 0 && self.rng.rn2(3) == 0
        };
        if make_emin {
            let min_align = (self.rng.rn2(3) - 1) as i8;
            let renegade = if mmflags & MM_ANGRY != 0 {
                true
            } else {
                self.rng.rn2(3) == 0
            };
            let ual = self.hero.ualign.type_;
            let m = self.mon_mut(mon);
            let m_id = m.m_id;
            // C newemin(): a new record remembers the monster's id.
            let emin = m
                .mextra
                .get_or_insert_with(Default::default)
                .emin
                .get_or_insert(crate::monst::EMin {
                    parentmid: m_id,
                    ..Default::default()
                });
            emin.min_align = min_align;
            emin.renegade = renegade;
            m.isminion = true;
            m.mpeaceful = if min_align == ual {
                !renegade
            } else {
                renegade
            };
        }
        self.set_malign(mon);
        if anymon && mmflags & MM_NOGRP == 0 {
            let (mx, my) = (self.mon(mon).mx, self.mon(mon).my);
            if pm.geno & G_SGROUP != 0 && self.rng.rn2(2) != 0 {
                self.m_initgrp(mon, mx, my, 3, mmflags);
            } else if pm.geno & G_LGROUP != 0 {
                if self.rng.rn2(3) != 0 {
                    self.m_initgrp(mon, mx, my, 10, mmflags);
                } else {
                    self.m_initgrp(mon, mx, my, 3, mmflags);
                }
            }
        }

        if allow_minvent {
            if pm.is_armed() {
                self.m_initweap(mon);
            }
            self.m_initinv(mon);
            self.m_dowear(mon, true);
            if self.rng.rn2(100) == 0
                && pm.is_domestic()
                && self.can_saddle(mon)
                && self.which_armor(mon, W_SADDLE).is_none()
            {
                self.put_saddle_on_mon(None, mon);
            }
        } else {
            assert!(
                self.mon(mon).minvent.is_none(),
                "discard_minvent() is not ported yet"
            );
            allow_minvent = false;
        }
        if pm.flags3 != 0 && mmflags & MM_NOWAIT == 0 {
            let m = self.mon_mut(mon);
            if pm.flags3 & M3_WAITFORU != 0 {
                m.mstrategy |= STRAT_WAITFORU;
            }
            if pm.flags3 & M3_CLOSE != 0 {
                m.mstrategy |= STRAT_CLOSE;
            }
            if pm.flags3 & (M3_WAITMASK | M3_COVETOUS) != 0 {
                m.mstrategy |= STRAT_APPEARMSG;
            }
        }
        if allow_minvent && self.migrating_objs.is_some() {
            // In case of waiting items.
            self.deliver_obj_to_mon(mon);
        }
        if !self.in_mklev {
            let (mx, my) = (self.mon(mon).mx, self.mon(mon).my);
            self.newsym(mx, my);
            // C then says the monster appears if the hero can see or sense
            // it, and stops an occupation. A new game makes its pet before
            // the hero's vision is first computed, so C says nothing then;
            // in play these need messages.
            assert!(
                !self.program_state.in_moveloop,
                "makemon()'s arrival message is not ported yet"
            );
        }
        Some(mon)
    }

    /// Gives new monster `mtmp` the first migrating object waiting for
    /// its kind, as an orc gang's loot waits for the gang's orcs. C's
    /// other callers deliver several (`DF_RANDOM`, `DF_ALL`).
    /// C: dokick.c:deliver_obj_to_mon(), with DF_NONE.
    fn deliver_obj_to_mon(&mut self, mtmp: MonId) {
        const MIGR_TO_SPECIES: i64 = 4096;
        const DELIVER_PM: u64 = M2_UNDEAD
            | M2_WERE
            | M2_HUMAN
            | M2_ELF
            | M2_DWARF
            | M2_GNOME
            | M2_ORC
            | M2_DEMON
            | M2_GIANT;
        let at_crime_scene = self.topology.in_mines(self.hero.level);
        for otmp in self.objs.nobj_chain(self.migrating_objs) {
            let o = self.objs.get(otmp);
            // The destination code.
            if o.owornmask & 0x7fff & MIGR_TO_SPECIES == 0 {
                continue;
            }
            let species = o.corpsenm;
            let flags2 = self.mon_data(mtmp).flags2;
            if species == i32::from(NON_PM) || (flags2 & DELIVER_PM) as i32 != species {
                continue;
            }
            self.obj_extract_self(otmp);
            let o = self.objs.get_mut(otmp);
            o.owornmask = 0;
            (o.ox, o.oy) = (0, 0);
            // Orcs and their kind name themselves after the gang.
            let oname = o.oextra.as_ref().and_then(|x| x.oname.clone());
            if species as u64 & M2_ORC != 0
                && let Some(oname) = oname
            {
                let named = self
                    .mon(mtmp)
                    .mextra
                    .as_ref()
                    .is_some_and(|x| x.mgivenname.is_some());
                if !named && (at_crime_scene || self.rng.rn2(2) == 0) {
                    // Away from the crime scene, one who bought the goods.
                    let gang = at_crime_scene.then_some(oname.as_bytes());
                    self.christen_orc(mtmp, gang, " the Fence");
                }
                // C: free_oname()
                if let Some(x) = self.objs.get_mut(otmp).oextra.as_mut() {
                    x.oname = None;
                }
            }
            let o = self.objs.get_mut(otmp);
            o.corpsenm = i32::from(NON_PM);
            o.omigr_from_dnum = 0;
            o.omigr_from_dlevel = 0;
            self.add_to_minv(mtmp, otmp);
            break;
        }
    }
}

/// C `steeds[]` (`steed.c`): the classes a saddle fits.
const STEEDS: [i8; 6] = [
    S_QUADRUPED,
    S_UNICORN,
    S_ANGEL,
    S_CENTAUR,
    S_DRAGON,
    S_JABBERWOCK,
];

impl Game {
    /// Whether monster `mon` can wear a saddle.
    /// C: steed.c:can_saddle()
    pub fn can_saddle(&self, mon: MonId) -> bool {
        let ptr = self.mon_data(mon);
        STEEDS.contains(&ptr.symbol)
            && ptr.size >= MZ_MEDIUM
            && (!ptr.humanoid() || ptr.symbol == S_CENTAUR)
            && !ptr.amorphous()
            && !ptr.noncorporeal()
            && !ptr.is_whirly()
            && !ptr.unsolid()
    }

    /// Puts `saddle`, or a new, fully identified one, on monster `mon`, if
    /// it can wear one and has none.
    /// C: steed.c:put_saddle_on_mon()
    pub fn put_saddle_on_mon(&mut self, saddle: Option<crate::game::ObjectId>, mon: MonId) {
        if !self.can_saddle(mon) || self.which_armor(mon, W_SADDLE).is_some() {
            // C reports a saddle that would be orphaned with impossible().
            return;
        }
        let saddle = match saddle {
            Some(saddle) => saddle,
            None => {
                let saddle = self.mksobj(SADDLE, true, false);
                self.fully_identify_obj(saddle);
                saddle
            }
        };
        assert!(!self.mpickobj(mon, saddle), "merged saddle?");
        let m_id = self.mon(mon).m_id;
        self.mon_mut(mon).misc_worn_check |= W_SADDLE;
        let o = self.objs.get_mut(saddle);
        o.owornmask = W_SADDLE;
        o.corpsenm = m_id as i32; // C `leashmon`
        self.update_mon_extrinsics(mon, saddle, true);
    }

    /// The hero learns everything about object `obj`.
    ///
    /// C also discovers an artifact and an egg's type; neither reaches this
    /// yet.
    /// C: invent.c:fully_identify_obj()
    /// C: invent.c:set_cknown_lknown()
    pub fn fully_identify_obj(&mut self, obj: crate::game::ObjectId) {
        let otyp = self.objs.get(obj).otyp;
        self.makeknown(otyp);
        let o = self.objs.get(obj);
        assert!(
            o.oartifact == 0 && !(o.otyp == EGG && o.corpsenm != i32::from(NON_PM)),
            "discovering artifacts and egg types is not ported yet"
        );
        self.observe_object(obj);
        let o = self.objs.get_mut(obj);
        o.known = true;
        o.bknown = true;
        o.rknown = true;
        // C set_cknown_lknown().
        if (LARGE_BOX..=BAG_OF_TRICKS).contains(&o.otyp) || o.otyp == STATUE {
            o.cknown = true;
            o.lknown = true;
        } else if o.otyp == TIN {
            o.cknown = true;
        }
    }

    /// The light radius of lit candles `obj`.
    /// C: light.c:candle_light_range()
    fn candle_light_range(&self, obj: crate::game::ObjectId) -> i16 {
        let o = self.objs.get(obj);
        if o.otyp == CANDELABRUM_OF_INVOCATION {
            if o.spe < 4 {
                2
            } else if o.spe < 7 {
                3
            } else {
                4
            }
        } else if o.otyp == TALLOW_CANDLE || o.otyp == WAX_CANDLE {
            let n = o.quan;
            let mut radius: i16 = 1;
            while i64::from(radius) * i64::from(radius) <= n && radius < crate::light::MAX_RADIUS {
                radius += 1;
            }
            radius
        } else {
            3
        }
    }

    /// Lights a candle carried by a monster or left on the floor.
    ///
    /// C also lights lamps, oil and artifacts; only candles are needed during
    /// creation so far.
    /// C: timeout.c:begin_burn()
    pub fn begin_burn(&mut self, obj: crate::game::ObjectId) {
        let o = self.objs.get(obj);
        assert!(
            matches!(o.otyp, TALLOW_CANDLE | WAX_CANDLE | OIL_LAMP)
                && matches!(o.where_, crate::obj::OBJ_MINVENT | crate::obj::OBJ_FLOOR),
            "begin_burn() of other objects is not ported yet"
        );
        if o.age == 0 {
            return;
        }
        let (turns, radius) = if o.otyp == OIL_LAMP {
            let turns = if o.age > 150 {
                o.age - 150
            } else if o.age > 100 {
                o.age - 100
            } else if o.age > 50 {
                o.age - 50
            } else if o.age > 25 {
                o.age - 25
            } else {
                o.age
            };
            (turns, 3)
        } else {
            let turns = if o.age > 75 {
                o.age - 75
            } else if o.age > 15 {
                o.age - 15
            } else {
                o.age
            };
            (turns, self.candle_light_range(obj))
        };
        let (where_, carrier, ox, oy) = (o.where_, o.ocarry, o.ox, o.oy);
        if self.start_timer(
            turns,
            crate::timeout::TIMER_OBJECT,
            crate::timeout::BURN_OBJECT,
            crate::timeout::TimerArg::Object(obj),
        ) {
            let o = self.objs.get_mut(obj);
            o.lamplit = true;
            o.age -= turns;
            let (x, y) = if where_ == crate::obj::OBJ_MINVENT {
                let m = self.mon(carrier.expect("carried"));
                (m.mx, m.my)
            } else {
                (ox, oy)
            };
            self.new_light_source(
                x,
                y,
                radius,
                crate::light::LS_OBJECT,
                crate::light::LightId::Object(obj),
            );
        } else {
            self.objs.get_mut(obj).lamplit = false;
        }
    }
}

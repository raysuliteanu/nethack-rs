//! Monster creation (`makemon.c`): choosing monster types for the level, and
//! making monsters with their inventory.
//!
//! C: makemon.c

use std::sync::Arc;

use crate::game::{Game, MonsterId};
use crate::tables::MonsterType;
use crate::tables::ids::*;

/// How strongly a dungeon's alignment favors monsters.
/// C: ALIGNWEIGHT
const ALIGNWEIGHT: i32 = 4;
/// C: A_NEUTRAL
const A_NEUTRAL: i8 = 0;
/// Alignment masks.
/// C: AM_LAWFUL, AM_NEUTRAL, AM_CHAOTIC
const AM_LAWFUL: i32 = 4;
const AM_NEUTRAL: i32 = 2;
const AM_CHAOTIC: i32 = 1;
/// The number of monster classes.
/// C: MAXMCLASSES
const MAXMCLASSES: usize = crate::tables::ids::MAXMCLASSES as usize;

/// C macro: monst.h:monmax_difficulty()
fn max_monster_difficulty(levdif: i32, ulevel: i32) -> i32 {
    (levdif + ulevel) / 2
}

/// C macro: monst.h:monmin_difficulty()
fn min_monster_difficulty(levdif: i32) -> i32 {
    levdif / 6
}

/// C: hacklib.c:sgn()
fn sign(n: i32) -> i32 {
    n.signum()
}

/// The monsters before `SPECIAL_PM` sorted by class and then difficulty,
/// and each class's highest frequency. C computes them when they are first
/// needed and keeps them, though an erinys gets harder with the hero's
/// abuse.
/// C: init_mongen_order()
#[derive(Debug)]
pub struct MonsterGenerationOrder {
    order: Vec<i32>,
    /// C: mclass_maxf
    class_max_frequency: [i8; MAXMCLASSES],
}

/// The element size of C's `mongen_order[]`.
/// C: sizeof(int)
const C_INT_SIZE: usize = 4;

impl MonsterGenerationOrder {
    /// C: makemon.c:init_mongen_order()
    /// C: makemon.c:cmp_init_mongen_order()
    fn new(monsters: &[MonsterType]) -> Self {
        let mut order: Vec<i32> = (0..i32::from(NUMMONS)).collect();
        let mut mclass_maxf = [0i8; MAXMCLASSES];
        for m in &monsters[..NUMMONS as usize] {
            let freq = (m.generation_flags & G_FREQ) as i8;
            let class = m.symbol as usize;
            if freq > mclass_maxf[class] {
                mclass_maxf[class] = freq;
            }
        }
        let key = |i: &i32| {
            let m = &monsters[*i as usize];
            i32::from(m.difficulty) | (i32::from(m.symbol) << 8)
        };
        crate::c_qsort::c_qsort(&mut order[..SPECIAL_PM as usize], C_INT_SIZE, |a, b| {
            key(a) - key(b)
        });
        MonsterGenerationOrder {
            order,
            class_max_frequency: mclass_maxf,
        }
    }
}

impl MonsterType {
    /// C macro: monst.h:montooweak()
    fn monster_too_weak(&self, level: i32) -> bool {
        i32::from(self.difficulty) < level
    }

    /// C macro: monst.h:montoostrong()
    pub(crate) fn monster_too_strong(&self, level: i32) -> bool {
        i32::from(self.difficulty) > level
    }
}

impl Game {
    /// Whether the hero is in Gehennom.
    /// C macro: dungeon.h:Inhell
    pub fn hero_in_gehennom(&self) -> bool {
        self.topology.in_hell(self.hero.level)
    }

    /// Whether monster type `monster_type` is the elemental native to the hero's
    /// elemental plane.
    /// C: makemon.c:is_home_elemental()
    pub fn is_home_elemental(&self, monster_type: &MonsterType) -> bool {
        if monster_type.symbol != S_ELEMENTAL {
            return false;
        }
        let uz = self.hero.level;
        let plane = match monster_type.species_index_of() {
            PM_AIR_ELEMENTAL => "air",
            PM_FIRE_ELEMENTAL => "fire",
            PM_EARTH_ELEMENTAL => "earth",
            PM_WATER_ELEMENTAL => "water",
            _ => return false,
        };
        self.topology.is_named(uz, plane)
    }

    /// Whether monster type `monster_type` cannot live on the hero's elemental
    /// plane.
    /// C: makemon.c:wrong_elem_type()
    fn wrong_element_type(&self, monster_type: &MonsterType) -> bool {
        let uz = self.hero.level;
        let topology = &self.topology;
        if monster_type.symbol == S_ELEMENTAL {
            !self.is_home_elemental(monster_type)
        } else if topology.is_named(uz, "earth") {
            false
        } else if topology.is_named(uz, "water") {
            !monster_type.is_swimmer()
        } else if topology.is_named(uz, "fire") {
            !monster_type.species_resistance(MR_FIRE)
        } else if topology.is_named(uz, "air") {
            !(monster_type.is_flyer() && monster_type.symbol != S_TRAPPER)
                && !monster_type.is_floater()
                && !monster_type.amorphous()
                && !monster_type.noncorporeal()
                && !monster_type.is_whirly()
        } else {
            false
        }
    }

    /// Whether monster type `species` is too rare for random generation here.
    /// C: makemon.c:uncommon()
    fn uncommon(&self, species: usize) -> bool {
        let m = &self.monster_types[species];
        if m.generation_flags & (G_NOGEN | G_UNIQ) != 0 {
            return true;
        }
        if u16::from(self.monster_vitals[species].flags) & G_GONE != 0 {
            return true;
        }
        if self.hero_in_gehennom() {
            m.alignment > A_NEUTRAL
        } else {
            m.generation_flags & G_HELL != 0
        }
    }

    /// How much the level's alignment favors monster type `monster_type` (0-5).
    /// C caches the special-level lookup by turn in statics, which the port
    /// keeps in `align_shift_cache`. The cache ignores the level, which is
    /// upstream bug UB-008; this is bug-compatible with C.
    /// C: makemon.c:align_shift()
    fn align_shift(&mut self, monster_type: &MonsterType) -> i32 {
        let uz = self.hero.level;
        let level_address = match self.align_shift_cache {
            Some((moves, level_address)) if moves == self.moves => level_address,
            _ => {
                let level_address = self.topology.is_special(uz).map(|level| level.address);
                self.align_shift_cache = Some((self.moves, level_address));
                level_address
            }
        };
        let align = match level_address {
            Some(level_address) => self.topology.generation_alignment(level_address),
            // Upstream bug UB-016: bug-compatible with C, whose dungeon
            // alignment is always none here.
            None => self.topology.dungeon_flags_align(uz),
        };
        let maligntyp = i32::from(monster_type.alignment);
        match align {
            AM_LAWFUL => (maligntyp + 20) / (2 * ALIGNWEIGHT),
            AM_NEUTRAL => (20 - maligntyp.abs()) / ALIGNWEIGHT,
            AM_CHAOTIC => (-(maligntyp - 20)) / (2 * ALIGNWEIGHT),
            _ => 0,
        }
    }

    /// 3 if monster type `monster_type` resists the level's heat or cold, else 0.
    /// C: makemon.c:temperature_shift()
    fn temperature_shift(&self, monster_type: &MonsterType) -> i32 {
        let temperature = self.level.temperature;
        if temperature != 0
            && monster_type.species_resistance(if temperature > 0 { MR_FIRE } else { MR_COLD })
        {
            3
        } else {
            0
        }
    }

    /// C: makemon.c:rndmonst()
    pub fn random_species(&mut self) -> Option<i16> {
        self.random_species_adjusted(0, 0)
    }

    /// A random monster type suitable for the hero's level, with the
    /// difficulty range shifted by `minadj` and `maxadj`, or `None` if no
    /// common type fits.
    /// C: makemon.c:rndmonst_adj()
    pub fn random_species_adjusted(&mut self, minadj: i32, maxadj: i32) -> Option<i16> {
        let uz = self.hero.level;
        if uz.dungeon == self.topology.special_dungeons.quest
            && self.rng.below(7) != 0
            && let Some(monster_type) = self.quest_monster_type()
        {
            return Some(monster_type);
        }
        let zlevel = self.level_difficulty();
        let minmlev = min_monster_difficulty(zlevel) + minadj;
        let maxmlev = max_monster_difficulty(zlevel, self.hero.experience_level) + maxadj;
        let upper = self.topology.is_named(uz, "rogue");
        let elemlevel = self.topology.in_endgame(uz) && !self.topology.is_named(uz, "astral");
        let inhell = self.hero_in_gehennom();

        let mut totalweight = 0;
        let mut selected = None;
        for species in LOW_PM as usize..SPECIAL_PM as usize {
            let monster_type = self.monster_types[species];
            if monster_type.monster_too_weak(minmlev) || monster_type.monster_too_strong(maxmlev) {
                continue;
            }
            let monsym = crate::tables::DEF_MONSYMS[monster_type.symbol as usize].symbol as u8;
            if upper && !monsym.is_ascii_uppercase() {
                continue;
            }
            if elemlevel && self.wrong_element_type(&monster_type) {
                continue;
            }
            if self.uncommon(species) {
                continue;
            }
            if inhell && monster_type.generation_flags & G_NOHELL != 0 {
                continue;
            }
            let mut weight =
                i32::from(monster_type.generation_flags & G_FREQ) + self.align_shift(&monster_type);
            weight += self.temperature_shift(&monster_type);
            if !(0..=127).contains(&weight) {
                // C reports this with impossible().
                weight = 0;
            }
            if weight > 0 {
                totalweight += weight;
                if self.rng.below(totalweight) < weight {
                    selected = Some(species);
                }
            }
        }
        match selected {
            Some(species) if !self.uncommon(species) => Some(species as i16),
            _ => None,
        }
    }

    /// A monster type of class `class` for the level; see
    /// [`Game::random_aligned_species_of_class`].
    /// C: makemon.c:mkclass()
    pub fn random_species_of_class(&mut self, class: i8, spc: u16) -> Option<i16> {
        self.random_aligned_species_of_class(class, spc, crate::artifact::A_NONE)
    }

    /// A random monster type of class `class` (of alignment `atyp` unless
    /// `A_NONE`), favoring weaker ones; `spc` holds `mons[].geno` bits to
    /// allow anyway, and `G_IGNORE` to allow genocided types.
    ///
    /// C reports a bad class or an empty one with impossible().
    /// C: makemon.c:mkclass_aligned()
    pub fn random_aligned_species_of_class(
        &mut self,
        class: i8,
        spc: u16,
        atyp: i8,
    ) -> Option<i16> {
        let maxmlev = self.level_difficulty() >> 1;
        let gehennom = self.hero_in_gehennom();
        if class < 1 || class as usize >= MAXMCLASSES {
            return None;
        }
        let mongen = Arc::clone(
            self.monster_generation_order
                .get_or_insert_with(|| Arc::new(MonsterGenerationOrder::new(&self.monster_types))),
        );
        let monsi = |i: usize| mongen.order[i] as usize;
        let zero_freq_for_entire_class = mongen.class_max_frequency[class as usize] == 0;
        let special = SPECIAL_PM as usize;
        let mut first = LOW_PM as usize;
        while first < special && self.monster_types[monsi(first)].symbol != class {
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
        while last < special && self.monster_types[monsi(last)].symbol == class {
            let m = monsi(last);
            if atyp != crate::artifact::A_NONE
                && sign(i32::from(self.monster_types[m].alignment)) != sign(i32::from(atyp))
            {
                last += 1;
                continue;
            }
            let mut gn_mask = G_NOGEN | G_UNIQ;
            if self.rng.below(9) != 0 || class == S_LICH {
                gn_mask |= if gehennom { G_NOHELL } else { G_HELL };
            }
            gn_mask &= !spc;
            if self.can_generate(m, mv_mask, gn_mask) {
                if num != 0
                    && self.monster_types[m].monster_too_strong(maxmlev)
                    && self.monster_types[m].difficulty
                        > self.monster_types[monsi(last - 1)].difficulty
                    && self.rng.below(2) != 0
                {
                    break;
                }
                let mut k = i32::from(self.monster_types[m].generation_flags & G_FREQ);
                if k == 0 && zero_freq_for_entire_class {
                    k = 1;
                }
                if k > 0 {
                    let monster_type = self.monster_types[m];
                    nums[m] = k + 1
                        - i32::from(
                            self.adjusted_level(&monster_type) > self.hero.experience_level * 2,
                        );
                    num += nums[m];
                }
            }
            last += 1;
        }
        if num == 0 {
            return None;
        }
        let mut num = self.rng.roll(num);
        while first < last {
            num -= nums[monsi(first)];
            if num <= 0 {
                break;
            }
            first += 1;
        }
        (nums[monsi(first)] != 0).then_some(monsi(first) as i16)
    }

    /// Whether `random_species_of_class()` may pick monster type `species`.
    /// C: makemon.c:mk_gen_ok()
    pub(crate) fn can_generate(&self, species: usize, mvflagsmask: u16, genomask: u16) -> bool {
        let monster_type = &self.monster_types[species];
        u16::from(self.monster_vitals[species].flags) & mvflagsmask == 0
            && monster_type.generation_flags & genomask == 0
            && !monster_type.is_placeholder()
            && monster_type.index != i32::from(PM_MAIL_DAEMON)
    }

    /// Monster type `monster_type`'s level, adjusted for the level's difficulty and
    /// the hero's experience level.
    /// C: makemon.c:adj_lev()
    pub fn adjusted_level(&self, monster_type: &MonsterType) -> i32 {
        let mlevel = i32::from(monster_type.level);
        if monster_type.index == i32::from(PM_WIZARD_OF_YENDOR) {
            let died = i32::from(self.monster_vitals[PM_WIZARD_OF_YENDOR as usize].died);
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
        let tmp2 = self.hero.experience_level - mlevel;
        if tmp2 > 0 {
            tmp += tmp2 / 4;
        }
        let limit = ((3 * mlevel) / 2).min(49);
        if tmp > limit { limit } else { tmp.max(0) }
    }

    /// A random quest enemy type for the hero's role.
    /// C: questpgr.c:qt_montype()
    pub fn quest_monster_type(&mut self) -> Option<i16> {
        let (num, symbol) = if self.rng.below(5) != 0 {
            (self.role.enemy1_species, self.role.enemy1_class)
        } else {
            (self.role.enemy2_species, self.role.enemy2_class)
        };
        if num != NON_PM
            && self.rng.below(5) != 0
            && u16::from(self.monster_vitals[num as usize].flags) & G_GENOD == 0
        {
            return Some(num);
        }
        self.random_species_of_class(symbol, 0)
    }
}

/// How many of a monster type can be born, by default.
/// C: MAXMONNO
pub const MAXMONNO: i32 = 120;
/// C: A_LAWFUL
const A_LAWFUL: i32 = 1;
/// What a mimic looks like.
/// C: M_AP_NOTHING
pub const APPEARANCE_NOTHING: u8 = 0;
/// C: M_AP_FURNITURE
pub const APPEARANCE_FURNITURE: u8 = 1;
/// C: M_AP_OBJECT
pub const APPEARANCE_OBJECT: u8 = 2;
/// C: M_AP_MONSTER
pub const APPEARANCE_MONSTER: u8 = 3;
/// Added to a kind when the hero has seen the mimicked object up close.
/// C: M_AP_F_DKNOWN
pub const APPEARANCE_SEEN_CLOSE: u8 = 8;
/// C: M_SEEN_NOTHING
const M_SEEN_NOTHING: u64 = 0;
/// Mimic furniture, a pseudo-class of `MIMIC_SYMS`.
/// C: MAXOCLASSES
const MAXOCLASSES_SYM: i8 = MAXOCLASSES;

/// What a mimic outside a shop pretends to be.
/// C: syms[]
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

/// C: ghostnames[]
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

/// A golem type's fixed hit points.
/// C: makemon.c:golemhp()
pub fn golem_hit_points(type_: i16) -> i32 {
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
pub fn birth_limit(species: i16) -> i32 {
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
    pub fn propagate(&mut self, species: i16, tally: bool, ghostly: bool) -> bool {
        let lim = birth_limit(species);
        let i = species as usize;
        let gone = u16::from(self.monster_vitals[i].flags) & G_GONE != 0;
        let result = i32::from(self.monster_vitals[i].born) < lim && !gone;
        let geno = self.monster_types[i].generation_flags;
        if geno & G_UNIQ != 0 && species != PM_HIGH_CLERIC {
            self.monster_vitals[i].flags |= G_EXTINCT as u8;
        }
        if self.monster_vitals[i].born < 255 && tally && (!ghostly || result) {
            self.monster_vitals[i].born += 1;
        }
        if i32::from(self.monster_vitals[i].born) >= lim
            && geno & G_NOGEN == 0
            && u16::from(self.monster_vitals[i].flags) & G_EXTINCT == 0
        {
            self.monster_vitals[i].flags |= G_EXTINCT as u8;
        }
        result
    }

    /// Sets a new monster's level and hit points for type `species`.
    /// C: makemon.c:newmonhp()
    pub fn new_monster_hit_points(&mut self, monster: crate::game::MonsterId, species: i16) {
        let monster_type = self.monster_types[species as usize];
        let m_lev = self.adjusted_level(&monster_type);
        let mut basehp = 0;
        let mut m_lev = m_lev;
        let mut hp;
        if monster_type.is_golem() {
            hp = golem_hit_points(species);
        } else if monster_type.is_rider() {
            basehp = 10;
            hp = self.rng.dice(basehp, 8);
        } else if monster_type.level > 49 {
            hp = 2 * (i32::from(monster_type.level) - 6);
            m_lev = hp / 4;
        } else if monster_type.symbol == S_DRAGON && species >= PM_GRAY_DRAGON {
            basehp = m_lev;
            hp = if self.topology.in_endgame(self.hero.level) {
                8 * basehp
            } else {
                4 * basehp + self.rng.dice(basehp, 4)
            };
        } else if m_lev == 0 {
            basehp = 1;
            hp = self.rng.roll(4);
        } else {
            basehp = m_lev;
            hp = self.rng.dice(basehp, 8);
            if self.is_home_elemental(&monster_type) {
                hp *= 3;
            }
        }
        let m = self.monster_mut(monster);
        m.level = m_lev as u8;
        m.hit_points = hp;
        m.max_hit_points = hp;
        if m.max_hit_points == basehp {
            m.max_hit_points += 1;
            m.hit_points = m.max_hit_points;
        }
    }

    /// C macro: makemon.c:quest_mon_represents_role()
    fn quest_monster_represents_role(&self, monster_type: &MonsterType, role_pm: i16) -> bool {
        monster_type.symbol == S_HUMAN
            && self.role.species == role_pm
            && (monster_type.sound == MS_LEADER || monster_type.sound == MS_NEMESIS)
    }

    /// The quest artifact (0) or the role's leader, nemesis or guardian
    /// monster type (`MS_*`).
    /// C: questpgr.c:quest_info()
    pub fn quest_info(&self, kind: u8) -> i16 {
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
    pub fn peace_minded(&mut self, monster_type: &MonsterType) -> bool {
        let mal = i32::from(monster_type.alignment);
        let ual = i32::from(self.hero.alignment.kind);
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
        if sign(mal) != sign(ual) {
            return false;
        }
        if mal < i32::from(A_NEUTRAL) && self.hero.special_items.amulet {
            return false;
        }
        if monster_type.is_minion() {
            return self.hero.alignment.record >= 0;
        }
        let record = self.hero.alignment.record.max(-15);
        self.rng.below(16 + record) != 0 && self.rng.below(2 + mal.abs()) != 0
    }

    /// Sets how killing monster `monster` changes the hero's alignment record.
    /// C: makemon.c:set_malign()
    pub fn set_malign(&mut self, monster: crate::game::MonsterId) {
        let m = self.monster(monster);
        let monster_type = self.monster_types[m.species as usize];
        let mut mal = i32::from(monster_type.alignment);
        if m.is_priest || m.is_minion {
            // Some monsters have individual alignments.
            let extra = m.extensions.as_ref();
            if m.is_priest
                && let Some(epri) = extra.and_then(|x| x.priest)
            {
                mal = i32::from(epri.shrine_alignment);
            } else if m.is_minion
                && let Some(emin) = extra.and_then(|x| x.minion)
            {
                mal = i32::from(emin.alignment);
            }
            // Unless the alignment is none, -5, 0 or 5.
            if mal != i32::from(crate::artifact::A_NONE) {
                mal *= 5;
            }
        }
        let coaligned = sign(mal) == sign(i32::from(self.hero.alignment.kind));
        let peaceful = m.peaceful;
        let absmal = mal.abs();
        let malign = if monster_type.sound == MS_LEADER {
            -20
        } else if mal == i32::from(crate::artifact::A_NONE) {
            if peaceful { 0 } else { 20 }
        } else if monster_type.always_peaceful() {
            if peaceful {
                -3 * absmal.max(5)
            } else {
                3 * absmal.max(5)
            }
        } else if monster_type.always_hostile() {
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
        self.monster_mut(monster).alignment = malign as i8;
    }

    /// Puts monster `monster` at (`x`, `y`) on the map.
    ///
    /// C reports a bad position or an occupied one with impossible().
    /// C: steed.c:place_monster()
    pub fn place_monster(&mut self, monster: crate::game::MonsterId, x: i16, y: i16) {
        let m = self.monster_mut(monster);
        m.x = x;
        m.y = y;
        m.state = crate::monster::MON_FLOOR;
        self.level.monster_at[x as usize * crate::level::ROWNO + y as usize] = Some(monster);
    }

    /// Gives free object `object` to monster `monster`; true if it merged into a
    /// stack (and `object` is gone).
    /// C: steal.c:mpickobj()
    pub fn monster_pick_up(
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
    pub fn give_monster_object(
        &mut self,
        monster: crate::game::MonsterId,
        object_type: i16,
    ) -> Option<crate::game::ObjectId> {
        if object_type == 0 {
            return None;
        }
        let object = self.make_object(object_type, true, false);
        let monster_type = self.monster_type_of(monster);
        let lminion =
            monster_type.is_minion() && self.monster_alignment_type(monster) == A_LAWFUL as i8;
        if monster_type.symbol == S_DEMON {
            if self.objects.get(object).blessed {
                self.curse(object);
            }
        } else if lminion {
            let o = self.objects.get_mut(object);
            o.cursed = false;
            if o.special < 0 {
                o.special = 0;
            }
            o.erodeproof = true;
            o.erosion = 0;
            o.corrosion = 0;
        } else if monster_type.is_player_monster() && self.is_sword(object) {
            let spe = 3 + self.rng.below(4);
            self.objects.get_mut(object).special = spe as i8;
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
    pub fn monster_alignment_type(&self, monster: crate::game::MonsterId) -> i8 {
        let m = self.monster(monster);
        let extra = m.extensions.as_ref();
        let algn = if m.is_priest {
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
        if algn == crate::artifact::A_NONE {
            crate::artifact::A_NONE
        } else {
            algn.signum()
        }
    }

    /// Gives monster `monster` a stack of `object_type` to throw, 3 to `oquan` + 2.
    /// C: makemon.c:m_initthrow()
    fn give_monster_missiles(
        &mut self,
        monster: crate::game::MonsterId,
        object_type: i16,
        oquan: i32,
    ) {
        let object = self.make_object(object_type, true, false);
        let quan = i64::from(self.rng.range(oquan, 3));
        self.objects.get_mut(object).quantity = quan;
        self.objects.get_mut(object).weight = self.weight(object) as u32;
        if object_type == ORCISH_ARROW {
            self.objects.get_mut(object).trapped = true;
        }
        self.monster_pick_up(monster, object);
    }

    /// Gives monster `monster` `amount` gold.
    /// C: makemon.c:mkmonmoney()
    pub fn give_monster_gold(&mut self, monster: crate::game::MonsterId, amount: i64) {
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
        let emin = m
            .extensions
            .as_mut()
            .and_then(|x| x.minion.as_mut())
            .expect("MM_EMIN made EMIN");
        emin.alignment = alignment;
        emin.renegade = coaligned && !peaceful;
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
    pub fn random_defensive_item(&mut self, monster: crate::game::MonsterId) -> i16 {
        let monster_type = self.monster_type_of(monster);
        let difficulty = i32::from(self.monster_types[monster_type.index as usize].difficulty);
        if !self.monster_uses_items(&monster_type) {
            return 0;
        }
        let mut trycnt = 0;
        loop {
            let roll = self.rng.below(
                8 + i32::from(difficulty > 3)
                    + i32::from(difficulty > 6)
                    + i32::from(difficulty > 8),
            );
            match roll {
                6 | 9 => {
                    if self.no_teleport_level(monster) && {
                        trycnt += 1;
                        trycnt < 2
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
    pub fn random_offensive_item(&mut self, monster: crate::game::MonsterId) -> i16 {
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
    pub fn random_misc_item(&mut self, monster: crate::game::MonsterId) -> i16 {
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
        let (isgd, peaceful) = (m.is_guard, m.peaceful);
        if self.rng.below(40) == 0 && !monster_type.nonliving() && !vampshifter {
            return AMULET_OF_LIFE_SAVING;
        }
        let see_invisible = self.has_property(SEE_INVIS);
        match self.rng.below(3) {
            0 => {
                if isgd {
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

impl Game {
    /// Gives an armed monster its weapons (and some its armor).
    /// C: makemon.c:m_initweap()
    fn give_monster_weapons(&mut self, monster: MonsterId) {
        let monster_type = self.monster_type_of(monster);
        let mm = monster_type.species_index_of();
        if self.topology.is_named(self.hero.level, "rogue") {
            return;
        }
        let mut handled = true;
        match monster_type.symbol {
            S_GIANT => {
                if self.rng.below(2) != 0 {
                    self.give_monster_object(monster, if mm != PM_ETTIN { BOULDER } else { CLUB });
                }
                if mm != PM_ETTIN && self.rng.below(5) == 0 {
                    let object_type = if self.rng.below(2) != 0 {
                        TWO_HANDED_SWORD
                    } else {
                        BATTLE_AXE
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_HUMAN => self.give_human_weapons(monster, &monster_type, mm),
            S_ANGEL => {
                if monster_type.humanoid() {
                    let weapon_type = if self.rng.below(3) != 0 {
                        LONG_SWORD
                    } else {
                        SILVER_MACE
                    };
                    let nam = if weapon_type == LONG_SWORD {
                        "Sunsword"
                    } else {
                        "Demonbane"
                    };
                    let mut object = self.make_object(weapon_type, false, false);
                    let m = self.monster(monster);
                    let mal = if m.is_minion {
                        m.extensions
                            .as_ref()
                            .and_then(|x| x.minion)
                            .map_or(0, |e| e.alignment)
                    } else {
                        monster_type.alignment
                    };
                    if (self.rng.below(20) == 0 || monster_type.is_lord())
                        && sign(i32::from(mal)) == A_LAWFUL
                    {
                        object = self.name_object(object, nam, ONAME_RANDOM);
                    }
                    self.bless(object);
                    let spe = self.rng.below(4) + if weapon_type == SILVER_MACE { 3 } else { 0 };
                    let o = self.objects.get_mut(object);
                    o.erodeproof = true;
                    o.special = spe as i8;
                    self.monster_pick_up(monster, object);
                    let shield = if self.rng.below(4) == 0 || monster_type.is_lord() {
                        SHIELD_OF_REFLECTION
                    } else {
                        LARGE_SHIELD
                    };
                    let object = self.make_object(shield, false, false);
                    let o = self.objects.get_mut(object);
                    o.erodeproof = true;
                    o.special = 0;
                    self.monster_pick_up(monster, object);
                }
            }
            S_HUMANOID => {
                if mm == PM_HOBBIT {
                    match self.rng.below(3) {
                        0 => {
                            self.give_monster_object(monster, DAGGER);
                        }
                        1 => {
                            self.give_monster_object(monster, ELVEN_DAGGER);
                        }
                        _ => {
                            self.give_monster_object(monster, SLING);
                            let object_type = if self.rng.below(4) == 0 { FLINT } else { ROCK };
                            self.give_monster_missiles(monster, object_type, 6);
                        }
                    }
                    if self.rng.below(10) == 0 {
                        self.give_monster_object(monster, ELVEN_MITHRIL_COAT);
                    }
                    if self.rng.below(10) == 0 {
                        self.give_monster_object(monster, DWARVISH_CLOAK);
                    }
                } else if monster_type.is_dwarf() {
                    if self.rng.below(7) != 0 {
                        self.give_monster_object(monster, DWARVISH_CLOAK);
                    }
                    if self.rng.below(7) != 0 {
                        self.give_monster_object(monster, IRON_SHOES);
                    }
                    if self.rng.below(4) == 0 {
                        self.give_monster_object(monster, DWARVISH_SHORT_SWORD);
                        if self.rng.below(2) != 0 {
                            self.give_monster_object(monster, DWARVISH_MATTOCK);
                        } else {
                            let object_type = if self.rng.below(2) != 0 {
                                AXE
                            } else {
                                DWARVISH_SPEAR
                            };
                            self.give_monster_object(monster, object_type);
                            self.give_monster_object(monster, DWARVISH_ROUNDSHIELD);
                        }
                        self.give_monster_object(monster, DWARVISH_IRON_HELM);
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, DWARVISH_MITHRIL_COAT);
                        }
                    } else {
                        let object_type = if self.rng.below(3) == 0 {
                            PICK_AXE
                        } else {
                            DAGGER
                        };
                        self.give_monster_object(monster, object_type);
                    }
                }
            }
            S_KOP => {
                if self.rng.below(4) == 0 {
                    self.give_monster_missiles(monster, CREAM_PIE, 2);
                }
                if self.rng.below(3) == 0 {
                    let object_type = if self.rng.below(2) != 0 {
                        CLUB
                    } else {
                        RUBBER_HOSE
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_ORC => {
                if self.rng.below(2) != 0 {
                    self.give_monster_object(monster, ORCISH_HELM);
                }
                let kind = if mm != PM_ORC_CAPTAIN {
                    mm
                } else if self.rng.below(2) != 0 {
                    PM_MORDOR_ORC
                } else {
                    PM_URUK_HAI
                };
                match kind {
                    PM_MORDOR_ORC => {
                        for object_type in [SCIMITAR, ORCISH_SHIELD, KNIFE, ORCISH_CHAIN_MAIL] {
                            if self.rng.below(3) == 0 {
                                self.give_monster_object(monster, object_type);
                            }
                        }
                    }
                    PM_URUK_HAI => {
                        for object_type in [ORCISH_CLOAK, ORCISH_SHORT_SWORD, IRON_SHOES] {
                            if self.rng.below(3) == 0 {
                                self.give_monster_object(monster, object_type);
                            }
                        }
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, ORCISH_BOW);
                            self.give_monster_missiles(monster, ORCISH_ARROW, 12);
                        }
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, URUK_HAI_SHIELD);
                        }
                    }
                    _ => {
                        if mm != PM_ORC_SHAMAN && self.rng.below(2) != 0 {
                            let object_type = if mm == PM_GOBLIN || self.rng.below(2) == 0 {
                                ORCISH_DAGGER
                            } else {
                                SCIMITAR
                            };
                            self.give_monster_object(monster, object_type);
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
                let object_type = if self.rng.below(chance) == 0 {
                    BATTLE_AXE
                } else {
                    CLUB
                };
                self.give_monster_object(monster, object_type);
            }
            S_TROLL => {
                if self.rng.below(2) == 0 {
                    let object_type =
                        [RANSEUR, PARTISAN, GLAIVE, SPETUM][self.rng.below(4) as usize];
                    self.give_monster_object(monster, object_type);
                }
            }
            S_KOBOLD => {
                if self.rng.below(4) == 0 {
                    self.give_monster_missiles(monster, DART, 12);
                }
            }
            S_CENTAUR => {
                if self.rng.below(2) != 0 {
                    if mm == PM_FOREST_CENTAUR {
                        self.give_monster_object(monster, BOW);
                        self.give_monster_missiles(monster, ARROW, 12);
                    } else {
                        self.give_monster_object(monster, CROSSBOW);
                        self.give_monster_missiles(monster, CROSSBOW_BOLT, 12);
                    }
                }
            }
            S_WRAITH => {
                self.give_monster_object(monster, KNIFE);
                self.give_monster_object(monster, LONG_SWORD);
            }
            S_ZOMBIE => {
                if self.rng.below(4) == 0 {
                    self.give_monster_object(monster, LEATHER_ARMOR);
                }
                if self.rng.below(4) == 0 {
                    let object_type = if self.rng.below(3) != 0 {
                        KNIFE
                    } else {
                        SHORT_SWORD
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_LIZARD => {
                if mm == PM_SALAMANDER {
                    let object_type = if self.rng.below(7) != 0 {
                        SPEAR
                    } else if self.rng.below(3) != 0 {
                        TRIDENT
                    } else {
                        STILETTO
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_DEMON => {
                match mm {
                    PM_BALROG => {
                        self.give_monster_object(monster, BULLWHIP);
                        self.give_monster_object(monster, BROADSWORD);
                    }
                    PM_ORCUS => {
                        self.give_monster_object(monster, WAN_DEATH);
                    }
                    PM_HORNED_DEVIL => {
                        let object_type = if self.rng.below(4) != 0 {
                            TRIDENT
                        } else {
                            BULLWHIP
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    PM_DISPATER => {
                        self.give_monster_object(monster, WAN_STRIKING);
                    }
                    PM_YEENOGHU => {
                        self.give_monster_object(monster, FLAIL);
                    }
                    _ => {}
                }
                // Djinn and mail daemons get nothing more; real demons go
                // on to the general case.
                handled = !monster_type.is_demon();
            }
            _ => handled = false,
        }
        if !handled {
            let bias = i32::from(monster_type.is_lord())
                + i32::from(monster_type.is_prince()) * 2
                + i32::from(monster_type.extra_nasty());
            let strong = monster_type.is_strong();
            match self.rng.roll(14 - 2 * bias) {
                1 => {
                    if strong {
                        self.give_monster_object(monster, BATTLE_AXE);
                    } else {
                        self.give_monster_missiles(monster, DART, 12);
                    }
                }
                2 => {
                    if strong {
                        self.give_monster_object(monster, TWO_HANDED_SWORD);
                    } else {
                        self.give_monster_object(monster, CROSSBOW);
                        self.give_monster_missiles(monster, CROSSBOW_BOLT, 12);
                    }
                }
                3 => {
                    self.give_monster_object(monster, BOW);
                    self.give_monster_missiles(monster, ARROW, 12);
                }
                4 => {
                    if strong {
                        self.give_monster_object(monster, LONG_SWORD);
                    } else {
                        self.give_monster_missiles(monster, DAGGER, 3);
                    }
                }
                5 => {
                    let object_type = if strong { LUCERN_HAMMER } else { AKLYS };
                    self.give_monster_object(monster, object_type);
                }
                _ => {}
            }
        }
        if i32::from(self.monster(monster).level) > self.rng.below(75) {
            let object_type = self.random_offensive_item(monster);
            self.give_monster_object(monster, object_type);
        }
    }

    /// The human part of [`Game::give_monster_weapons`].
    fn give_human_weapons(&mut self, monster: MonsterId, monster_type: &MonsterType, mm: i16) {
        if monster_type.is_mercenary() {
            let (mut w1, mut w2) = (0, 0);
            match mm {
                PM_WATCHMAN | PM_SOLDIER => {
                    if self.rng.below(3) == 0 {
                        loop {
                            w1 = self
                                .rng
                                .range(i32::from(BEC_DE_CORBIN - PARTISAN) + 1, i32::from(PARTISAN))
                                as i16;
                            if self.object_types.types[w1 as usize].subtype == P_POLEARMS {
                                break;
                            }
                        }
                        w2 = if self.rng.below(2) != 0 {
                            DAGGER
                        } else {
                            KNIFE
                        };
                    } else {
                        w1 = if self.rng.below(2) != 0 {
                            SPEAR
                        } else {
                            SHORT_SWORD
                        };
                    }
                }
                PM_SERGEANT => w1 = if self.rng.below(2) != 0 { FLAIL } else { MACE },
                PM_LIEUTENANT => {
                    w1 = if self.rng.below(2) != 0 {
                        BROADSWORD
                    } else {
                        LONG_SWORD
                    }
                }
                PM_CAPTAIN | PM_WATCH_CAPTAIN => {
                    w1 = if self.rng.below(2) != 0 {
                        LONG_SWORD
                    } else {
                        SILVER_SABER
                    };
                }
                _ => {
                    if self.rng.below(4) == 0 {
                        w1 = DAGGER;
                    }
                    if self.rng.below(7) == 0 {
                        w2 = SPEAR;
                    }
                }
            }
            if w1 != 0 {
                self.give_monster_object(monster, w1);
            }
            if w2 == 0 && w1 != DAGGER && self.rng.below(4) == 0 {
                w2 = KNIFE;
            }
            if w2 != 0 {
                self.give_monster_object(monster, w2);
            }
        } else if monster_type.is_elf() {
            if self.rng.below(2) != 0 {
                let object_type = if self.rng.below(2) != 0 {
                    ELVEN_MITHRIL_COAT
                } else {
                    ELVEN_CLOAK
                };
                self.give_monster_object(monster, object_type);
            }
            if self.rng.below(2) != 0 {
                self.give_monster_object(monster, ELVEN_LEATHER_HELM);
            } else if self.rng.below(4) == 0 {
                self.give_monster_object(monster, ELVEN_BOOTS);
            }
            if self.rng.below(2) != 0 {
                self.give_monster_object(monster, ELVEN_DAGGER);
            }
            match self.rng.below(3) {
                0 => {
                    if self.rng.below(4) == 0 {
                        self.give_monster_object(monster, ELVEN_SHIELD);
                    }
                    if self.rng.below(3) != 0 {
                        self.give_monster_object(monster, ELVEN_SHORT_SWORD);
                    }
                    self.give_monster_object(monster, ELVEN_BOW);
                    self.give_monster_missiles(monster, ELVEN_ARROW, 12);
                }
                1 => {
                    self.give_monster_object(monster, ELVEN_BROADSWORD);
                    if self.rng.below(2) != 0 {
                        self.give_monster_object(monster, ELVEN_SHIELD);
                    }
                }
                _ => {
                    if self.rng.below(2) != 0 {
                        self.give_monster_object(monster, ELVEN_SPEAR);
                        self.give_monster_object(monster, ELVEN_SHIELD);
                    }
                }
            }
            if mm == PM_ELVEN_MONARCH {
                if self.rng.below(3) != 0
                    || (self.making_level && self.topology.is_named(self.hero.level, "earth"))
                {
                    self.give_monster_object(monster, PICK_AXE);
                }
                if self.rng.below(50) == 0 {
                    self.give_monster_object(monster, CRYSTAL_BALL);
                }
            }
        } else if monster_type.sound == MS_PRIEST
            || self.quest_monster_represents_role(monster_type, PM_CLERIC)
        {
            let object = self.make_object(MACE, false, false);
            let spe = self.rng.roll(3);
            self.objects.get_mut(object).special = spe as i8;
            if self.rng.below(2) == 0 {
                self.curse(object);
            }
            self.monster_pick_up(monster, object);
        } else if mm == PM_NINJA {
            let object_type = if self.rng.below(4) != 0 {
                SHURIKEN
            } else {
                DART
            };
            self.give_monster_object(monster, object_type);
            let object_type = if self.rng.below(4) != 0 {
                SHORT_SWORD
            } else {
                AXE
            };
            self.give_monster_object(monster, object_type);
        } else if monster_type.sound == MS_GUARDIAN {
            match mm {
                PM_STUDENT | PM_ATTENDANT | PM_ABBOT | PM_ACOLYTE | PM_GUIDE | PM_APPRENTICE => {
                    if self.rng.below(2) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            DAGGER
                        } else {
                            KNIFE
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            LEATHER_JACKET
                        } else {
                            LEATHER_CLOAK
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(3) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            LOW_BOOTS
                        } else {
                            HIGH_BOOTS
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(3) != 0 {
                        self.give_monster_object(monster, POT_HEALING);
                    }
                }
                PM_CHIEFTAIN | PM_PAGE | PM_ROSHI | PM_WARRIOR => {
                    let object_type = if self.rng.below(3) != 0 {
                        LONG_SWORD
                    } else {
                        SHORT_SWORD
                    };
                    self.give_monster_object(monster, object_type);
                    let object_type = if self.rng.below(3) != 0 {
                        CHAIN_MAIL
                    } else {
                        LEATHER_ARMOR
                    };
                    self.give_monster_object(monster, object_type);
                    if self.rng.below(2) != 0 {
                        let object_type = if self.rng.below(2) != 0 {
                            LOW_BOOTS
                        } else {
                            HIGH_BOOTS
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(3) == 0 {
                        self.give_monster_object(monster, LEATHER_CLOAK);
                    }
                    if self.rng.below(3) == 0 {
                        self.give_monster_object(monster, BOW);
                        self.give_monster_missiles(monster, ARROW, 12);
                    }
                }
                PM_HUNTER => {
                    let object_type = if self.rng.below(3) != 0 {
                        SHORT_SWORD
                    } else {
                        DAGGER
                    };
                    self.give_monster_object(monster, object_type);
                    if self.rng.below(2) != 0 {
                        let object_type = if self.rng.below(2) != 0 {
                            LEATHER_JACKET
                        } else {
                            LEATHER_ARMOR
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    self.give_monster_object(monster, BOW);
                    self.give_monster_missiles(monster, ARROW, 12);
                }
                PM_THUG => {
                    self.give_monster_object(monster, CLUB);
                    let object_type = if self.rng.below(3) != 0 {
                        DAGGER
                    } else {
                        KNIFE
                    };
                    self.give_monster_object(monster, object_type);
                    if self.rng.below(2) != 0 {
                        self.give_monster_object(monster, LEATHER_GLOVES);
                    }
                    let object_type = if self.rng.below(2) != 0 {
                        LEATHER_JACKET
                    } else {
                        LEATHER_ARMOR
                    };
                    self.give_monster_object(monster, object_type);
                }
                PM_NEANDERTHAL => {
                    self.give_monster_object(monster, CLUB);
                    self.give_monster_object(monster, LEATHER_ARMOR);
                }
                _ => {}
            }
        }
    }

    /// What a piece of armor adds to armor class.
    /// C macro: hack.h:ARM_BONUS()
    pub(crate) fn arm_bonus(&self, object: crate::game::ObjectId) -> i32 {
        let o = self.objects.get(object);
        let a_ac = i32::from(self.object_types.types[o.kind as usize].armor_class());
        a_ac + i32::from(o.special) - i32::from(o.erosion.max(o.corrosion)).min(a_ac)
    }

    /// Gives a new monster its other starting items.
    /// C: makemon.c:m_initinv()
    fn give_monster_inventory(&mut self, monster: MonsterId) {
        let monster_type = self.monster_type_of(monster);
        let mm = monster_type.species_index_of();
        if self.topology.is_named(self.hero.level, "rogue") {
            return;
        }
        match monster_type.symbol {
            S_HUMAN => {
                if monster_type.is_mercenary() {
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
                    let object = if mac < -1 && self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(5) != 0 {
                            PLATE_MAIL
                        } else {
                            CRYSTAL_PLATE_MAIL
                        };
                        self.give_monster_object(monster, object_type)
                    } else if mac < 3 && self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            SPLINT_MAIL
                        } else {
                            BANDED_MAIL
                        };
                        self.give_monster_object(monster, object_type)
                    } else if self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            RING_MAIL
                        } else {
                            STUDDED_LEATHER_ARMOR
                        };
                        self.give_monster_object(monster, object_type)
                    } else {
                        self.give_monster_object(monster, LEATHER_ARMOR)
                    };
                    if let Some(object) = object {
                        mac += self.arm_bonus(object);
                    }
                    for (first, second) in [
                        (HELMET, DENTED_POT),
                        (SMALL_SHIELD, LARGE_SHIELD),
                        (LOW_BOOTS, HIGH_BOOTS),
                        (LEATHER_GLOVES, LEATHER_CLOAK),
                    ] {
                        let object = if mac < 10 && self.rng.below(3) != 0 {
                            self.give_monster_object(monster, first)
                        } else if mac < 10 && self.rng.below(2) != 0 {
                            self.give_monster_object(monster, second)
                        } else {
                            None
                        };
                        if let Some(object) = object {
                            mac += self.arm_bonus(object);
                        }
                    }
                    if mm == PM_WATCH_CAPTAIN {
                    } else if mm == PM_WATCHMAN {
                        if self.rng.below(3) != 0 {
                            self.give_monster_object(monster, TIN_WHISTLE);
                        }
                    } else if mm == PM_GUARD {
                        let object = self.make_object(TIN_WHISTLE, true, false);
                        self.curse(object);
                        self.monster_pick_up(monster, object);
                    } else {
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, K_RATION);
                        }
                        if self.rng.below(2) == 0 {
                            self.give_monster_object(monster, C_RATION);
                        }
                        if mm != PM_SOLDIER && self.rng.below(3) == 0 {
                            self.give_monster_object(monster, BUGLE);
                        }
                    }
                } else if mm == PM_SHOPKEEPER {
                    self.give_monster_object(monster, SKELETON_KEY);
                    let start = self.rng.below(4);
                    let items = [
                        WAN_MAGIC_MISSILE,
                        POT_EXTRA_HEALING,
                        POT_HEALING,
                        WAN_STRIKING,
                    ];
                    for &object_type in &items[start as usize..] {
                        self.give_monster_object(monster, object_type);
                    }
                } else if monster_type.sound == MS_PRIEST
                    || self.quest_monster_represents_role(&monster_type, PM_CLERIC)
                {
                    let object_type = if self.rng.below(7) != 0 {
                        ROBE
                    } else if self.rng.below(3) != 0 {
                        CLOAK_OF_PROTECTION
                    } else {
                        CLOAK_OF_MAGIC_RESISTANCE
                    };
                    self.give_monster_object(monster, object_type);
                    self.give_monster_object(monster, SMALL_SHIELD);
                    let amount = i64::from(self.rng.range(10, 20));
                    self.give_monster_gold(monster, amount);
                } else if self.quest_monster_represents_role(&monster_type, PM_MONK) {
                    let object_type = if self.rng.below(11) != 0 {
                        ROBE
                    } else {
                        CLOAK_OF_MAGIC_RESISTANCE
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_NYMPH => {
                if self.rng.below(2) == 0 {
                    self.give_monster_object(monster, MIRROR);
                }
                if self.rng.below(2) == 0 {
                    self.give_monster_object(monster, POT_OBJECT_DETECTION);
                }
            }
            S_GIANT => {
                if mm == PM_MINOTAUR {
                    if self.rng.below(8) == 0
                        || (self.making_level && self.topology.is_named(self.hero.level, "earth"))
                    {
                        self.give_monster_object(monster, WAN_DIGGING);
                    }
                } else if monster_type.is_giant() {
                    let mut count = self.rng.below(i32::from(self.monster(monster).level / 2));
                    while count > 0 {
                        let object_type =
                            self.random_type_in_range(DILITHIUM_CRYSTAL, LUCKSTONE - 1);
                        let object = self.make_object(object_type, false, false);
                        let quan = i64::from(self.rng.range(2, 3));
                        self.objects.get_mut(object).quantity = quan;
                        self.objects.get_mut(object).weight = self.weight(object) as u32;
                        self.monster_pick_up(monster, object);
                        count -= 1;
                    }
                }
            }
            S_WRAITH => {
                if mm == PM_NAZGUL {
                    let object = self.make_object(RIN_INVISIBILITY, false, false);
                    self.curse(object);
                    self.monster_pick_up(monster, object);
                }
            }
            S_LICH => {
                if mm == PM_MASTER_LICH && self.rng.below(13) == 0 {
                    let object_type = if self.rng.below(7) != 0 {
                        ATHAME
                    } else {
                        WAN_NOTHING
                    };
                    self.give_monster_object(monster, object_type);
                } else if mm == PM_ARCH_LICH && self.rng.below(3) == 0 {
                    // Upstream bug UB-022: bug-compatible with C, whose
                    // mksobj() arguments draw in the lane's order.
                    let draw_otyp = |game: &mut Game| {
                        if game.rng.below(3) != 0 {
                            ATHAME
                        } else {
                            QUARTERSTAFF
                        }
                    };
                    let (object_type, artif) = if crate::rng::C_ARGS_RIGHT_TO_LEFT {
                        let artif = self.rng.below(13) == 0;
                        (draw_otyp(self), artif)
                    } else {
                        let object_type = draw_otyp(self);
                        (object_type, self.rng.below(13) == 0)
                    };
                    let object = self.make_object(object_type, true, artif);
                    if self.objects.get(object).special < 2 {
                        let spe = self.rng.roll(3);
                        self.objects.get_mut(object).special = spe as i8;
                    }
                    if self.rng.below(4) == 0 {
                        self.objects.get_mut(object).erodeproof = true;
                    }
                    self.monster_pick_up(monster, object);
                }
            }
            S_MUMMY => {
                if self.rng.below(7) != 0 {
                    self.give_monster_object(monster, MUMMY_WRAPPING);
                }
            }
            S_QUANTMECH => {
                if self.rng.below(20) == 0 && mm == PM_QUANTUM_MECHANIC {
                    let object = self.make_object(LARGE_BOX, false, false);
                    let catcorpse = self.make_object(CORPSE, true, false);
                    self.objects.get_mut(object).special = 1;
                    self.set_corpse_species(catcorpse, i32::from(PM_HOUSECAT));
                    self.stop_timer(
                        crate::timer::ROT_CORPSE,
                        crate::timer::TimerArg::Object(catcorpse),
                    );
                    self.add_to_container(object, catcorpse);
                    self.objects.get_mut(object).weight = self.weight(object) as u32;
                    self.monster_pick_up(monster, object);
                }
            }
            S_LEPRECHAUN => {
                let difficulty = self.level_difficulty();
                let amount = i64::from(self.rng.dice(difficulty, 30));
                self.give_monster_gold(monster, amount);
            }
            S_DEMON => {
                if mm == PM_ICE_DEVIL && self.rng.below(4) == 0 {
                    self.give_monster_object(monster, SPEAR);
                } else if mm == PM_ASMODEUS {
                    self.give_monster_object(monster, WAN_COLD);
                    self.give_monster_object(monster, WAN_FIRE);
                }
            }
            S_GNOME => {
                let chance = if self.topology.in_mines(self.hero.level) && self.making_level {
                    20
                } else {
                    60
                };
                if self.rng.below(chance) == 0 {
                    let object_type = if self.rng.below(4) != 0 {
                        TALLOW_CANDLE
                    } else {
                        WAX_CANDLE
                    };
                    let object = self.make_object(object_type, true, false);
                    self.objects.get_mut(object).quantity = 1;
                    self.objects.get_mut(object).weight = self.weight(object) as u32;
                    let m = self.monster(monster);
                    let lit = self
                        .level
                        .cell(crate::level::Coord { x: m.x, y: m.y })
                        .is_ok_and(|c| c.lit);
                    if !self.monster_pick_up(monster, object) && !lit {
                        self.begin_burn(object, false);
                    }
                }
            }
            _ => {}
        }
        if mm == PM_SOLDIER && self.rng.below(13) != 0 {
            return;
        }
        if i32::from(self.monster(monster).level) > self.rng.below(50) {
            let object_type = self.random_defensive_item(monster);
            self.give_monster_object(monster, object_type);
        }
        if i32::from(self.monster(monster).level) > self.rng.below(100) {
            let object_type = self.random_misc_item(monster);
            self.give_monster_object(monster, object_type);
        }
        let minvent = self.monster(monster).inventory;
        let has_gold = self
            .objects
            .object_chain(minvent)
            .into_iter()
            .any(|o| self.objects.get(o).kind == GOLD_PIECE);
        if monster_type.likes_gold() && !has_gold && self.rng.below(5) == 0 {
            let difficulty = self.level_difficulty();
            let amount = i64::from(
                self.rng
                    .dice(difficulty, if minvent.is_some() { 5 } else { 10 }),
            );
            self.give_monster_gold(monster, amount);
        }
    }

    /// Makes a group of up to `n` more monsters like `monster` around
    /// (`x`, `y`).
    /// C: makemon.c:m_initgrp()
    fn make_group(&mut self, monster: MonsterId, x: i16, y: i16, n: i32, mmflags: u32) {
        let mut count = self.rng.roll(n);
        let ulevel = self.hero.experience_level;
        count /= if ulevel < 3 {
            4
        } else if ulevel < 5 {
            2
        } else {
            1
        };
        if count == 0 {
            count += 1;
        }
        let data = self.monster(monster).species;
        let monster_type = self.monster_types[data as usize];
        let (mut monster_x, mut monster_y) = (x, y);
        while count > 0 {
            count -= 1;
            if self.peace_minded(&monster_type) {
                continue;
            }
            if let Some(cc) = self.nearby_position_with_flags(monster_x, monster_y, data, mmflags) {
                monster_x = cc.x;
                monster_y = cc.y;
                if let Some(new) =
                    self.make_monster(Some(data), monster_x, monster_y, mmflags | MM_NOGRP)
                {
                    let m = self.monster_mut(new);
                    m.peaceful = false;
                    m.deserves_retaliation = false;
                    self.set_malign(new);
                }
            }
        }
    }

    /// Makes mimic `monster` look like an object or furniture suiting its
    /// place.
    ///
    /// C also blocks vision at a spot the mimic now hides; vision is not
    /// ported yet.
    /// C: makemon.c:set_mimic_sym()
    pub fn set_mimic_appearance(&mut self, monster: MonsterId) {
        if self.has_property(crate::tables::ids::PROT_FROM_SHAPE_CHANGERS) {
            return;
        }
        let m = self.monster(monster);
        let (monster_x, monster_y) = (m.x, m.y);
        let cell = self
            .level
            .cell(crate::level::Coord {
                x: monster_x,
                y: monster_y,
            })
            .copied()
            .expect("mimic on the map");
        let terrain = cell.terrain;
        let roomno = i32::from(cell.room_no) - i32::from(crate::level::ROOM_OFFSET);
        let rt = if roomno >= 0 {
            self.level
                .room_by_c_index(roomno as usize)
                .map_or(0, |room| i32::from(room.kind as u8))
        } else {
            0
        };
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let index = monster_x as usize * crate::level::ROWNO + monster_y as usize;
        let obj_here = self.level.objects_at[index];
        let is_wall = terrain != crate::level::Terrain::Stone
            && terrain <= crate::level::Terrain::DrawbridgeWall;
        use crate::level::Terrain as T;
        let (ap_type, appear): (u8, u32);
        let mut s_sym: Option<i8> = None;
        if let Some(obj) = obj_here {
            ap_type = APPEARANCE_OBJECT;
            appear = self.objects.get(obj).kind as u32;
        } else if terrain == T::Door
            || is_wall
            || terrain == T::SecretDoor
            || terrain == T::SecretCorridor
        {
            ap_type = APPEARANCE_FURNITURE;
            let left = if monster_x != 0 {
                self.level
                    .cell(crate::level::Coord {
                        x: monster_x - 1,
                        y: monster_y,
                    })
                    .map_or(T::Stone, |c| c.terrain)
            } else {
                T::Stone
            };
            let horizontal = monster_x != 0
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
        } else if self.level.is_maze
            && !(self.topology.in_mines(self.hero.level) && self.in_town_hero())
            && !self.topology.in_sokoban(self.hero.level)
            && self.rng.below(2) != 0
        {
            ap_type = APPEARANCE_OBJECT;
            appear = STATUE as u32;
        } else if roomno < 0
            && self
                .t_at(crate::level::Coord {
                    x: monster_x,
                    y: monster_y,
                })
                .is_none()
        {
            ap_type = APPEARANCE_OBJECT;
            appear = BOULDER as u32;
        } else if rt == crate::tables::ids::ZOO || rt == crate::tables::ids::VAULT {
            ap_type = APPEARANCE_OBJECT;
            appear = GOLD_PIECE as u32;
        } else if rt == crate::tables::ids::DELPHI {
            if self.rng.below(2) != 0 {
                ap_type = APPEARANCE_OBJECT;
                appear = STATUE as u32;
            } else {
                ap_type = APPEARANCE_FURNITURE;
                appear = crate::tables::ids::S_fountain;
            }
        } else if rt == crate::tables::ids::TEMPLE {
            ap_type = APPEARANCE_FURNITURE;
            appear = crate::tables::ids::S_altar;
        // Not for beehives, morgues, barracks or throne rooms, which should
        // not hold many mimics.
        } else if rt >= crate::tables::ids::SHOPBASE {
            ap_type = 0;
            appear = 0;
            if self.rng.below(10) >= self.topology.depth(self.hero.level) {
                s_sym = Some(S_MIMIC_DEF);
            } else {
                let item = self.get_shop_item((rt - crate::tables::ids::SHOPBASE) as usize);
                if item < 0 {
                    return self.finish_mimic_appearance(
                        monster,
                        APPEARANCE_OBJECT,
                        (-item) as u32,
                    );
                } else if rt == crate::tables::ids::FODDERSHOP && item > i32::from(MAXOCLASSES) {
                    // A health food store's VEGETARIAN_CLASS: not worth
                    // choosing among every vegetarian food.
                    let appear = if self.rng.below(2) != 0 {
                        crate::tables::ids::LUMP_OF_ROYAL_JELLY
                    } else {
                        crate::tables::ids::SLIME_MOLD
                    };
                    return self.finish_mimic_appearance(monster, APPEARANCE_OBJECT, appear as u32);
                } else {
                    let mut symbol = item as i8;
                    if item == i32::from(RANDOM_CLASS) || item >= i32::from(MAXOCLASSES) {
                        symbol =
                            MIMIC_SYMS[self.rng.below(MIMIC_SYMS.len() as i32 - 2) as usize + 2];
                    }
                    s_sym = Some(symbol);
                }
            }
        } else {
            s_sym = Some(MIMIC_SYMS[self.rng.below(MIMIC_SYMS.len() as i32) as usize]);
            ap_type = 0;
            appear = 0;
        }
        let (ap_type, appear) = match s_sym {
            None => (ap_type, appear),
            Some(MAXOCLASSES_SYM) => {
                const FURNSYMS: [u32; 8] = [
                    S_upstair, S_upstair, S_dnstair, S_dnstair, S_altar, S_grave, S_throne, S_sink,
                ];
                (APPEARANCE_FURNITURE, FURNSYMS[self.rng.below(8) as usize])
            }
            Some(S_MIMIC_DEF) => (APPEARANCE_OBJECT, STRANGE_OBJECT as u32),
            Some(COIN_CLASS) => (APPEARANCE_OBJECT, GOLD_PIECE as u32),
            Some(class) => {
                let object = self.make_random_object(class, false);
                let object_type = self.objects.get(object).kind;
                self.free_object_tree(object);
                (APPEARANCE_OBJECT, object_type as u32)
            }
        };
        self.finish_mimic_appearance(monster, ap_type, appear);
    }

    /// The end of `set_mimic_appearance()`: sets the disguise, and for one based
    /// on a monster type or the fruit, which one.
    /// C: makemon.c:set_mimic_sym()
    fn finish_mimic_appearance(&mut self, monster: MonsterId, ap_type: u8, appear: u32) {
        let m = self.monster_mut(monster);
        m.appearance_type = ap_type;
        m.appearance = appear;
        let appear16 = appear as i16;
        if ap_type == APPEARANCE_OBJECT
            && matches!(appear16, STATUE | FIGURINE | CORPSE | EGG | TIN)
        {
            let mut species = self.random_monster_species();
            let nocorpse = u16::from(self.monster_vitals[species as usize].flags) & G_NOCORPSE != 0;
            if appear16 == CORPSE && nocorpse {
                species = self.rng.range(
                    i32::from(PM_WIZARD - PM_ARCHEOLOGIST) + 1,
                    i32::from(PM_ARCHEOLOGIST),
                );
            // Upstream bug UB-013 (docs/upstream-bugs.md): bug-compatible
            // with C, whose !can_be_hatched() is only true for monster 0.
            } else if (appear16 == EGG && self.can_be_hatched(species) == 0)
                || (appear16 == TIN && nocorpse)
            {
                species = i32::from(NON_PM);
            }
            self.new_corpse_species(monster).corpse_species = species;
        } else if ap_type == APPEARANCE_OBJECT && appear16 == SLIME_MOLD {
            let fruit = self.action_context.current_fruit;
            self.new_corpse_species(monster).corpse_species = fruit;
            self.flags.made_fruit = true;
        } else if ap_type == APPEARANCE_FURNITURE && appear == S_altar {
            let algn = self.rng.below(3) - 1;
            let mask = if self.hero_in_gehennom() && self.rng.below(3) != 0 {
                0
            } else {
                match algn {
                    -1 => AM_CHAOTIC,
                    0 => AM_NEUTRAL,
                    _ => AM_LAWFUL,
                }
            };
            self.new_corpse_species(monster).corpse_species = mask;
        } else if let Some(x) = self.monster_mut(monster).extensions.as_mut() {
            x.corpse_species = i32::from(NON_PM);
        }
        let m = self.monster(monster);
        let (x, y) = (m.x, m.y);
        if self.does_block(x, y) != 0 {
            self.block_point(x, y);
        }
    }

    /// Whether the hero is in a town.
    /// C: hack.c:in_town()
    fn in_town_hero(&self) -> bool {
        self.level.in_town(self.hero.position)
    }

    /// Gives monster `monster` an extension holding `corpse_species` (unset).
    /// C: makemon.c:newmcorpsenm()
    fn new_corpse_species(&mut self, monster: MonsterId) -> &mut crate::monster::MonsterExtensions {
        let x = self
            .monster_mut(monster)
            .extensions
            .get_or_insert_with(Default::default);
        x.corpse_species = i32::from(NON_PM);
        x
    }

    /// Frees everything in container `object`.
    /// C: shk.c:delete_contents()
    pub fn delete_contents(&mut self, object: crate::game::ObjectId) {
        while let Some(content) = self.objects.get(object).contents {
            self.extract_object(content);
            self.free_object_tree(content);
        }
    }

    /// Frees free object `object` and everything in it.
    /// C: shk.c:obfree()
    /// C: shk.c:delete_contents()
    pub(crate) fn free_object_tree(&mut self, object: crate::game::ObjectId) {
        self.delete_object(object, None);
    }

    /// Hides monster `monster` under an object or in water where it is, if it
    /// can; true if hidden.
    /// C: mon.c:hideunder(), for a monster
    pub fn hide_under(&mut self, monster: MonsterId) -> bool {
        let m = self.monster(monster).clone();
        let monster_type = self.monster_types[m.species as usize];
        let (x, y) = (m.x, m.y);
        let seen = !self.making_level && self.can_see_monster(monster);
        let mut undetected = false;
        let mut place = None;
        let mut verb = None;
        // No hiding while trapped, or on any trap but a pit.
        let on_trap = self.t_at(crate::level::Coord { x, y }).is_some_and(|t| {
            !matches!(
                i32::from(self.level.traps[t].kind),
                crate::tables::ids::PIT | crate::tables::ids::SPIKED_PIT
            )
        });
        if self.hero.stuck_to == Some(monster) || m.trapped || on_trap {
            // Can't hide if holding you or held by you either.
        } else if monster_type.symbol == S_EEL {
            // Aquatic creatures only hide under water, not when hero is also
            // under water unless some obstacle blocks line-of-sight.
            undetected = self.is_pool(x, y)
                && !self.topology.is_named(self.hero.level, "water")
                && (!self.underwater() || !self.vision.could_see(x, y));
            if seen {
                place = Some("the water".to_owned());
                verb = Some("dive");
            }
        } else if monster_type.hides_under() {
            let index = crate::level::cell_index(x, y);
            if let Some(top) = self.level.objects_at[index]
                && self.can_hide_under_object(top)
                && (m.tameness == 0 || !self.cursed_object_at(x, y))
                && !(self.is_pool(x, y) || self.is_lava(x, y))
            {
                if seen {
                    place = Some(self.a_simple_object_name(top));
                }
                // Most monsters won't hide under a cockatrice corpse but they
                // can hide under a pile containing more than just such corpses.
                let mut object = Some(top);
                if !self.resists_stoning(crate::monster_traits::Creature::Monster(monster)) {
                    while let Some(o) = object
                        && self.objects.get(o).kind == CORPSE
                        && self.monster_types[self.objects.get(o).corpse_species as usize]
                            .touch_petrifies()
                    {
                        object = self.objects.get(o).next_here;
                    }
                }
                undetected = object.is_some();
            }
        }
        let name = seen.then(|| self.monster_name_your(monster));
        self.monster_mut(monster).undetected = undetected;
        if undetected && let (Some(name), Some(place)) = (name, place) {
            let verb = verb.unwrap_or_else(|| monster_type.locomotion("hide"));
            self.set_message_location(x, y);
            self.you_see(&format!("{name} {verb} under {place}."));
            self.instance_flags.last_msg = crate::monster_fight::PLNMSG_HIDE_UNDER;
            self.loop_state.last_hider_id = m.id;
        }
        if undetected != m.undetected {
            self.update_location(x, y);
        }
        undetected
    }

    /// C: monmove.c:can_hide_under_obj()
    pub(crate) fn can_hide_under_object(&self, object: crate::game::ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.location != crate::object::OBJ_FLOOR {
            return false;
        }
        // Can't hide in, on or under traps (except pits) even when there is an
        // object here.
        if self
            .t_at(crate::level::Coord { x: o.x, y: o.y })
            .is_some_and(|t| !crate::trap::is_pit(i32::from(self.level.traps[t].kind)))
        {
            return false;
        }
        if o.class == COIN_CLASS {
            let mut coinquan = 0;
            let mut cur = Some(object);
            loop {
                let Some(c) = cur else { return false };
                let o = self.objects.get(c);
                if o.class != COIN_CLASS {
                    break;
                }
                coinquan += o.quantity;
                if coinquan >= 10 {
                    break;
                }
                cur = o.next_here;
                if cur.is_none() {
                    return false;
                }
            }
        }
        true
    }

    /// C: dogmove.c:cursed_object_at()
    pub(crate) fn cursed_object_at(&self, x: i16, y: i16) -> bool {
        let head = self.level.objects_at[x as usize * crate::level::ROWNO + y as usize];
        self.objects
            .next_here_chain(head)
            .into_iter()
            .any(|o| self.objects.get(o).cursed)
    }

    /// Names monster `monster` `name` (cut to `PL_PSIZ - 1` bytes).
    /// C: do_name.c:christen_monst()
    pub fn name_monster(&mut self, monster: MonsterId, name: &str) {
        let name = if name.len() + 1 > crate::artifact::PL_PSIZ {
            &name[..crate::artifact::PL_PSIZ - 1]
        } else {
            name
        };
        let x = self
            .monster_mut(monster)
            .extensions
            .get_or_insert_with(Default::default);
        x.given_name = (!name.is_empty()).then(|| name.to_owned());
    }

    /// A random ghost name, or the player's.
    /// C: do_name.c:rndghostname()
    pub fn random_ghost_name(&mut self) -> String {
        if self.rng.below(7) != 0 {
            GHOSTNAMES[self.rng.below(GHOSTNAMES.len() as i32) as usize].to_owned()
        } else {
            self.player_name.clone()
        }
    }

    /// A random good position on the map for a new monster (of `monster`'s type,
    /// or for anything with `None`).
    ///
    /// Outside level creation, positions the hero cannot see are preferred.
    /// C: makemon.c:makemon_rnd_goodpos()
    fn random_good_position_for_monster(
        &mut self,
        monster: Option<&crate::monster::Monster>,
        gpflags: u32,
    ) -> Option<crate::level::Coord> {
        let mut gpflags = gpflags | GP_AVOID_MONPOS;
        let (mut nx, mut ny);
        let mut tryct = 0;
        loop {
            nx = self.rng.range(crate::level::COLNO as i32 - 3, 2) as i16;
            ny = self.rng.below(crate::level::ROWNO as i32) as i16;
            let in_sight = !self.making_level && self.vision.can_see_location(nx, ny);
            let good = !in_sight && self.good_position(nx, ny, monster, gpflags);
            tryct += 1;
            if good {
                return Some(crate::level::Coord { x: nx, y: ny });
            }
            if tryct >= 50 {
                break;
            }
        }
        let (xofs, yofs) = (i32::from(nx), i32::from(ny));
        let bl_start = if self.making_level || self.blind() {
            1
        } else {
            0
        };
        for bl in bl_start..2 {
            if bl == 0 {
                gpflags &= !GP_CHECKSCARY;
            }
            for dx in 0..crate::level::COLNO as i32 {
                for dy in 0..crate::level::ROWNO as i32 {
                    let x = ((dx + xofs) % (crate::level::COLNO as i32 - 1)) + 1;
                    let y = ((dy + yofs) % (crate::level::ROWNO as i32 - 1)) + 1;
                    // C's fallback below starts from the last one tried.
                    (nx, ny) = (x as i16, y as i16);
                    if bl == 0 && self.vision.can_see_location(nx, ny) {
                        continue;
                    }
                    if self.good_position(x as i16, y as i16, monster, gpflags) {
                        return Some(crate::level::Coord {
                            x: x as i16,
                            y: y as i16,
                        });
                    }
                }
            }
            if bl == 0 && monster.is_none_or(|m| self.monster_types[m.species as usize].speed != 0)
            {
                let uz = self.hero.level;
                for stair in self.level.stairs.clone() {
                    if stair.destination.dungeon == uz.dungeon && self.rng.below(2) == 0 {
                        nx = stair.position.x;
                        ny = stair.position.y;
                        break;
                    }
                }
                if self.good_position(nx, ny, monster, gpflags) {
                    return Some(crate::level::Coord { x: nx, y: ny });
                }
            }
        }
        None
    }

    /// Makes a monster of type `monster_type` (a random one for the level with
    /// `None`) at (`x`, `y`) (anywhere with (0, 0)), with `MM_*` flags.
    ///
    /// Not ported yet, and asserted: shapechangers, long worm tails, vault
    /// guards, priests, shopkeepers and pets (their `MM_E*` extensions),
    /// saddles, objects waiting to migrate to the monster, and making a
    /// monster next to the hero outside level creation. Messages and
    /// display updates come with the display.
    /// C: makemon.c:makemon()
    pub fn make_monster(
        &mut self,
        monster_type: Option<i16>,
        x: i16,
        y: i16,
        mmflags: u32,
    ) -> Option<MonsterId> {
        let anymon = monster_type.is_none();
        let byyou = self.hero_at(x, y);
        let mut allow_minvent = mmflags & NO_MINVENT == 0;
        let countbirth = mmflags & MM_NOCOUNTBIRTH == 0;
        let gpflags = (mmflags & MM_IGNOREWATER) | GP_CHECKSCARY | GP_AVOID_MONPOS;
        if self.instance_flags.debug_mongen
            || (!self.level.random_monster_generation && monster_type.is_none())
        {
            return None;
        }
        let (mut x, mut y) = (x, y);
        if x == 0 && y == 0 {
            let mut fakemon = crate::monster::Monster {
                species: -1,
                ..Default::default()
            };
            let fake = monster_type.map(|p| {
                fakemon.set_monster_species(&self.monster_types, p);
                fakemon.clone()
            });
            let cc = self.random_good_position_for_monster(fake.as_ref(), gpflags)?;
            x = cc.x;
            y = cc.y;
        } else if byyou && !self.making_level {
            let chosen_species = monster_type.unwrap_or(NON_PM);
            let cc = match self.nearby_position_core(
                self.hero.position.x,
                self.hero.position.y,
                chosen_species,
                gpflags,
            ) {
                Some(cc) => cc,
                None => self.nearby_position_core(
                    self.hero.position.x,
                    self.hero.position.y,
                    chosen_species,
                    gpflags & !GP_CHECKSCARY,
                )?,
            };
            x = cc.x;
            y = cc.y;
        }
        if !crate::teleport::is_on_map(x, y) {
            return None;
        }
        if self.monster_at_position(x, y).is_some() {
            if mmflags & MM_ADJACENTOK == 0 {
                return None;
            }
            let cc = self.nearby_position_core(x, y, monster_type.unwrap_or(NON_PM), gpflags)?;
            x = cc.x;
            y = cc.y;
        }
        let (monster_type, species_index) = match monster_type {
            Some(p) => {
                if u16::from(self.monster_vitals[p as usize].flags) & G_GENOD != 0 {
                    return None;
                }
                (p, p)
            }
            None => {
                let mut tryct = 0;
                let mut p;
                loop {
                    p = self.random_species()?;
                    let mut fakemon = crate::monster::Monster {
                        species: -1,
                        ..Default::default()
                    };
                    fakemon.set_monster_species(&self.monster_types, p);
                    tryct += 1;
                    let chosen_species = self.monster_types[p as usize];
                    let retry = tryct <= 50
                        && ((tryct == 1
                            && chosen_species.throws_rocks()
                            && self.topology.in_sokoban(self.hero.level))
                            || !self.good_position(x, y, Some(&fakemon), gpflags));
                    if !retry {
                        break;
                    }
                }
                (p, p)
            }
        };
        let chosen_species = self.monster_types[monster_type as usize];
        self.propagate(species_index, countbirth, false);

        let m_id = self.next_id();
        let mut monst = crate::monster::Monster {
            id: m_id,
            species: -1,
            next: self.level.monsters,
            ..Default::default()
        };
        // C calls newepri(), neweshk(), newemin() and newedog() before the
        // monster has its id, so parentmid stays 0: upstream bug UB-009,
        // kept bug-compatible.
        if mmflags & (MM_EGD | MM_EPRI | MM_ESHK | MM_EMIN | MM_EDOG) != 0 {
            monst.extensions = Some(Box::new(crate::monster::MonsterExtensions {
                guard: (mmflags & MM_EGD != 0).then(crate::vault::GuardInfo::default),
                priest: (mmflags & MM_EPRI != 0).then(crate::monster::PriestInfo::default),
                shopkeeper: (mmflags & MM_ESHK != 0).then(crate::monster::ShopkeeperInfo::default),
                minion: (mmflags & MM_EMIN != 0).then(crate::monster::MinionInfo::default),
                pet: (mmflags & MM_EDOG != 0).then(crate::monster::PetMemory::default),
                ..Default::default()
            }));
        }
        if mmflags & MM_ASLEEP != 0 {
            monst.sleeping = true;
        }
        monst.set_monster_species(&self.monster_types, monster_type);
        let monster = self.monsters.insert(monst);
        self.level.monsters = Some(monster);
        if chosen_species.sound == MS_LEADER && self.quest_info(MS_LEADER) == species_index {
            self.quest_status.leader_id = m_id;
        }
        self.monster_mut(monster).species_index = species_index;
        self.new_monster_hit_points(monster, species_index);

        let femaleok = !chosen_species.is_male() && !chosen_species.is_neuter();
        let maleok = !chosen_species.is_female() && !chosen_species.is_neuter();
        let female = if chosen_species.is_female() || (mmflags & MM_FEMALE != 0 && femaleok) {
            true
        } else if chosen_species.is_male() || (mmflags & MM_MALE != 0 && maleok) {
            false
        } else if chosen_species.sound == MS_LEADER && self.quest_info(MS_LEADER) == species_index {
            self.quest_status.leader_gender != 0
        } else if chosen_species.sound == MS_NEMESIS && self.quest_info(MS_NEMESIS) == species_index
        {
            self.quest_status.nemesis_gender != 0
        } else {
            femaleok && self.rng.below(2) != 0
        };
        self.monster_mut(monster).female = female;

        let uz = self.hero.level;
        if self.topology.in_sokoban(uz) && !chosen_species.mindless() {
            self.monster_mut(monster).monster_learns_traps(PIT);
            self.monster_mut(monster).monster_learns_traps(HOLE);
        }
        if self.topology.is_named(uz, "castle") && !chosen_species.mindless() {
            self.monster_mut(monster).monster_learns_traps(TRAPDOOR);
        }
        if chosen_species.sound == MS_LEADER || chosen_species.sound == MS_NEMESIS {
            self.monster_mut(monster).monster_learns_traps(ALL_TRAPS);
        }
        if self.topology.is_named(uz, "castle")
            || self.topology.is_named(uz, "knox")
            || self.topology.in_endgame(uz)
            || self.topology.in_hell(uz)
            || self.topology.in_v_tower(uz)
            || self.topology.in_quest(uz)
        {
            self.monster_mut(monster).wand_experienced = true;
        }

        self.place_monster(monster, x, y);
        let in_mklev = self.making_level;
        let m = self.monster_mut(monster);
        m.can_see = true;
        m.can_move = true;
        m.made_by_level_generation = in_mklev;
        m.seen_resistances = M_SEEN_NOTHING;
        let peaceful = if mmflags & MM_ANGRY != 0 {
            false
        } else {
            self.peace_minded(&chosen_species)
        };
        self.monster_mut(monster).peaceful = peaceful;
        if mmflags & MM_MINVIS != 0 {
            let m = self.monster_mut(monster);
            m.permanently_invisible = true;
            if !m.invisibility_blocked {
                m.invisible = true;
            }
        }

        match chosen_species.symbol {
            S_MIMIC => self.set_mimic_appearance(monster),
            S_SPIDER | S_SNAKE => {
                if self.making_level {
                    if x != 0 && y != 0 {
                        self.make_random_object_at(
                            crate::object_creation::RANDOM_CLASS,
                            x,
                            y,
                            true,
                        );
                    }
                    self.hide_under(monster);
                }
            }
            S_LIGHT | S_ELEMENTAL => {
                if species_index == PM_STALKER || species_index == PM_BLACK_LIGHT {
                    let m = self.monster_mut(monster);
                    m.permanently_invisible = true;
                    m.invisible = true;
                }
            }
            S_EEL => {
                if self.making_level {
                    self.hide_under(monster);
                }
            }
            S_LEPRECHAUN => self.monster_mut(monster).sleeping = true,
            S_JABBERWOCK | S_NYMPH => {
                if self.rng.below(5) != 0 && !self.hero.special_items.amulet {
                    self.monster_mut(monster).sleeping = true;
                }
            }
            S_ORC => {
                if self.race.species == PM_ELF {
                    self.monster_mut(monster).peaceful = false;
                }
            }
            S_UNICORN => {
                if chosen_species.is_unicorn()
                    && sign(i32::from(self.hero.alignment.kind))
                        == sign(i32::from(chosen_species.alignment))
                {
                    self.monster_mut(monster).peaceful = true;
                }
            }
            S_BAT if self.hero_in_gehennom() && chosen_species.is_bat() => {
                self.monster_adjust_speed(monster, 2);
            }
            _ => {}
        }
        let ct = self.monster_types[self.monster(monster).species as usize].emits_light();
        if ct > 0 {
            let m = self.monster(monster);
            let (monster_x, monster_y) = (m.x, m.y);
            self.new_light_source(
                monster_x,
                monster_y,
                ct as i16,
                crate::light::LS_MONSTER,
                crate::light::LightId::Monster(monster),
            );
        }
        let mut mitem = STRANGE_OBJECT;
        if species_index == PM_VLAD_THE_IMPALER {
            mitem = CANDELABRUM_OF_INVOCATION;
        }
        self.monster_mut(monster).shapeshifter_species = NON_PM;
        // C also checks the hero's Protection_from_shape_changers; the
        // hero's intrinsics are not ported yet, so the hero has none.
        let mcham = crate::shapechange::shapeshifter_of(species_index);
        if mcham != NON_PM {
            self.monster_mut(monster).shapeshifter_species = mcham;
            if species_index != PM_VLAD_THE_IMPALER
                && self.change_shape(monster, None, false, false)
            {
                allow_minvent = false;
            }
        } else if species_index == PM_WIZARD_OF_YENDOR {
            self.monster_mut(monster).is_wizard = true;
            self.action_context.wizard_count += 1;
            if self.action_context.wizard_count == 1 && self.topology.is_named(uz, "earth") {
                mitem = SPE_DIG;
            }
        } else if species_index == PM_GHOST && mmflags & MM_NONAME == 0 {
            let name = self.random_ghost_name();
            self.name_monster(monster, &name);
        } else if species_index == PM_CROESUS {
            mitem = TWO_HANDED_SWORD;
        } else if chosen_species.sound == MS_NEMESIS {
            mitem = BELL_OF_OPENING;
        } else if species_index == PM_PESTILENCE {
            mitem = POT_SICKNESS;
        }
        if mitem != STRANGE_OBJECT && allow_minvent {
            self.give_monster_object(monster, mitem);
        }

        if self.making_level {
            if (chosen_species.is_ordinary_demon()
                || species_index == PM_WUMPUS
                || species_index == PM_LONG_WORM
                || species_index == PM_GIANT_EEL)
                && !self.hero.special_items.amulet
                && self.rng.below(5) != 0
            {
                self.monster_mut(monster).sleeping = true;
            }
        } else if byyou {
            let (monster_x, monster_y) = (self.monster(monster).x, self.monster(monster).y);
            self.update_location(monster_x, monster_y);
            self.set_believed_hero_position(monster);
        }
        if chosen_species.is_demon_prince() && chosen_species.sound == MS_BRIBE {
            let m = self.monster_mut(monster);
            m.peaceful = true;
            m.invisible = true;
            m.permanently_invisible = true;
            m.deserves_retaliation = false;
        }
        if species_index == PM_LONG_WORM {
            let wormno = self.get_worm_number();
            self.monster_mut(monster).worm_number = wormno;
            if wormno != 0 {
                let segs = if mmflags & MM_NOTAIL == 0 {
                    self.rng.below(5)
                } else {
                    0
                };
                self.init_worm(monster, segs);
                if self.count_worm_segments(monster) != 0 {
                    self.place_worm_tail_randomly(monster, x, y);
                }
            }
        }
        let make_emin = if species_index == PM_ALIGNED_CLERIC || species_index == PM_HIGH_CLERIC {
            mmflags & (MM_EPRI | MM_EMIN) == 0
        } else {
            species_index == PM_ANGEL && mmflags & MM_EMIN == 0 && self.rng.below(3) == 0
        };
        if make_emin {
            let min_align = (self.rng.below(3) - 1) as i8;
            let renegade = if mmflags & MM_ANGRY != 0 {
                true
            } else {
                self.rng.below(3) == 0
            };
            let ual = self.hero.alignment.kind;
            let m = self.monster_mut(monster);
            let m_id = m.id;
            // C newemin(): a new record remembers the monster's id.
            let emin = m
                .extensions
                .get_or_insert_with(Default::default)
                .minion
                .get_or_insert(crate::monster::MinionInfo {
                    owner_id: m_id,
                    ..Default::default()
                });
            emin.alignment = min_align;
            emin.renegade = renegade;
            m.is_minion = true;
            m.peaceful = if min_align == ual {
                !renegade
            } else {
                renegade
            };
        }
        self.set_malign(monster);
        if anymon && mmflags & MM_NOGRP == 0 {
            let (monster_x, monster_y) = (self.monster(monster).x, self.monster(monster).y);
            if chosen_species.generation_flags & G_SGROUP != 0 && self.rng.below(2) != 0 {
                self.make_group(monster, monster_x, monster_y, 3, mmflags);
            } else if chosen_species.generation_flags & G_LGROUP != 0 {
                if self.rng.below(3) != 0 {
                    self.make_group(monster, monster_x, monster_y, 10, mmflags);
                } else {
                    self.make_group(monster, monster_x, monster_y, 3, mmflags);
                }
            }
        }

        if allow_minvent {
            if chosen_species.is_armed() {
                self.give_monster_weapons(monster);
            }
            self.give_monster_inventory(monster);
            self.monster_wear(monster, true);
            if self.rng.below(100) == 0
                && chosen_species.is_domestic()
                && self.can_saddle(monster)
                && self.which_armor(monster, W_SADDLE).is_none()
            {
                self.put_saddle_on_monster(None, monster);
            }
        } else {
            assert!(
                self.monster(monster).inventory.is_none(),
                "discard_minvent() is not ported yet"
            );
            allow_minvent = false;
        }
        if chosen_species.flags3 != 0 && mmflags & MM_NOWAIT == 0 {
            let m = self.monster_mut(monster);
            if chosen_species.flags3 & M3_WAITFORU != 0 {
                m.strategy |= STRAT_WAITFORU;
            }
            if chosen_species.flags3 & M3_CLOSE != 0 {
                m.strategy |= STRAT_CLOSE;
            }
            if chosen_species.flags3 & (M3_WAITMASK | M3_COVETOUS) != 0 {
                m.strategy |= STRAT_APPEARMSG;
            }
        }
        if allow_minvent && self.migrating_objects.is_some() {
            // In case of waiting items.
            self.deliver_object_to_monster(monster, false);
        }
        if !self.making_level {
            let (monster_x, monster_y) = (self.monster(monster).x, self.monster(monster).y);
            self.update_location(monster_x, monster_y);
            // A new game makes its pet before the hero's vision is first
            // computed, so C says nothing then.
            if mmflags & MM_NOMSG == 0 {
                self.report_new_monster(monster, mmflags & MM_NOEXCLAM == 0);
            }
            // If discernable and a threat, stop fiddling while Rome burns.
            if self.loop_state.occupation.is_some() {
                self.monster_acts_watched(monster, false);
            }
        }
        Some(monster)
    }

    /// Says that new monster `monster` appears, if the hero can see or sense
    /// it.
    /// C: makemon.c:makemon()
    fn report_new_monster(&mut self, monster: MonsterId, exclaim: bool) {
        let m = self.monster(monster);
        let (x, y, appearance) = (m.x, m.y, m.appearance_kind());
        let seen = self.can_see_monster(monster);
        let poses_as_monster = appearance == APPEARANCE_MONSTER;
        let undisguised = appearance == APPEARANCE_NOTHING || poses_as_monster;
        if !(seen && undisguised) && !self.senses_monster(monster) {
            if !seen {
                return;
            }
            // A mimic masquerading as furniture or an object.
            let how = crate::wand_effects::HiddenDescription {
                prefix: false,
                article: true,
                other_monsters: true,
                region: false,
            };
            let what = self.describe_hidden_monster(monster, how);
            let what = crate::object_names::upstart_string(what);
            self.say_monster_appears(x, y, &what, exclaim);
            return;
        }
        let what = self.a_monster_name_upper(monster);
        self.say_monster_appears(x, y, &what, exclaim || poses_as_monster);
    }

    /// `what` appears at (`x`, `y`).
    /// C: makemon.c:makemon()
    fn say_monster_appears(&mut self, x: i16, y: i16, what: &str, exclaim: bool) {
        self.set_message_location(x, y);
        let suddenly = if exclaim { " suddenly" } else { "" };
        let verb = crate::object_names::verb_tense(Some(what), "appear");
        let hero = self.hero.position;
        let place = if (x - hero.x).abs() <= 1 && (y - hero.y).abs() <= 1 {
            " next to you"
        } else if self.distance_to_hero(x, y) <= BOLT_LIM * BOLT_LIM {
            " close by"
        } else {
            ""
        };
        let mark = if exclaim { '!' } else { '.' };
        self.message_no_repeat(&format!("{what}{suddenly} {verb}{place}{mark}"));
    }

    /// Gives monster `monster` the first migrating object waiting for its
    /// kind, or `all` of them, as an orc gang's loot waits for the gang's orcs.
    /// C: dokick.c:deliver_obj_to_mon(), with DF_NONE or DF_ALL.
    /// C: do_name.c:free_oname()
    pub(crate) fn deliver_object_to_monster(&mut self, monster: MonsterId, all: bool) {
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
        for object in self.objects.object_chain(self.migrating_objects) {
            let o = self.objects.get(object);
            // The destination code.
            if o.worn_mask & 0x7fff & MIGR_TO_SPECIES == 0 {
                continue;
            }
            let species = o.corpse_species;
            let flags2 = self.monster_type_of(monster).flags2;
            if species == i32::from(NON_PM) || (flags2 & DELIVER_PM) as i32 != species {
                continue;
            }
            self.extract_object(object);
            let o = self.objects.get_mut(object);
            o.worn_mask = 0;
            (o.x, o.y) = (0, 0);
            // Orcs and their kind name themselves after the gang.
            let oname = o.extensions.as_ref().and_then(|x| x.name.clone());
            if species as u64 & M2_ORC != 0
                && let Some(oname) = oname
            {
                let named = self
                    .monster(monster)
                    .extensions
                    .as_ref()
                    .is_some_and(|x| x.given_name.is_some());
                if !named && (at_crime_scene || self.rng.below(2) == 0) {
                    // Away from the crime scene, one who bought the goods.
                    let gang = at_crime_scene.then_some(oname.as_bytes());
                    self.christen_orc(monster, gang, " the Fence");
                }
                if let Some(x) = self.objects.get_mut(object).extensions.as_mut() {
                    x.name = None;
                }
            }
            let o = self.objects.get_mut(object);
            o.corpse_species = i32::from(NON_PM);
            o.migrating_from_dungeon = 0;
            o.migrating_from_level = 0;
            self.add_to_monster_inventory(monster, object);
            if !all {
                break;
            }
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
    pub fn mark_as_identified(&mut self, object: crate::game::ObjectId) {
        let o = self.objects.get_mut(object);
        o.description_known = true;
        o.known = true;
        o.buc_known = true;
        o.erodeproof_known = true;
        if (LARGE_BOX..=BAG_OF_TRICKS).contains(&o.kind) || o.kind == STATUE {
            o.contents_known = true;
            o.lock_known = true;
        } else if o.kind == TIN {
            o.contents_known = true;
        }
    }

    /// The hero learns everything about object `object`.
    /// C: invent.c:fully_identify_obj()
    pub fn fully_identify_object(&mut self, object: crate::game::ObjectId) {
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
        self.mark_as_identified(object);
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
            while i64::from(radius) * i64::from(radius) <= n && radius < crate::light::MAX_RADIUS {
                radius += 1;
            }
            radius
        } else {
            3
        }
    }
}

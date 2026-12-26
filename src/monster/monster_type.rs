// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mondata.c, mon.c and botl.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! Monster-type predicates and accessors: the macros of `mondata.h` and the
//! functions of `mondata.c` that only read a monster type (C
//! `struct permonst`) or a monster.
//!
//! C compares monster types by pointer (`ptr == &mons[PM_X]`); the port
//! compares their `index` (C `pmidx`), which is the same test because each
//! type has one entry. Macros carry a `C macro:` marker, which
//! `just port-coverage` does not count.
//!
//! C: mondata.c

use nethack_data::tables::Species;
use nethack_data::tables::ids::*;
use nethack_data::tables::monster_type::{FEMALE, MALE, NEUTRAL, NUM_MGENDERS};
use nethack_data::tables::{DamageType, MONSTERS, MonsterType};

/// The number of attacks of a monster type.
/// C: NATTK
pub(crate) const NATTK: usize = 6;

/// Each monster type that grows up, and what it becomes. C's terminating
/// `NON_PM` pair is left out.
/// C: grownups[]
const GROWNUPS: [(Species, Species); 67] = [
    (PM_CHICKATRICE, PM_COCKATRICE),
    (PM_LITTLE_DOG, PM_DOG),
    (PM_DOG, PM_LARGE_DOG),
    (PM_HELL_HOUND_PUP, PM_HELL_HOUND),
    (PM_WINTER_WOLF_CUB, PM_WINTER_WOLF),
    (PM_KITTEN, PM_HOUSECAT),
    (PM_HOUSECAT, PM_LARGE_CAT),
    (PM_PONY, PM_HORSE),
    (PM_HORSE, PM_WARHORSE),
    (PM_KOBOLD, PM_LARGE_KOBOLD),
    (PM_LARGE_KOBOLD, PM_KOBOLD_LEADER),
    (PM_GNOME, PM_GNOME_LEADER),
    (PM_GNOME_LEADER, PM_GNOME_RULER),
    (PM_DWARF, PM_DWARF_LEADER),
    (PM_DWARF_LEADER, PM_DWARF_RULER),
    (PM_MIND_FLAYER, PM_MASTER_MIND_FLAYER),
    (PM_ORC, PM_ORC_CAPTAIN),
    (PM_HILL_ORC, PM_ORC_CAPTAIN),
    (PM_MORDOR_ORC, PM_ORC_CAPTAIN),
    (PM_URUK_HAI, PM_ORC_CAPTAIN),
    (PM_SEWER_RAT, PM_GIANT_RAT),
    (PM_CAVE_SPIDER, PM_GIANT_SPIDER),
    (PM_OGRE, PM_OGRE_LEADER),
    (PM_OGRE_LEADER, PM_OGRE_TYRANT),
    (PM_ELF, PM_ELF_NOBLE),
    (PM_WOODLAND_ELF, PM_ELF_NOBLE),
    (PM_GREEN_ELF, PM_ELF_NOBLE),
    (PM_GREY_ELF, PM_ELF_NOBLE),
    (PM_ELF_NOBLE, PM_ELVEN_MONARCH),
    (PM_LICH, PM_DEMILICH),
    (PM_DEMILICH, PM_MASTER_LICH),
    (PM_MASTER_LICH, PM_ARCH_LICH),
    (PM_VAMPIRE, PM_VAMPIRE_LEADER),
    (PM_BAT, PM_GIANT_BAT),
    (PM_BABY_GRAY_DRAGON, PM_GRAY_DRAGON),
    (PM_BABY_GOLD_DRAGON, PM_GOLD_DRAGON),
    (PM_BABY_SILVER_DRAGON, PM_SILVER_DRAGON),
    (PM_BABY_RED_DRAGON, PM_RED_DRAGON),
    (PM_BABY_WHITE_DRAGON, PM_WHITE_DRAGON),
    (PM_BABY_ORANGE_DRAGON, PM_ORANGE_DRAGON),
    (PM_BABY_BLACK_DRAGON, PM_BLACK_DRAGON),
    (PM_BABY_BLUE_DRAGON, PM_BLUE_DRAGON),
    (PM_BABY_GREEN_DRAGON, PM_GREEN_DRAGON),
    (PM_BABY_YELLOW_DRAGON, PM_YELLOW_DRAGON),
    (PM_RED_NAGA_HATCHLING, PM_RED_NAGA),
    (PM_BLACK_NAGA_HATCHLING, PM_BLACK_NAGA),
    (PM_GOLDEN_NAGA_HATCHLING, PM_GOLDEN_NAGA),
    (PM_GUARDIAN_NAGA_HATCHLING, PM_GUARDIAN_NAGA),
    (PM_SMALL_MIMIC, PM_LARGE_MIMIC),
    (PM_LARGE_MIMIC, PM_GIANT_MIMIC),
    (PM_BABY_LONG_WORM, PM_LONG_WORM),
    (PM_BABY_PURPLE_WORM, PM_PURPLE_WORM),
    (PM_BABY_CROCODILE, PM_CROCODILE),
    (PM_SOLDIER, PM_SERGEANT),
    (PM_SERGEANT, PM_LIEUTENANT),
    (PM_LIEUTENANT, PM_CAPTAIN),
    (PM_WATCHMAN, PM_WATCH_CAPTAIN),
    (PM_ALIGNED_CLERIC, PM_HIGH_CLERIC),
    (PM_STUDENT, PM_ARCHEOLOGIST),
    (PM_ATTENDANT, PM_HEALER),
    (PM_PAGE, PM_KNIGHT),
    (PM_ACOLYTE, PM_CLERIC),
    (PM_APPRENTICE, PM_WIZARD),
    (PM_MANES, PM_LEMURE),
    (PM_KEYSTONE_KOP, PM_KOP_SERGEANT),
    (PM_KOP_SERGEANT, PM_KOP_LIEUTENANT),
    (PM_KOP_LIEUTENANT, PM_KOP_KAPTAIN),
];

/// What `species` grows up into, or itself.
/// C: mondata.c:little_to_big()
pub fn little_to_big(species: i32) -> i32 {
    GROWNUPS
        .iter()
        .find(|&&(little, _)| i32::from(little.0) == species)
        .map_or(species, |&(_, big)| i32::from(big.0))
}

/// What grows up into `species`, or itself.
/// C: mondata.c:big_to_little()
pub fn big_to_little(species: i32) -> i32 {
    GROWNUPS
        .iter()
        .find(|&&(_, big)| i32::from(big.0) == species)
        .map_or(species, |&(little, _)| i32::from(little.0))
}

/// Whether one of the two monster types grows up into the other.
/// C: mondata.c:big_little_match()
pub fn big_little_match(first_species: i32, second_species: i32) -> bool {
    if first_species == second_species {
        return true;
    }
    if MONSTERS[first_species as usize].symbol != MONSTERS[second_species as usize].symbol {
        return false;
    }
    let grows_into = |from: i32, to: i32| {
        let mut l = from;
        loop {
            let b = little_to_big(l);
            if b == l {
                return false;
            }
            if b == to {
                return true;
            }
            l = b;
        }
    };
    grows_into(first_species, second_species) || grows_into(second_species, first_species)
}

/// The role or race that monster type `species` belongs to: quest guardians
/// count as their role, or as human without `as_role`.
/// C: mon.c:genus()
pub(crate) fn genus(species: Species, as_role: bool) -> Species {
    let role = match species {
        PM_STUDENT => PM_ARCHEOLOGIST,
        PM_CHIEFTAIN => PM_BARBARIAN,
        PM_NEANDERTHAL => PM_CAVE_DWELLER,
        PM_ATTENDANT => PM_HEALER,
        PM_PAGE => PM_KNIGHT,
        PM_ABBOT => PM_MONK,
        PM_ACOLYTE => PM_CLERIC,
        PM_HUNTER => PM_RANGER,
        PM_THUG => PM_ROGUE,
        PM_ROSHI => PM_SAMURAI,
        PM_GUIDE => PM_TOURIST,
        PM_APPRENTICE => PM_WIZARD,
        PM_WARRIOR => PM_VALKYRIE,
        _ => {
            let Some(t) = nethack_data::tables::MONSTERS.get(species.index()) else {
                return species;
            };
            return if t.is_human() {
                PM_HUMAN
            } else if t.is_elf() {
                PM_ELF
            } else if t.is_dwarf() {
                PM_DWARF
            } else if t.is_gnome() {
                PM_GNOME
            } else if t.is_orc() {
                PM_ORC
            } else {
                species
            };
        }
    };
    if as_role { role } else { PM_HUMAN }
}

/// Whether two monster types are of the same species.
/// C: mondata.c:same_race()
pub fn same_race(first_type: &MonsterType, second_type: &MonsterType) -> bool {
    let (let1, let2) = (first_type.symbol, second_type.symbol);
    let kobold = |kind: &MonsterType| {
        kind.symbol == S_KOBOLD || kind.is(PM_KOBOLD_ZOMBIE) || kind.is(PM_KOBOLD_MUMMY)
    };
    if first_type.index == second_type.index {
        return true;
    }
    for test in [
        MonsterType::is_human,
        MonsterType::is_elf,
        MonsterType::is_dwarf,
        MonsterType::is_gnome,
        MonsterType::is_orc,
        MonsterType::is_giant,
        MonsterType::is_golem,
        MonsterType::is_mind_flayer,
    ] {
        if test(first_type) {
            return test(second_type);
        }
    }
    if kobold(first_type) {
        return kobold(second_type);
    }
    for class in [S_OGRE, S_NYMPH, S_CENTAUR] {
        if let1 == class {
            return let2 == class;
        }
    }
    if first_type.is_unicorn() {
        return second_type.is_unicorn();
    }
    for class in [S_DRAGON, S_NAGA] {
        if let1 == class {
            return let2 == class;
        }
    }
    if first_type.is_rider() {
        return second_type.is_rider();
    }
    if first_type.is_minion() {
        return second_type.is_minion();
    }
    if first_type.is(PM_TENGU) || second_type.is(PM_TENGU) {
        return false;
    }
    if let1 == S_IMP {
        return let2 == S_IMP;
    } else if let2 == S_IMP {
        return false;
    }
    if first_type.is_demon() {
        return second_type.is_demon();
    }
    if first_type.is_undead() {
        for class in [S_ZOMBIE, S_MUMMY, S_VAMPIRE, S_LICH, S_WRAITH, S_GHOST] {
            if let1 == class {
                return let2 == class;
            }
        }
    } else if second_type.is_undead() {
        return false;
    }
    if let1 == let2 {
        let (m1, m2) = (first_type.index, second_type.index);
        let mut previous = m1;
        let mut next_char = big_to_little(m1);
        while next_char != previous {
            if next_char == m2 {
                return true;
            }
            previous = next_char;
            next_char = big_to_little(next_char);
        }
        previous = m1;
        next_char = little_to_big(m1);
        while next_char != previous {
            if next_char == m2 {
                return true;
            }
            previous = next_char;
            next_char = little_to_big(next_char);
        }
    }
    let gargoyle = |kind: &MonsterType| kind.is(PM_GARGOYLE) || kind.is(PM_WINGED_GARGOYLE);
    if gargoyle(first_type) {
        return gargoyle(second_type);
    }
    let bee = |kind: &MonsterType| kind.is(PM_KILLER_BEE) || kind.is(PM_QUEEN_BEE);
    if bee(first_type) {
        return bee(second_type);
    }
    if first_type.is_long_worm() {
        return second_type.is_long_worm();
    }
    false
}

/// The resistance a monster sees the hero show against damage `damage_type`.
/// C: mondata.c:cvt_adtyp_to_mseenres()
pub fn damage_type_seen_resistance(damage_type: DamageType) -> u64 {
    match damage_type {
        AD_MAGM => M_SEEN_MAGR,
        AD_FIRE => M_SEEN_FIRE,
        AD_COLD => M_SEEN_COLD,
        AD_SLEE => M_SEEN_SLEEP,
        AD_DISN => M_SEEN_DISINT,
        AD_ELEC => M_SEEN_ELEC,
        AD_DRST => M_SEEN_POISON,
        AD_ACID => M_SEEN_ACID,
        _ => M_SEEN_NOTHING,
    }
}

/// A random breath type for `AD_RBRE`, else `damage_type`.
/// C: mondata.c:get_atkdam_type()
pub(crate) fn attack_damage_type(
    damage_type: DamageType,
    rng: &mut nethack_data::rng::GameRng,
) -> DamageType {
    const RND_BREATH_TYP: [DamageType; 8] = [
        AD_MAGM, AD_FIRE, AD_COLD, AD_SLEE, AD_DISN, AD_ELEC, AD_DRST, AD_ACID,
    ];
    if damage_type == AD_RBRE {
        RND_BREATH_TYP[rng.below(RND_BREATH_TYP.len() as i32) as usize]
    } else {
        damage_type
    }
}

impl crate::monster::Monster {
    /// Changes the monster's form to `monster_type` (an index into `monster_types`),
    /// prorating its unused movement if the new form is slower.
    /// C: mondata.c:set_mon_data()
    pub(crate) fn set_monster_species(&mut self, monsters: &[MonsterType], monster_type: Species) {
        let old_speed = if self.species >= Species(0) {
            i32::from(monsters[self.species.index()].speed)
        } else {
            0
        };
        self.species = monster_type;
        self.species_index = monsters[monster_type.index()].species_index_of();
        if self.movement != 0 {
            let new_speed = i32::from(monsters[monster_type.index()].speed);
            if new_speed < old_speed {
                let mut movement = i32::from(self.movement) * new_speed;
                if old_speed > 0 {
                    movement /= old_speed;
                }
                self.movement = movement as i16;
            }
        }
    }

    /// 0 male, 1 female, 2 neuter.
    /// C: mondata.c:gender()
    pub(crate) fn gender(&self, monsters: &[MonsterType]) -> i32 {
        if monsters[self.species.index()].is_neuter() {
            2
        } else {
            i32::from(self.female)
        }
    }

    /// Whether the monster knows traps of type `kind` (or, for
    /// `ALL_TRAPS`, any; for `NO_TRAP`, none).
    /// C: mondata.c:mon_knows_traps()
    pub(super) fn monster_knows_traps(&self, trap_type: i32) -> bool {
        match trap_type {
            ALL_TRAPS => self.traps_seen != 0,
            NO_TRAP => self.traps_seen == 0,
            _ => self.traps_seen & (1i64 << (trap_type - 1)) != 0,
        }
    }

    /// The monster learns traps of type `kind` (all for `ALL_TRAPS`, none
    /// for `NO_TRAP`).
    /// C: mondata.c:mon_learns_traps()
    pub(crate) fn monster_learns_traps(&mut self, trap_type: i32) {
        match trap_type {
            ALL_TRAPS => self.traps_seen = !0,
            NO_TRAP => self.traps_seen = 0,
            _ => self.traps_seen |= 1i64 << (trap_type - 1),
        }
    }
}

impl crate::monster::Monster {
    /// A vampire in another shape.
    /// C macro: monst.h:is_vampshifter()
    pub(crate) fn is_vampire_shapeshifter(&self) -> bool {
        matches!(
            self.shapeshifter_species,
            PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER
        )
    }

    /// C: mondata.c:mon_hates_silver()
    pub(crate) fn hates_silver(&self) -> bool {
        self.is_vampire_shapeshifter() || MONSTERS[self.species.index()].hates_silver()
    }

    /// C: mondata.c:mon_hates_blessings()
    pub(crate) fn hates_blessings(&self) -> bool {
        self.is_vampire_shapeshifter() || MONSTERS[self.species.index()].hates_blessings()
    }

    /// C: mondata.c:mon_hates_light()
    pub(crate) fn hates_light(&self) -> bool {
        MONSTERS[self.species.index()].hates_light()
    }
}

/// The `M_SEEN_*` bit for resistance property `prop`.
/// C: mondata.c:cvt_prop_to_mseenres()
pub fn property_seen_resistance(prop: u8) -> u64 {
    match prop {
        ANTIMAGIC => M_SEEN_MAGR,
        FIRE_RES => M_SEEN_FIRE,
        COLD_RES => M_SEEN_COLD,
        SLEEP_RES => M_SEEN_SLEEP,
        DISINT_RES => M_SEEN_DISINT,
        POISON_RES => M_SEEN_POISON,
        SHOCK_RES => M_SEEN_ELEC,
        ACID_RES => M_SEEN_ACID,
        REFLECTING => M_SEEN_REFL,
        _ => M_SEEN_NOTHING,
    }
}

/// The names that `name_to_monster_plus()` takes before the monster names:
/// alternate spellings, old names and irregular plurals.
/// C: names[]
const ALT_SPELLINGS: [(&str, Species, i32); 55] = [
    ("grey dragon", PM_GRAY_DRAGON, NEUTRAL),
    ("baby grey dragon", PM_BABY_GRAY_DRAGON, NEUTRAL),
    ("grey unicorn", PM_GRAY_UNICORN, NEUTRAL),
    ("grey ooze", PM_GRAY_OOZE, NEUTRAL),
    ("gray-elf", PM_GREY_ELF, NEUTRAL),
    ("mindflayer", PM_MIND_FLAYER, NEUTRAL),
    ("master mindflayer", PM_MASTER_MIND_FLAYER, NEUTRAL),
    ("aligned priest", PM_ALIGNED_CLERIC, MALE),
    ("aligned priestess", PM_ALIGNED_CLERIC, FEMALE),
    ("high priest", PM_HIGH_CLERIC, MALE),
    ("high priestess", PM_HIGH_CLERIC, FEMALE),
    ("master of thief", PM_MASTER_OF_THIEVES, NEUTRAL),
    ("master thief", PM_MASTER_OF_THIEVES, NEUTRAL),
    ("master of assassin", PM_MASTER_ASSASSIN, NEUTRAL),
    ("master-lich", PM_MASTER_LICH, NEUTRAL),
    ("masterlich", PM_MASTER_LICH, NEUTRAL),
    ("invisible stalker", PM_STALKER, NEUTRAL),
    ("high-elf", PM_ELVEN_MONARCH, NEUTRAL),
    ("wood-elf", PM_WOODLAND_ELF, NEUTRAL),
    ("wood elf", PM_WOODLAND_ELF, NEUTRAL),
    ("woodland nymph", PM_WOOD_NYMPH, NEUTRAL),
    ("halfling", PM_HOBBIT, NEUTRAL),
    ("genie", PM_DJINNI, NEUTRAL),
    ("human wererat", PM_HUMAN_WERERAT, NEUTRAL),
    ("human werejackal", PM_HUMAN_WEREJACKAL, NEUTRAL),
    ("human werewolf", PM_HUMAN_WEREWOLF, NEUTRAL),
    ("rat wererat", PM_WERERAT, NEUTRAL),
    ("jackal werejackal", PM_WEREJACKAL, NEUTRAL),
    ("wolf werewolf", PM_WEREWOLF, NEUTRAL),
    ("ki rin", PM_KI_RIN, NEUTRAL),
    ("kirin", PM_KI_RIN, NEUTRAL),
    ("uruk hai", PM_URUK_HAI, NEUTRAL),
    ("orc captain", PM_ORC_CAPTAIN, NEUTRAL),
    ("woodland elf", PM_WOODLAND_ELF, NEUTRAL),
    ("green elf", PM_GREEN_ELF, NEUTRAL),
    ("grey elf", PM_GREY_ELF, NEUTRAL),
    ("gray elf", PM_GREY_ELF, NEUTRAL),
    ("elf lady", PM_ELF_NOBLE, FEMALE),
    ("elf lord", PM_ELF_NOBLE, MALE),
    ("elf noble", PM_ELF_NOBLE, NEUTRAL),
    ("olog hai", PM_OLOG_HAI, NEUTRAL),
    ("arch lich", PM_ARCH_LICH, NEUTRAL),
    ("archlich", PM_ARCH_LICH, NEUTRAL),
    ("incubi", PM_AMOROUS_DEMON, MALE),
    ("succubi", PM_AMOROUS_DEMON, FEMALE),
    ("violet fungi", PM_VIOLET_FUNGUS, NEUTRAL),
    ("homunculi", PM_HOMUNCULUS, NEUTRAL),
    ("baluchitheria", PM_BALUCHITHERIUM, NEUTRAL),
    ("lurkers above", PM_LURKER_ABOVE, NEUTRAL),
    ("cavemen", PM_CAVE_DWELLER, MALE),
    ("cavewomen", PM_CAVE_DWELLER, FEMALE),
    ("watchmen", PM_WATCHMAN, NEUTRAL),
    ("djinn", PM_DJINNI, NEUTRAL),
    ("mumakil", PM_MUMAK, NEUTRAL),
    ("erinyes", PM_ERINYS, NEUTRAL),
];

/// The monster type whose rank title `s` starts with, and the title's
/// length.
/// C: botl.c:title_to_mon()
fn title_to_monster(s: &[u8]) -> (Species, usize) {
    for role in nethack_data::tables::ROLES
        .iter()
        .take_while(|r| r.name.male.is_some())
    {
        for rank in &role.rank {
            for title in [rank.male, rank.female].into_iter().flatten() {
                if nethack_data::support::util::starts_with(s, title.as_bytes(), true) {
                    return (role.species, title.len());
                }
            }
        }
    }
    (NON_PM, 0)
}

/// The monster type named at the start of `in_str`, which may go on with
/// other words ("ettin zombie corpse") or be plural. Returns the type
/// and, if a name matched, where the rest of `in_str` starts; sets
/// `gender_name_var` to the gender of the name that matched.
/// C: mondata.c:name_to_monplus()
pub fn name_to_monster_plus(
    in_str: &str,
    gender_name_var: Option<&mut i32>,
) -> (Species, Option<usize>) {
    use nethack_data::support::util::{
        compare_ignore_case, compare_ignore_case_n, find_substring_ignore_case,
    };
    let mut buf: Vec<u8> = in_str.as_bytes().to_vec();
    let start = if buf.starts_with(b"a ") {
        2
    } else if buf.starts_with(b"an ") {
        3
    } else if buf.starts_with(b"the ") {
        4
    } else {
        0
    };
    let suffix_length = buf.len() - start;
    if let Some(s) = find_substring_ignore_case(&buf[start..], b"vortices") {
        buf.truncate(start + s + 4);
        buf.extend_from_slice(b"ex");
    } else if suffix_length > 3
        && compare_ignore_case(&buf[buf.len() - 3..], b"ies") == 0
        && (suffix_length < 7 || compare_ignore_case(&buf[buf.len() - 7..], b"zombies") != 0)
    {
        buf.truncate(buf.len() - 3);
        buf.push(b'y');
    } else if suffix_length > 3 && compare_ignore_case(&buf[buf.len() - 3..], b"ves") == 0 {
        buf.truncate(buf.len() - 3);
        buf.push(b'f');
    }
    let s = &buf[start..];
    let suffix_length = s.len();

    for (name, kind, gender) in ALT_SPELLINGS {
        let len = name.len();
        if compare_ignore_case_n(s, name.as_bytes(), len as i32) == 0
            && matches!(s.get(len), None | Some(b' ' | b'\''))
        {
            if let Some(g) = gender_name_var {
                *g = gender;
            }
            return (kind, Some(start + len));
        }
    }

    let mut species = NON_PM;
    let mut len = 0;
    let mut matched_gender = -1;
    // C compares the rest of the input as a string, so its end is a NUL.
    let rest_is = |at: usize, word: &[u8]| compare_ignore_case(&s[at..], word) == 0;
    let rest_starts =
        |at: usize, word: &[u8]| compare_ignore_case_n(&s[at..], word, word.len() as i32) == 0;
    'types: for i in (LOW_PM.0..NUMMONS).map(Species) {
        for name_gender in MALE..NUM_MGENDERS {
            let Some(name) = MONSTERS[i.index()].names[name_gender as usize] else {
                continue;
            };
            let m_i_len = name.len();
            if m_i_len > len && compare_ignore_case_n(name.as_bytes(), s, m_i_len as i32) == 0 {
                if m_i_len == suffix_length {
                    species = i;
                    len = m_i_len;
                    matched_gender = name_gender;
                    break 'types;
                } else if suffix_length > m_i_len
                    && (s[m_i_len] == b' '
                        || rest_is(m_i_len, b"s")
                        || rest_starts(m_i_len, b"s ")
                        || rest_is(m_i_len, b"'")
                        || rest_starts(m_i_len, b"' ")
                        || rest_is(m_i_len, b"'s")
                        || rest_starts(m_i_len, b"'s ")
                        || rest_is(m_i_len, b"es")
                        || rest_starts(m_i_len, b"es "))
                {
                    species = i;
                    len = m_i_len;
                    matched_gender = name_gender;
                }
            }
        }
    }
    if species == NON_PM {
        (species, len) = title_to_monster(s);
    }
    let remainder = (len != 0).then_some(start + len);
    if let Some(g) = gender_name_var
        && matched_gender != -1
        && (*g == -1 || matched_gender != NEUTRAL)
    {
        *g = matched_gender;
    }
    (species, remainder)
}

/// C: mondata.c:name_to_mon()
pub fn name_to_monster(in_str: &str, gender_name_var: Option<&mut i32>) -> Species {
    name_to_monster_plus(in_str, gender_name_var).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    fn index(species: Species) -> i32 {
        i32::from(species.0)
    }

    fn monster(species: Species, shapeshifter_species: Species) -> Monster {
        Monster {
            species,
            shapeshifter_species,
            ..Monster::default()
        }
    }

    /// C's little_to_big() in mondata.c takes the first row of `grownups[]`
    /// whose small form matches, one step at a time.
    #[test]
    fn growing_up_takes_one_step() {
        for (little, big) in [
            (PM_LITTLE_DOG, PM_DOG),
            (PM_DOG, PM_LARGE_DOG),
            (PM_LARGE_DOG, PM_LARGE_DOG),
            (PM_NEWT, PM_NEWT),
            (PM_HILL_ORC, PM_ORC_CAPTAIN),
            (PM_KOP_LIEUTENANT, PM_KOP_KAPTAIN),
            (PM_APPRENTICE, PM_WIZARD),
        ] {
            assert_eq!(little_to_big(index(little)), index(big), "{little:?}");
        }
    }

    /// C's big_to_little() in mondata.c takes the first row whose grown
    /// form matches, so of the four orcs that become captains, the plain
    /// orc comes back.
    #[test]
    fn growing_down_takes_the_first_row() {
        for (big, little) in [
            (PM_DOG, PM_LITTLE_DOG),
            (PM_LITTLE_DOG, PM_LITTLE_DOG),
            (PM_ORC_CAPTAIN, PM_ORC),
            (PM_ELF_NOBLE, PM_ELF),
            (PM_ELVEN_MONARCH, PM_ELF_NOBLE),
            (PM_NEWT, PM_NEWT),
        ] {
            assert_eq!(big_to_little(index(big)), index(little), "{big:?}");
        }
    }

    /// C's big_little_match() in mondata.c: two types match when either
    /// grows into the other in any number of steps, never across classes.
    #[test]
    fn types_match_along_a_growth_chain() {
        for (first, second, expected) in [
            (PM_NEWT, PM_NEWT, true),
            (PM_LITTLE_DOG, PM_LARGE_DOG, true),
            (PM_LARGE_DOG, PM_LITTLE_DOG, true),
            (PM_HILL_ORC, PM_ORC_CAPTAIN, true),
            // Both grow into captains, but neither into the other.
            (PM_HILL_ORC, PM_ORC, false),
            (PM_KITTEN, PM_LITTLE_DOG, false),
            (PM_STUDENT, PM_ARCHEOLOGIST, true),
            (PM_JACKAL, PM_LITTLE_DOG, false),
        ] {
            assert_eq!(
                big_little_match(index(first), index(second)),
                expected,
                "{first:?} {second:?}"
            );
        }
    }

    /// C's genus() in mon.c: quest guardians are their role in mode 1 and
    /// human otherwise; other types fall to the race their flags give.
    #[test]
    fn genus_finds_role_or_race() {
        for (species, as_role, expected) in [
            (PM_STUDENT, true, PM_ARCHEOLOGIST),
            (PM_STUDENT, false, PM_HUMAN),
            (PM_WARRIOR, true, PM_VALKYRIE),
            (PM_APPRENTICE, false, PM_HUMAN),
            // A role's own type is human even in mode 1.
            (PM_ARCHEOLOGIST, true, PM_HUMAN),
            (PM_HILL_ORC, true, PM_ORC),
            (PM_WOODLAND_ELF, false, PM_ELF),
            (PM_DWARF_RULER, true, PM_DWARF),
            (PM_GNOME_LEADER, true, PM_GNOME),
            (PM_NEWT, true, PM_NEWT),
            (PM_WEREWOLF, true, PM_WEREWOLF),
        ] {
            assert_eq!(genus(species, as_role), expected, "{species:?}");
        }
    }

    /// C's same_race() in mondata.c, through each kind of test it makes.
    #[test]
    fn same_race_follows_c_order_of_tests() {
        let t = |species: Species| &MONSTERS[species.index()];
        for (first, second, expected) in [
            (PM_NEWT, PM_NEWT, true),
            (PM_HILL_ORC, PM_ORC_CAPTAIN, true),
            (PM_HILL_ORC, PM_HUMAN, false),
            (PM_ARCHEOLOGIST, PM_HUMAN, true),
            (PM_WOODLAND_ELF, PM_HUMAN, false),
            // Kobold zombies and mummies count as kobolds.
            (PM_KOBOLD_ZOMBIE, PM_LARGE_KOBOLD, true),
            (PM_KOBOLD_ZOMBIE, PM_GNOME_ZOMBIE, false),
            (PM_ETTIN_ZOMBIE, PM_GHOUL, true),
            (PM_TENGU, PM_IMP, false),
            (PM_IMP, PM_LEMURE, true),
            (PM_JACKAL, PM_GHOUL, false),
            (PM_LITTLE_DOG, PM_LARGE_DOG, true),
            (PM_JACKAL, PM_LITTLE_DOG, false),
            (PM_GARGOYLE, PM_WINGED_GARGOYLE, true),
            (PM_GARGOYLE, PM_GREMLIN, false),
            (PM_KILLER_BEE, PM_QUEEN_BEE, true),
            (PM_BABY_LONG_WORM, PM_LONG_WORM_TAIL, true),
        ] {
            assert_eq!(
                same_race(t(first), t(second)),
                expected,
                "{first:?} {second:?}"
            );
        }
    }

    /// C's cvt_adtyp_to_mseenres() in mondata.c: the eight breath damage
    /// types map to a seen resistance; reflection has no damage type.
    #[test]
    fn damage_types_map_to_seen_resistances() {
        for (damage_type, expected) in [
            (AD_MAGM, M_SEEN_MAGR),
            (AD_FIRE, M_SEEN_FIRE),
            (AD_COLD, M_SEEN_COLD),
            (AD_SLEE, M_SEEN_SLEEP),
            (AD_DISN, M_SEEN_DISINT),
            (AD_ELEC, M_SEEN_ELEC),
            (AD_DRST, M_SEEN_POISON),
            (AD_ACID, M_SEEN_ACID),
            (AD_PHYS, M_SEEN_NOTHING),
            (AD_RBRE, M_SEEN_NOTHING),
        ] {
            assert_eq!(damage_type_seen_resistance(damage_type), expected);
        }
    }

    /// C's cvt_prop_to_mseenres() in mondata.c.
    #[test]
    fn properties_map_to_seen_resistances() {
        for (prop, expected) in [
            (ANTIMAGIC, 0x0001),
            (FIRE_RES, 0x0002),
            (COLD_RES, 0x0004),
            (SLEEP_RES, 0x0008),
            (DISINT_RES, 0x0010),
            (SHOCK_RES, 0x0020),
            (POISON_RES, 0x0040),
            (ACID_RES, 0x0080),
            (REFLECTING, 0x0100),
            (STEALTH, 0),
        ] {
            assert_eq!(property_seen_resistance(prop), expected, "{prop}");
        }
    }

    /// C's mon_knows_traps() and mon_learns_traps() in mondata.c: bit
    /// `type - 1` per trap type, with `ALL_TRAPS` and `NO_TRAP` meaning any
    /// and none.
    #[test]
    fn monsters_learn_and_know_trap_types() {
        let mut m = Monster::default();
        assert!(!m.monster_knows_traps(ALL_TRAPS));
        assert!(m.monster_knows_traps(NO_TRAP));
        assert!(!m.monster_knows_traps(ARROW_TRAP));

        m.monster_learns_traps(ARROW_TRAP);
        assert_eq!(m.traps_seen, 1);
        m.monster_learns_traps(TRAPPED_CHEST);
        assert_eq!(m.traps_seen, 1 | 1 << 24);
        assert!(m.monster_knows_traps(ARROW_TRAP));
        assert!(m.monster_knows_traps(TRAPPED_CHEST));
        assert!(!m.monster_knows_traps(DART_TRAP));
        assert!(m.monster_knows_traps(ALL_TRAPS));
        assert!(!m.monster_knows_traps(NO_TRAP));

        m.monster_learns_traps(NO_TRAP);
        assert_eq!(m.traps_seen, 0);
        m.monster_learns_traps(ALL_TRAPS);
        assert_eq!(m.traps_seen, -1);
        assert!(m.monster_knows_traps(DART_TRAP));
    }

    /// C's gender() in mondata.c: neuter types are 2 whatever the
    /// monster's own flag says.
    #[test]
    fn neuter_types_have_no_gender() {
        for (species, female, expected) in [
            (PM_HUMAN, false, 0),
            (PM_HUMAN, true, 1),
            (PM_LEMURE, true, 2),
            (PM_ENERGY_VORTEX, false, 2),
        ] {
            let m = Monster {
                female,
                ..monster(species, NON_PM)
            };
            assert_eq!(m.gender(&MONSTERS), expected, "{species:?}");
        }
    }

    /// C's mon_hates_silver(), mon_hates_blessings() and mon_hates_light()
    /// in mondata.c: a shapeshifted vampire keeps its hates.
    #[test]
    fn what_monsters_hate_follows_c() {
        // (species, shapeshifter, silver, blessings, light)
        for (species, shifter, silver, blessings, light) in [
            (PM_WEREWOLF, NON_PM, true, false, false),
            (PM_VAMPIRE, NON_PM, true, true, false),
            (PM_VAMPIRE_BAT, NON_PM, false, false, false),
            (PM_VAMPIRE_BAT, PM_VAMPIRE, true, true, false),
            (PM_JACKAL, PM_VLAD_THE_IMPALER, true, true, false),
            (PM_SHADE, NON_PM, true, true, false),
            (PM_IMP, NON_PM, true, false, false),
            (PM_TENGU, NON_PM, false, false, false),
            (PM_GHOUL, NON_PM, false, true, false),
            (PM_GREMLIN, NON_PM, false, false, true),
            (PM_GARGOYLE, NON_PM, false, false, false),
        ] {
            let m = monster(species, shifter);
            assert_eq!(m.hates_silver(), silver, "{species:?} silver");
            assert_eq!(m.hates_blessings(), blessings, "{species:?} blessings");
            assert_eq!(m.hates_light(), light, "{species:?} light");
        }
    }

    /// C's name_to_monplus() in mondata.c: articles, plurals, alternate
    /// spellings, the longest name that ends at a word, and rank titles.
    #[test]
    fn names_read_as_c_reads_them() {
        for (input, species, remainder) in [
            ("newt", PM_NEWT, Some(4)),
            ("a newt", PM_NEWT, Some(6)),
            ("the newt", PM_NEWT, Some(8)),
            ("newts", PM_NEWT, Some(4)),
            ("ettin zombie corpse", PM_ETTIN_ZOMBIE, Some(12)),
            ("energy vortices", PM_ENERGY_VORTEX, Some(13)),
            ("ponies", PM_PONY, Some(4)),
            ("kobold zombies", PM_KOBOLD_ZOMBIE, Some(13)),
            ("wolves", PM_WOLF, Some(4)),
            ("grey dragon", PM_GRAY_DRAGON, Some(11)),
            ("the master of thieves", PM_MASTER_OF_THIEVES, Some(19)),
            // The aligned cleric comes first among the types named so.
            ("priests", PM_ALIGNED_CLERIC, Some(6)),
            ("Stripling", PM_VALKYRIE, Some(9)),
            ("xyzzy", NON_PM, None),
        ] {
            assert_eq!(
                name_to_monster_plus(input, None),
                (species, remainder),
                "{input}"
            );
        }
    }

    /// C's name_to_monplus() in mondata.c sets the gender of the name that
    /// matched, but a neutral name leaves a gender the caller chose.
    #[test]
    fn names_give_their_gender() {
        for (input, given, species, gender) in [
            ("high priestess", -1, PM_HIGH_CLERIC, FEMALE),
            ("elf lord's", -1, PM_ELF_NOBLE, MALE),
            ("priestess", -1, PM_ALIGNED_CLERIC, FEMALE),
            ("cavewoman", -1, PM_CAVE_DWELLER, FEMALE),
            ("cave dweller", -1, PM_CAVE_DWELLER, NEUTRAL),
            ("cave dweller", MALE, PM_CAVE_DWELLER, MALE),
            ("Stripling", -1, PM_VALKYRIE, -1),
        ] {
            let mut g = given;
            assert_eq!(name_to_monster(input, Some(&mut g)), species, "{input}");
            assert_eq!(g, gender, "{input}");
        }
    }
}

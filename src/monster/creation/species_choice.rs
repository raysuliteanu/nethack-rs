// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from makemon.c and questpgr.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright 1991, M. Stephenson
// NetHack may be freely redistributed.  See license for details.

//! Choosing monster types for the level: difficulty, frequency,
//! alignment and temperature (`rndmonst()`, `mkclass()`).
//! C: makemon.c
//! C: questpgr.c

use super::{AM_CHAOTIC, AM_LAWFUL, AM_NEUTRAL};
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::Level;
use crate::game::Hero;
use crate::game::{A_NEUTRAL, A_NONE, Catalog, Game};
use nethack_data::support::util::sign_of;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::MonsterType;
use nethack_data::tables::Species;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::ids::*;
use std::fmt::Write as _;
use std::sync::Arc;

/// How strongly a dungeon's alignment favors monsters.
/// C: ALIGNWEIGHT
const ALIGNWEIGHT: i32 = 4;
/// The number of monster classes.
/// C: MAXMCLASSES
const MAXMCLASSES: usize = nethack_data::tables::ids::MAXMCLASSES as usize;

/// C macro: monst.h:monmax_difficulty()
fn max_monster_difficulty(level_difficulty: i32, hero_level: i32) -> i32 {
    (level_difficulty + hero_level) / 2
}

/// C macro: monst.h:monmin_difficulty()
fn min_monster_difficulty(level_difficulty: i32) -> i32 {
    level_difficulty / 6
}

/// The monsters before `SPECIAL_PM` sorted by class and then difficulty,
/// and each class's highest frequency. C computes them when they are first
/// needed and keeps them, though an erinys gets harder with the hero's
/// abuse.
/// C: init_mongen_order()
#[derive(Debug)]
pub(crate) struct MonsterGenerationOrder {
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
        let mut max_frequencies = [0i8; MAXMCLASSES];
        for m in &monsters[..NUMMONS as usize] {
            let frequency = m.generation_flags.frequency() as i8;
            let class = m.symbol as usize;
            if frequency > max_frequencies[class] {
                max_frequencies[class] = frequency;
            }
        }
        let key = |i: &i32| {
            let m = &monsters[*i as usize];
            i32::from(m.difficulty) | (i32::from(m.symbol) << 8)
        };
        nethack_data::support::c_qsort::c_qsort(
            &mut order[..SPECIAL_PM.index()],
            C_INT_SIZE,
            |a, b| key(a) - key(b),
        );
        MonsterGenerationOrder {
            order,
            class_max_frequency: max_frequencies,
        }
    }
}

/// The order that monsters are made in, as C code for developers.
/// C: makemon.c:dump_mongen()
pub(crate) fn monster_order_text(monsters: &[MonsterType]) -> String {
    let order = MonsterGenerationOrder::new(monsters);
    let mut text = String::from("int mongen_order[] = {\n");
    let mut previous = None;
    let names = &nethack_data::tables::ENUM_NAMES[0].entries;
    for sequence in 0..SPECIAL_PM.index() {
        let index = order.order[sequence] as usize;
        let monster = &monsters[index];
        let symbol =
            nethack_data::tables::DEF_MONSYMS[monster.symbol as usize].symbol as u8 as char;
        if previous.is_some_and(|previous| previous != symbol) {
            text.push('\n');
        }
        previous = Some(symbol);
        let comma = if sequence == SPECIAL_PM.index() - 1 {
            ""
        } else {
            ","
        };
        let name = format!("{}{comma}", names[index].0);
        let special = match monster.generation_flags & (G_NOGEN | G_UNIQ) {
            flags if flags == G_NOGEN | G_UNIQ => "(G_NOGEN | G_UNIQ)",
            G_NOGEN => "(G_NOGEN)",
            G_UNIQ => "(G_UNIQ)",
            _ => "",
        };
        let moved = if sequence == index { ' ' } else { '.' };
        let _ = writeln!(
            text,
            "    {name:<27} /* {moved} seq={sequence:3}, idx={index:3}, sym='{symbol}', diff={:2}, freq={:2}[{}] {special} */",
            monster.difficulty,
            monster.generation_flags.frequency(),
            order.class_max_frequency[monster.symbol as usize],
        );
    }
    text + "};\n\n"
}

impl Game {
    /// Whether monster type `species` is too rare for random generation here.
    /// C: makemon.c:uncommon()
    fn uncommon(&self, species: usize) -> bool {
        let m = &self.catalog.monster_types[species];
        if m.generation_flags.intersects(G_NOGEN | G_UNIQ) {
            return true;
        }
        if self.catalog.monster_vitals[species]
            .flags
            .intersects(G_GONE)
        {
            return true;
        }
        if self.hero.is_in_gehennom(&self.topology) {
            m.alignment > A_NEUTRAL
        } else {
            m.generation_flags.intersects(G_HELL)
        }
    }

    /// How much the level's alignment favors monster type `monster_type` (0-5).
    /// C caches the special-level lookup by turn and level in statics,
    /// which the port keeps in `align_shift_cache`.
    /// C: makemon.c:align_shift()
    fn align_shift(&mut self, monster_type: &MonsterType) -> i32 {
        let hero_level = self.hero.level;
        let level_address = match self.dungeon_state.align_shift_cache {
            Some((moves, level, level_address))
                if moves == self.clock.moves && level == hero_level =>
            {
                level_address
            }
            _ => {
                let level_address = self
                    .topology
                    .is_special(hero_level)
                    .map(|level| level.address);
                self.dungeon_state.align_shift_cache =
                    Some((self.clock.moves, hero_level, level_address));
                level_address
            }
        };
        let align = match level_address {
            Some(level_address) => self.topology.generation_alignment(level_address),
            None => self.topology.dungeon_flags_align(hero_level),
        };
        let alignment = i32::from(monster_type.alignment);
        match align {
            AM_LAWFUL => (alignment + 20) / (2 * ALIGNWEIGHT),
            AM_NEUTRAL => (20 - alignment.abs()) / ALIGNWEIGHT,
            AM_CHAOTIC => (-(alignment - 20)) / (2 * ALIGNWEIGHT),
            _ => 0,
        }
    }

    /// C: makemon.c:rndmonst()
    pub(crate) fn random_species(&mut self) -> Option<Species> {
        self.random_species_adjusted(0, 0)
    }

    /// A random monster type suitable for the hero's level, with the
    /// difficulty range shifted by `min_adjustment` and `max_adjustment`, or `None` if no
    /// common type fits.
    /// C: makemon.c:rndmonst_adj()
    pub(crate) fn random_species_adjusted(
        &mut self,
        min_adjustment: i32,
        max_adjustment: i32,
    ) -> Option<Species> {
        let hero_level = self.hero.level;
        if hero_level.dungeon == self.topology.special_dungeons.quest
            && self.rng.below(7) != 0
            && let Some(monster_type) = self.quest_monster_type()
        {
            return Some(monster_type);
        }
        let level_difficulty = self.hero.level_difficulty(&self.topology);
        let min_level = min_monster_difficulty(level_difficulty) + min_adjustment;
        let max_level =
            max_monster_difficulty(level_difficulty, self.hero.experience_level) + max_adjustment;
        let upper = self.topology.is_named(hero_level, "rogue");
        let elemental_level =
            self.topology.in_endgame(hero_level) && !self.topology.is_named(hero_level, "astral");
        let in_hell = self.hero.is_in_gehennom(&self.topology);

        let mut total_weight = 0;
        let mut selected = None;
        for species in LOW_PM.index()..SPECIAL_PM.index() {
            let monster_type = self.catalog.monster_types[species];
            if monster_type.too_weak(min_level) || monster_type.too_strong(max_level) {
                continue;
            }
            let monster_symbol =
                nethack_data::tables::DEF_MONSYMS[monster_type.symbol as usize].symbol as u8;
            if upper && !monster_symbol.is_ascii_uppercase() {
                continue;
            }
            if elemental_level && self.hero.wrong_element_type(&self.topology, &monster_type) {
                continue;
            }
            if self.uncommon(species) {
                continue;
            }
            if in_hell && monster_type.generation_flags.intersects(G_NOHELL) {
                continue;
            }
            let mut weight = i32::from(monster_type.generation_flags.frequency())
                + self.align_shift(&monster_type);
            weight += self.level.temperature_shift(&monster_type);
            if !(0..=127).contains(&weight) {
                // C reports this with impossible().
                weight = 0;
            }
            if weight > 0 {
                total_weight += weight;
                if self.rng.below(total_weight) < weight {
                    selected = Some(species);
                }
            }
        }
        match selected {
            Some(species) if !self.uncommon(species) => Some(Species(species as i16)),
            _ => None,
        }
    }

    /// A monster type of class `class` for the level; see
    /// [`Game::random_aligned_species_of_class`].
    /// C: makemon.c:mkclass()
    pub(crate) fn random_species_of_class(
        &mut self,
        class: i8,
        class_flags: GenerationFlags,
    ) -> Option<Species> {
        self.random_aligned_species_of_class(class, class_flags, A_NONE)
    }

    /// A random monster type of class `class` (of alignment `attack_type` unless
    /// `A_NONE`), favoring weaker ones; `class_flags` holds `mons[].geno` bits to
    /// allow anyway, and `G_IGNORE` to allow genocided types.
    ///
    /// C reports a bad class or an empty one with impossible().
    /// C: makemon.c:mkclass_aligned()
    pub(in crate::monster) fn random_aligned_species_of_class(
        &mut self,
        class: i8,
        class_flags: GenerationFlags,
        attack_type: i8,
    ) -> Option<Species> {
        let max_level = self.hero.level_difficulty(&self.topology) >> 1;
        let gehennom = self.hero.is_in_gehennom(&self.topology);
        if class < 1 || class as usize >= MAXMCLASSES {
            return None;
        }
        let generation_order = Arc::clone(
            self.catalog
                .monster_generation_order
                .get_or_insert_with(|| {
                    Arc::new(MonsterGenerationOrder::new(&self.catalog.monster_types))
                }),
        );
        let species_at = |i: usize| generation_order.order[i] as usize;
        let zero_frequency_for_entire_class =
            generation_order.class_max_frequency[class as usize] == 0;
        let special = SPECIAL_PM.index();
        let mut first = LOW_PM.index();
        while first < special && self.catalog.monster_types[species_at(first)].symbol != class {
            first += 1;
        }
        if first == special {
            return None;
        }
        let mut excluded_vitals = G_GONE;
        let mut class_flags = class_flags;
        if class_flags.intersects(G_IGNORE) {
            excluded_vitals = SpeciesStatus::empty();
            class_flags &= !G_IGNORE;
        }

        let mut class_counts = vec![0i32; special + 1];
        let mut count = 0;
        let mut last = first;
        while last < special && self.catalog.monster_types[species_at(last)].symbol == class {
            let m = species_at(last);
            if attack_type != A_NONE
                && sign_of(i32::from(self.catalog.monster_types[m].alignment))
                    != sign_of(i32::from(attack_type))
            {
                last += 1;
                continue;
            }
            let mut excluded_generation = G_NOGEN | G_UNIQ;
            if self.rng.below(9) != 0 || class == S_LICH {
                excluded_generation |= if gehennom { G_NOHELL } else { G_HELL };
            }
            excluded_generation &= !class_flags;
            if self
                .catalog
                .can_generate(m, excluded_vitals, excluded_generation)
            {
                if count != 0
                    && self.catalog.monster_types[m].too_strong(max_level)
                    && self.catalog.monster_types[m].difficulty
                        > self.catalog.monster_types[species_at(last - 1)].difficulty
                    && self.rng.below(2) != 0
                {
                    break;
                }
                let mut k = i32::from(self.catalog.monster_types[m].generation_flags.frequency());
                if k == 0 && zero_frequency_for_entire_class {
                    k = 1;
                }
                if k > 0 {
                    let monster_type = self.catalog.monster_types[m];
                    class_counts[m] = k + 1
                        - i32::from(
                            self.adjusted_level(&monster_type) > self.hero.experience_level * 2,
                        );
                    count += class_counts[m];
                }
            }
            last += 1;
        }
        if count == 0 {
            return None;
        }
        let mut count = self.rng.roll(count);
        while first < last {
            count -= class_counts[species_at(first)];
            if count <= 0 {
                break;
            }
            first += 1;
        }
        (class_counts[species_at(first)] != 0).then_some(Species(species_at(first) as i16))
    }

    /// Monster type `monster_type`'s level, adjusted for the level's difficulty and
    /// the hero's experience level.
    /// C: makemon.c:adj_lev()
    pub(crate) fn adjusted_level(&self, monster_type: &MonsterType) -> i32 {
        let monster_level = i32::from(monster_type.level);
        if monster_type.index == i32::from(PM_WIZARD_OF_YENDOR.0) {
            let died = i32::from(self.catalog.monster_vitals[PM_WIZARD_OF_YENDOR.index()].died);
            return (monster_level + died).min(49);
        }
        if monster_level > 49 {
            return 50;
        }
        let mut tmp = monster_level;
        let second_adjustment = self.hero.level_difficulty(&self.topology) - monster_level;
        if second_adjustment < 0 {
            tmp -= 1;
        } else {
            tmp += second_adjustment / 5;
        }
        let second_adjustment = self.hero.experience_level - monster_level;
        if second_adjustment > 0 {
            tmp += second_adjustment / 4;
        }
        let limit = ((3 * monster_level) / 2).min(49);
        if tmp > limit { limit } else { tmp.max(0) }
    }

    /// A random quest enemy type for the hero's role.
    /// C: questpgr.c:qt_montype()
    fn quest_monster_type(&mut self) -> Option<Species> {
        let (count, symbol) = if self.rng.below(5) != 0 {
            (
                self.hero_extras.role.enemy1_species,
                self.hero_extras.role.enemy1_class,
            )
        } else {
            (
                self.hero_extras.role.enemy2_species,
                self.hero_extras.role.enemy2_class,
            )
        };
        if let Some(count) = count
            && self.rng.below(5) != 0
            && !self.catalog.monster_vitals[count.index()]
                .flags
                .intersects(G_GENOD)
        {
            return Some(count);
        }
        self.random_species_of_class(symbol, GenerationFlags::empty())
    }
}

impl Hero {
    /// Whether the hero is in Gehennom.
    /// C macro: dungeon.h:Inhell
    pub(crate) fn is_in_gehennom(&self, topology: &DungeonTopology) -> bool {
        topology.in_hell(self.level)
    }

    /// Whether monster type `monster_type` is the elemental native to the hero's
    /// elemental plane.
    /// C: makemon.c:is_home_elemental()
    pub(crate) fn is_home_elemental(
        &self,
        topology: &DungeonTopology,
        monster_type: &MonsterType,
    ) -> bool {
        if monster_type.symbol != S_ELEMENTAL {
            return false;
        }
        let hero_level = self.level;
        let plane = match monster_type.species_index_of() {
            PM_AIR_ELEMENTAL => "air",
            PM_FIRE_ELEMENTAL => "fire",
            PM_EARTH_ELEMENTAL => "earth",
            PM_WATER_ELEMENTAL => "water",
            _ => return false,
        };
        topology.is_named(hero_level, plane)
    }

    /// Whether monster type `monster_type` cannot live on the hero's elemental
    /// plane.
    /// C: makemon.c:wrong_elem_type()
    fn wrong_element_type(&self, topology: &DungeonTopology, monster_type: &MonsterType) -> bool {
        let hero_level = self.level;
        if monster_type.symbol == S_ELEMENTAL {
            !self.is_home_elemental(topology, monster_type)
        } else if topology.is_named(hero_level, "earth") {
            false
        } else if topology.is_named(hero_level, "water") {
            !monster_type.is_swimmer()
        } else if topology.is_named(hero_level, "fire") {
            !monster_type.species_resistance(MR_FIRE)
        } else if topology.is_named(hero_level, "air") {
            !(monster_type.is_flyer() && monster_type.symbol != S_TRAPPER)
                && !monster_type.is_floater()
                && !monster_type.amorphous()
                && !monster_type.noncorporeal()
                && !monster_type.is_whirly()
        } else {
            false
        }
    }
}

impl Level {
    /// 3 if monster type `monster_type` resists the level's heat or cold, else 0.
    /// C: makemon.c:temperature_shift()
    fn temperature_shift(&self, monster_type: &MonsterType) -> i32 {
        let temperature = self.temperature;
        if temperature != 0
            && monster_type.species_resistance(if temperature > 0 { MR_FIRE } else { MR_COLD })
        {
            3
        } else {
            0
        }
    }
}

impl Catalog {
    /// Whether `random_species_of_class()` may pick monster type `species`.
    /// C: makemon.c:mk_gen_ok()
    pub(crate) fn can_generate(
        &self,
        species: usize,
        vitals_mask: SpeciesStatus,
        generation_mask: GenerationFlags,
    ) -> bool {
        let monster_type = &self.monster_types[species];
        !self.monster_vitals[species].flags.intersects(vitals_mask)
            && !monster_type.generation_flags.intersects(generation_mask)
            && !monster_type.is_placeholder()
            && monster_type.index != i32::from(PM_MAIL_DAEMON.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's mk_gen_ok() in makemon.c: refused for a status or generation
    /// flag in the masks, for the four placeholder types, and for the mail
    /// daemon.
    #[test]
    fn some_types_are_never_chosen_at_random() {
        let mut catalog = Catalog::default();
        let none = (SpeciesStatus::empty(), GenerationFlags::empty());
        let ok = |catalog: &Catalog, species: Species, (vitals, generation)| {
            catalog.can_generate(species.index(), vitals, generation)
        };
        assert!(ok(&catalog, PM_NEWT, none));
        assert!(ok(&catalog, PM_HIGH_CLERIC, none));
        assert!(!ok(
            &catalog,
            PM_HIGH_CLERIC,
            (SpeciesStatus::empty(), G_NOGEN)
        ));
        assert!(!ok(&catalog, PM_MEDUSA, (SpeciesStatus::empty(), G_UNIQ)));
        assert!(ok(
            &catalog,
            PM_NEWT,
            (SpeciesStatus::empty(), G_NOGEN | G_UNIQ)
        ));
        for placeholder in [PM_ORC, PM_GIANT, PM_ELF, PM_HUMAN] {
            assert!(!ok(&catalog, placeholder, none), "{placeholder:?}");
        }
        assert!(!ok(&catalog, PM_MAIL_DAEMON, none));

        catalog.monster_vitals[PM_NEWT.index()].flags = G_GENOD;
        assert!(!ok(&catalog, PM_NEWT, (G_GONE, GenerationFlags::empty())));
        assert!(ok(&catalog, PM_NEWT, none));
    }
}

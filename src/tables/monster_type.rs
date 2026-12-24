// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from mondata.c and dungeon.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The monster-type predicates and accessors: the macros of `mondata.h`
//! and `monst.h` and the functions of `mondata.c` that only read a monster
//! type (C `struct permonst`).
//!
//! C compares monster types by pointer (`ptr == &mons[PM_X]`); the port
//! compares their `index` (C `pmidx`), which is the same test because each
//! type has one entry. Macros carry a `C macro:` marker, which
//! `just port-coverage` does not count.
//!
//! C: mondata.c

use crate::tables::Species;
use crate::tables::ids::*;
use crate::tables::{Attack, MonsterType};
use crate::tables::{AttackKind, DamageType, MonsterFlags1, MonsterFlags2};

/// An attack that reaches beyond melee range.
/// C macro: monattk.h:DISTANCE_ATTK_TYPE()
fn distance_attack_type(attack_type: AttackKind) -> bool {
    attack_type == AT_SPIT
        || attack_type == AT_BREA
        || attack_type == AT_MAGC
        || attack_type == AT_GAZE
}

/// Indices into a monster type's names.
/// C: enum mgender
pub(crate) const MALE: i32 = 0;
pub(crate) const FEMALE: i32 = 1;
pub(crate) const NEUTRAL: i32 = 2;
pub(crate) const NUM_MGENDERS: i32 = 3;

/// The verbs for how a monster type moves: normal and capitalized, then
/// staggering and capitalized (C's `locoverbs` tables).
const LEVITATE: [&str; 4] = ["float", "Float", "wobble", "Wobble"];
const FLYS: [&str; 4] = ["fly", "Fly", "flutter", "Flutter"];
const FLYL: [&str; 4] = ["fly", "Fly", "stagger", "Stagger"];
const SLITHER: [&str; 4] = ["slither", "Slither", "falter", "Falter"];
const OOZE: [&str; 4] = ["ooze", "Ooze", "tremble", "Tremble"];
const IMMOBILE: [&str; 4] = ["wiggle", "Wiggle", "pulsate", "Pulsate"];
const CRAWL: [&str; 4] = ["crawl", "Crawl", "falter", "Falter"];

impl MonsterType {
    pub(crate) fn is(&self, species: Species) -> bool {
        self.index == i32::from(species.0)
    }

    fn has_flag1(&self, mask: MonsterFlags1) -> bool {
        self.flags1.intersects(mask)
    }

    fn has_flag2(&self, mask: MonsterFlags2) -> bool {
        self.flags2.intersects(mask)
    }

    /// C macro: mondata.h:monsndx()
    pub(crate) fn species_index_of(&self) -> Species {
        Species(self.index as i16)
    }
    /// C macro: mondata.h:verysmall()
    pub fn is_very_small(&self) -> bool {
        self.size < MZ_SMALL
    }
    /// C macro: mondata.h:bigmonst()
    pub fn is_big(&self) -> bool {
        self.size >= MZ_LARGE
    }
    /// C macro: mondata.h:pm_resistance()
    pub(crate) fn species_resistance(&self, resistance: u8) -> bool {
        self.resists & resistance != 0
    }
    /// C macro: mondata.h:immune_poisongas()
    pub fn immune_poison_gas(&self) -> bool {
        self.is(PM_HEZROU) || self.is(PM_VROCK)
    }
    /// C macro: mondata.h:is_flyer()
    pub fn is_flyer(&self) -> bool {
        self.has_flag1(M1_FLY)
    }
    /// C macro: mondata.h:is_floater()
    pub fn is_floater(&self) -> bool {
        self.symbol == S_EYE || self.symbol == S_LIGHT
    }
    /// C macro: mondata.h:is_clinger()
    pub fn is_clinger(&self) -> bool {
        self.has_flag1(M1_CLING)
    }
    /// Whether the type stays on the ground, given whether the hero's level
    /// has a ceiling.
    /// C macro: mondata.h:grounded()
    /// C: dungeon.c:has_ceiling()
    pub(crate) fn grounded(&self, has_ceiling: bool) -> bool {
        !self.is_flyer() && !self.is_floater() && (!self.is_clinger() || !has_ceiling)
    }
    /// C macro: mondata.h:is_swimmer()
    pub fn is_swimmer(&self) -> bool {
        self.has_flag1(M1_SWIM)
    }
    /// C macro: mondata.h:breathless()
    pub fn breathless(&self) -> bool {
        self.has_flag1(M1_BREATHLESS)
    }
    /// C macro: mondata.h:amphibious()
    pub fn amphibious(&self) -> bool {
        self.has_flag1(M1_AMPHIBIOUS)
    }
    /// C macro: mondata.h:cant_drown()
    pub fn cant_drown(&self) -> bool {
        self.is_swimmer() || self.amphibious() || self.breathless()
    }
    /// C macro: mondata.h:passes_walls()
    pub fn passes_walls(&self) -> bool {
        self.has_flag1(M1_WALLWALK)
    }
    /// C macro: mondata.h:amorphous()
    pub fn amorphous(&self) -> bool {
        self.has_flag1(M1_AMORPHOUS)
    }
    /// C macro: mondata.h:noncorporeal()
    pub fn noncorporeal(&self) -> bool {
        self.symbol == S_GHOST
    }
    /// C macro: mondata.h:tunnels()
    pub fn tunnels(&self) -> bool {
        self.has_flag1(M1_TUNNEL)
    }
    /// C macro: mondata.h:needspick()
    pub fn needs_pick(&self) -> bool {
        self.has_flag1(M1_NEEDPICK)
    }
    /// C macro: mondata.h:hides_under()
    pub fn hides_under(&self) -> bool {
        self.has_flag1(M1_CONCEAL)
    }
    /// C macro: mondata.h:is_hider()
    pub fn is_hider(&self) -> bool {
        self.has_flag1(M1_HIDE)
    }
    /// C macro: mondata.h:ceiling_hider()
    pub fn ceiling_hider(&self) -> bool {
        self.is_hider() && ((self.is_clinger() && self.symbol != S_MIMIC) || self.is_flyer())
    }
    /// C macro: mondata.h:haseyes()
    pub fn has_eyes(&self) -> bool {
        !self.flags1.intersects(M1_NOEYES)
    }
    /// C macro: mondata.h:eyecount()
    pub fn eye_count(&self) -> i32 {
        if !self.has_eyes() {
            0
        } else if self.is(PM_CYCLOPS) || self.is(PM_FLOATING_EYE) {
            1
        } else {
            2
        }
    }
    /// C macro: mondata.h:nohands()
    pub fn has_no_hands(&self) -> bool {
        self.has_flag1(M1_NOHANDS)
    }
    /// C macro: mondata.h:nolimbs()
    pub fn has_no_limbs(&self) -> bool {
        self.flags1.contains(M1_NOLIMBS)
    }
    /// C macro: mondata.h:notake()
    pub fn cant_pick_up(&self) -> bool {
        self.has_flag1(M1_NOTAKE)
    }
    /// C macro: mondata.h:has_head()
    pub fn has_head(&self) -> bool {
        !self.flags1.intersects(M1_NOHEAD)
    }
    /// C macro: mondata.h:has_horns()
    pub fn has_horns(&self) -> bool {
        self.horn_count() > 0
    }
    /// C macro: mondata.h:is_whirly()
    pub fn is_whirly(&self) -> bool {
        self.symbol == S_VORTEX || self.is(PM_AIR_ELEMENTAL)
    }
    /// C macro: mondata.h:flaming()
    pub fn flaming(&self) -> bool {
        self.is(PM_FIRE_VORTEX)
            || self.is(PM_FLAMING_SPHERE)
            || self.is(PM_FIRE_ELEMENTAL)
            || self.is(PM_SALAMANDER)
    }
    /// C macro: mondata.h:is_silent()
    pub fn is_silent(&self) -> bool {
        self.sound == MS_SILENT
    }
    /// C macro: mondata.h:unsolid()
    pub fn unsolid(&self) -> bool {
        self.has_flag1(M1_UNSOLID)
    }
    /// C macro: mondata.h:mindless()
    pub fn mindless(&self) -> bool {
        self.has_flag1(M1_MINDLESS)
    }
    /// C macro: mondata.h:humanoid()
    pub fn humanoid(&self) -> bool {
        self.has_flag1(M1_HUMANOID)
    }
    /// C macro: mondata.h:is_animal()
    pub fn is_animal(&self) -> bool {
        self.has_flag1(M1_ANIMAL)
    }
    /// C macro: mondata.h:slithy()
    pub fn slithy(&self) -> bool {
        self.has_flag1(M1_SLITHY)
    }
    /// C macro: mondata.h:is_wooden()
    pub fn is_wooden(&self) -> bool {
        self.is(PM_WOOD_GOLEM)
    }
    /// C macro: mondata.h:thick_skinned()
    pub fn thick_skinned(&self) -> bool {
        self.has_flag1(M1_THICK_HIDE)
    }
    /// C macro: mondata.h:hug_throttles()
    pub fn hug_throttles(&self) -> bool {
        self.is(PM_ROPE_GOLEM)
    }
    /// C macro: mondata.h:digests()
    pub fn digests(&self) -> bool {
        self.damage_type_from_attack(AD_DGST, Some(AT_ENGL))
            .is_some()
    }
    /// C macro: mondata.h:enfolds()
    pub fn enfolds(&self) -> bool {
        self.damage_type_from_attack(AD_WRAP, Some(AT_ENGL))
            .is_some()
    }
    /// C macro: mondata.h:slimeproof()
    pub fn slimeproof(&self) -> bool {
        self.is(PM_GREEN_SLIME) || self.flaming() || self.noncorporeal()
    }
    /// C macro: mondata.h:lays_eggs()
    pub fn lays_eggs(&self) -> bool {
        self.has_flag1(M1_OVIPAROUS)
    }
    /// C macro: mondata.h:eggs_in_water()
    pub fn eggs_in_water(&self) -> bool {
        self.lays_eggs() && self.symbol == S_EEL && self.is_swimmer()
    }
    /// C macro: mondata.h:regenerates()
    pub fn regenerates(&self) -> bool {
        self.has_flag1(M1_REGEN)
    }
    /// C macro: mondata.h:perceives()
    pub fn perceives(&self) -> bool {
        self.has_flag1(M1_SEE_INVIS)
    }
    /// C macro: mondata.h:can_teleport()
    pub fn can_teleport(&self) -> bool {
        self.has_flag1(M1_TPORT)
    }
    /// C macro: mondata.h:control_teleport()
    pub fn control_teleport(&self) -> bool {
        self.has_flag1(M1_TPORT_CNTRL)
    }
    /// C macro: mondata.h:telepathic()
    pub fn telepathic(&self) -> bool {
        self.is(PM_FLOATING_EYE) || self.is(PM_MIND_FLAYER) || self.is(PM_MASTER_MIND_FLAYER)
    }
    /// C macro: mondata.h:is_armed()
    pub fn is_armed(&self) -> bool {
        self.has_attack_type(AT_WEAP)
    }
    /// C macro: mondata.h:acidic()
    pub fn acidic(&self) -> bool {
        self.has_flag1(M1_ACID)
    }
    /// C macro: mondata.h:poisonous()
    pub fn poisonous(&self) -> bool {
        self.has_flag1(M1_POIS)
    }
    /// C macro: mondata.h:carnivorous()
    pub fn carnivorous(&self) -> bool {
        self.has_flag1(M1_CARNIVORE)
    }
    /// C macro: mondata.h:herbivorous()
    pub fn herbivorous(&self) -> bool {
        self.has_flag1(M1_HERBIVORE)
    }
    /// C macro: mondata.h:metallivorous()
    pub fn metallivorous(&self) -> bool {
        self.has_flag1(M1_METALLIVORE)
    }
    /// C macro: mondata.h:polyok()
    pub fn can_polymorph_into(&self) -> bool {
        !self.flags2.intersects(M2_NOPOLY)
    }
    /// C macro: mondata.h:is_shapeshifter()
    pub fn is_shapeshifter(&self) -> bool {
        self.has_flag2(M2_SHAPESHIFTER)
    }
    /// C macro: mondata.h:is_undead()
    pub fn is_undead(&self) -> bool {
        self.has_flag2(M2_UNDEAD)
    }
    /// C macro: mondata.h:is_were()
    pub fn is_were(&self) -> bool {
        self.has_flag2(M2_WERE)
    }
    /// C macro: mondata.h:is_elf()
    pub fn is_elf(&self) -> bool {
        self.has_flag2(M2_ELF)
    }
    /// C macro: mondata.h:is_dwarf()
    pub fn is_dwarf(&self) -> bool {
        self.has_flag2(M2_DWARF)
    }
    /// C macro: mondata.h:is_gnome()
    pub fn is_gnome(&self) -> bool {
        self.has_flag2(M2_GNOME)
    }
    /// C macro: mondata.h:is_orc()
    pub fn is_orc(&self) -> bool {
        self.has_flag2(M2_ORC)
    }
    /// C macro: mondata.h:is_human()
    pub fn is_human(&self) -> bool {
        self.has_flag2(M2_HUMAN)
    }
    /// Whether the type is of the hero's race, given its `self_mask`.
    /// C macro: mondata.h:your_race()
    pub(crate) fn your_race(&self, race_self_mask: i16) -> bool {
        self.flags2.bits() & race_mask(race_self_mask) != 0
    }
    /// C macro: mondata.h:is_bat()
    pub fn is_bat(&self) -> bool {
        self.is(PM_BAT) || self.is(PM_GIANT_BAT) || self.is(PM_VAMPIRE_BAT)
    }
    /// C macro: mondata.h:is_bird()
    pub fn is_bird(&self) -> bool {
        self.symbol == S_BAT && !self.is_bat()
    }
    /// C macro: mondata.h:is_giant()
    pub fn is_giant(&self) -> bool {
        self.has_flag2(M2_GIANT)
    }
    /// C macro: mondata.h:is_golem()
    pub fn is_golem(&self) -> bool {
        self.symbol == S_GOLEM
    }
    /// C macro: mondata.h:is_domestic()
    pub fn is_domestic(&self) -> bool {
        self.has_flag2(M2_DOMESTIC)
    }
    /// C macro: mondata.h:is_demon()
    pub fn is_demon(&self) -> bool {
        self.has_flag2(M2_DEMON)
    }
    /// C macro: mondata.h:is_mercenary()
    pub fn is_mercenary(&self) -> bool {
        self.has_flag2(M2_MERC)
    }
    /// C macro: mondata.h:is_male()
    pub fn is_male(&self) -> bool {
        self.has_flag2(M2_MALE)
    }
    /// C macro: mondata.h:is_female()
    pub fn is_female(&self) -> bool {
        self.has_flag2(M2_FEMALE)
    }
    /// C macro: mondata.h:is_neuter()
    pub fn is_neuter(&self) -> bool {
        self.has_flag2(M2_NEUTER)
    }
    /// C macro: mondata.h:is_wanderer()
    pub fn is_wanderer(&self) -> bool {
        self.has_flag2(M2_WANDER)
    }
    /// C macro: mondata.h:always_hostile()
    pub fn always_hostile(&self) -> bool {
        self.has_flag2(M2_HOSTILE)
    }
    /// C macro: mondata.h:always_peaceful()
    pub fn always_peaceful(&self) -> bool {
        self.has_flag2(M2_PEACEFUL)
    }
    /// Whether the hero's race (with `hate_mask`) hates this type.
    /// C macro: mondata.h:race_hostile()
    pub(crate) fn race_hostile(&self, race_hate_mask: i16) -> bool {
        self.flags2.bits() & race_mask(race_hate_mask) != 0
    }
    /// Whether the hero's race (with `love_mask`) likes this type.
    /// C macro: mondata.h:race_peaceful()
    pub(crate) fn race_peaceful(&self, race_love_mask: i16) -> bool {
        self.flags2.bits() & race_mask(race_love_mask) != 0
    }
    /// C macro: mondata.h:extra_nasty()
    pub fn extra_nasty(&self) -> bool {
        self.has_flag2(M2_NASTY)
    }
    /// C macro: mondata.h:strongmonst()
    pub fn is_strong(&self) -> bool {
        self.has_flag2(M2_STRONG)
    }
    /// C macro: mondata.h:can_breathe()
    pub fn can_breathe(&self) -> bool {
        self.has_attack_type(AT_BREA)
    }
    /// C macro: mondata.h:cantwield()
    pub fn cant_wield(&self) -> bool {
        self.has_no_hands() || self.is_very_small()
    }
    /// C macro: mondata.h:could_twoweap()
    pub fn could_two_weapon(&self) -> bool {
        self.attacks[..3]
            .iter()
            .filter(|a| a.kind == AT_WEAP)
            .count()
            > 1
    }
    /// C macro: mondata.h:cantweararm()
    pub fn cant_wear_armor(&self) -> bool {
        self.breaks_armor() || self.slips_out_of_armor()
    }
    /// C macro: mondata.h:throws_rocks()
    pub fn throws_rocks(&self) -> bool {
        self.has_flag2(M2_ROCKTHROW)
    }
    /// C macro: mondata.h:type_is_pname()
    pub fn type_is_proper_name(&self) -> bool {
        self.has_flag2(M2_PNAME)
    }
    /// C macro: mondata.h:is_lord()
    pub fn is_lord(&self) -> bool {
        self.has_flag2(M2_LORD)
    }
    /// C macro: mondata.h:is_prince()
    pub fn is_prince(&self) -> bool {
        self.has_flag2(M2_PRINCE)
    }
    /// C macro: mondata.h:is_ndemon()
    pub fn is_ordinary_demon(&self) -> bool {
        self.is_demon() && !self.flags2.intersects(M2_LORD | M2_PRINCE)
    }
    /// C macro: mondata.h:is_dlord()
    pub fn is_demon_lord(&self) -> bool {
        self.is_demon() && self.is_lord()
    }
    /// C macro: mondata.h:is_dprince()
    pub fn is_demon_prince(&self) -> bool {
        self.is_demon() && self.is_prince()
    }
    /// C macro: mondata.h:is_minion()
    pub fn is_minion(&self) -> bool {
        self.has_flag2(M2_MINION)
    }
    /// C macro: mondata.h:likes_gold()
    pub fn likes_gold(&self) -> bool {
        self.has_flag2(M2_GREEDY)
    }
    /// C macro: mondata.h:likes_gems()
    pub fn likes_gems(&self) -> bool {
        self.has_flag2(M2_JEWELS)
    }
    /// C macro: mondata.h:likes_objs()
    pub fn likes_objects(&self) -> bool {
        self.has_flag2(M2_COLLECT) || self.is_armed()
    }
    /// C macro: mondata.h:likes_magic()
    pub fn likes_magic(&self) -> bool {
        self.has_flag2(M2_MAGIC)
    }
    /// Whether a mummy wrapping fits: it adapts to small and very big sizes.
    /// C macro: obj.h:WrappingAllowed()
    pub(crate) fn wrapping_allowed(&self) -> bool {
        self.humanoid()
            && (MZ_SMALL..=MZ_HUGE).contains(&self.size)
            && !self.noncorporeal()
            && self.symbol != S_CENTAUR
            && !matches!(Species(self.index as i16), PM_WINGED_GARGOYLE | PM_MARILITH)
    }

    /// C macro: mondata.h:webmaker()
    pub fn webmaker(&self) -> bool {
        self.is(PM_CAVE_SPIDER) || self.is(PM_GIANT_SPIDER)
    }
    /// C macro: mondata.h:is_unicorn()
    pub fn is_unicorn(&self) -> bool {
        self.symbol == S_UNICORN && self.likes_gems()
    }
    /// C macro: mondata.h:is_longworm()
    pub fn is_long_worm(&self) -> bool {
        self.is(PM_BABY_LONG_WORM) || self.is(PM_LONG_WORM) || self.is(PM_LONG_WORM_TAIL)
    }
    /// C macro: mondata.h:is_covetous()
    pub fn is_covetous(&self) -> bool {
        self.flags3.intersects(M3_COVETOUS)
    }
    /// C macro: mondata.h:infravision()
    pub fn infravision(&self) -> bool {
        self.flags3.intersects(M3_INFRAVISION)
    }
    /// C macro: mondata.h:infravisible()
    pub fn infravisible(&self) -> bool {
        self.flags3.intersects(M3_INFRAVISIBLE)
    }
    /// C macro: mondata.h:is_displacer()
    pub fn is_displacer(&self) -> bool {
        self.flags3.intersects(M3_DISPLACES)
    }
    /// C macro: mondata.h:is_mplayer()
    pub fn is_player_monster(&self) -> bool {
        (i32::from(PM_ARCHEOLOGIST.0)..=i32::from(PM_WIZARD.0)).contains(&self.index)
    }
    /// C macro: mondata.h:is_watch()
    pub fn is_watch(&self) -> bool {
        self.is(PM_WATCHMAN) || self.is(PM_WATCH_CAPTAIN)
    }
    /// C macro: mondata.h:is_rider()
    pub fn is_rider(&self) -> bool {
        self.is(PM_DEATH) || self.is(PM_FAMINE) || self.is(PM_PESTILENCE)
    }
    /// C macro: mondata.h:is_placeholder()
    pub fn is_placeholder(&self) -> bool {
        self.is(PM_ORC) || self.is(PM_GIANT) || self.is(PM_ELF) || self.is(PM_HUMAN)
    }
    /// C macro: mondata.h:is_reviver()
    pub fn is_reviver(&self) -> bool {
        self.is_rider() || self.symbol == S_TROLL
    }
    /// C macro: mondata.h:unique_corpstat()
    pub fn unique_corpse_statue(&self) -> bool {
        self.generation_flags.intersects(G_UNIQ)
    }
    /// The radius of light the type gives off, 0 for none.
    /// C macro: mondata.h:emits_light()
    pub fn emits_light(&self) -> i32 {
        i32::from(
            self.symbol == S_LIGHT
                || self.is(PM_FLAMING_SPHERE)
                || self.is(PM_SHOCKING_SPHERE)
                || self.is(PM_BABY_GOLD_DRAGON)
                || self.is(PM_FIRE_VORTEX)
                || self.is(PM_FIRE_ELEMENTAL)
                || self.is(PM_GOLD_DRAGON),
        )
    }
    /// C macro: mondata.h:likes_lava()
    pub fn likes_lava(&self) -> bool {
        self.is(PM_FIRE_ELEMENTAL) || self.is(PM_SALAMANDER)
    }
    /// C macro: mondata.h:pm_invisible()
    pub fn species_invisible(&self) -> bool {
        self.is(PM_STALKER) || self.is(PM_BLACK_LIGHT)
    }
    /// C macro: mondata.h:likes_fire()
    pub fn likes_fire(&self) -> bool {
        self.is(PM_FIRE_VORTEX) || self.is(PM_FLAMING_SPHERE) || self.likes_lava()
    }
    /// C macro: mondata.h:touch_petrifies()
    pub fn touch_petrifies(&self) -> bool {
        self.is(PM_COCKATRICE) || self.is(PM_CHICKATRICE)
    }
    /// C macro: mondata.h:flesh_petrifies()
    pub fn flesh_petrifies(&self) -> bool {
        self.touch_petrifies() || self.is(PM_MEDUSA)
    }
    /// C macro: mondata.h:passes_rocks()
    pub fn passes_rocks(&self) -> bool {
        self.passes_walls() && !self.unsolid()
    }
    /// C macro: mondata.h:is_mind_flayer()
    pub fn is_mind_flayer(&self) -> bool {
        self.is(PM_MIND_FLAYER) || self.is(PM_MASTER_MIND_FLAYER)
    }
    /// C macro: mondata.h:is_vampire()
    pub fn is_vampire(&self) -> bool {
        self.symbol == S_VAMPIRE
    }
    /// C macro: mondata.h:hates_light()
    pub fn hates_light(&self) -> bool {
        self.is(PM_GREMLIN)
    }
    /// C macro: mondata.h:weirdnonliving()
    pub fn is_weird_nonliving(&self) -> bool {
        self.is_golem() || self.symbol == S_VORTEX
    }
    /// C macro: mondata.h:nonliving()
    pub fn nonliving(&self) -> bool {
        self.is_undead() || self.is(PM_MANES) || self.is_weird_nonliving()
    }
    /// C macro: mondata.h:completelyburns()
    pub fn completely_burns(&self) -> bool {
        self.is(PM_PAPER_GOLEM) || self.is(PM_STRAW_GOLEM)
    }
    /// C macro: mondata.h:completelyrots()
    pub fn completely_rots(&self) -> bool {
        self.is(PM_WOOD_GOLEM) || self.is(PM_LEATHER_GOLEM)
    }
    /// C macro: mondata.h:completelyrusts()
    pub fn completely_rusts(&self) -> bool {
        self.is(PM_IRON_GOLEM)
    }
    /// C macro: mondata.h:vegan()
    pub fn vegan(&self) -> bool {
        let s = self.symbol;
        s == S_BLOB
            || s == S_JELLY
            || s == S_FUNGUS
            || s == S_VORTEX
            || s == S_LIGHT
            || (s == S_ELEMENTAL && !self.is(PM_STALKER))
            || (s == S_GOLEM && !self.is(PM_FLESH_GOLEM) && !self.is(PM_LEATHER_GOLEM))
            || self.noncorporeal()
    }
    /// C macro: mondata.h:vegetarian()
    pub fn vegetarian(&self) -> bool {
        self.vegan() || (self.symbol == S_PUDDING && !self.is(PM_BLACK_PUDDING))
    }
    /// C macro: mondata.h:corpse_eater()
    pub fn corpse_eater(&self) -> bool {
        self.is(PM_PURPLE_WORM)
            || self.is(PM_BABY_PURPLE_WORM)
            || self.is(PM_GHOUL)
            || self.is(PM_PIRANHA)
    }

    /// The first attack of type `attack_type` with damage type `damage_type`
    /// (any with `None`, C's `AD_ANY`).
    /// C: mondata.c:attacktype_fordmg()
    pub(crate) fn attack_for_damage_type(
        &self,
        attack_type: AttackKind,
        damage_type: Option<DamageType>,
    ) -> Option<&Attack> {
        self.attacks.iter().find(|a| {
            a.kind == attack_type && damage_type.is_none_or(|damage| a.damage_type == damage)
        })
    }

    /// C: mondata.c:attacktype()
    pub fn has_attack_type(&self, attack_type: AttackKind) -> bool {
        self.attack_for_damage_type(attack_type, None).is_some()
    }

    /// Whether the type has no attack, a gas spore's explosion aside.
    /// C: mondata.c:noattacks()
    pub fn has_no_attacks(&self) -> bool {
        self.attacks
            .iter()
            .all(|a| a.kind == AT_BOOM || a.kind == AT_NONE)
    }

    /// Whether the type turns into a stone golem when petrified, given
    /// whether stone golems have been genocided.
    /// C: mondata.c:poly_when_stoned()
    pub fn polymorphs_when_stoned(&self, stone_golems_genocided: bool) -> bool {
        self.is_golem() && !self.is(PM_STONE_GOLEM) && !stone_golems_genocided
    }

    /// C: mondata.c:ranged_attk()
    pub fn has_ranged_attack(&self) -> bool {
        self.attacks.iter().any(|a| distance_attack_type(a.kind))
    }

    /// C: mondata.c:hates_silver()
    pub fn hates_silver(&self) -> bool {
        self.is_were()
            || self.symbol == S_VAMPIRE
            || self.is_demon()
            || self.is(PM_SHADE)
            || (self.symbol == S_IMP && !self.is(PM_TENGU))
    }

    /// C: mondata.c:hates_blessings()
    pub fn hates_blessings(&self) -> bool {
        self.is_undead() || self.is_demon()
    }

    /// C: mondata.c:passes_bars()
    pub fn passes_bars(&self) -> bool {
        self.passes_walls()
            || self.amorphous()
            || self.unsolid()
            || self.is_whirly()
            || self.is_very_small()
            || self.has_damage_type(AD_RUST)
            || self.has_damage_type(AD_CORR)
            || self.metallivorous()
            || (self.slithy() && !self.is_big())
    }

    /// C: mondata.c:sliparm()
    pub fn slips_out_of_armor(&self) -> bool {
        self.is_whirly() || self.size <= MZ_SMALL || self.noncorporeal()
    }

    /// C: mondata.c:breakarm()
    pub fn breaks_armor(&self) -> bool {
        if self.slips_out_of_armor() {
            return false;
        }
        self.is_big()
            || (self.size > MZ_SMALL && !self.humanoid())
            || self.is(PM_MARILITH)
            || self.is(PM_WINGED_GARGOYLE)
    }

    /// C: mondata.c:sticks()
    pub fn sticks(&self) -> bool {
        self.has_damage_type(AD_STCK)
            || (self.has_damage_type(AD_WRAP) && !self.has_attack_type(AT_ENGL))
            || self.has_attack_type(AT_HUGS)
    }

    /// C: mondata.c:cantvomit()
    pub fn cant_vomit(&self) -> bool {
        (self.symbol == S_RODENT && !self.is(PM_ROCK_MOLE) && !self.is(PM_WOODCHUCK))
            || self.is(PM_WARHORSE)
            || self.is(PM_HORSE)
            || self.is(PM_PONY)
    }

    /// C: mondata.c:num_horns()
    pub fn horn_count(&self) -> i32 {
        match self.species_index_of() {
            PM_HORNED_DEVIL | PM_MINOTAUR | PM_ASMODEUS | PM_BALROG => 2,
            PM_WHITE_UNICORN | PM_GRAY_UNICORN | PM_BLACK_UNICORN | PM_KI_RIN => 1,
            _ => 0,
        }
    }

    /// The first attack of type `attack_type` (any with `None`, C's `AT_ANY`)
    /// with damage type `damage_type`.
    /// C: mondata.c:dmgtype_fromattack()
    pub(crate) fn damage_type_from_attack(
        &self,
        damage_type: DamageType,
        attack_type: Option<AttackKind>,
    ) -> Option<&Attack> {
        self.attacks
            .iter()
            .find(|a| a.damage_type == damage_type && attack_type.is_none_or(|kind| a.kind == kind))
    }

    /// C: mondata.c:dmgtype()
    pub fn has_damage_type(&self, damage_type: DamageType) -> bool {
        self.damage_type_from_attack(damage_type, None).is_some()
    }
}

/// A race's `self_mask`, `love_mask` or `hate_mask` (`short` in C, sign-extended
/// as C converts it to `unsigned long`) as an `mflags2` mask.
pub(crate) fn race_mask(mask: i16) -> u64 {
    i64::from(mask) as u64
}

impl MonsterType {
    /// Whether the type can smell.
    /// C: mondata.c:olfaction()
    pub fn olfaction(&self) -> bool {
        !(self.is_golem()
            || [
                S_EYE,
                S_JELLY,
                S_PUDDING,
                S_BLOB,
                S_VORTEX,
                S_ELEMENTAL,
                S_FUNGUS,
                S_LIGHT,
            ]
            .contains(&self.symbol))
    }
}

impl MonsterType {
    /// The difficulty of this type, from its level, attacks and speed.
    /// C: mondata.c:mstrength()
    pub fn monster_strength(&self) -> i32 {
        let mut tmp = i32::from(self.level);
        if tmp > 49 {
            tmp = 2 * (tmp - 6) / 4;
        }
        let mut n = i32::from(self.generation_flags.intersects(G_SGROUP));
        n += i32::from(self.generation_flags.intersects(G_LGROUP)) << 1;
        if self.strength_ranged_attack() {
            n += 1;
        }
        n += i32::from(self.armor_class < 4);
        n += i32::from(self.armor_class < 0);
        n += i32::from(self.speed >= 18);
        for a in &self.attacks {
            let at = a.kind;
            n += i32::from(at > AT_NONE);
            n += i32::from(at == AT_MAGC);
            n += i32::from(at == AT_WEAP && self.flags2.intersects(M2_STRONG));
            if at == AT_EXPL {
                let damage_type = a.damage_type;
                n += if damage_type == AD_COLD || damage_type == AD_FIRE {
                    3
                } else if damage_type == AD_ELEC {
                    5
                } else {
                    0
                };
            }
        }
        let neuter = self.names[NEUTRAL as usize].unwrap_or_default();
        for a in &self.attacks {
            let damage_type = a.damage_type;
            if matches!(
                damage_type,
                AD_DRLI | AD_STON | AD_DRST | AD_DRDX | AD_DRCO | AD_WERE
            ) {
                n += 2;
            } else if neuter != "grid bug" {
                n += i32::from(damage_type != AD_PHYS);
            }
            n += i32::from(i32::from(a.dice_sides) * i32::from(a.dice_count) > 23);
        }
        if neuter == "leprechaun" {
            n -= 2;
        }
        if neuter == "killer bee" || neuter == "soldier ant" {
            n += 2;
        }
        if n == 0 {
            tmp -= 1;
        } else if n < 6 {
            tmp += n / 3 + 1;
        } else {
            tmp += n / 2;
        }
        tmp.max(0)
    }

    /// Whether this type has an attack that reaches beyond melee.
    /// C: mondata.c:mstrength_ranged_attk()
    fn strength_ranged_attack(&self) -> bool {
        let attack_mask = (1 << AT_BREA.0) | (1 << AT_SPIT.0) | (1 << AT_GAZE.0);
        self.attacks.iter().any(|a| {
            let j = a.kind;
            j >= AT_WEAP || (j.0 < 32 && attack_mask & (1 << j.0) != 0)
        })
    }

    fn locomotion_verb(&self, verbs_index: usize, default: &'static str) -> &'static str {
        if self.is_floater() {
            LEVITATE[verbs_index]
        } else if self.is_flyer() && self.size <= MZ_SMALL {
            FLYS[verbs_index]
        } else if self.is_flyer() && self.size > MZ_SMALL {
            FLYL[verbs_index]
        } else if self.slithy() {
            SLITHER[verbs_index]
        } else if self.amorphous() {
            OOZE[verbs_index]
        } else if self.speed == 0 {
            IMMOBILE[verbs_index]
        } else if self.has_no_limbs() {
            CRAWL[verbs_index]
        } else {
            default
        }
    }

    /// How this type moves, in place of the verb `default` and capitalized
    /// like it.
    /// C: mondata.c:locomotion()
    pub fn locomotion(&self, default: &'static str) -> &'static str {
        let first = default.bytes().next().unwrap_or(0);
        let index = usize::from(first == crate::support::util::upper_char(first));
        self.locomotion_verb(index, default)
    }

    /// How this type staggers, in place of the verb `default` and capitalized
    /// like it.
    /// C: mondata.c:stagger()
    pub fn stagger(&self, default: &'static str) -> &'static str {
        let first = default.bytes().next().unwrap_or(0);
        let index = 2 + usize::from(first == crate::support::util::upper_char(first));
        self.locomotion_verb(index, default)
    }

    /// What happens to this type when it is set on fire by attack `attack`.
    /// C: mondata.c:on_fire()
    pub fn on_fire(&self, attack: &Attack) -> &'static str {
        match self.species_index_of() {
            PM_FLAMING_SPHERE | PM_FIRE_VORTEX | PM_FIRE_ELEMENTAL | PM_SALAMANDER => {
                "already on fire"
            }
            PM_WATER_ELEMENTAL | PM_FOG_CLOUD | PM_STEAM_VORTEX => "boiling",
            PM_ICE_VORTEX | PM_GLASS_GOLEM => "melting",
            PM_STONE_GOLEM | PM_CLAY_GOLEM | PM_GOLD_GOLEM | PM_AIR_ELEMENTAL
            | PM_EARTH_ELEMENTAL | PM_DUST_VORTEX | PM_ENERGY_VORTEX => "heating up",
            _ if attack.kind == AT_HUGS => "being roasted",
            _ => "on fire",
        }
    }

    /// What this type appears in when summoned, as (what, cloud): "cloud"
    /// of "smoke" and so on.
    /// C: mondata.c:msummon_environ()
    pub fn summon_environment(&self) -> (&'static str, &'static str) {
        let species = if self.symbol == S_ANGEL {
            PM_ANGEL
        } else if self.symbol == S_LIGHT {
            PM_YELLOW_LIGHT
        } else {
            self.species_index_of()
        };
        match species {
            PM_WATER_DEMON | PM_AIR_ELEMENTAL | PM_WATER_ELEMENTAL | PM_FOG_CLOUD
            | PM_ICE_VORTEX | PM_FREEZING_SPHERE => ("vapor", "cloud"),
            PM_STEAM_VORTEX => ("steam", "cloud"),
            PM_ENERGY_VORTEX | PM_SHOCKING_SPHERE => ("sparks", "shower"),
            PM_EARTH_ELEMENTAL | PM_DUST_VORTEX => ("dust", "cloud"),
            PM_FIRE_ELEMENTAL | PM_FIRE_VORTEX | PM_FLAMING_SPHERE => ("flame", "ball"),
            PM_ANGEL | PM_YELLOW_LIGHT => ("light", "flash"),
            _ => ("smoke", "cloud"),
        }
    }
}

impl MonsterType {
    /// C macro: monst.h:montooweak()
    pub(crate) fn too_weak(&self, level: i32) -> bool {
        i32::from(self.difficulty) < level
    }

    /// C macro: monst.h:montoostrong()
    pub(crate) fn too_strong(&self, level: i32) -> bool {
        i32::from(self.difficulty) > level
    }
}

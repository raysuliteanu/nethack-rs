//! Monster-type predicates and accessors: the macros of `mondata.h` and the
//! functions of `mondata.c` that only read a monster type (C
//! `struct permonst`) or a monster.
//!
//! C compares monster types by pointer (`ptr == &mons[PM_X]`); the port
//! compares their `index` (C `pmidx`), which is the same test because each
//! type has one entry. Macros carry a `C macro:` marker, which
//! `just port-coverage` does not count.

use crate::tables::ids::*;
use crate::tables::{Attack, MONSTERS, MonsterType};

/// C `NATTK`: the number of attacks of a monster type.
pub const NATTK: usize = 6;

/// An attack that reaches beyond melee range.
/// C macro: monattk.h:DISTANCE_ATTK_TYPE()
fn distance_attk_type(aatyp: i32) -> bool {
    aatyp == AT_SPIT || aatyp == AT_BREA || aatyp == AT_MAGC || aatyp == AT_GAZE
}

impl MonsterType {
    fn is(&self, pm: i16) -> bool {
        self.index == i32::from(pm)
    }

    fn flags1(&self, mask: u64) -> bool {
        self.flags1 & mask != 0
    }

    fn flags2(&self, mask: u64) -> bool {
        self.flags2 & mask != 0
    }

    /// C macro: mondata.h:monsndx()
    pub fn monsndx(&self) -> i16 {
        self.index as i16
    }
    /// C macro: mondata.h:verysmall()
    pub fn verysmall(&self) -> bool {
        self.size < MZ_SMALL
    }
    /// C macro: mondata.h:bigmonst()
    pub fn bigmonst(&self) -> bool {
        self.size >= MZ_LARGE
    }
    /// C macro: mondata.h:pm_resistance()
    pub fn pm_resistance(&self, typ: u8) -> bool {
        self.resists & typ != 0
    }
    /// C macro: mondata.h:immune_poisongas()
    pub fn immune_poisongas(&self) -> bool {
        self.is(PM_HEZROU) || self.is(PM_VROCK)
    }
    /// C macro: mondata.h:is_flyer()
    pub fn is_flyer(&self) -> bool {
        self.flags1(M1_FLY)
    }
    /// C macro: mondata.h:is_floater()
    pub fn is_floater(&self) -> bool {
        self.symbol == S_EYE || self.symbol == S_LIGHT
    }
    /// C macro: mondata.h:is_clinger()
    pub fn is_clinger(&self) -> bool {
        self.flags1(M1_CLING)
    }
    /// Whether the type stays on the ground, given whether the hero's level
    /// has a ceiling (C `has_ceiling(&u.uz)`).
    /// C macro: mondata.h:grounded()
    pub fn grounded(&self, has_ceiling: bool) -> bool {
        !self.is_flyer() && !self.is_floater() && (!self.is_clinger() || !has_ceiling)
    }
    /// C macro: mondata.h:is_swimmer()
    pub fn is_swimmer(&self) -> bool {
        self.flags1(M1_SWIM)
    }
    /// C macro: mondata.h:breathless()
    pub fn breathless(&self) -> bool {
        self.flags1(M1_BREATHLESS)
    }
    /// C macro: mondata.h:amphibious()
    pub fn amphibious(&self) -> bool {
        self.flags1(M1_AMPHIBIOUS)
    }
    /// C macro: mondata.h:cant_drown()
    pub fn cant_drown(&self) -> bool {
        self.is_swimmer() || self.amphibious() || self.breathless()
    }
    /// C macro: mondata.h:passes_walls()
    pub fn passes_walls(&self) -> bool {
        self.flags1(M1_WALLWALK)
    }
    /// C macro: mondata.h:amorphous()
    pub fn amorphous(&self) -> bool {
        self.flags1(M1_AMORPHOUS)
    }
    /// C macro: mondata.h:noncorporeal()
    pub fn noncorporeal(&self) -> bool {
        self.symbol == S_GHOST
    }
    /// C macro: mondata.h:tunnels()
    pub fn tunnels(&self) -> bool {
        self.flags1(M1_TUNNEL)
    }
    /// C macro: mondata.h:needspick()
    pub fn needspick(&self) -> bool {
        self.flags1(M1_NEEDPICK)
    }
    /// C macro: mondata.h:hides_under()
    pub fn hides_under(&self) -> bool {
        self.flags1(M1_CONCEAL)
    }
    /// C macro: mondata.h:is_hider()
    pub fn is_hider(&self) -> bool {
        self.flags1(M1_HIDE)
    }
    /// C macro: mondata.h:ceiling_hider()
    pub fn ceiling_hider(&self) -> bool {
        self.is_hider() && ((self.is_clinger() && self.symbol != S_MIMIC) || self.is_flyer())
    }
    /// C macro: mondata.h:haseyes()
    pub fn haseyes(&self) -> bool {
        self.flags1 & M1_NOEYES == 0
    }
    /// C macro: mondata.h:eyecount()
    pub fn eyecount(&self) -> i32 {
        if !self.haseyes() {
            0
        } else if self.is(PM_CYCLOPS) || self.is(PM_FLOATING_EYE) {
            1
        } else {
            2
        }
    }
    /// C macro: mondata.h:nohands()
    pub fn nohands(&self) -> bool {
        self.flags1(M1_NOHANDS)
    }
    /// C macro: mondata.h:nolimbs()
    pub fn nolimbs(&self) -> bool {
        self.flags1 & M1_NOLIMBS == M1_NOLIMBS
    }
    /// C macro: mondata.h:notake()
    pub fn notake(&self) -> bool {
        self.flags1(M1_NOTAKE)
    }
    /// C macro: mondata.h:has_head()
    pub fn has_head(&self) -> bool {
        self.flags1 & M1_NOHEAD == 0
    }
    /// C macro: mondata.h:has_horns()
    pub fn has_horns(&self) -> bool {
        self.num_horns() > 0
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
        self.flags1(M1_UNSOLID)
    }
    /// C macro: mondata.h:mindless()
    pub fn mindless(&self) -> bool {
        self.flags1(M1_MINDLESS)
    }
    /// C macro: mondata.h:humanoid()
    pub fn humanoid(&self) -> bool {
        self.flags1(M1_HUMANOID)
    }
    /// C macro: mondata.h:is_animal()
    pub fn is_animal(&self) -> bool {
        self.flags1(M1_ANIMAL)
    }
    /// C macro: mondata.h:slithy()
    pub fn slithy(&self) -> bool {
        self.flags1(M1_SLITHY)
    }
    /// C macro: mondata.h:is_wooden()
    pub fn is_wooden(&self) -> bool {
        self.is(PM_WOOD_GOLEM)
    }
    /// C macro: mondata.h:thick_skinned()
    pub fn thick_skinned(&self) -> bool {
        self.flags1(M1_THICK_HIDE)
    }
    /// C macro: mondata.h:hug_throttles()
    pub fn hug_throttles(&self) -> bool {
        self.is(PM_ROPE_GOLEM)
    }
    /// C macro: mondata.h:digests()
    pub fn digests(&self) -> bool {
        self.dmgtype_fromattack(AD_DGST, AT_ENGL).is_some()
    }
    /// C macro: mondata.h:enfolds()
    pub fn enfolds(&self) -> bool {
        self.dmgtype_fromattack(AD_WRAP, AT_ENGL).is_some()
    }
    /// C macro: mondata.h:slimeproof()
    pub fn slimeproof(&self) -> bool {
        self.is(PM_GREEN_SLIME) || self.flaming() || self.noncorporeal()
    }
    /// C macro: mondata.h:lays_eggs()
    pub fn lays_eggs(&self) -> bool {
        self.flags1(M1_OVIPAROUS)
    }
    /// C macro: mondata.h:eggs_in_water()
    pub fn eggs_in_water(&self) -> bool {
        self.lays_eggs() && self.symbol == S_EEL && self.is_swimmer()
    }
    /// C macro: mondata.h:regenerates()
    pub fn regenerates(&self) -> bool {
        self.flags1(M1_REGEN)
    }
    /// C macro: mondata.h:perceives()
    pub fn perceives(&self) -> bool {
        self.flags1(M1_SEE_INVIS)
    }
    /// C macro: mondata.h:can_teleport()
    pub fn can_teleport(&self) -> bool {
        self.flags1(M1_TPORT)
    }
    /// C macro: mondata.h:control_teleport()
    pub fn control_teleport(&self) -> bool {
        self.flags1(M1_TPORT_CNTRL)
    }
    /// C macro: mondata.h:telepathic()
    pub fn telepathic(&self) -> bool {
        self.is(PM_FLOATING_EYE) || self.is(PM_MIND_FLAYER) || self.is(PM_MASTER_MIND_FLAYER)
    }
    /// C macro: mondata.h:is_armed()
    pub fn is_armed(&self) -> bool {
        self.attacktype(AT_WEAP)
    }
    /// C macro: mondata.h:acidic()
    pub fn acidic(&self) -> bool {
        self.flags1(M1_ACID)
    }
    /// C macro: mondata.h:poisonous()
    pub fn poisonous(&self) -> bool {
        self.flags1(M1_POIS)
    }
    /// C macro: mondata.h:carnivorous()
    pub fn carnivorous(&self) -> bool {
        self.flags1(M1_CARNIVORE)
    }
    /// C macro: mondata.h:herbivorous()
    pub fn herbivorous(&self) -> bool {
        self.flags1(M1_HERBIVORE)
    }
    /// C macro: mondata.h:metallivorous()
    pub fn metallivorous(&self) -> bool {
        self.flags1(M1_METALLIVORE)
    }
    /// C macro: mondata.h:polyok()
    pub fn polyok(&self) -> bool {
        self.flags2 & M2_NOPOLY == 0
    }
    /// C macro: mondata.h:is_shapeshifter()
    pub fn is_shapeshifter(&self) -> bool {
        self.flags2(M2_SHAPESHIFTER)
    }
    /// C macro: mondata.h:is_undead()
    pub fn is_undead(&self) -> bool {
        self.flags2(M2_UNDEAD)
    }
    /// C macro: mondata.h:is_were()
    pub fn is_were(&self) -> bool {
        self.flags2(M2_WERE)
    }
    /// C macro: mondata.h:is_elf()
    pub fn is_elf(&self) -> bool {
        self.flags2(M2_ELF)
    }
    /// C macro: mondata.h:is_dwarf()
    pub fn is_dwarf(&self) -> bool {
        self.flags2(M2_DWARF)
    }
    /// C macro: mondata.h:is_gnome()
    pub fn is_gnome(&self) -> bool {
        self.flags2(M2_GNOME)
    }
    /// C macro: mondata.h:is_orc()
    pub fn is_orc(&self) -> bool {
        self.flags2(M2_ORC)
    }
    /// C macro: mondata.h:is_human()
    pub fn is_human(&self) -> bool {
        self.flags2(M2_HUMAN)
    }
    /// Whether the type is of the hero's race, given its `selfmask`.
    /// C macro: mondata.h:your_race()
    pub fn your_race(&self, urace_selfmask: i16) -> bool {
        self.flags2 & race_mask(urace_selfmask) != 0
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
        self.flags2(M2_GIANT)
    }
    /// C macro: mondata.h:is_golem()
    pub fn is_golem(&self) -> bool {
        self.symbol == S_GOLEM
    }
    /// C macro: mondata.h:is_domestic()
    pub fn is_domestic(&self) -> bool {
        self.flags2(M2_DOMESTIC)
    }
    /// C macro: mondata.h:is_demon()
    pub fn is_demon(&self) -> bool {
        self.flags2(M2_DEMON)
    }
    /// C macro: mondata.h:is_mercenary()
    pub fn is_mercenary(&self) -> bool {
        self.flags2(M2_MERC)
    }
    /// C macro: mondata.h:is_male()
    pub fn is_male(&self) -> bool {
        self.flags2(M2_MALE)
    }
    /// C macro: mondata.h:is_female()
    pub fn is_female(&self) -> bool {
        self.flags2(M2_FEMALE)
    }
    /// C macro: mondata.h:is_neuter()
    pub fn is_neuter(&self) -> bool {
        self.flags2(M2_NEUTER)
    }
    /// C macro: mondata.h:is_wanderer()
    pub fn is_wanderer(&self) -> bool {
        self.flags2(M2_WANDER)
    }
    /// C macro: mondata.h:always_hostile()
    pub fn always_hostile(&self) -> bool {
        self.flags2(M2_HOSTILE)
    }
    /// C macro: mondata.h:always_peaceful()
    pub fn always_peaceful(&self) -> bool {
        self.flags2(M2_PEACEFUL)
    }
    /// Whether the hero's race (with `hatemask`) hates this type.
    /// C macro: mondata.h:race_hostile()
    pub fn race_hostile(&self, urace_hatemask: i16) -> bool {
        self.flags2 & race_mask(urace_hatemask) != 0
    }
    /// Whether the hero's race (with `lovemask`) likes this type.
    /// C macro: mondata.h:race_peaceful()
    pub fn race_peaceful(&self, urace_lovemask: i16) -> bool {
        self.flags2 & race_mask(urace_lovemask) != 0
    }
    /// C macro: mondata.h:extra_nasty()
    pub fn extra_nasty(&self) -> bool {
        self.flags2(M2_NASTY)
    }
    /// C macro: mondata.h:strongmonst()
    pub fn strongmonst(&self) -> bool {
        self.flags2(M2_STRONG)
    }
    /// C macro: mondata.h:can_breathe()
    pub fn can_breathe(&self) -> bool {
        self.attacktype(AT_BREA)
    }
    /// C macro: mondata.h:cantwield()
    pub fn cantwield(&self) -> bool {
        self.nohands() || self.verysmall()
    }
    /// C macro: mondata.h:could_twoweap()
    pub fn could_twoweap(&self) -> bool {
        self.attacks[..3]
            .iter()
            .filter(|a| i32::from(a.aatyp) == AT_WEAP)
            .count()
            > 1
    }
    /// C macro: mondata.h:cantweararm()
    pub fn cantweararm(&self) -> bool {
        self.breakarm() || self.sliparm()
    }
    /// C macro: mondata.h:throws_rocks()
    pub fn throws_rocks(&self) -> bool {
        self.flags2(M2_ROCKTHROW)
    }
    /// C macro: mondata.h:type_is_pname()
    pub fn type_is_pname(&self) -> bool {
        self.flags2(M2_PNAME)
    }
    /// C macro: mondata.h:is_lord()
    pub fn is_lord(&self) -> bool {
        self.flags2(M2_LORD)
    }
    /// C macro: mondata.h:is_prince()
    pub fn is_prince(&self) -> bool {
        self.flags2(M2_PRINCE)
    }
    /// C macro: mondata.h:is_ndemon()
    pub fn is_ndemon(&self) -> bool {
        self.is_demon() && self.flags2 & (M2_LORD | M2_PRINCE) == 0
    }
    /// C macro: mondata.h:is_dlord()
    pub fn is_dlord(&self) -> bool {
        self.is_demon() && self.is_lord()
    }
    /// C macro: mondata.h:is_dprince()
    pub fn is_dprince(&self) -> bool {
        self.is_demon() && self.is_prince()
    }
    /// C macro: mondata.h:is_minion()
    pub fn is_minion(&self) -> bool {
        self.flags2(M2_MINION)
    }
    /// C macro: mondata.h:likes_gold()
    pub fn likes_gold(&self) -> bool {
        self.flags2(M2_GREEDY)
    }
    /// C macro: mondata.h:likes_gems()
    pub fn likes_gems(&self) -> bool {
        self.flags2(M2_JEWELS)
    }
    /// C macro: mondata.h:likes_objs()
    pub fn likes_objs(&self) -> bool {
        self.flags2(M2_COLLECT) || self.is_armed()
    }
    /// C macro: mondata.h:likes_magic()
    pub fn likes_magic(&self) -> bool {
        self.flags2(M2_MAGIC)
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
    pub fn is_longworm(&self) -> bool {
        self.is(PM_BABY_LONG_WORM) || self.is(PM_LONG_WORM) || self.is(PM_LONG_WORM_TAIL)
    }
    /// C macro: mondata.h:is_covetous()
    pub fn is_covetous(&self) -> bool {
        self.flags3 & M3_COVETOUS != 0
    }
    /// C macro: mondata.h:infravision()
    pub fn infravision(&self) -> bool {
        self.flags3 & M3_INFRAVISION != 0
    }
    /// C macro: mondata.h:infravisible()
    pub fn infravisible(&self) -> bool {
        self.flags3 & M3_INFRAVISIBLE != 0
    }
    /// C macro: mondata.h:is_displacer()
    pub fn is_displacer(&self) -> bool {
        self.flags3 & M3_DISPLACES != 0
    }
    /// C macro: mondata.h:is_mplayer()
    pub fn is_mplayer(&self) -> bool {
        (i32::from(PM_ARCHEOLOGIST)..=i32::from(PM_WIZARD)).contains(&self.index)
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
    pub fn unique_corpstat(&self) -> bool {
        self.geno & G_UNIQ != 0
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
    pub fn pm_invisible(&self) -> bool {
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
    pub fn weirdnonliving(&self) -> bool {
        self.is_golem() || self.symbol == S_VORTEX
    }
    /// C macro: mondata.h:nonliving()
    pub fn nonliving(&self) -> bool {
        self.is_undead() || self.is(PM_MANES) || self.weirdnonliving()
    }
    /// C macro: mondata.h:completelyburns()
    pub fn completelyburns(&self) -> bool {
        self.is(PM_PAPER_GOLEM) || self.is(PM_STRAW_GOLEM)
    }
    /// C macro: mondata.h:completelyrots()
    pub fn completelyrots(&self) -> bool {
        self.is(PM_WOOD_GOLEM) || self.is(PM_LEATHER_GOLEM)
    }
    /// C macro: mondata.h:completelyrusts()
    pub fn completelyrusts(&self) -> bool {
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

    /// The first attack of type `atyp` with damage type `dtyp` (any with
    /// `AD_ANY`).
    /// C: mondata.c:attacktype_fordmg()
    pub fn attacktype_fordmg(&self, atyp: i32, dtyp: i32) -> Option<&Attack> {
        self.attacks
            .iter()
            .find(|a| i32::from(a.aatyp) == atyp && (dtyp == AD_ANY || i32::from(a.adtyp) == dtyp))
    }

    /// C: mondata.c:attacktype()
    pub fn attacktype(&self, atyp: i32) -> bool {
        self.attacktype_fordmg(atyp, AD_ANY).is_some()
    }

    /// Whether the type has no attack, a gas spore's explosion aside.
    /// C: mondata.c:noattacks()
    pub fn noattacks(&self) -> bool {
        self.attacks
            .iter()
            .all(|a| i32::from(a.aatyp) == AT_BOOM || a.aatyp == 0)
    }

    /// Whether the type turns into a stone golem when petrified, given
    /// whether stone golems have been genocided.
    /// C: mondata.c:poly_when_stoned()
    pub fn poly_when_stoned(&self, stone_golems_genocided: bool) -> bool {
        self.is_golem() && !self.is(PM_STONE_GOLEM) && !stone_golems_genocided
    }

    /// C: mondata.c:ranged_attk()
    pub fn ranged_attk(&self) -> bool {
        self.attacks
            .iter()
            .any(|a| distance_attk_type(i32::from(a.aatyp)))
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
            || self.verysmall()
            || self.dmgtype(AD_RUST)
            || self.dmgtype(AD_CORR)
            || self.metallivorous()
            || (self.slithy() && !self.bigmonst())
    }

    /// C: mondata.c:sliparm()
    pub fn sliparm(&self) -> bool {
        self.is_whirly() || self.size <= MZ_SMALL || self.noncorporeal()
    }

    /// C: mondata.c:breakarm()
    pub fn breakarm(&self) -> bool {
        if self.sliparm() {
            return false;
        }
        self.bigmonst()
            || (self.size > MZ_SMALL && !self.humanoid())
            || self.is(PM_MARILITH)
            || self.is(PM_WINGED_GARGOYLE)
    }

    /// C: mondata.c:sticks()
    pub fn sticks(&self) -> bool {
        self.dmgtype(AD_STCK)
            || (self.dmgtype(AD_WRAP) && !self.attacktype(AT_ENGL))
            || self.attacktype(AT_HUGS)
    }

    /// C: mondata.c:cantvomit()
    pub fn cantvomit(&self) -> bool {
        (self.symbol == S_RODENT && !self.is(PM_ROCK_MOLE) && !self.is(PM_WOODCHUCK))
            || self.is(PM_WARHORSE)
            || self.is(PM_HORSE)
            || self.is(PM_PONY)
    }

    /// C: mondata.c:num_horns()
    pub fn num_horns(&self) -> i32 {
        match self.monsndx() {
            PM_HORNED_DEVIL | PM_MINOTAUR | PM_ASMODEUS | PM_BALROG => 2,
            PM_WHITE_UNICORN | PM_GRAY_UNICORN | PM_BLACK_UNICORN | PM_KI_RIN => 1,
            _ => 0,
        }
    }

    /// The first attack of type `atyp` (any with `AT_ANY`) with damage type
    /// `dtyp`.
    /// C: mondata.c:dmgtype_fromattack()
    pub fn dmgtype_fromattack(&self, dtyp: i32, atyp: i32) -> Option<&Attack> {
        self.attacks
            .iter()
            .find(|a| i32::from(a.adtyp) == dtyp && (atyp == AT_ANY || i32::from(a.aatyp) == atyp))
    }

    /// C: mondata.c:dmgtype()
    pub fn dmgtype(&self, dtyp: i32) -> bool {
        self.dmgtype_fromattack(dtyp, AT_ANY).is_some()
    }
}

/// A race's `selfmask`, `lovemask` or `hatemask` (C `short`, sign-extended
/// as C converts it to `unsigned long`) as an `mflags2` mask.
fn race_mask(mask: i16) -> u64 {
    i64::from(mask) as u64
}

/// C `grownups[]`: each monster type that grows up, and what it becomes.
/// C's terminating `NON_PM` pair is left out.
const GROWNUPS: [(i16, i16); 67] = [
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

/// What `montype` grows up into, or itself.
/// C: mondata.c:little_to_big()
pub fn little_to_big(montype: i32) -> i32 {
    GROWNUPS
        .iter()
        .find(|&&(little, _)| i32::from(little) == montype)
        .map_or(montype, |&(_, big)| i32::from(big))
}

/// What grows up into `montype`, or itself.
/// C: mondata.c:big_to_little()
pub fn big_to_little(montype: i32) -> i32 {
    GROWNUPS
        .iter()
        .find(|&&(_, big)| i32::from(big) == montype)
        .map_or(montype, |&(little, _)| i32::from(little))
}

/// Whether one of the two monster types grows up into the other.
/// C: mondata.c:big_little_match()
pub fn big_little_match(montyp1: i32, montyp2: i32) -> bool {
    if montyp1 == montyp2 {
        return true;
    }
    if MONSTERS[montyp1 as usize].symbol != MONSTERS[montyp2 as usize].symbol {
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
    grows_into(montyp1, montyp2) || grows_into(montyp2, montyp1)
}

/// Whether two monster types are of the same species.
/// C: mondata.c:same_race()
pub fn same_race(pm1: &MonsterType, pm2: &MonsterType) -> bool {
    let (let1, let2) = (pm1.symbol, pm2.symbol);
    let kobold = |pm: &MonsterType| {
        pm.symbol == S_KOBOLD || pm.is(PM_KOBOLD_ZOMBIE) || pm.is(PM_KOBOLD_MUMMY)
    };
    if pm1.index == pm2.index {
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
        if test(pm1) {
            return test(pm2);
        }
    }
    if kobold(pm1) {
        return kobold(pm2);
    }
    for class in [S_OGRE, S_NYMPH, S_CENTAUR] {
        if let1 == class {
            return let2 == class;
        }
    }
    if pm1.is_unicorn() {
        return pm2.is_unicorn();
    }
    for class in [S_DRAGON, S_NAGA] {
        if let1 == class {
            return let2 == class;
        }
    }
    if pm1.is_rider() {
        return pm2.is_rider();
    }
    if pm1.is_minion() {
        return pm2.is_minion();
    }
    if pm1.is(PM_TENGU) || pm2.is(PM_TENGU) {
        return false;
    }
    if let1 == S_IMP {
        return let2 == S_IMP;
    } else if let2 == S_IMP {
        return false;
    }
    if pm1.is_demon() {
        return pm2.is_demon();
    }
    if pm1.is_undead() {
        for class in [S_ZOMBIE, S_MUMMY, S_VAMPIRE, S_LICH, S_WRAITH, S_GHOST] {
            if let1 == class {
                return let2 == class;
            }
        }
    } else if pm2.is_undead() {
        return false;
    }
    if let1 == let2 {
        let (m1, m2) = (pm1.index, pm2.index);
        let mut prv = m1;
        let mut nxt = big_to_little(m1);
        while nxt != prv {
            if nxt == m2 {
                return true;
            }
            prv = nxt;
            nxt = big_to_little(nxt);
        }
        prv = m1;
        nxt = little_to_big(m1);
        while nxt != prv {
            if nxt == m2 {
                return true;
            }
            prv = nxt;
            nxt = little_to_big(nxt);
        }
    }
    let gargoyle = |pm: &MonsterType| pm.is(PM_GARGOYLE) || pm.is(PM_WINGED_GARGOYLE);
    if gargoyle(pm1) {
        return gargoyle(pm2);
    }
    let bee = |pm: &MonsterType| pm.is(PM_KILLER_BEE) || pm.is(PM_QUEEN_BEE);
    if bee(pm1) {
        return bee(pm2);
    }
    if pm1.is_longworm() {
        return pm2.is_longworm();
    }
    false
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

/// The resistance a monster sees the hero show against damage `adtyp`.
/// C: mondata.c:cvt_adtyp_to_mseenres()
pub fn cvt_adtyp_to_mseenres(adtyp: u8) -> u64 {
    match i32::from(adtyp) {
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

/// A random breath type for `AD_RBRE`, else `adtyp`.
/// C: mondata.c:get_atkdam_type()
pub fn get_atkdam_type(adtyp: i32, rng: &mut crate::rng::GameRng) -> i32 {
    const RND_BREATH_TYP: [i32; 8] = [
        AD_MAGM, AD_FIRE, AD_COLD, AD_SLEE, AD_DISN, AD_ELEC, AD_DRST, AD_ACID,
    ];
    if adtyp == AD_RBRE {
        RND_BREATH_TYP[rng.rn2(RND_BREATH_TYP.len() as i32) as usize]
    } else {
        adtyp
    }
}

impl crate::monst::Monst {
    /// Changes the monster's form to `ptr` (an index into `monsters`),
    /// prorating its unused movement if the new form is slower.
    /// C: mondata.c:set_mon_data()
    pub fn set_mon_data(&mut self, monsters: &[MonsterType], ptr: i16) {
        let old_speed = if self.data >= 0 {
            i32::from(monsters[self.data as usize].speed)
        } else {
            0
        };
        self.data = ptr;
        self.mnum = monsters[ptr as usize].monsndx();
        if self.movement != 0 {
            let new_speed = i32::from(monsters[ptr as usize].speed);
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
    pub fn gender(&self, monsters: &[MonsterType]) -> i32 {
        if monsters[self.data as usize].is_neuter() {
            2
        } else {
            i32::from(self.female)
        }
    }

    /// Whether the monster knows traps of type `ttyp` (or, for
    /// `ALL_TRAPS`, any; for `NO_TRAP`, none).
    /// C: mondata.c:mon_knows_traps()
    pub fn mon_knows_traps(&self, ttyp: i32) -> bool {
        match ttyp {
            ALL_TRAPS => self.mtrapseen != 0,
            NO_TRAP => self.mtrapseen == 0,
            _ => self.mtrapseen & (1i64 << (ttyp - 1)) != 0,
        }
    }

    /// The monster learns traps of type `ttyp` (all for `ALL_TRAPS`, none
    /// for `NO_TRAP`).
    /// C: mondata.c:mon_learns_traps()
    pub fn mon_learns_traps(&mut self, ttyp: i32) {
        match ttyp {
            ALL_TRAPS => self.mtrapseen = !0,
            NO_TRAP => self.mtrapseen = 0,
            _ => self.mtrapseen |= 1i64 << (ttyp - 1),
        }
    }
}

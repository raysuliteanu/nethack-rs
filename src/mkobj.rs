//! Object creation and object lists (`mkobj.c`), with the helpers it calls
//! from other C files: corpse and egg types (`mon.c`), tins (`eat.c`),
//! novels (`do_name.c`), candy (`read.c`), `rnd_class()` (`objnam.c`) and
//! merging (`invent.c`).

use crate::game::{Game, MonsterId, ObjectId};
use crate::obj::*;
use crate::tables::ids::*;
use crate::timeout::{REVIVE_MON, ROT_CORPSE, SHRINK_GLOB, TIMER_OBJECT, TimerArg, ZOMBIFY_MON};

/// C `ROT_AGE`, `TAINT_AGE`, `TROLL_REVIVE_CHANCE` (`hack.h`).
const ROT_AGE: i64 = 250;
const TAINT_AGE: i64 = 50;
const TROLL_REVIVE_CHANCE: i32 = 37;
/// C `LARGEST_INT` (`global.h`): kept at 16-bit `int`'s maximum, which
/// caps a corpse stack's weight.
const LARGEST_INT: i64 = 32767;
/// C `ROT_ICE_ADJUSTMENT`: corpses rot this many times slower on ice.
const ROT_ICE_ADJUSTMENT: i64 = 2;
/// C `DB_UNDER`, `DB_ICE` (`rm.h`): what is under a raised drawbridge.
const DB_UNDER: u8 = 28;
const DB_ICE: u8 = 8;
/// C `MAX_OIL_IN_FLASK`.
const MAX_OIL_IN_FLASK: i64 = 400;
/// C `LOST_NONE`, `LOST_EXPLODING` (`how_lost`).
const LOST_NONE: u8 = 0;
const LOST_EXPLODING: u8 = 4;
/// C tin varieties (`hack.h`) and the number of `tintxts[]` entries.
const ROTTEN_TIN: i32 = 0;
const HOMEMADE_TIN: i32 = 1;
const SPINACH_TIN: i32 = -1;
const RANDOM_TIN: i32 = -2;
pub(crate) const HEALTHY_TIN: i32 = -3;
/// Which tin types (C `tintxts[].fodder`) health food shops stock.
const TIN_FODDER: [bool; 16] = [
    false, true, true, false, true, true, true, true, false, true, false, false, false, true, true,
    false,
];
const TTSZ: i32 = 16;
/// C `SIZE(candy_wrappers)`.
const CANDY_WRAPPERS: i32 = 13;
/// C `sir_Terry_novels[]`.
const NOVELS: [&str; 41] = [
    "The Colour of Magic",
    "The Light Fantastic",
    "Equal Rites",
    "Mort",
    "Sourcery",
    "Wyrd Sisters",
    "Pyramids",
    "Guards! Guards!",
    "Eric",
    "Moving Pictures",
    "Reaper Man",
    "Witches Abroad",
    "Small Gods",
    "Lords and Ladies",
    "Men at Arms",
    "Soul Music",
    "Interesting Times",
    "Maskerade",
    "Feet of Clay",
    "Hogfather",
    "Jingo",
    "The Last Continent",
    "Carpe Jugulum",
    "The Fifth Elephant",
    "The Truth",
    "Thief of Time",
    "The Last Hero",
    "The Amazing Maurice and His Educated Rodents",
    "Night Watch",
    "The Wee Free Men",
    "Monstrous Regiment",
    "A Hat Full of Sky",
    "Going Postal",
    "Thud!",
    "Wintersmith",
    "Making Money",
    "Unseen Academicals",
    "I Shall Wear Midnight",
    "Snuff",
    "Raising Steam",
    "The Shepherd's Crown",
];

/// C `struct icp`: a class's share of random objects, in percent.
type ClassProbability = (i32, i8);

/// C `mkobjprobs[]`, `boxiprobs[]`, `rogueprobs[]`, `hellprobs[]`.
const MKOBJ_PROBS: [ClassProbability; 11] = [
    (10, WEAPON_CLASS),
    (11, ARMOR_CLASS),
    (20, FOOD_CLASS),
    (8, TOOL_CLASS),
    (7, GEM_CLASS),
    (16, POTION_CLASS),
    (16, SCROLL_CLASS),
    (4, SPBOOK_CLASS),
    (4, WAND_CLASS),
    (3, RING_CLASS),
    (1, AMULET_CLASS),
];
const BOX_PROBS: [ClassProbability; 9] = [
    (18, GEM_CLASS),
    (15, FOOD_CLASS),
    (18, POTION_CLASS),
    (18, SCROLL_CLASS),
    (12, SPBOOK_CLASS),
    (7, COIN_CLASS),
    (6, WAND_CLASS),
    (5, RING_CLASS),
    (1, AMULET_CLASS),
];
const ROGUE_PROBS: [ClassProbability; 7] = [
    (12, WEAPON_CLASS),
    (12, ARMOR_CLASS),
    (22, FOOD_CLASS),
    (22, POTION_CLASS),
    (22, SCROLL_CLASS),
    (5, WAND_CLASS),
    (5, RING_CLASS),
];
const HELL_PROBS: [ClassProbability; 10] = [
    (20, WEAPON_CLASS),
    (20, ARMOR_CLASS),
    (16, FOOD_CLASS),
    (12, TOOL_CLASS),
    (10, GEM_CLASS),
    (1, POTION_CLASS),
    (1, SCROLL_CLASS),
    (8, WAND_CLASS),
    (8, RING_CLASS),
    (4, AMULET_CLASS),
];

/// C `SPBOOK_no_NOVEL`: a spellbook class request that excludes the novel.
pub const SPBOOK_NO_NOVEL: i8 = -SPBOOK_CLASS;
/// C `RANDOM_CLASS`.
pub const RANDOM_CLASS: i8 = 0;

/// C `dknowns[]`: classes whose description is unknown at first.
const DKNOWNS: [i8; 9] = [
    WAND_CLASS,
    RING_CLASS,
    POTION_CLASS,
    SCROLL_CLASS,
    GEM_CLASS,
    SPBOOK_CLASS,
    WEAPON_CLASS,
    TOOL_CLASS,
    VENOM_CLASS,
];

/// Draws a class from a probability table (C's `rnd(100)` walk).
fn pick_class(rng: &mut crate::rng::GameRng, probs: &[ClassProbability]) -> i8 {
    let mut tprob = rng.rnd(100);
    let mut i = 0;
    loop {
        tprob -= probs[i].0;
        if tprob <= 0 {
            return probs[i].1;
        }
        i += 1;
    }
}

/// The living counterpart of an undead monster type.
/// C: mon.c:undead_to_corpse()
pub fn undead_to_corpse(mndx: i32) -> i32 {
    let living = match mndx as i16 {
        PM_KOBOLD_ZOMBIE | PM_KOBOLD_MUMMY => PM_KOBOLD,
        PM_DWARF_ZOMBIE | PM_DWARF_MUMMY => PM_DWARF,
        PM_GNOME_ZOMBIE | PM_GNOME_MUMMY => PM_GNOME,
        PM_ORC_ZOMBIE | PM_ORC_MUMMY => PM_ORC,
        PM_ELF_ZOMBIE | PM_ELF_MUMMY => PM_ELF,
        PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_HUMAN_ZOMBIE | PM_HUMAN_MUMMY => PM_HUMAN,
        PM_GIANT_ZOMBIE | PM_GIANT_MUMMY => PM_GIANT,
        PM_ETTIN_ZOMBIE | PM_ETTIN_MUMMY => PM_ETTIN,
        _ => return mndx,
    };
    i32::from(living)
}

/// The zombie a corpse of monster type `pm` rises as, or `NON_PM`.
/// C: mon.c:zombie_form()
pub fn zombie_form(pm: &crate::tables::MonsterType) -> i32 {
    let zombie = match pm.symbol {
        S_KOBOLD => PM_KOBOLD_ZOMBIE,
        S_ORC => PM_ORC_ZOMBIE,
        S_GIANT if pm.index == i32::from(PM_ETTIN) => PM_ETTIN_ZOMBIE,
        S_GIANT => PM_GIANT_ZOMBIE,
        S_HUMAN | S_KOP if pm.is_elf() => PM_ELF_ZOMBIE,
        S_HUMAN | S_KOP => PM_HUMAN_ZOMBIE,
        S_HUMANOID if pm.is_dwarf() => PM_DWARF_ZOMBIE,
        S_GNOME => PM_GNOME_ZOMBIE,
        _ => NON_PM,
    };
    i32::from(zombie)
}

/// C `nonrotting_corpse()` (`eat.c`).
fn nonrotting_corpse(mnum: i32) -> bool {
    mnum == i32::from(PM_LIZARD)
        || mnum == i32::from(PM_LICHEN)
        || crate::tables::MONSTERS[mnum as usize].is_rider()
        || mnum == i32::from(PM_ACID_BLOB)
}

impl Game {
    fn obj(&self, id: ObjectId) -> &Obj {
        self.objs.get(id)
    }

    fn obj_mut(&mut self, id: ObjectId) -> &mut Obj {
        self.objs.get_mut(id)
    }

    fn otyp_class(&self, otyp: i16) -> &crate::tables::ObjectClass {
        &self.objects.classes[otyp as usize]
    }

    /// C `Blind || Hallucination`. The hero's intrinsics are not ported
    /// yet (Phase 5), so this is always false.
    fn blind_or_hallucinating(&self) -> bool {
        false
    }

    /// C `Role_if()`.
    fn role_is(&self, pm: i16) -> bool {
        self.urole.mnum == pm
    }

    /// Whether `obj` is Grimtooth, which is always poisoned.
    /// C: artifact.c:permapoisoned()
    pub fn permapoisoned(&self, obj: ObjectId) -> bool {
        i16::from(self.obj(obj).oartifact) == ART_GRIMTOOTH
    }

    /// C macro: obj.h:is_multigen()
    pub fn is_multigen(&self, obj: ObjectId) -> bool {
        let o = self.obj(obj);
        let skill = self.otyp_class(o.otyp).subtyp;
        o.oclass == WEAPON_CLASS && (-P_SHURIKEN..=-P_BOW).contains(&skill)
    }

    /// C macro: obj.h:is_poisonable()
    pub fn is_poisonable(&self, obj: ObjectId) -> bool {
        self.is_multigen(obj) || self.permapoisoned(obj)
    }

    /// C macro: obj.h:Is_pudding()
    fn is_pudding(otyp: i16) -> bool {
        matches!(
            otyp,
            GLOB_OF_GRAY_OOZE | GLOB_OF_BROWN_PUDDING | GLOB_OF_GREEN_SLIME | GLOB_OF_BLACK_PUDDING
        )
    }

    /// C macro: obj.h:Is_candle()
    pub(crate) fn is_candle(otyp: i16) -> bool {
        otyp == TALLOW_CANDLE || otyp == WAX_CANDLE
    }

    /// C macro: obj.h:Is_container()
    pub(crate) fn is_container(otyp: i16) -> bool {
        (LARGE_BOX..=BAG_OF_TRICKS).contains(&otyp)
    }

    /// C macro: obj.h:Is_mbag()
    pub(crate) fn is_mbag(otyp: i16) -> bool {
        otyp == BAG_OF_HOLDING || otyp == BAG_OF_TRICKS
    }

    fn material(&self, obj: ObjectId) -> u8 {
        self.otyp_class(self.obj(obj).otyp).material
    }

    /// C: mkobj.c:is_flammable()
    pub fn is_flammable(&self, obj: ObjectId) -> bool {
        let otyp = self.obj(obj).otyp;
        if Self::is_candle(otyp) {
            return false;
        }
        if self.otyp_class(otyp).oprop == FIRE_RES || otyp == WAN_FIRE {
            return false;
        }
        let omat = self.material(obj);
        (omat <= WOOD && omat != LIQUID) || omat == PLASTIC
    }

    /// C: mkobj.c:is_rottable()
    pub fn is_rottable(&self, obj: ObjectId) -> bool {
        let omat = self.material(obj);
        (omat <= WOOD && omat != LIQUID) || omat == DRAGON_HIDE
    }

    /// C macro: objclass.h:is_rustprone()
    pub fn is_rustprone(&self, obj: ObjectId) -> bool {
        self.material(obj) == IRON
    }

    /// C macro: objclass.h:is_crackable()
    pub fn is_crackable(&self, obj: ObjectId) -> bool {
        self.material(obj) == GLASS && self.obj(obj).oclass == ARMOR_CLASS
    }

    /// C macro: objclass.h:is_corrodeable()
    pub fn is_corrodeable(&self, obj: ObjectId) -> bool {
        let omat = self.material(obj);
        omat == COPPER || omat == IRON
    }

    /// C macro: objclass.h:is_damageable()
    pub fn is_damageable(&self, obj: ObjectId) -> bool {
        self.is_rustprone(obj)
            || self.is_flammable(obj)
            || self.is_rottable(obj)
            || self.is_corrodeable(obj)
            || self.is_crackable(obj)
    }

    /// Whether erosion shows in the object's name.
    /// C: objnam.c:erosion_matters()
    pub fn erosion_matters(&self, obj: ObjectId) -> bool {
        let o = self.obj(obj);
        match o.oclass {
            TOOL_CLASS => self.otyp_class(o.otyp).subtyp != P_NONE,
            WEAPON_CLASS | ARMOR_CLASS | BALL_CLASS | CHAIN_CLASS => true,
            _ => false,
        }
    }

    /// Whether a new object may start eroded or erodeproof.
    /// C: mkobj.c:may_generate_eroded()
    fn may_generate_eroded(&self, obj: ObjectId) -> bool {
        if self.moves <= 1 && !self.in_mklev {
            return false;
        }
        let o = self.obj(obj);
        if o.oerodeproof || !self.erosion_matters(obj) || !self.is_damageable(obj) {
            return false;
        }
        o.otyp != WORM_TOOTH && o.otyp != UNICORN_HORN && o.oartifact == 0
    }

    /// Randomly makes a new object eroded, erodeproof or greased.
    /// C: mkobj.c:mkobj_erosions()
    fn mkobj_erosions(&mut self, obj: ObjectId) {
        if !self.may_generate_eroded(obj) {
            return;
        }
        if self.rng.rn2(100) == 0 {
            self.obj_mut(obj).oerodeproof = true;
        } else {
            if self.rng.rn2(80) == 0
                && (self.is_flammable(obj) || self.is_rustprone(obj) || self.is_crackable(obj))
            {
                loop {
                    self.obj_mut(obj).oeroded += 1;
                    if !(self.obj(obj).oeroded < 3 && self.rng.rn2(9) == 0) {
                        break;
                    }
                }
            }
            if self.rng.rn2(80) == 0 && (self.is_rottable(obj) || self.is_corrodeable(obj)) {
                loop {
                    self.obj_mut(obj).oeroded2 += 1;
                    if !(self.obj(obj).oeroded2 < 3 && self.rng.rn2(9) == 0) {
                        break;
                    }
                }
            }
        }
        if self.rng.rn2(1000) == 0 {
            self.obj_mut(obj).greased = true;
        }
    }

    /// A random object type between `first` and `last` by probability, or
    /// any of them with equal chance if none has a probability.
    /// C: objnam.c:rnd_class()
    pub fn rnd_class(&mut self, first: i16, last: i16) -> i16 {
        if last > first {
            let sum: i32 = (first..=last)
                .map(|i| i32::from(self.otyp_class(i).prob))
                .sum();
            if sum == 0 {
                return self.rng.rn1(i32::from(last - first) + 1, i32::from(first)) as i16;
            }
            let mut x = self.rng.rnd(sum);
            for i in first..=last {
                x -= i32::from(self.otyp_class(i).prob);
                if x <= 0 {
                    return i;
                }
            }
        }
        if first == last { first } else { STRANGE_OBJECT }
    }

    /// A random object of class `oclass` (any class for `RANDOM_CLASS`,
    /// spellbooks other than the novel for [`SPBOOK_NO_NOVEL`]), possibly
    /// an artifact if `artif`.
    ///
    /// C reports a class whose probabilities lead outside it with
    /// impossible() and makes the class's first type.
    /// C: mkobj.c:mkobj()
    pub fn mkobj(&mut self, oclass: i8, artif: bool) -> ObjectId {
        let mut oclass = oclass;
        if oclass == RANDOM_CLASS {
            let uz = self.hero.level;
            let probs: &[ClassProbability] = if self.topology.is_named(uz, "rogue") {
                &ROGUE_PROBS
            } else if self.inhell() {
                &HELL_PROBS
            } else {
                &MKOBJ_PROBS
            };
            oclass = pick_class(&mut self.rng, probs);
        }
        let mut i;
        if oclass == SPBOOK_NO_NOVEL {
            i = self.rnd_class(
                self.objects.bases[SPBOOK_CLASS as usize] as i16,
                SPE_BLANK_PAPER,
            );
            oclass = SPBOOK_CLASS;
        } else {
            let mut prob = self
                .rng
                .rnd(i32::from(self.objects.oclass_prob_totals[oclass as usize]));
            i = self.objects.bases[oclass as usize] as i16;
            loop {
                prob -= i32::from(self.otyp_class(i).prob);
                if prob <= 0 {
                    break;
                }
                i += 1;
            }
        }
        if self.otyp_class(i).class != oclass || self.otyp_class(i).name.is_none() {
            i = self.objects.bases[oclass as usize] as i16;
        }
        self.mksobj(i, true, artif)
    }

    /// C: mkobj.c:mkobj_at()
    pub fn mkobj_at(&mut self, oclass: i8, x: i16, y: i16, artif: bool) -> ObjectId {
        let obj = self.mkobj(oclass, artif);
        self.place_object(obj, x, y);
        obj
    }

    /// C: mkobj.c:mksobj_at()
    pub fn mksobj_at(&mut self, otyp: i16, x: i16, y: i16, init: bool, artif: bool) -> ObjectId {
        let obj = self.mksobj(otyp, init, artif);
        self.place_object(obj, x, y);
        obj
    }

    /// Fills a new container with random contents.
    /// C: mkobj.c:mkbox_cnts()
    fn mkbox_cnts(&mut self, boxid: ObjectId) {
        self.obj_mut(boxid).cobj = None;
        let b = self.obj(boxid);
        let n = match b.otyp {
            ICE_BOX => 20,
            CHEST => {
                if b.olocked {
                    7
                } else {
                    5
                }
            }
            LARGE_BOX => {
                if b.olocked {
                    5
                } else {
                    3
                }
            }
            SACK | OILSKIN_SACK if self.moves <= 1 && !self.in_mklev => 0,
            SACK | OILSKIN_SACK | BAG_OF_HOLDING => 1,
            _ => 0,
        };
        let box_otyp = b.otyp;
        let mut n = self.rng.rn2(n + 1);
        while n > 0 {
            let otmp;
            if box_otyp == ICE_BOX {
                otmp = self.mksobj(CORPSE, true, false);
                self.obj_mut(otmp).age = 0;
                if self.obj(otmp).timed != 0 {
                    let arg = TimerArg::Object(otmp);
                    self.stop_timer(ROT_CORPSE, arg);
                    self.stop_timer(REVIVE_MON, arg);
                    self.stop_timer(SHRINK_GLOB, arg);
                }
            } else {
                let class = pick_class(&mut self.rng, &BOX_PROBS);
                otmp = self.mkobj(class, false);
                if self.obj(otmp).oclass == COIN_CLASS {
                    let difficulty = self.level_difficulty();
                    let quan = i64::from(self.rng.rnd(difficulty + 2) * self.rng.rnd(75));
                    self.obj_mut(otmp).quan = quan;
                    self.obj_mut(otmp).owt = self.weight(otmp) as u32;
                } else {
                    while self.obj(otmp).otyp == ROCK {
                        let otyp = self.rnd_class(DILITHIUM_CRYSTAL, LOADSTONE);
                        let o = self.obj_mut(otmp);
                        o.otyp = otyp;
                        if o.quan > 2 {
                            o.quan = 1;
                        }
                        self.obj_mut(otmp).owt = self.weight(otmp) as u32;
                    }
                }
                if box_otyp == BAG_OF_HOLDING {
                    if Self::is_mbag(self.obj(otmp).otyp) {
                        let o = self.obj_mut(otmp);
                        o.otyp = SACK;
                        o.spe = 0;
                        self.obj_mut(otmp).owt = self.weight(otmp) as u32;
                    } else {
                        while self.obj(otmp).otyp == WAN_CANCELLATION {
                            let otyp = self.rnd_class(WAN_LIGHT, WAN_LIGHTNING);
                            self.obj_mut(otmp).otyp = otyp;
                        }
                    }
                }
            }
            self.add_to_container(boxid, otmp);
            n -= 1;
        }
    }

    /// A random common monster type, preferably one that suits the level.
    /// C: mkobj.c:rndmonnum()
    pub fn rndmonnum(&mut self) -> i32 {
        self.rndmonnum_adj(0, 0)
    }

    /// [`Game::rndmonnum`] with the difficulty range shifted.
    /// C: mkobj.c:rndmonnum_adj()
    pub fn rndmonnum_adj(&mut self, minadj: i32, maxadj: i32) -> i32 {
        if let Some(ptr) = self.rndmonst_adj(minadj, maxadj) {
            return i32::from(ptr);
        }
        let excludeflags = G_UNIQ | G_NOGEN | if self.inhell() { G_NOHELL } else { G_HELL };
        loop {
            let i = self
                .rng
                .rn1(i32::from(SPECIAL_PM - LOW_PM), i32::from(LOW_PM));
            if self.monsters[i as usize].geno & excludeflags == 0 {
                return i;
            }
        }
    }

    /// Forgets what the hero knows about object `obj`'s description.
    /// C: mkobj.c:clear_dknown()
    fn clear_dknown(&mut self, obj: ObjectId) {
        let o = self.obj(obj);
        let otyp = o.otyp;
        let mut dknown = !DKNOWNS.contains(&o.oclass);
        if (ELVEN_SHIELD..=ORCISH_SHIELD).contains(&otyp)
            || otyp == SHIELD_OF_REFLECTION
            || self.otyp_class(otyp).merge
        {
            dknown = false;
        }
        if Self::is_pudding(otyp) {
            dknown = true;
        }
        self.obj_mut(obj).dknown = dknown;
    }

    /// Forgets what the hero knows about object `obj`.
    /// C: mkobj.c:unknow_object()
    pub fn unknow_object(&mut self, obj: ObjectId) {
        self.clear_dknown(obj);
        let uses_known = self.otyp_class(self.obj(obj).otyp).uses_known;
        let o = self.obj_mut(obj);
        o.bknown = false;
        o.rknown = false;
        o.cknown = false;
        o.lknown = false;
        o.tknown = false;
        o.known = !uses_known;
    }

    /// Initializes a new object of its type: quantity, enchantment,
    /// blessing, contents and so on. An artifact may replace it.
    /// C: mkobj.c:mksobj_init()
    fn mksobj_init(&mut self, obj: ObjectId, artif: bool) -> ObjectId {
        let mut obj = obj;
        let otyp = self.obj(obj).otyp;
        let let_ = self.otyp_class(otyp).class;
        match let_ {
            WEAPON_CLASS => {
                let quan = if self.is_multigen(obj) {
                    i64::from(self.rng.rn1(6, 6))
                } else {
                    1
                };
                self.obj_mut(obj).quan = quan;
                if self.rng.rn2(11) == 0 {
                    let spe = self.rne(3);
                    let blessed = self.rng.rn2(2) != 0;
                    let o = self.obj_mut(obj);
                    o.spe = spe as i8;
                    o.blessed = blessed;
                } else if self.rng.rn2(10) == 0 {
                    self.curse(obj);
                    let spe = -self.rne(3);
                    self.obj_mut(obj).spe = spe as i8;
                } else {
                    self.blessorcurse(obj, 10);
                }
                if self.is_poisonable(obj) && self.rng.rn2(100) == 0 {
                    self.obj_mut(obj).otrapped = true;
                }
                if artif && self.rng.rn2(20 + 10 * self.nartifact_exist()) == 0 {
                    obj = self.mk_artifact(obj, crate::artifact::A_NONE, 99, true);
                }
            }
            FOOD_CLASS => {
                self.obj_mut(obj).oeaten = 0;
                match otyp {
                    CORPSE => {
                        let mut tryct = 50;
                        loop {
                            let mndx = undead_to_corpse(self.rndmonnum());
                            self.obj_mut(obj).corpsenm = mndx;
                            tryct -= 1;
                            if !(u16::from(self.mvitals[mndx as usize].mvflags) & G_NOCORPSE != 0
                                && tryct > 0)
                            {
                                break;
                            }
                        }
                        if tryct == 0 {
                            self.obj_mut(obj).corpsenm = i32::from(PM_HUMAN);
                        }
                    }
                    EGG => {
                        self.obj_mut(obj).corpsenm = i32::from(NON_PM);
                        if self.rng.rn2(3) == 0 {
                            for _ in 0..200 {
                                let mndx = self.rndmonnum();
                                let mndx = self.can_be_hatched(mndx);
                                if mndx != i32::from(NON_PM) && !self.dead_species(mndx, true) {
                                    self.obj_mut(obj).corpsenm = mndx;
                                    break;
                                }
                            }
                        }
                    }
                    TIN => {
                        self.obj_mut(obj).corpsenm = i32::from(NON_PM);
                        if self.rng.rn2(6) == 0 {
                            self.set_tin_variety(obj, SPINACH_TIN);
                        } else {
                            for _ in 0..200 {
                                let mndx = undead_to_corpse(self.rndmonnum());
                                if self.monsters[mndx as usize].corpse_nutrition != 0
                                    && u16::from(self.mvitals[mndx as usize].mvflags) & G_NOCORPSE
                                        == 0
                                {
                                    self.obj_mut(obj).corpsenm = mndx;
                                    self.set_tin_variety(obj, RANDOM_TIN);
                                    break;
                                }
                            }
                        }
                        self.blessorcurse(obj, 10);
                    }
                    SLIME_MOLD => {
                        let fruit = self.context.current_fruit;
                        self.obj_mut(obj).spe = fruit as i8;
                        self.flags.made_fruit = true;
                    }
                    KELP_FROND => {
                        let quan = i64::from(self.rng.rnd(2));
                        self.obj_mut(obj).quan = quan;
                    }
                    CANDY_BAR => self.assign_candy_wrapper(obj),
                    _ => {}
                }
                if Self::is_pudding(otyp) {
                    let weight = self.otyp_class(otyp).weight;
                    let o = self.obj_mut(obj);
                    o.globby = true;
                    o.quan = 1;
                    o.owt = weight;
                    o.known = true;
                    o.dknown = true;
                    o.corpsenm = i32::from(PM_GRAY_OOZE + (otyp - GLOB_OF_GRAY_OOZE));
                    self.start_glob_timeout(obj, 0);
                } else if otyp != CORPSE
                    && otyp != MEAT_RING
                    && otyp != KELP_FROND
                    && self.rng.rn2(6) == 0
                {
                    self.obj_mut(obj).quan = 2;
                }
            }
            GEM_CLASS => {
                self.obj_mut(obj).corpsenm = 0;
                if otyp == LOADSTONE {
                    self.curse(obj);
                } else if otyp == ROCK {
                    let quan = i64::from(self.rng.rn1(6, 6));
                    self.obj_mut(obj).quan = quan;
                } else if otyp != LUCKSTONE && self.rng.rn2(6) == 0 {
                    self.obj_mut(obj).quan = 2;
                } else {
                    self.obj_mut(obj).quan = 1;
                }
            }
            TOOL_CLASS => self.mksobj_init_tool(obj, otyp),
            AMULET_CLASS => {
                if otyp == AMULET_OF_YENDOR {
                    self.context.made_amulet = true;
                }
                if self.rng.rn2(10) != 0
                    && (otyp == AMULET_OF_STRANGULATION
                        || otyp == AMULET_OF_CHANGE
                        || otyp == AMULET_OF_RESTFUL_SLEEP)
                {
                    self.curse(obj);
                } else {
                    self.blessorcurse(obj, 10);
                }
            }
            VENOM_CLASS | CHAIN_CLASS | BALL_CLASS => {}
            POTION_CLASS | SCROLL_CLASS => {
                if otyp != SCR_MAIL {
                    self.blessorcurse(obj, 4);
                }
            }
            SPBOOK_CLASS => {
                self.obj_mut(obj).usecount = 0;
                self.blessorcurse(obj, 17);
            }
            ARMOR_CLASS => {
                if self.rng.rn2(10) != 0
                    && (otyp == FUMBLE_BOOTS
                        || otyp == LEVITATION_BOOTS
                        || otyp == HELM_OF_OPPOSITE_ALIGNMENT
                        || otyp == GAUNTLETS_OF_FUMBLING
                        || self.rng.rn2(11) == 0)
                {
                    self.curse(obj);
                    let spe = -self.rne(3);
                    self.obj_mut(obj).spe = spe as i8;
                } else if self.rng.rn2(10) == 0 {
                    let blessed = self.rng.rn2(2) != 0;
                    let spe = self.rne(3);
                    let o = self.obj_mut(obj);
                    o.blessed = blessed;
                    o.spe = spe as i8;
                } else {
                    self.blessorcurse(obj, 10);
                }
                if artif && self.rng.rn2(40 + 10 * self.nartifact_exist()) == 0 {
                    obj = self.mk_artifact(obj, crate::artifact::A_NONE, 99, true);
                }
                let uz = self.hero.level;
                if self.role_is(PM_SAMURAI)
                    && self.obj(obj).otyp == SPLINT_MAIL
                    && (self.moves <= 1 || self.topology.in_quest(uz))
                {
                    let o = self.obj_mut(obj);
                    o.oerodeproof = true;
                    o.rknown = true;
                }
            }
            WAND_CLASS => {
                let spe = if otyp == WAN_WISHING {
                    1
                } else if otyp == WAN_STASIS {
                    self.rng.rn1(4, 3)
                } else {
                    let base = if self.otyp_class(otyp).dir == crate::objects::NODIR {
                        11
                    } else {
                        4
                    };
                    self.rng.rn1(5, base)
                };
                self.obj_mut(obj).spe = spe as i8;
                self.blessorcurse(obj, 17);
                self.obj_mut(obj).recharged = 0;
            }
            RING_CLASS => {
                if self.otyp_class(otyp).charged {
                    self.blessorcurse(obj, 3);
                    if self.rng.rn2(10) != 0 {
                        let sign = self.bcsign(obj);
                        let spe = if self.rng.rn2(10) != 0 && sign != 0 {
                            sign * self.rne(3)
                        } else if self.rng.rn2(2) != 0 {
                            self.rne(3)
                        } else {
                            -self.rne(3)
                        };
                        self.obj_mut(obj).spe = spe as i8;
                    }
                    if self.obj(obj).spe == 0 {
                        let spe = self.rng.rn2(4) - self.rng.rn2(3);
                        self.obj_mut(obj).spe = spe as i8;
                    }
                    if self.obj(obj).spe < 0 && self.rng.rn2(5) != 0 {
                        self.curse(obj);
                    }
                } else if self.rng.rn2(10) != 0
                    && (otyp == RIN_TELEPORTATION
                        || otyp == RIN_POLYMORPH
                        || otyp == RIN_AGGRAVATE_MONSTER
                        || otyp == RIN_HUNGER
                        || self.rng.rn2(9) == 0)
                {
                    self.curse(obj);
                }
            }
            ROCK_CLASS => {
                if otyp == STATUE {
                    let mndx = self.rndmonnum();
                    self.obj_mut(obj).corpsenm = mndx;
                    let difficulty = self.level_difficulty();
                    if !self.monsters[mndx as usize].verysmall()
                        && self.rng.rn2(difficulty / 2 + 10) > 10
                    {
                        let book = self.mkobj(SPBOOK_NO_NOVEL, false);
                        self.add_to_container(obj, book);
                    }
                }
            }
            COIN_CLASS => {}
            _ => panic!("mksobj tried to make type {otyp}, class {let_}."),
        }
        self.mkobj_erosions(obj);
        if self.permapoisoned(obj) {
            self.obj_mut(obj).otrapped = true;
        }
        obj
    }

    /// The tool part of [`Game::mksobj_init`].
    fn mksobj_init_tool(&mut self, obj: ObjectId, otyp: i16) {
        match otyp {
            TALLOW_CANDLE | WAX_CANDLE => {
                let cost = i64::from(self.otyp_class(otyp).cost);
                let quan = 1 + if self.rng.rn2(2) != 0 {
                    i64::from(self.rng.rn2(7))
                } else {
                    0
                };
                let o = self.obj_mut(obj);
                o.spe = 1;
                o.age = 20 * cost;
                o.lamplit = false;
                o.quan = quan;
                self.blessorcurse(obj, 5);
            }
            BRASS_LANTERN | OIL_LAMP => {
                let age = i64::from(self.rng.rn1(500, 1000));
                let o = self.obj_mut(obj);
                o.spe = 1;
                o.age = age;
                o.lamplit = false;
                self.blessorcurse(obj, 5);
            }
            MAGIC_LAMP => {
                let o = self.obj_mut(obj);
                o.spe = 1;
                o.lamplit = false;
                self.blessorcurse(obj, 2);
            }
            CHEST | LARGE_BOX | ICE_BOX | SACK | OILSKIN_SACK | BAG_OF_HOLDING => {
                if otyp == CHEST || otyp == LARGE_BOX {
                    let olocked = self.rng.rn2(5) != 0;
                    let otrapped = self.rng.rn2(10) == 0;
                    let tknown = otrapped && self.rng.rn2(100) == 0;
                    let o = self.obj_mut(obj);
                    o.olocked = olocked;
                    o.otrapped = otrapped;
                    o.tknown = tknown;
                }
                self.mkbox_cnts(obj);
            }
            EXPENSIVE_CAMERA | TINNING_KIT | MAGIC_MARKER => {
                let spe = self.rng.rn1(70, 30);
                self.obj_mut(obj).spe = spe as i8;
            }
            CAN_OF_GREASE => {
                let spe = self.rng.rn1(21, 5);
                self.obj_mut(obj).spe = spe as i8;
                self.blessorcurse(obj, 10);
            }
            CRYSTAL_BALL => {
                let spe = self.rng.rn1(5, 3);
                self.obj_mut(obj).spe = spe as i8;
                self.blessorcurse(obj, 2);
            }
            HORN_OF_PLENTY | BAG_OF_TRICKS => {
                let spe = self.rng.rn1(18, 3);
                self.obj_mut(obj).spe = spe as i8;
            }
            FIGURINE => {
                let mut tryct = 0;
                loop {
                    let mndx = self.rndmonnum_adj(5, 10);
                    self.obj_mut(obj).corpsenm = mndx;
                    let human = self.monsters[mndx as usize].is_human();
                    let again = tryct < 30;
                    tryct += 1;
                    if !(human && again) {
                        break;
                    }
                }
                self.blessorcurse(obj, 4);
            }
            BELL_OF_OPENING => self.obj_mut(obj).spe = 3,
            MAGIC_FLUTE | MAGIC_HARP | FROST_HORN | FIRE_HORN | DRUM_OF_EARTHQUAKE => {
                let spe = self.rng.rn1(5, 4);
                self.obj_mut(obj).spe = spe as i8;
            }
            _ => {}
        }
    }

    /// C `rne()` with the hero's level.
    fn rne(&mut self, x: i32) -> i32 {
        let ulevel = self.hero.ulevel;
        self.rng.rne(x, ulevel)
    }

    /// Makes an object of type `otyp`, initialized by its type with
    /// `init`, possibly an artifact with `artif`; it is free (on no list).
    /// C: mkobj.c:mksobj()
    pub fn mksobj(&mut self, otyp: i16, init: bool, artif: bool) -> ObjectId {
        let let_ = self.otyp_class(otyp).class;
        let o_id = self.next_ident();
        let obj = self.objs.insert(Obj {
            age: self.moves.max(1),
            o_id,
            quan: 1,
            oclass: let_,
            otyp,
            where_: OBJ_FREE,
            ..Obj::default()
        });
        self.unknow_object(obj);
        let o = self.obj_mut(obj);
        o.corpsenm = i32::from(NON_PM);
        o.lua_ref_cnt = 0;
        o.pickup_prev = false;

        let mut obj = obj;
        if init {
            obj = self.mksobj_init(obj, artif);
        }

        let o = self.obj(obj);
        let kind = if o.oclass == POTION_CLASS && o.otyp != POT_OIL {
            POT_WATER
        } else {
            o.otyp
        };
        if kind == CORPSE && self.obj(obj).corpsenm == i32::from(NON_PM) {
            let mut mndx = undead_to_corpse(self.rndmonnum());
            if u16::from(self.mvitals[mndx as usize].mvflags) & (G_NOCORPSE | G_GONE) != 0 {
                mndx = i32::from(self.urole.mnum);
            }
            self.obj_mut(obj).corpsenm = mndx;
        }
        if matches!(kind, CORPSE | STATUE | FIGURINE) {
            if self.obj(obj).corpsenm == i32::from(NON_PM) {
                let mndx = self.rndmonnum();
                self.obj_mut(obj).corpsenm = mndx;
            }
            let mndx = self.obj(obj).corpsenm;
            if mndx != i32::from(NON_PM) {
                let ptr = self.monsters[mndx as usize];
                let spe = if ptr.is_neuter() {
                    CORPSTAT_NEUTER
                } else if ptr.is_female() {
                    CORPSTAT_FEMALE
                } else if ptr.is_male() {
                    CORPSTAT_MALE
                } else if self.rng.rn2(2) != 0 {
                    CORPSTAT_FEMALE
                } else {
                    CORPSTAT_MALE
                };
                self.obj_mut(obj).spe = spe;
            }
        }
        match kind {
            CORPSE | STATUE | FIGURINE | EGG => {
                let id = self.obj(obj).corpsenm;
                self.set_corpsenm(obj, id);
            }
            BOULDER => self.obj_mut(obj).corpsenm = 0,
            POT_OIL => {
                let o = self.obj_mut(obj);
                o.age = MAX_OIL_IN_FLASK;
                o.corpsenm = 0;
            }
            POT_WATER | LEASH => self.obj_mut(obj).corpsenm = 0,
            SPE_NOVEL => {
                let mut novelidx = -1;
                let title = self.noveltitle(&mut novelidx);
                self.obj_mut(obj).corpsenm = novelidx;
                obj = self.oname(obj, title, ONAME_NO_FLAGS);
            }
            _ => {}
        }

        if self.otyp_class(otyp).unique && self.obj(obj).oartifact == 0 {
            obj = self.mk_artifact(obj, crate::artifact::A_NONE, 99, false);
        }
        self.obj_mut(obj).owt = self.weight(obj) as u32;
        obj
    }

    /// Sets the monster type of corpse, figurine, egg or tin `obj`, and
    /// restarts its timers.
    /// C: mkobj.c:set_corpsenm()
    pub fn set_corpsenm(&mut self, obj: ObjectId, id: i32) {
        let o = self.obj(obj);
        let old_id = o.corpsenm;
        let mut when = 0;
        if o.timed != 0 {
            if o.otyp == EGG {
                when = self.stop_timer(crate::timeout::HATCH_EGG, TimerArg::Object(obj));
            } else {
                self.obj_stop_timers(obj);
            }
        }
        let o = self.obj(obj);
        if o.otyp == CORPSE
            && o.oeaten != 0
            && self.monsters[old_id as usize].corpse_nutrition
                != self.monsters[id as usize].corpse_nutrition
        {
            let oeaten = i64::from(o.oeaten)
                * i64::from(self.monsters[id as usize].corpse_nutrition)
                / i64::from(self.monsters[old_id as usize].corpse_nutrition);
            self.obj_mut(obj).oeaten = oeaten as u32;
        }
        self.obj_mut(obj).corpsenm = id;
        match self.obj(obj).otyp {
            CORPSE => {
                self.start_corpse_timeout(obj);
                self.obj_mut(obj).owt = self.weight(obj) as u32;
            }
            FIGURINE => {
                let where_ = self.obj(obj).where_;
                assert!(
                    id == i32::from(NON_PM)
                        || self.dead_species(id, true)
                        || (where_ != OBJ_INVENT && where_ != OBJ_MINVENT),
                    "figurine transform timers are not ported yet"
                );
                self.obj_mut(obj).owt = self.weight(obj) as u32;
            }
            EGG => {
                if id != i32::from(NON_PM) && !self.dead_species(id, true) {
                    self.attach_egg_hatch_timeout(obj, when);
                }
            }
            _ => self.obj_mut(obj).owt = self.weight(obj) as u32,
        }
    }

    /// The turns after which a Rider's corpse revives.
    /// C: mkobj.c:rider_revival_time()
    pub fn rider_revival_time(&mut self, obj: ObjectId, retry: bool) -> i64 {
        let minturn = if retry {
            3
        } else if self.obj(obj).corpsenm == i32::from(PM_DEATH) {
            6
        } else {
            12
        };
        let mut when = minturn;
        while when < 67 {
            if self.rng.rn2(3) == 0 {
                break;
            }
            when += 1;
        }
        when
    }

    /// Starts the timer that makes corpse `body` rot away, revive or rise
    /// as a zombie.
    /// C: mkobj.c:start_corpse_timeout()
    pub fn start_corpse_timeout(&mut self, body: ObjectId) {
        let corpsenm = self.obj(body).corpsenm;
        if corpsenm == i32::from(PM_LIZARD) || corpsenm == i32::from(PM_LICHEN) {
            return;
        }
        let mut action = ROT_CORPSE;
        let rot_adjust = if self.in_mklev { 25 } else { 10 };
        let age = self.moves.max(1) - self.obj(body).age;
        let mut when = if age > ROT_AGE {
            i64::from(rot_adjust)
        } else {
            ROT_AGE - age
        };
        let ulevel = self.hero.ulevel;
        when += i64::from(self.rng.rnz(rot_adjust, ulevel) - rot_adjust);

        let ptr = self.monsters[corpsenm as usize];
        if ptr.is_rider() {
            action = REVIVE_MON;
            when = self.rider_revival_time(body, false);
        } else if ptr.symbol == S_TROLL {
            for age in 2..=TAINT_AGE {
                if self.rng.rn2(TROLL_REVIVE_CHANCE) == 0 {
                    action = REVIVE_MON;
                    when = age;
                    break;
                }
            }
        } else if self.zombify
            && zombie_form(&ptr) != i32::from(NON_PM)
            && self.obj(body).oeroded2 == 0
        {
            action = ZOMBIFY_MON;
            when = i64::from(self.rng.rn1(15, 5));
        }
        self.start_timer(when, TIMER_OBJECT, action, TimerArg::Object(body));
    }

    /// Starts the timer that shrinks glob `obj`, after `when` turns or a
    /// random 23 to 27.
    ///
    /// C reports a non-glob with impossible() and makes no timer.
    /// C: mkobj.c:start_glob_timeout()
    pub fn start_glob_timeout(&mut self, obj: ObjectId, when: i64) {
        if !self.obj(obj).globby {
            return;
        }
        if self.obj(obj).timed != 0 {
            self.stop_timer(SHRINK_GLOB, TimerArg::Object(obj));
        }
        let mut when = when;
        if when < 1 {
            when = 25 + i64::from(self.rng.rn2(5)) - 2;
        }
        self.start_timer(when, TIMER_OBJECT, SHRINK_GLOB, TimerArg::Object(obj));
    }

    /// The egg type monster type `mnum` hatches from, or `NON_PM`.
    /// C: mon.c:can_be_hatched()
    pub fn can_be_hatched(&mut self, mnum: i32) -> i32 {
        let mut mnum = mnum;
        if mnum == i32::from(PM_SCORPIUS) {
            mnum = i32::from(PM_SCORPION);
        }
        mnum = crate::mondata::little_to_big(mnum);
        if mnum == i32::from(PM_KILLER_BEE)
            || mnum == i32::from(PM_GARGOYLE)
            || (self.monsters[mnum as usize].lays_eggs()
                && (self.rng.rn2(77) == 0
                    || (mnum != i32::from(PM_QUEEN_BEE) && mnum != i32::from(PM_WINGED_GARGOYLE))))
        {
            mnum
        } else {
            i32::from(NON_PM)
        }
    }

    /// Whether monster type `m_idx` (or, for an `egg`, its young form) has
    /// been genocided.
    /// C: mon.c:dead_species()
    pub fn dead_species(&self, m_idx: i32, egg: bool) -> bool {
        if m_idx < i32::from(LOW_PM) {
            return true;
        }
        let alt_idx = if egg {
            crate::mondata::big_to_little(m_idx)
        } else {
            m_idx
        };
        let genod = |m: i32| u16::from(self.mvitals[m as usize].mvflags) & G_GENOD != 0;
        genod(m_idx) || genod(alt_idx)
    }

    /// Sets how tin `obj` was prepared (C `spe`), or makes it spinach.
    /// C: eat.c:set_tin_variety()
    pub fn set_tin_variety(&mut self, obj: ObjectId, forcetype: i32) {
        let mnum = self.obj(obj).corpsenm;
        let is_mnum = (0..i32::from(NUMMONS)).contains(&mnum);
        let r = if forcetype == SPINACH_TIN
            || (forcetype == HEALTHY_TIN
                // Empty or already spinach, or replace meat.
                && (mnum == i32::from(NON_PM)
                    || !self.monsters[mnum as usize].vegetarian()))
        {
            let o = self.obj_mut(obj);
            o.corpsenm = i32::from(NON_PM);
            o.spe = 1;
            return;
        } else if forcetype == HEALTHY_TIN {
            let mut r = self.tin_variety(obj, false);
            if !(0..TTSZ).contains(&r) {
                r = ROTTEN_TIN; // shouldn't happen
            }
            while (r == ROTTEN_TIN && !self.obj(obj).cursed) || !TIN_FODDER[r as usize] {
                r = self.rng.rn2(TTSZ - 1);
            }
            r
        } else if (0..TTSZ - 1).contains(&forcetype) {
            forcetype
        } else {
            let mut r = self.rng.rn2(TTSZ - 1);
            if r == ROTTEN_TIN && is_mnum && nonrotting_corpse(mnum) {
                r = HOMEMADE_TIN;
            }
            r
        };
        self.obj_mut(obj).spe = -(r + 1) as i8;
    }

    /// How tin `obj` was prepared, perhaps rolling one; `displ` only looks.
    /// C: eat.c:tin_variety()
    pub fn tin_variety(&mut self, obj: ObjectId, displ: bool) -> i32 {
        let o = self.obj(obj);
        let (mnum, spe, cursed, blessed) = (o.corpsenm, o.spe, o.cursed, o.blessed);
        let mut r = if spe == 1 {
            SPINACH_TIN
        } else if cursed {
            ROTTEN_TIN // always rotten if cursed
        } else if spe < 0 {
            -i32::from(spe) - 1 // remove the offset
        } else {
            self.rng.rn2(TTSZ - 1)
        };
        if !displ && r == HOMEMADE_TIN && !blessed && self.rng.rn2(7) == 0 {
            r = ROTTEN_TIN; // some homemade tins go bad
        }
        if r == ROTTEN_TIN && (0..i32::from(NUMMONS)).contains(&mnum) && nonrotting_corpse(mnum) {
            r = HOMEMADE_TIN; // lizards don't rot
        }
        r
    }

    /// Picks candy bar `obj`'s wrapper.
    /// C: read.c:assign_candy_wrapper()
    pub fn assign_candy_wrapper(&mut self, obj: ObjectId) {
        if self.obj(obj).otyp == CANDY_BAR {
            let spe = 1 + self.rng.rn2(CANDY_WRAPPERS - 1);
            self.obj_mut(obj).spe = spe as i8;
        }
    }

    /// A random novel's title; `novidx` -1 receives the choice, and a
    /// valid index chooses the title instead.
    /// C: do_name.c:noveltitle()
    pub fn noveltitle(&mut self, novidx: &mut i32) -> &'static str {
        let k = NOVELS.len() as i32;
        let mut j = self.rng.rn2(k);
        if *novidx == -1 {
            *novidx = j;
        } else if (0..k).contains(novidx) {
            j = *novidx;
        }
        NOVELS[j as usize]
    }

    /// C: mkobj.c:bcsign()
    pub fn bcsign(&self, obj: ObjectId) -> i32 {
        let o = self.obj(obj);
        i32::from(o.blessed) - i32::from(o.cursed)
    }

    /// Asserts that `obj` is in none of the states whose blessing and
    /// cursing effects are not ported yet: carried by the hero (luck, the
    /// wielded weapons) or lit.
    fn assert_bless_curse_ported(&self, obj: ObjectId) {
        let o = self.obj(obj);
        assert!(
            o.where_ != OBJ_INVENT && !o.lamplit,
            "blessing or cursing a carried or lit object is not ported yet"
        );
    }

    /// C: mkobj.c:bless()
    pub fn bless(&mut self, obj: ObjectId) {
        if self.obj(obj).oclass == COIN_CLASS {
            return;
        }
        self.assert_bless_curse_ported(obj);
        let o = self.obj_mut(obj);
        o.cursed = false;
        o.blessed = true;
        match o.otyp {
            BAG_OF_HOLDING => self.obj_mut(obj).owt = self.weight(obj) as u32,
            FIGURINE if o.timed != 0 => {
                self.stop_timer(crate::timeout::FIG_TRANSFORM, TimerArg::Object(obj));
            }
            _ => {}
        }
    }

    /// C: mkobj.c:curse()
    pub fn curse(&mut self, obj: ObjectId) {
        if self.obj(obj).oclass == COIN_CLASS {
            return;
        }
        self.assert_bless_curse_ported(obj);
        let o = self.obj_mut(obj);
        o.blessed = false;
        o.cursed = true;
        match o.otyp {
            BAG_OF_HOLDING => self.obj_mut(obj).owt = self.weight(obj) as u32,
            FIGURINE => {
                let (corpsenm, where_) = (o.corpsenm, o.where_);
                assert!(
                    corpsenm == i32::from(NON_PM)
                        || self.dead_species(corpsenm, true)
                        || where_ != OBJ_MINVENT,
                    "figurine transform timers are not ported yet"
                );
            }
            // C's book_cursed() only matters while the hero reads it.
            _ => {}
        }
    }

    /// C: mkobj.c:unbless()
    pub fn unbless(&mut self, obj: ObjectId) {
        self.assert_bless_curse_ported(obj);
        self.obj_mut(obj).blessed = false;
        if self.obj(obj).otyp == BAG_OF_HOLDING {
            self.obj_mut(obj).owt = self.weight(obj) as u32;
        }
    }

    /// C: mkobj.c:uncurse()
    pub fn uncurse(&mut self, obj: ObjectId) {
        self.assert_bless_curse_ported(obj);
        self.obj_mut(obj).cursed = false;
        let o = self.obj(obj);
        if o.otyp == BAG_OF_HOLDING {
            self.obj_mut(obj).owt = self.weight(obj) as u32;
        } else if o.otyp == FIGURINE && o.timed != 0 {
            self.stop_timer(crate::timeout::FIG_TRANSFORM, TimerArg::Object(obj));
        }
    }

    /// Randomly blesses or curses an uncursed object, with chance
    /// 1/`chance`.
    /// C: mkobj.c:blessorcurse()
    pub fn blessorcurse(&mut self, obj: ObjectId, chance: i32) {
        let o = self.obj(obj);
        if o.blessed || o.cursed {
            return;
        }
        if self.rng.rn2(chance) == 0 {
            if self.rng.rn2(2) == 0 {
                self.curse(obj);
            } else {
                self.bless(obj);
            }
        }
    }

    /// The object's weight, contents included.
    ///
    /// C reports a quantity below 1 with impossible() and returns 0.
    /// Partly eaten food needs `eaten_stat()` (Phase 7).
    /// C: mkobj.c:weight()
    pub fn weight(&self, obj: ObjectId) -> i32 {
        let o = self.obj(obj);
        let mut wt = self.otyp_class(o.otyp).weight as i32;
        if o.quan < 1 {
            return 0;
        }
        if o.globby {
            return o.owt as i32;
        }
        let ismnum = (0..i32::from(NUMMONS)).contains(&o.corpsenm);
        if Self::is_container(o.otyp) || o.otyp == STATUE {
            if o.otyp == STATUE && ismnum {
                let m = &self.monsters[o.corpsenm as usize];
                let msize = i32::from(m.size);
                let minwt = (msize + msize + 1) * 100;
                wt = (3 * m.corpse_weight as i32 / 2).max(minwt);
                wt *= o.quan as i32;
            }
            let mut cwt: i32 = self
                .objs
                .nobj_chain(o.cobj)
                .into_iter()
                .map(|c| self.weight(c))
                .sum();
            if o.otyp == BAG_OF_HOLDING {
                cwt = if o.cursed {
                    cwt * 2
                } else if o.blessed {
                    (cwt + 3) / 4
                } else {
                    (cwt + 1) / 2
                };
            }
            return wt + cwt;
        }
        if o.otyp == CORPSE && ismnum {
            let long_wt = o.quan * i64::from(self.monsters[o.corpsenm as usize].corpse_weight);
            let wt = long_wt.min(LARGEST_INT) as i32;
            return if o.oeaten != 0 {
                self.eaten_stat(wt, obj)
            } else {
                wt
            };
        } else if o.oclass == FOOD_CLASS && o.oeaten != 0 {
            return self.eaten_stat(o.quan as i32 * wt, obj);
        } else if o.oclass == COIN_CLASS {
            return (((o.quan + 50) / 100) as i32).max(1);
        } else if o.otyp == HEAVY_IRON_BALL && o.owt != 0 {
            return o.owt as i32;
        } else if o.otyp == CANDELABRUM_OF_INVOCATION && o.spe != 0 {
            return wt + i32::from(o.spe) * self.otyp_class(TALLOW_CANDLE).weight as i32;
        }
        if wt != 0 {
            wt * o.quan as i32
        } else {
            (o.quan as i32 + 1) >> 1
        }
    }

    /// Puts free object `obj` on the floor at (`x`, `y`): on top of the
    /// pile, or under any boulders there.
    ///
    /// C also updates vision for a boulder and the object's shop and
    /// ice timers, which are not ported yet.
    /// C: mkobj.c:place_object()
    pub fn place_object(&mut self, obj: ObjectId, x: i16, y: i16) {
        assert_eq!(self.obj(obj).where_, OBJ_FREE, "place_object: obj not free");
        let index = x as usize * crate::level::ROWNO + y as usize;
        let mut top = self.level.obj_at[index];
        self.obj_no_longer_held(obj);
        let otyp = self.obj(obj).otyp;
        if otyp == BOULDER && top.is_none_or(|t| self.obj(t).otyp != BOULDER) {
            self.block_point(x, y);
        }
        if let Some(t) = top
            && self.obj(t).otyp == BOULDER
            && otyp != BOULDER
        {
            let mut t = t;
            while let Some(next) = self.obj(t).nexthere
                && self.obj(next).otyp == BOULDER
            {
                t = next;
            }
            let below = self.obj(t).nexthere;
            self.obj_mut(obj).nexthere = below;
            self.obj_mut(t).nexthere = Some(obj);
        } else {
            self.obj_mut(obj).nexthere = top.take();
            self.level.obj_at[index] = Some(obj);
        }
        let fobj = self.level.objlist;
        let o = self.obj_mut(obj);
        o.ox = x;
        o.oy = y;
        o.where_ = OBJ_FLOOR;
        assert!(!o.no_charge, "shops are not ported yet");
        o.nobj = fobj;
        self.level.objlist = Some(obj);
        if self.obj(obj).timed != 0 {
            self.obj_timer_checks(obj, x, y, 0);
        }
    }

    /// Places a corridor boulder in `level` while the active `Game::level`
    /// is temporarily moved out to drive corridor generation.
    pub(crate) fn place_corridor_boulder(
        &mut self,
        level: &mut crate::level::Level,
        obj: ObjectId,
        x: i16,
        y: i16,
    ) {
        assert_eq!(self.obj(obj).where_, OBJ_FREE, "place_object: obj not free");
        assert_eq!(self.obj(obj).otyp, BOULDER);
        assert_eq!(self.obj(obj).timed, 0);
        let index = x as usize * crate::level::ROWNO + y as usize;
        let top = level.obj_at[index];
        self.obj_no_longer_held(obj);
        self.obj_mut(obj).nexthere = top;
        level.obj_at[index] = Some(obj);
        let fobj = level.objlist;
        let o = self.obj_mut(obj);
        o.ox = x;
        o.oy = y;
        o.where_ = OBJ_FLOOR;
        o.nobj = fobj;
        level.objlist = Some(obj);
        level.objects.push(crate::level::LevelObject {
            kind: crate::level::ObjectKind::Boulder,
            position: crate::level::Coord { x, y },
        });
    }

    /// Whether (`x`, `y`) is ice, or a raised drawbridge over ice.
    /// C: dbridge.c:is_ice()
    pub fn is_ice(&self, x: i16, y: i16) -> bool {
        let Ok(cell) = self.level.cell(crate::level::Coord { x, y }) else {
            return false;
        };
        cell.terrain == crate::level::Terrain::Ice
            || (cell.terrain == crate::level::Terrain::DrawbridgeUp
                && cell.doormask & DB_UNDER == DB_ICE)
    }

    /// Adjusts the rot timers of the objects at (`x`, `y`), and of those
    /// buried there with `do_buried`, for the ice there coming or going.
    /// C: mkobj.c:obj_ice_effects()
    pub fn obj_ice_effects(&mut self, x: i16, y: i16, do_buried: bool) {
        let here = self.level.obj_at[x as usize * crate::level::ROWNO + y as usize];
        for otmp in self.objs.nexthere_chain(here) {
            if self.objs.get(otmp).timed != 0 {
                self.obj_timer_checks(otmp, x, y, 0);
            }
        }
        if do_buried {
            for otmp in self.objs.nobj_chain(self.level.buriedobjlist) {
                let o = self.objs.get(otmp);
                if (o.ox, o.oy) == (x, y) && o.timed != 0 {
                    self.obj_timer_checks(otmp, x, y, 0);
                }
            }
        }
    }

    /// Slows a corpse's rot or revival while it lies on ice, and undoes
    /// that when it leaves (or when `force` is negative).
    /// C: mkobj.c:obj_timer_checks()
    pub fn obj_timer_checks(&mut self, obj: ObjectId, x: i16, y: i16, force: i32) {
        let o = self.obj(obj);
        let on_floor = o.where_ == OBJ_FLOOR;
        let buried = o.where_ == OBJ_BURIED;
        let arg = TimerArg::Object(obj);
        let mut action = ROT_CORPSE;
        let mut tleft = 0;
        let mut restart_timer = false;
        let on_ice_here = (on_floor || buried) && self.is_ice(x, y);
        if o.otyp == CORPSE && on_ice_here {
            tleft = self.stop_timer(action, arg);
            if tleft == 0 {
                action = REVIVE_MON;
                tleft = self.stop_timer(action, arg);
            }
            if tleft != 0 {
                let moves = self.moves;
                let o = self.obj_mut(obj);
                o.recharged = 1; // C `on_ice`
                tleft *= ROT_ICE_ADJUSTMENT;
                restart_timer = true;
                let age = moves - o.age;
                o.age = moves - age * ROT_ICE_ADJUSTMENT;
            }
        } else if force < 0 || (o.otyp == CORPSE && o.recharged != 0 && !on_ice_here) {
            tleft = self.stop_timer(action, arg);
            if tleft == 0 {
                action = REVIVE_MON;
                tleft = self.stop_timer(action, arg);
            }
            if tleft != 0 {
                let moves = self.moves;
                let o = self.obj_mut(obj);
                o.recharged = 0;
                tleft /= ROT_ICE_ADJUSTMENT;
                restart_timer = true;
                let age = moves - o.age;
                o.age += age * (ROT_ICE_ADJUSTMENT - 1) / ROT_ICE_ADJUSTMENT;
            }
        }
        if restart_timer {
            self.start_timer(tleft, TIMER_OBJECT, action, arg);
        }
    }

    /// Reverts a crysknife that nobody holds to a worm tooth, usually.
    /// C: do.c:obj_no_longer_held()
    pub fn obj_no_longer_held(&mut self, obj: ObjectId) {
        for content in self.objs.nobj_chain(self.obj(obj).cobj) {
            self.obj_no_longer_held(content);
        }
        if self.obj(obj).otyp == CRYSKNIFE && (!self.obj(obj).oerodeproof || self.rng.rn2(10) == 0)
        {
            // C calls costly_alteration(), which does nothing for a free,
            // unpaid-free object such as a new one.
            assert!(
                self.context.mon_moving || !self.obj(obj).unpaid,
                "costly_alteration() is not ported yet"
            );
            let o = self.obj_mut(obj);
            o.otyp = WORM_TOOTH;
            o.oerodeproof = false;
        }
    }

    /// Takes floor object `obj` off the floor.
    /// C: mkobj.c:remove_object()
    pub fn remove_object(&mut self, obj: ObjectId) {
        let o = self.obj(obj);
        assert_eq!(o.where_, OBJ_FLOOR, "remove_object: not on floor");
        let index = o.ox as usize * crate::level::ROWNO + o.oy as usize;
        let mut head = self.level.obj_at[index];
        self.extract_nexthere(obj, &mut head);
        self.level.obj_at[index] = head;
        let mut fobj = self.level.objlist;
        self.extract_nobj(obj, &mut fobj);
        self.level.objlist = fobj;
        if self.obj(obj).otyp == BOULDER {
            let (x, y) = (self.obj(obj).ox, self.obj(obj).oy);
            self.recalc_block_point(x, y);
        }
        if self.obj(obj).timed != 0 {
            let (x, y) = (self.obj(obj).ox, self.obj(obj).oy);
            self.obj_timer_checks(obj, x, y, 0);
        }
    }

    /// Takes `obj` off whatever list it is on.
    /// C: mkobj.c:obj_extract_self()
    pub fn obj_extract_self(&mut self, obj: ObjectId) {
        let o = self.obj(obj);
        match o.where_ {
            OBJ_FREE | OBJ_LUAFREE | OBJ_DELETED => {}
            OBJ_FLOOR => self.remove_object(obj),
            OBJ_CONTAINED => {
                let container = o.ocontainer.expect("contained object has a container");
                let mut head = self.obj(container).cobj;
                self.extract_nobj(obj, &mut head);
                self.obj_mut(container).cobj = head;
                self.container_weight(container);
                self.obj_mut(obj).ocontainer = None;
            }
            OBJ_MINVENT => {
                let mon = o.ocarry.expect("carried object has a carrier");
                let mut head = self.monsts.get(mon).minvent;
                self.extract_nobj(obj, &mut head);
                self.monsts.get_mut(mon).minvent = head;
                self.obj_mut(obj).ocarry = None;
            }
            OBJ_MIGRATING => {
                let mut head = self.migrating_objs;
                self.extract_nobj(obj, &mut head);
                self.migrating_objs = head;
            }
            OBJ_BURIED => {
                let mut head = self.level.buriedobjlist;
                self.extract_nobj(obj, &mut head);
                self.level.buriedobjlist = head;
            }
            OBJ_ONBILL => {
                let mut head = self.billobjs;
                self.extract_nobj(obj, &mut head);
                self.billobjs = head;
            }
            OBJ_INVENT => panic!("freeinv() is not ported yet"),
            where_ => panic!("obj_extract_self, where={where_}"),
        }
    }

    /// Unlinks `obj` from the `nobj` list at `head`, freeing it.
    /// C: mkobj.c:extract_nobj()
    pub fn extract_nobj(&mut self, obj: ObjectId, head: &mut Option<ObjectId>) {
        let mut prev: Option<ObjectId> = None;
        let mut curr = *head;
        while let Some(c) = curr {
            if c == obj {
                let next = self.obj(c).nobj;
                match prev {
                    Some(p) => self.obj_mut(p).nobj = next,
                    None => *head = next,
                }
                break;
            }
            prev = curr;
            curr = self.obj(c).nobj;
        }
        assert!(curr.is_some(), "extract_nobj: object lost");
        let o = self.obj_mut(obj);
        o.where_ = OBJ_FREE;
        o.nobj = None;
    }

    /// Unlinks `obj` from the `nexthere` list at `head`.
    /// C: mkobj.c:extract_nexthere()
    pub fn extract_nexthere(&mut self, obj: ObjectId, head: &mut Option<ObjectId>) {
        let mut prev: Option<ObjectId> = None;
        let mut curr = *head;
        while let Some(c) = curr {
            if c == obj {
                let next = self.obj(c).nexthere;
                match prev {
                    Some(p) => self.obj_mut(p).nexthere = next,
                    None => *head = next,
                }
                break;
            }
            prev = curr;
            curr = self.obj(c).nexthere;
        }
        assert!(curr.is_some(), "extract_nexthere: object lost");
        self.obj_mut(obj).nexthere = None;
    }

    /// Gives free object `obj` to monster `mon`, merging it into a stack
    /// it has if possible; true if it merged (and `obj` is gone).
    /// C: mkobj.c:add_to_minv()
    pub fn add_to_minv(&mut self, mon: MonsterId, obj: ObjectId) -> bool {
        assert_eq!(self.obj(obj).where_, OBJ_FREE, "add_to_minv: obj not free");
        for otmp in self.objs.nobj_chain(self.monsts.get(mon).minvent) {
            if self.merged(otmp, obj).is_some() {
                return true;
            }
        }
        let head = self.monsts.get(mon).minvent;
        let o = self.obj_mut(obj);
        o.where_ = OBJ_MINVENT;
        o.ocarry = Some(mon);
        o.nobj = head;
        self.monsts.get_mut(mon).minvent = Some(obj);
        false
    }

    /// Puts free object `obj` into `container`, merging it into a stack
    /// there if possible, and returns the object it ended up as. The
    /// container's weight is not updated.
    /// C: mkobj.c:add_to_container()
    pub fn add_to_container(&mut self, container: ObjectId, obj: ObjectId) -> ObjectId {
        assert_eq!(
            self.obj(obj).where_,
            OBJ_FREE,
            "add_to_container: obj not free"
        );
        let cwhere = self.obj(container).where_;
        if cwhere != OBJ_INVENT && cwhere != OBJ_MINVENT {
            self.obj_no_longer_held(obj);
        }
        for otmp in self.objs.nobj_chain(self.obj(container).cobj) {
            if let Some(merged) = self.merged(otmp, obj) {
                return merged;
            }
        }
        let head = self.obj(container).cobj;
        let o = self.obj_mut(obj);
        o.where_ = OBJ_CONTAINED;
        o.ocontainer = Some(container);
        o.nobj = head;
        self.obj_mut(container).cobj = Some(obj);
        obj
    }

    /// Makes an object that migrates to the next monster made with the
    /// `M2_*` flags `mflags2`.
    /// C: mkobj.c:mksobj_migr_to_species()
    pub(crate) fn mksobj_migr_to_species(
        &mut self,
        otyp: i16,
        mflags2: u64,
        init: bool,
        artif: bool,
    ) -> ObjectId {
        const MIGR_TO_SPECIES: i64 = 4096;
        let otmp = self.mksobj(otyp, init, artif);
        self.add_to_migration(otmp);
        let o = self.objs.get_mut(otmp);
        o.owornmask = MIGR_TO_SPECIES;
        // C `migr_species`, an alias of `corpsenm`.
        o.corpsenm = mflags2 as i32;
        otmp
    }

    /// Sends free object `obj` to the migrating list, from the hero's level.
    /// C: mkobj.c:add_to_migration()
    pub fn add_to_migration(&mut self, obj: ObjectId) {
        let o = self.obj(obj);
        assert_eq!(o.where_, OBJ_FREE, "add_to_migration: obj not free");
        // C: maybe_reset_pick(), for a container being unlocked (Phase
        // 7.4.5).
        let (head, uz) = (self.migrating_objs, self.hero.level);
        let o = self.obj_mut(obj);
        o.no_charge = false;
        o.where_ = OBJ_MIGRATING;
        o.nobj = head;
        o.omigr_from_dnum = uz.dungeon;
        o.omigr_from_dlevel = uz.level;
        self.migrating_objs = Some(obj);
    }

    /// Buries free object `obj`.
    /// C: mkobj.c:add_to_buried()
    pub fn add_to_buried(&mut self, obj: ObjectId) {
        assert_eq!(
            self.obj(obj).where_,
            OBJ_FREE,
            "add_to_buried: obj not free"
        );
        let head = self.level.buriedobjlist;
        let o = self.obj_mut(obj);
        o.where_ = OBJ_BURIED;
        o.nobj = head;
        self.level.buriedobjlist = Some(obj);
    }

    /// Recomputes `obj`'s weight and that of the containers it is in.
    /// C: mkobj.c:container_weight()
    pub fn container_weight(&mut self, obj: ObjectId) {
        let wt = self.weight(obj) as u32;
        self.obj_mut(obj).owt = wt;
        if self.obj(obj).where_ == OBJ_CONTAINED {
            let container = self.obj(obj).ocontainer.expect("contained");
            self.container_weight(container);
        }
    }

    /// Whether free object `obj` can join stack `otmp`.
    /// C: invent.c:mergable()
    pub fn mergable(&self, otmp: ObjectId, obj: ObjectId) -> bool {
        let (a, b) = (self.obj(otmp), self.obj(obj));
        if otmp == obj
            || b.otyp != a.otyp
            || b.nomerge
            || a.nomerge
            || !self.otyp_class(b.otyp).merge
        {
            return false;
        }
        if b.oclass == COIN_CLASS {
            return true;
        }
        if b.cursed != a.cursed || b.blessed != a.blessed {
            return false;
        }
        if b.how_lost == LOST_EXPLODING || a.how_lost == LOST_EXPLODING {
            return false;
        }
        if a.how_lost != LOST_NONE && b.how_lost != a.how_lost {
            return false;
        }
        if b.globby {
            return true;
        }
        let blind = self.blind_or_hallucinating();
        if b.unpaid != a.unpaid
            || b.spe != a.spe
            || b.no_charge != a.no_charge
            || b.obroken != a.obroken
            || b.otrapped != a.otrapped
            || b.lamplit != a.lamplit
        {
            return false;
        }
        if b.oclass == FOOD_CLASS && (b.oeaten != a.oeaten || b.oeroded != a.oeroded) {
            return false;
        }
        if b.dknown != a.dknown
            || (b.bknown != a.bknown && !self.role_is(PM_CLERIC) && blind)
            || b.oeroded != a.oeroded
            || b.oeroded2 != a.oeroded2
            || b.greased != a.greased
        {
            return false;
        }
        if self.erosion_matters(obj)
            && (b.oerodeproof != a.oerodeproof || (b.rknown != a.rknown && blind))
        {
            return false;
        }
        if matches!(b.otyp, CORPSE | EGG | TIN) && b.corpsenm != a.corpsenm {
            return false;
        }
        if (b.otyp == EGG && (b.timed != 0 || a.timed != 0))
            || (b.otyp == CORPSE
                && a.corpsenm >= i32::from(LOW_PM)
                && self.monsters[a.corpsenm as usize].is_reviver())
        {
            return false;
        }
        if Self::is_candle(b.otyp) && b.age / 25 != a.age / 25 {
            return false;
        }
        if b.otyp == POT_OIL && b.lamplit {
            return false;
        }
        assert!(!b.unpaid, "same_price() is not ported yet");
        fn extra(o: &Obj) -> Option<&OExtra> {
            o.oextra.as_deref()
        }
        let has_omonst = |o: &Obj| extra(o).is_some_and(|x| x.omonst.is_some());
        let has_omid = |o: &Obj| extra(o).is_some_and(|x| x.omid != 0);
        if has_omonst(b) || has_omid(b) || has_omonst(a) || has_omid(a) {
            return false;
        }
        fn name(o: &Obj) -> &str {
            extra(o).and_then(|x| x.oname.as_deref()).unwrap_or("")
        }
        let (bname, aname) = (name(b), name(a));
        if (bname.len() != aname.len()
            && ((!bname.is_empty() && !aname.is_empty()) || b.otyp == CORPSE))
            || (!bname.is_empty()
                && !aname.is_empty()
                && aname.as_bytes()[..bname.len().min(aname.len())]
                    != bname.as_bytes()[..bname.len().min(aname.len())])
        {
            return false;
        }
        fn mailcmd(o: &Obj) -> Option<&str> {
            extra(o).and_then(|x| x.omailcmd.as_deref())
        }
        if mailcmd(b) != mailcmd(a) {
            return false;
        }
        if b.otyp == SCR_MAIL && b.spe > 0 && (b.o_id % 2) != (a.o_id % 2) {
            return false;
        }
        if b.oartifact != a.oartifact {
            return false;
        }
        if b.known != a.known && blind {
            return false;
        }
        true
    }

    /// Merges free object `obj` into stack `otmp` if they are mergable,
    /// freeing `obj`, and returns the stack it became.
    ///
    /// C also merges globs, which have no source before Phase 9.1.
    /// C: invent.c:merged()
    pub fn merged(&mut self, otmp: ObjectId, obj: ObjectId) -> Option<ObjectId> {
        if !self.mergable(otmp, obj) {
            return None;
        }
        let b = self.obj(obj).clone();
        assert!(!b.globby, "merging globs is Phase 9.1");
        let a = self.obj_mut(otmp);
        if !b.lamplit {
            a.age = (a.age * a.quan + b.age * b.quan) / (a.quan + b.quan);
        }
        a.quan += b.quan;
        if a.oclass == COIN_CLASS {
            a.bknown = false;
        }
        self.obj_mut(otmp).owt = self.weight(otmp) as u32;
        let aname = self
            .obj(otmp)
            .oextra
            .as_ref()
            .and_then(|x| x.oname.as_ref());
        if aname.is_none()
            && let Some(name) = b.oextra.as_ref().and_then(|x| x.oname.clone())
        {
            self.oname(otmp, &name, ONAME_SKIP_INVUPD);
        }
        self.obj_extract_self(obj);
        if b.pickup_prev && self.obj(otmp).where_ == OBJ_INVENT {
            self.obj_mut(otmp).pickup_prev = true;
        }
        if b.lamplit {
            self.obj_merge_light_sources(obj, otmp);
        }
        if b.timed != 0 {
            self.obj_stop_timers(obj);
        }
        let cleric = self.role_is(PM_CLERIC);
        let a = self.obj_mut(otmp);
        let mut discovered = false;
        if b.known != a.known {
            a.known = true;
            discovered = true;
        }
        if b.rknown != a.rknown {
            a.rknown = true;
            if a.oerodeproof {
                discovered = true;
            }
        }
        if b.bknown != a.bknown {
            a.bknown = true;
            if !cleric {
                discovered = true;
            }
        }
        if b.bypass {
            a.bypass = true;
        }
        let carried = a.where_ == OBJ_INVENT;
        let tell = discovered
            && a.where_ == OBJ_INVENT
            && b.how_lost != LOST_THROWN
            && a.how_lost != LOST_THROWN;
        if b.owornmask != 0 && carried {
            // #adjust merging wielded stacks: the better slot wins.
            let both = self.obj(otmp).owornmask | b.owornmask;
            let wmask = [W_WEP, W_SWAPWEP, W_QUIVER]
                .into_iter()
                .find(|w| both & w != 0)
                .expect("merging strangely worn items");
            if self.obj(otmp).owornmask & !wmask != 0 {
                self.setnotworn(Some(otmp));
            }
            self.setworn(Some(otmp), wmask);
            self.setnotworn(Some(obj));
        }
        if tell {
            self.pline("You learn more about your items by comparing them.");
        }
        let otmp = self
            .obfree(obj, Some(otmp))
            .expect("the merged stack survives");
        Some(otmp)
    }

    /// Merges a floor object into a compatible stack at the same location.
    /// C: invent.c:stackobj()
    pub fn stackobj(&mut self, object: ObjectId) {
        let position = self.obj(object);
        let index = position.ox as usize * crate::level::ROWNO + position.oy as usize;
        for other in self.objs.nexthere_chain(self.level.obj_at[index]) {
            if other != object && self.merged(object, other).is_some() {
                break;
            }
        }
    }

    /// Frees object `obj`, which is on no list. When it was merged into
    /// stack `merge` and its id gives a higher shop price, the stack takes
    /// its id; returns `merge`'s id after that.
    ///
    /// C also settles a shop bill and frees contents, which creation never
    /// reaches.
    /// C: shk.c:obfree()
    pub fn obfree(&mut self, obj: ObjectId, merge: Option<ObjectId>) -> Option<ObjectId> {
        let o = self.dealloc_obj(obj);
        assert!(
            !o.unpaid && o.cobj.is_none(),
            "freeing an object on a bill or with contents is not ported yet"
        );
        let merge = merge?;
        if self.oid_price_adjustment(&o, o.o_id)
            > self.oid_price_adjustment(self.obj(merge), self.obj(merge).o_id)
        {
            self.change_o_id(merge, obj);
            return Some(obj);
        }
        Some(merge)
    }

    /// Frees object `obj`, which is on no list, removes it from the store
    /// and returns it. A Lua script that still refers to it then sees no
    /// object, as C's `OBJ_LUAFREE` makes it.
    ///
    /// C also forgets an object thrown, kicked, being eaten or just split;
    /// none of those exist yet. C stages the memory on a deletion list,
    /// which has no visible effect.
    /// C: mkobj.c:dealloc_obj()
    pub fn dealloc_obj(&mut self, obj: ObjectId) -> Obj {
        let o = self.obj(obj);
        assert!(
            (o.where_ == OBJ_FREE || o.where_ == OBJ_LUAFREE)
                && o.nobj.is_none()
                && o.cobj.is_none(),
            "dealloc_obj: obj not free"
        );
        if o.timed != 0 {
            self.obj_stop_timers(obj);
        }
        assert!(
            !self.obj(obj).lamplit,
            "light sources on objects are not ported yet"
        );
        let o = self.obj_mut(obj);
        if o.otyp == BOULDER {
            o.corpsenm = 0; // C `next_boulder`
        }
        let oid = o.o_id;
        let split = &mut self.context.objsplit;
        if oid == split.parent_oid || oid == split.child_oid {
            split.parent_oid = 0;
            split.child_oid = 0;
        }
        if self.obj(obj).lua_ref_cnt != 0 {
            // C keeps it as OBJ_LUAFREE for the script's references, which
            // then see no object; the port marks those references instead.
            for slot in self.lua_obj_slots.iter_mut().flatten() {
                if *slot == Some(obj) {
                    *slot = None;
                }
            }
            self.obj_mut(obj).where_ = OBJ_LUAFREE;
        }
        self.objs.remove(obj)
    }

    /// 1 if a shop charges more for unidentified `obj` given id `oid`.
    /// C: shk.c:oid_price_adjustment()
    pub fn oid_price_adjustment(&self, obj: &Obj, oid: u32) -> i32 {
        let class = self.otyp_class(obj.otyp);
        if !(obj.dknown && class.name_known) && (obj.oclass != GEM_CLASS || class.material != GLASS)
        {
            i32::from(oid.is_multiple_of(4))
        } else {
            0
        }
    }

    /// Gives object `old` the id `new`, as C does by assigning `o_id`,
    /// and repoints every link to it: its list, its contents' back-links,
    /// its carrier's weapon and its timers.
    pub fn change_o_id(&mut self, old: ObjectId, new: ObjectId) {
        let repoint = |link: &mut Option<ObjectId>| {
            if *link == Some(old) {
                *link = Some(new);
            }
        };
        let o = self.obj(old).clone();
        // The list head or predecessor that points at the object.
        let head: Option<ObjectId> = match o.where_ {
            OBJ_FLOOR => self.level.objlist,
            OBJ_CONTAINED => self.obj(o.ocontainer.expect("contained")).cobj,
            OBJ_MINVENT => self.monsts.get(o.ocarry.expect("carried")).minvent,
            OBJ_MIGRATING => self.migrating_objs,
            OBJ_BURIED => self.level.buriedobjlist,
            OBJ_ONBILL => self.billobjs,
            OBJ_INVENT => self.invent,
            _ => None,
        };
        if let Some(prev) = self
            .objs
            .nobj_chain(head)
            .into_iter()
            .find(|&p| self.obj(p).nobj == Some(old))
        {
            repoint(&mut self.obj_mut(prev).nobj);
        }
        match o.where_ {
            OBJ_FLOOR => {
                repoint(&mut self.level.objlist);
                let index = o.ox as usize * crate::level::ROWNO + o.oy as usize;
                let pile = self.level.obj_at[index];
                if let Some(prev) = self
                    .objs
                    .nexthere_chain(pile)
                    .into_iter()
                    .find(|&p| self.obj(p).nexthere == Some(old))
                {
                    repoint(&mut self.obj_mut(prev).nexthere);
                }
                repoint(&mut self.level.obj_at[index]);
            }
            OBJ_CONTAINED => {
                let container = o.ocontainer.expect("contained");
                repoint(&mut self.obj_mut(container).cobj);
            }
            OBJ_MINVENT => {
                let mon = self.monsts.get_mut(o.ocarry.expect("carried"));
                repoint(&mut mon.minvent);
                repoint(&mut mon.mw);
            }
            OBJ_MIGRATING => repoint(&mut self.migrating_objs),
            OBJ_BURIED => repoint(&mut self.level.buriedobjlist),
            OBJ_ONBILL => repoint(&mut self.billobjs),
            OBJ_INVENT => repoint(&mut self.invent),
            _ => {}
        }
        for content in self.objs.nobj_chain(o.cobj) {
            self.obj_mut(content).ocontainer = Some(new);
        }
        for timer in &mut self.timers {
            if timer.arg == TimerArg::Object(old) {
                timer.arg = TimerArg::Object(new);
            }
        }
        for slot in self.lua_obj_slots.iter_mut().flatten() {
            if *slot == Some(old) {
                *slot = Some(new);
            }
        }
        self.objs.rekey(old, new);
    }

    /// Copies `obj1`'s name, monster, mail command and monster id to
    /// `obj2`.
    /// C: mkobj.c:copy_oextra()
    pub fn copy_oextra(&mut self, obj2: ObjectId, obj1: ObjectId) {
        let Some(x1) = self.obj(obj1).oextra.as_deref().cloned() else {
            return;
        };
        self.obj_mut(obj2)
            .oextra
            .get_or_insert_with(Default::default);
        if let Some(name) = &x1.oname {
            self.oname(obj2, name, ONAME_SKIP_INVUPD);
        }
        let x2 = self.obj_mut(obj2).oextra.as_mut().expect("just made");
        if let Some(omonst) = x1.omonst {
            let mut copy = omonst.clone();
            copy.nmon = None;
            // C copies the mextra through copy_mextra().
            x2.omonst = Some(copy);
        }
        if x1.omailcmd.is_some() {
            x2.omailcmd = x1.omailcmd;
        }
        if x1.omid != 0 {
            x2.omid = x1.omid;
        }
    }

    /// Splits `num` objects off stack `obj` into a new stack right after it
    /// on its list, which is returned.
    /// C: mkobj.c:splitobj()
    pub fn splitobj(&mut self, obj: ObjectId, num: i64) -> ObjectId {
        let o = self.obj(obj).clone();
        assert!(
            o.cobj.is_none() && num > 0 && o.quan > num,
            "splitobj [num={num} quan={}]",
            o.quan
        );
        let mut new = o.clone();
        new.oextra = None;
        let oid = self.nextoid(obj, &new);
        new.o_id = oid;
        new.timed = 0;
        new.lamplit = false;
        new.owornmask = 0;
        new.quan = num;
        new.lua_ref_cnt = 0;
        new.pickup_prev = false;
        if new.where_ == OBJ_LUAFREE {
            new.where_ = OBJ_FREE;
        }
        let otmp = self.objs.insert(new);
        self.obj_mut(obj).quan -= num;
        self.obj_mut(obj).owt = self.weight(obj) as u32;
        self.obj_mut(otmp).owt = self.weight(otmp) as u32;
        self.context.objsplit.parent_oid = o.o_id;
        self.context.objsplit.child_oid = oid;
        self.obj_mut(obj).nobj = Some(otmp);
        if o.where_ == OBJ_FLOOR {
            self.obj_mut(obj).nexthere = Some(otmp);
        }
        assert!(!o.unpaid, "splitbill() is not ported yet");
        self.copy_oextra(otmp, obj);
        if let Some(x) = self.obj_mut(otmp).oextra.as_mut() {
            x.omid = 0;
        }
        if o.timed != 0 {
            self.obj_split_timers(obj, otmp);
        }
        if o.lamplit {
            self.obj_split_light_source(obj, otmp);
        }
        otmp
    }

    /// Merges carried or contained `obj` with the stack it was last split
    /// from, or that was split from it: the whole stack, if so.
    /// C: mkobj.c:unsplitobj()
    pub fn unsplitobj(&mut self, obj: ObjectId) -> Option<ObjectId> {
        let o = self.obj(obj);
        let list = match o.where_ {
            OBJ_INVENT => self.invent,
            OBJ_CONTAINED => self.obj(o.ocontainer.expect("a container")).cobj,
            _ => return None,
        };
        let split = &self.context.objsplit;
        let (parent_oid, child_oid) = (split.parent_oid, split.child_oid);
        if o.o_id != child_oid && o.o_id != parent_oid {
            return None;
        }
        let list = self.objs.nobj_chain(list);
        let find = |oid| list.iter().copied().find(|&o| self.obj(o).o_id == oid);
        let (parent, child) = (find(parent_oid)?, find(child_oid)?);
        self.merged(parent, child)
    }

    /// The id for a stack split off `oldobj` that keeps its shop price,
    /// advancing the id counter past it.
    /// C: mkobj.c:nextoid()
    fn nextoid(&mut self, oldobj: ObjectId, newobj: &Obj) -> u32 {
        let mut trylimit = 256;
        let mut oid = self.context.ident.wrapping_sub(1);
        let old = self.obj(oldobj);
        let olddif = self.oid_price_adjustment(old, old.o_id);
        loop {
            oid = oid.wrapping_add(1);
            if oid == 0 {
                oid += 1;
            }
            let newdif = self.oid_price_adjustment(newobj, oid);
            trylimit -= 1;
            if newdif == olddif || trylimit < 0 {
                break;
            }
        }
        self.context.ident = oid;
        self.next_ident();
        oid
    }

    /// Makes a corpse or statue (`objtype`) at (`x`, `y`), of monster type
    /// `ptr` if given, with the gender and historic bits of
    /// `corpstatflags` (C `CORPSTAT_*`).
    ///
    /// C also places it at random for (0, 0) and records a dead monster's
    /// traits; those come with level and monster death code.
    /// C: mkobj.c:mkcorpstat()
    pub fn mkcorpstat(
        &mut self,
        objtype: i16,
        ptr: Option<i16>,
        x: i16,
        y: i16,
        corpstatflags: i8,
    ) -> ObjectId {
        assert!(x != 0 || y != 0, "rloco() is not ported yet");
        let init = corpstatflags & CORPSTAT_INIT != 0;
        let otmp = self.mksobj_at(objtype, x, y, init, false);
        let norevive = self.mkcorpstat_norevive;
        let o = self.obj_mut(otmp);
        o.spe = corpstatflags & CORPSTAT_SPE_VAL;
        o.oeroded2 = u8::from(norevive);
        if let Some(ptr) = ptr {
            let old_corpsenm = self.obj(otmp).corpsenm;
            self.obj_mut(otmp).corpsenm = i32::from(ptr);
            self.obj_mut(otmp).owt = self.weight(otmp) as u32;
            let special = |game: &Self, num: i32| {
                num >= 0
                    && (num == i32::from(PM_LIZARD)
                        || num == i32::from(PM_LICHEN)
                        || game.monsters[num as usize].symbol == S_TROLL
                        || game.monsters[num as usize].is_rider())
            };
            if self.obj(otmp).otyp == CORPSE
                && (self.zombify || special(self, old_corpsenm) || special(self, i32::from(ptr)))
            {
                self.obj_stop_timers(otmp);
                self.start_corpse_timeout(otmp);
            }
        }
        otmp
    }

    /// Gold at (`x`, `y`): `amount` pieces, or a random amount for the
    /// level, added to any gold already there.
    /// C: mkobj.c:mkgold()
    pub fn mkgold(&mut self, amount: i64, x: i16, y: i16) -> ObjectId {
        let gold = self.g_at(x, y);
        let mut amount = amount;
        if amount <= 0 {
            let depth = self.topology.depth(self.hero.level);
            let mul = i64::from(self.rng.rnd(30 / (12 - depth).max(2)));
            let difficulty = self.level_difficulty();
            amount = 1 + i64::from(self.rng.rnd(difficulty + 2)) * mul;
        }
        let gold = match gold {
            Some(gold) => {
                self.obj_mut(gold).quan += amount;
                gold
            }
            None => {
                let gold = self.mksobj_at(GOLD_PIECE, x, y, true, false);
                self.obj_mut(gold).quan = amount;
                gold
            }
        };
        self.obj_mut(gold).owt = self.weight(gold) as u32;
        gold
    }

    /// The gold on the floor at (`x`, `y`), if any.
    /// C: invent.c:g_at()
    pub fn g_at(&self, x: i16, y: i16) -> Option<ObjectId> {
        let index = x as usize * crate::level::ROWNO + y as usize;
        self.objs
            .nexthere_chain(self.level.obj_at[index])
            .into_iter()
            .find(|&o| self.obj(o).oclass == COIN_CLASS)
    }
}

//! What monsters wear (`worn.c`), as far as making a monster needs it:
//! putting on the best armor it carries, and the speed and properties that
//! armor gives.

use crate::game::{Game, MonsterId, ObjectId};
use crate::tables::ids::*;

/// C `MSLOW`, `MFAST`: a monster's speed state.
pub const MSLOW: u8 = 1;
pub const MFAST: u8 = 2;

/// C `res_to_mr()` (`prop.h`): a resistance property as a `MR_*` bit.
fn res_to_mr(r: u8) -> u16 {
    if (FIRE_RES..=STONE_RES).contains(&r) {
        1 << (r - 1)
    } else {
        0
    }
}

impl Game {
    fn armcat(&self, obj: ObjectId) -> Option<i8> {
        let o = self.objs.get(obj);
        (o.oclass == ARMOR_CLASS).then(|| self.objects.classes[o.otyp as usize].subtyp)
    }

    /// C `w_blocks()` (`worn.c`): the property `obj` blocks when worn in
    /// `mask`.
    fn w_blocks(&self, obj: ObjectId, mask: i64) -> u8 {
        let o = self.objs.get(obj);
        if o.otyp == MUMMY_WRAPPING && mask & W_ARMC != 0 {
            INVIS
        } else if o.otyp == CORNUTHAUM && mask & W_ARMH != 0 && self.urole.mnum != PM_WIZARD {
            CLAIRVOYANT
        } else if i16::from(o.oartifact) == ART_EYES_OF_THE_OVERWORLD && mask & W_TOOL != 0 {
            BLINDED
        } else {
            0
        }
    }

    /// Sets monster `mon`'s speed after a change of `adjust` (-4 to 2),
    /// counting worn speed boots.
    ///
    /// C also reports a speed change the hero sees; vision is not ported
    /// yet, so the hero sees none.
    /// C: worn.c:mon_adjust_speed()
    pub fn mon_adjust_speed(&mut self, mon: MonsterId, adjust: i32) {
        let m = self.monsts.get_mut(mon);
        match adjust {
            2 => m.permspeed = MFAST,
            1 => m.permspeed = if m.permspeed == MSLOW { 0 } else { MFAST },
            -1 => m.permspeed = if m.permspeed == MFAST { 0 } else { MSLOW },
            -2 => m.permspeed = MSLOW,
            -3 | -4 if m.permspeed == MFAST => m.permspeed = 0,
            _ => {}
        }
        let minvent = m.minvent;
        let boots = self.objs.nobj_chain(minvent).into_iter().any(|o| {
            let obj = self.objs.get(o);
            obj.owornmask != 0 && self.objects.classes[obj.otyp as usize].oprop == FAST
        });
        let m = self.monsts.get_mut(mon);
        m.mspeed = if boots { MFAST } else { m.permspeed };
    }

    /// Updates monster `mon`'s properties for armor `obj` put on (`on`) or
    /// taken off.
    ///
    /// C also redraws a monster whose visibility changed; display is not
    /// ported yet.
    /// C: worn.c:update_mon_extrinsics()
    pub fn update_mon_extrinsics(&mut self, mon: MonsterId, obj: ObjectId, on: bool) {
        let otyp = self.objs.get(obj).otyp;
        let oprop = self.objects.classes[otyp as usize].oprop;
        let altprop = if otyp == ALCHEMY_SMOCK {
            POISON_RES + ACID_RES - oprop
        } else {
            0
        };
        let mut which = oprop;
        if which != 0 || altprop != 0 {
            loop {
                if on {
                    match which {
                        INVIS => {
                            let m = self.monsts.get_mut(mon);
                            m.minvis = !m.invis_blkd;
                        }
                        FAST => self.mon_adjust_speed(mon, 0),
                        ANTIMAGIC | REFLECTING | PROTECTION | CLAIRVOYANT | STEALTH | TELEPAT
                        | LEVITATION | FLYING | WWALKING | DISPLACED | FUMBLING | JUMPING => {}
                        _ => self.monsts.get_mut(mon).mextrinsics |= res_to_mr(which),
                    }
                } else {
                    match which {
                        INVIS => {
                            let m = self.monsts.get_mut(mon);
                            m.minvis = m.perminvis;
                        }
                        FAST => self.mon_adjust_speed(mon, 0),
                        FIRE_RES..=STONE_RES => {
                            let minvent = self.monsts.get(mon).minvent;
                            let still = self.objs.nobj_chain(minvent).into_iter().any(|o| {
                                let other = self.objs.get(o);
                                let oprop = self.objects.classes[other.otyp as usize].oprop;
                                let alt = if other.otyp == ALCHEMY_SMOCK {
                                    POISON_RES + ACID_RES - oprop
                                } else {
                                    0
                                };
                                o != obj && other.owornmask != 0 && (oprop == which || alt == which)
                            });
                            if !still {
                                self.monsts.get_mut(mon).mextrinsics &= !res_to_mr(which);
                            }
                        }
                        _ => {}
                    }
                }
                if altprop != 0 && which != altprop {
                    which = altprop;
                    continue;
                }
                break;
            }
        }
        if self.w_blocks(obj, !0) == INVIS {
            let m = self.monsts.get_mut(mon);
            m.invis_blkd = on;
            m.minvis = if on { false } else { m.perminvis };
        }
    }

    /// Extra preference for armor beyond its armor class (speed boots).
    /// C: worn.c:extra_pref()
    pub fn extra_pref(&self, mon: MonsterId, obj: ObjectId) -> i32 {
        if self.objs.get(obj).otyp == SPEED_BOOTS && self.monsts.get(mon).permspeed != MFAST {
            20
        } else {
            0
        }
    }

    /// 1 if monster `mon`'s race may wear `obj` against the usual rules
    /// (hobbits in elven armor), else 0.
    /// C: worn.c:racial_exception()
    pub fn racial_exception(&self, mon: MonsterId, obj: ObjectId) -> i32 {
        let otyp = self.objs.get(obj).otyp;
        let elven = matches!(
            otyp,
            ELVEN_LEATHER_HELM | ELVEN_MITHRIL_COAT | ELVEN_CLOAK | ELVEN_SHIELD | ELVEN_BOOTS
        );
        i32::from(self.monsts.get(mon).data == PM_HOBBIT && elven)
    }

    /// Whether `obj` gives light without burning: worn gold dragon scales
    /// or Sunsword.
    /// C: artifact.c:artifact_light()
    pub fn artifact_light(&self, obj: ObjectId) -> bool {
        let o = self.objs.get(obj);
        ((o.otyp == GOLD_DRAGON_SCALE_MAIL || o.otyp == GOLD_DRAGON_SCALES)
            && o.owornmask & W_ARM != 0)
            || i16::from(o.oartifact) == ART_SUNSWORD
    }

    /// Has monster `mon` put on the best armor it carries, slot by slot.
    /// C: worn.c:m_dowear()
    pub fn m_dowear(&mut self, mon: MonsterId, creation: bool) {
        let ptr = self.monsters[self.monsts.get(mon).data as usize];
        if ptr.verysmall() || ptr.nohands() || ptr.is_animal() {
            return;
        }
        if ptr.mindless()
            && (!creation || (ptr.symbol != S_MUMMY && ptr.index != i32::from(PM_SKELETON)))
        {
            return;
        }
        self.m_dowear_type(mon, W_AMUL, creation, false);
        let can_wear_armor = !ptr.cantweararm();
        if can_wear_armor && self.monsts.get(mon).misc_worn_check & W_ARM == 0 {
            self.m_dowear_type(mon, W_ARMU, creation, false);
        }
        let wrapping_allowed = ptr.humanoid()
            && (MZ_SMALL..=MZ_HUGE).contains(&ptr.size)
            && !ptr.noncorporeal()
            && ptr.symbol != S_CENTAUR
            && ptr.index != i32::from(PM_WINGED_GARGOYLE)
            && ptr.index != i32::from(PM_MARILITH);
        if can_wear_armor || wrapping_allowed {
            self.m_dowear_type(mon, W_ARMC, creation, false);
        }
        self.m_dowear_type(mon, W_ARMH, creation, false);
        let bimanual_weapon = self.monsts.get(mon).mw.is_some_and(|w| {
            let o = self.objs.get(w);
            (o.oclass == WEAPON_CLASS || o.oclass == TOOL_CLASS)
                && self.objects.classes[o.otyp as usize].big
        });
        if !bimanual_weapon {
            self.m_dowear_type(mon, W_ARMS, creation, false);
        }
        self.m_dowear_type(mon, W_ARMG, creation, false);
        if !ptr.slithy() && ptr.symbol != S_CENTAUR {
            self.m_dowear_type(mon, W_ARMF, creation, false);
        }
        self.m_dowear_type(mon, W_ARM, creation, !can_wear_armor);
    }

    /// Has monster `mon` put on its best item for slot `flag`.
    ///
    /// C also has a monster take time and announces it outside level
    /// creation, and lights Sunsword; those come with the code that needs
    /// them.
    /// C: worn.c:m_dowear_type()
    fn m_dowear_type(&mut self, mon: MonsterId, flag: i64, creation: bool, racialexception: bool) {
        assert!(
            creation,
            "putting on armor after creation is not ported yet"
        );
        let m = self.monsts.get(mon).clone();
        if m.mfrozen != 0 {
            return;
        }
        let ptr = self.monsters[m.data as usize];
        let old = self.which_armor(mon, flag);
        if let Some(old) = old {
            let o = self.objs.get(old);
            if o.cursed || (flag == W_AMUL && o.otyp != AMULET_OF_GUARDING) {
                return;
            }
        }
        let mut best = old;
        for obj in self.objs.nobj_chain(m.minvent) {
            let o = self.objs.get(obj);
            let armcat = self.armcat(obj);
            match flag {
                W_AMUL => {
                    if o.oclass != AMULET_CLASS
                        || !matches!(
                            o.otyp,
                            AMULET_OF_LIFE_SAVING | AMULET_OF_REFLECTION | AMULET_OF_GUARDING
                        )
                    {
                        continue;
                    }
                    if best.is_none() || o.otyp != AMULET_OF_GUARDING {
                        best = Some(obj);
                        if o.otyp != AMULET_OF_GUARDING {
                            break;
                        }
                    }
                    continue;
                }
                W_ARMU => {
                    if armcat != Some(ARM_SHIRT) {
                        continue;
                    }
                }
                W_ARMC => {
                    if armcat != Some(ARM_CLOAK) {
                        continue;
                    }
                    if ptr.size > MZ_HUMAN && o.otyp != MUMMY_WRAPPING {
                        continue;
                    }
                    if m.minvis && self.w_blocks(obj, W_ARMC) == INVIS && !creation {
                        continue;
                    }
                }
                W_ARMH => {
                    if armcat != Some(ARM_HELM) {
                        continue;
                    }
                    if o.otyp == HELM_OF_OPPOSITE_ALIGNMENT && (m.ispriest || m.isminion) {
                        continue;
                    }
                    let class = &self.objects.classes[o.otyp as usize];
                    let flimsy = class.material <= LEATHER || o.otyp == RUBBER_HOSE;
                    if ptr.has_horns() && !flimsy {
                        continue;
                    }
                }
                W_ARMS => {
                    if armcat != Some(ARM_SHIELD) {
                        continue;
                    }
                }
                W_ARMG => {
                    if armcat != Some(ARM_GLOVES) {
                        continue;
                    }
                }
                W_ARMF => {
                    if armcat != Some(ARM_BOOTS) {
                        continue;
                    }
                }
                W_ARM => {
                    if armcat != Some(ARM_SUIT) {
                        continue;
                    }
                    if racialexception && self.racial_exception(mon, obj) < 1 {
                        continue;
                    }
                }
                _ => {}
            }
            if o.owornmask != 0 {
                continue;
            }
            if let Some(b) = best
                && self.arm_bonus_of(b) + self.extra_pref(mon, b)
                    >= self.arm_bonus_of(obj) + self.extra_pref(mon, obj)
            {
                continue;
            }
            best = Some(obj);
        }
        let Some(best) = best else { return };
        if Some(best) == old {
            return;
        }
        let b = self.objs.get(best);
        let autocurse = (b.otyp == HELM_OF_OPPOSITE_ALIGNMENT || b.otyp == DUNCE_CAP) && !b.cursed;
        if let Some(old) = old {
            self.objs.get_mut(old).owornmask = 0;
            self.update_mon_extrinsics(mon, old, false);
            assert!(
                !self.objs.get(old).lamplit,
                "light sources on armor are not ported yet"
            );
        }
        self.monsts.get_mut(mon).misc_worn_check |= flag;
        self.objs.get_mut(best).owornmask |= flag;
        if autocurse {
            self.curse(best);
        }
        assert!(
            !(self.artifact_light(best) && !self.objs.get(best).lamplit),
            "begin_burn() is not ported yet"
        );
        self.update_mon_extrinsics(mon, best, true);
    }

    /// C `ARM_BONUS()`.
    fn arm_bonus_of(&self, obj: ObjectId) -> i32 {
        let o = self.objs.get(obj);
        let a_ac = i32::from(self.objects.classes[o.otyp as usize].oc1);
        a_ac + i32::from(o.spe) - i32::from(o.oeroded.max(o.oeroded2)).min(a_ac)
    }
}

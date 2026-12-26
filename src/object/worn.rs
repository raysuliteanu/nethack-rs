// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from worn.c, mondata.c, weapon.c, mon.c,
// mkobj.c and artifact.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! What monsters and the hero wear (`worn.c`): putting on the best armor a
//! monster carries, and the speed and properties that armor gives.
//! C: worn.c

use crate::game::Catalog;
use crate::game::Context;
use crate::game::{Game, HeroExtras, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::object::ObjectStore;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::DamageType;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// The hero's equipment slots, in C's order.
/// C: worn[]
const WORN_MASKS: [WornSlots; 16] = [
    W_ARM, W_ARMC, W_ARMH, W_ARMS, W_ARMG, W_ARMF, W_ARMU, W_RINGL, W_RINGR, W_WEP, W_SWAPWEP,
    W_QUIVER, W_AMUL, W_TOOL, W_BALL, W_CHAIN,
];

/// A monster's speed state.
/// C: MSLOW, MFAST
pub(crate) const MSLOW: u8 = 1;
pub(crate) const MFAST: u8 = 2;

/// The hero's worn and wielded objects: the C globals `body_armor`, `cloak`,
/// `helmet`, `shield`, `gloves`, `boots`, `shirt`, `amulet`, `left_ring`, `right_ring`,
/// `blindfold`, `skin`, `weapon`, `swap_weapon`, `quiver`, `ball` and `chain`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroWorn {
    /// C: uarm
    pub body_armor: Option<ObjectId>,
    /// C: uarmc
    pub cloak: Option<ObjectId>,
    /// C: uarmh
    pub helmet: Option<ObjectId>,
    /// C: uarms
    pub shield: Option<ObjectId>,
    /// C: uarmg
    pub gloves: Option<ObjectId>,
    /// C: uarmf
    pub boots: Option<ObjectId>,
    /// C: uarmu
    pub shirt: Option<ObjectId>,
    /// C: uamul
    pub amulet: Option<ObjectId>,
    /// C: uleft
    pub left_ring: Option<ObjectId>,
    /// C: uright
    pub right_ring: Option<ObjectId>,
    /// C: ublindf
    pub blindfold: Option<ObjectId>,
    /// Dragon armor that is part of a hero turned dragon.
    /// C: uskin
    pub skin: Option<ObjectId>,
    /// C: uwep
    pub weapon: Option<ObjectId>,
    /// C: uswapwep
    pub swap_weapon: Option<ObjectId>,
    /// C: uquiver
    pub quiver: Option<ObjectId>,
    /// C: uball
    pub ball: Option<ObjectId>,
    /// C: uchain
    pub chain: Option<ObjectId>,
}

/// A resistance property as a `MR_*` bit.
/// C macro: prop.h:res_to_mr()
pub(crate) fn resistance_to_monster_resistance(r: u8) -> u16 {
    if (FIRE_RES..=STONE_RES).contains(&r) {
        1 << (r - 1)
    } else {
        0
    }
}

impl Game {
    /// Sets monster `monster`'s speed after a change of `adjust` (-4 to 2),
    /// counting worn speed boots.
    pub(crate) fn monster_adjust_speed(&mut self, monster: MonsterId, adjust: i32) {
        self.monster_changes_speed(monster, adjust, None, false);
    }

    /// Changes monster `monster`'s speed by `adjust` (-4 to 2), which the hero
    /// learns about `object` from if it shows, unless `silently`.
    /// C: worn.c:mon_adjust_speed()
    pub(crate) fn monster_changes_speed(
        &mut self,
        monster: MonsterId,
        adjust: i32,
        object: Option<ObjectId>,
        silently: bool,
    ) {
        let m = self.monsters.get_mut(monster);
        let old_speed = m.speed;
        match adjust {
            2 => m.permanent_speed = MFAST,
            1 => m.permanent_speed = if m.permanent_speed == MSLOW { 0 } else { MFAST },
            -1 => m.permanent_speed = if m.permanent_speed == MFAST { 0 } else { MSLOW },
            -2 => m.permanent_speed = MSLOW,
            -3 | -4 if m.permanent_speed == MFAST => m.permanent_speed = 0,
            _ => {}
        }
        let inventory = m.inventory;
        let boots = self.objects.object_chain(inventory).into_iter().any(|o| {
            let object = self.objects.get(o);
            !object.worn_mask.is_empty()
                && self.catalog.object_types.types[object.kind.index()].property == FAST
        });
        let m = self.monsters.get_mut(monster);
        m.speed = if boots { MFAST } else { m.permanent_speed };
        let speed = m.speed;
        // No message if monster is immobile (temp or perm) or unseen.
        let immobile = m.frozen_timeout != 0 || m.sleeping;
        let petrifying = adjust == -3;
        if silently
            || self.level_generation.making_level
            || matches!(adjust, 2 | -2 | -4)
            || (speed == old_speed && !petrifying)
            || self.monsters.monster_type_of(&self.catalog, monster).speed == 0
            || immobile
            || !self.can_see_monster(monster)
        {
            return;
        }
        // Fast to slow (skipping intermediate state) or vice versa.
        let much = if speed + old_speed == MFAST + MSLOW {
            "much "
        } else {
            ""
        };
        let how = if petrifying {
            // Mimic the player's petrification countdown.
            self.flags.verbose.then(|| "is slowing down.".to_owned())
        } else if adjust > 0 || speed == MFAST {
            Some(format!("is suddenly moving {much}faster."))
        } else {
            Some(format!("seems to be moving {much}slower."))
        };
        if let Some(how) = how {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} {how}"));
        }
        // Might discover an object if we see the speed change happen.
        if let Some(object) = object {
            self.learn_wand(object);
        }
    }

    /// Whether monster `monster` resists element `property` (C `FIRE_RES` to
    /// `STONE_RES`): by nature, intrinsically, or by what it wields,
    /// wears or carries.
    /// C: mondata.c:Resists_Elem()
    pub(crate) fn resists_element(&self, monster: MonsterId, property: u8) -> bool {
        use nethack_data::tables::ids::{
            ACID_RES, ALCHEMY_SMOCK, POISON_RES, W_ACCESSORY, W_ARMC, W_ARMOR, W_WEP,
        };
        let m = self.monsters.get(monster);
        let resistance_mask = 1u16 << (property - 1);
        // C mon_resistancebits()
        let bits = u16::from(self.catalog.monster_types[m.species.index()].resists)
            | m.extrinsics
            | m.intrinsics;
        if bits & resistance_mask != 0 {
            return true;
        }
        // C damage type AD_FIRE to AD_STON.
        let damage_type = DamageType(property + 1);
        // Resistance from a wielded artifact.
        if let Some(w) = m.weapon
            && self.objects.get(w).artifact != 0
            && self.objects.defends(&self.catalog, damage_type, w)
        {
            return true;
        }
        // From what it wears or carries; monsters wield only weapons.
        let slot_mask = W_ARMOR | W_ACCESSORY | W_WEP;
        for id in self.objects.object_chain(m.inventory) {
            let o = self.objects.get(id);
            if (o.worn_mask.intersects(slot_mask)
                && self.catalog.object_types.types[o.kind.index()].property == property)
                || (o.worn_mask.contains(W_ARMC)
                    && o.kind == ALCHEMY_SMOCK
                    && (property == POISON_RES || property == ACID_RES))
                || (o.artifact != 0
                    && self
                        .objects
                        .defends_when_carried(&self.catalog, damage_type, id))
            {
                return true;
            }
        }
        false
    }

    /// Takes object `object` out of monster `monster`'s inventory, unwearing and
    /// unwielding it.
    /// C: worn.c:extract_from_minvent()
    /// C: weapon.c:mwepgone()
    /// C: weapon.c:setmnotwielded()
    /// C: mon.c:check_gear_next_turn()
    pub(crate) fn extract_from_monster_inventory(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        do_extrinsics: bool,
    ) {
        use nethack_data::tables::ids::{W_ARM, W_WEP};
        let o = self.objects.get(object);
        // C reports an object not in a monster's inventory with impossible().
        assert_eq!(
            o.location,
            crate::object::OBJ_MINVENT,
            "the object is in a monster's inventory; C reports others with impossible()"
        );
        let unworn_mask = o.worn_mask;
        if unworn_mask.contains(W_ARM) && o.lit && self.objects.artifact_light(object) {
            self.end_burn(object, false);
        }
        self.extract_object(object);
        self.objects.get_mut(object).worn_mask = WornSlots::empty();
        if !unworn_mask.is_empty() {
            if self.monsters.get(monster).hit_points >= 1 && do_extrinsics {
                self.update_monster_extrinsics(monster, object, false, false);
            }
            let m = self.monsters.get_mut(monster);
            m.worn_mask &= !unworn_mask;
            // Wear other gear next move, without waiting for a pickup.
            m.worn_mask |= WornSlots::SPECIAL;
        }
        self.object_no_longer_held(object);
        if unworn_mask.contains(W_WEP) {
            self.monster_stops_wielding(monster);
        }
    }

    /// Monster `monster` stops wielding `object`, if any.
    /// C: weapon.c:setmnotwielded()
    pub(crate) fn set_not_wielded(&mut self, monster: MonsterId, object: Option<ObjectId>) {
        let Some(object) = object else {
            return;
        };
        if self.objects.artifact_light(object) && self.objects.get(object).lit {
            self.end_burn(object, false);
            if self.can_see_monster(monster) {
                let what = self.object_name(object);
                let what = self.catalog.the_upper(&mut self.program, &what);
                let name = crate::object::names::grammar::possessive(&self.monster_name(monster));
                let hand = self.monsters.monster_body_part(
                    &self.catalog,
                    monster,
                    crate::monster::body_parts::HAND,
                );
                let stops = self.objects.object_tense(&self.catalog, object, "stop");
                self.print_message(&format!("{what} in {name} {hand} {stops} shining."));
            }
        }
        let m = self.monsters.get_mut(monster);
        if m.weapon == Some(object) {
            m.weapon = None;
        }
        self.objects.get_mut(object).worn_mask &= !nethack_data::tables::ids::W_WEP;
    }

    /// Frees everything monster `monster` carries, uncreating its artifacts if
    /// `uncreate_artifacts`.
    /// C: mkobj.c:discard_minvent()
    pub(crate) fn discard_monster_inventory(
        &mut self,
        monster: MonsterId,
        uncreate_artifacts: bool,
    ) {
        while let Some(object) = self.monsters.get(monster).inventory {
            self.extract_from_monster_inventory(monster, object, true);
            if uncreate_artifacts && self.objects.get(object).artifact != 0 {
                let name = self
                    .objects
                    .get(object)
                    .extensions
                    .as_ref()
                    .and_then(|x| x.name.clone())
                    .unwrap_or_default();
                self.objects.artifact_exists(
                    &mut self.catalog,
                    object,
                    &name,
                    false,
                    nethack_data::tables::ids::ONAME_NO_FLAGS,
                );
            }
            self.free_object_tree(object);
        }
    }

    /// Updates monster `monster`'s properties for armor `object` put on (`on`) or
    /// taken off.
    /// C: worn.c:update_mon_extrinsics()
    pub(crate) fn update_monster_extrinsics(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        on: bool,
        silently: bool,
    ) {
        let seen = self.can_see_monster(monster);
        let object_type = self.objects.get(object).kind;
        let object_property = self.catalog.object_types.types[object_type.index()].property;
        let alternative_property = if object_type == ALCHEMY_SMOCK {
            POISON_RES + ACID_RES - object_property
        } else {
            0
        };
        let mut which = object_property;
        if which != 0 || alternative_property != 0 {
            loop {
                if on {
                    match which {
                        INVIS => {
                            let m = self.monsters.get_mut(monster);
                            m.invisible = !m.invisibility_blocked;
                        }
                        FAST => self.monster_changes_speed(monster, 0, Some(object), silently),
                        ANTIMAGIC | REFLECTING | PROTECTION | CLAIRVOYANT | STEALTH | TELEPAT
                        | LEVITATION | FLYING | WWALKING | DISPLACED | FUMBLING | JUMPING => {}
                        _ => {
                            self.monsters.get_mut(monster).extrinsics |=
                                resistance_to_monster_resistance(which)
                        }
                    }
                } else {
                    match which {
                        INVIS => {
                            let m = self.monsters.get_mut(monster);
                            m.invisible = m.permanently_invisible;
                        }
                        FAST => self.monster_changes_speed(monster, 0, Some(object), silently),
                        FIRE_RES..=STONE_RES => {
                            let inventory = self.monsters.get(monster).inventory;
                            let still = self.objects.object_chain(inventory).into_iter().any(|o| {
                                let other = self.objects.get(o);
                                let object_property =
                                    self.catalog.object_types.types[other.kind.index()].property;
                                let alt = if other.kind == ALCHEMY_SMOCK {
                                    POISON_RES + ACID_RES - object_property
                                } else {
                                    0
                                };
                                o != object
                                    && !other.worn_mask.is_empty()
                                    && (object_property == which || alt == which)
                            });
                            if !still {
                                self.monsters.get_mut(monster).extrinsics &=
                                    !resistance_to_monster_resistance(which);
                            }
                        }
                        _ => {}
                    }
                }
                if alternative_property != 0 && which != alternative_property {
                    which = alternative_property;
                    continue;
                }
                break;
            }
        }
        if self
            .objects
            .worn_blocks(&self.hero_extras, object, WornSlots::all())
            == INVIS
        {
            let m = self.monsters.get_mut(monster);
            m.invisibility_blocked = on;
            m.invisible = if on { false } else { m.permanently_invisible };
        }
        if !on && self.hero.steed == Some(monster) && self.objects.get(object).kind == SADDLE {
            self.dismount(crate::monster::death::DismountReason::Fell);
        }
        // If couldn't see it but now can, or vice versa, update display.
        if !silently && seen != self.can_see_monster(monster) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
        }
    }

    /// 1 if monster `monster`'s race may wear `object` against the usual rules
    /// (hobbits in elven armor), else 0.
    /// C: worn.c:racial_exception()
    /// C: mondata.c:raceptr()
    pub(crate) fn racial_exception(
        &self,
        creature: crate::monster::traits::Creature,
        object: ObjectId,
    ) -> i32 {
        let object_type = self.objects.get(object).kind;
        let elven = matches!(
            object_type,
            ELVEN_LEATHER_HELM | ELVEN_MITHRIL_COAT | ELVEN_CLOAK | ELVEN_SHIELD | ELVEN_BOOTS
        );
        i32::from(self.creature_type(creature).index == i32::from(PM_HOBBIT.0) && elven)
    }

    /// Has monster `monster` put on the best armor it carries, slot by slot.
    /// C: worn.c:m_dowear()
    pub(crate) fn monster_wear(&mut self, monster: MonsterId, creation: bool) {
        let monster_type = self.catalog.monster_types[self.monsters.get(monster).species.index()];
        if monster_type.is_very_small() || monster_type.has_no_hands() || monster_type.is_animal() {
            return;
        }
        if monster_type.mindless()
            && (!creation
                || (monster_type.symbol != S_MUMMY
                    && monster_type.index != i32::from(PM_SKELETON.0)))
        {
            return;
        }
        self.monster_wear_type(monster, W_AMUL, creation, false);
        let can_wear_armor = !monster_type.cant_wear_armor();
        if can_wear_armor && !self.monsters.get(monster).worn_mask.contains(W_ARM) {
            self.monster_wear_type(monster, W_ARMU, creation, false);
        }
        let wrapping_allowed = monster_type.humanoid()
            && (MZ_SMALL..=MZ_HUGE).contains(&monster_type.size)
            && !monster_type.noncorporeal()
            && monster_type.symbol != S_CENTAUR
            && monster_type.index != i32::from(PM_WINGED_GARGOYLE.0)
            && monster_type.index != i32::from(PM_MARILITH.0);
        if can_wear_armor || wrapping_allowed {
            self.monster_wear_type(monster, W_ARMC, creation, false);
        }
        self.monster_wear_type(monster, W_ARMH, creation, false);
        let bimanual_weapon = self.monsters.get(monster).weapon.is_some_and(|w| {
            let o = self.objects.get(w);
            (o.class == WEAPON_CLASS || o.class == TOOL_CLASS)
                && self.catalog.object_types.types[o.kind.index()].big
        });
        if !bimanual_weapon {
            self.monster_wear_type(monster, W_ARMS, creation, false);
        }
        self.monster_wear_type(monster, W_ARMG, creation, false);
        if !monster_type.slithy() && monster_type.symbol != S_CENTAUR {
            self.monster_wear_type(monster, W_ARMF, creation, false);
        }
        self.monster_wear_type(monster, W_ARM, creation, !can_wear_armor);
    }

    /// Has monster `monster` put on its best item for slot `flag`.
    /// C: worn.c:m_dowear_type()
    fn monster_wear_type(
        &mut self,
        monster: MonsterId,
        flag: WornSlots,
        creation: bool,
        racial_exception: bool,
    ) {
        let m = self.monsters.get(monster).clone();
        if m.frozen_timeout != 0 {
            return; // Probably putting previous item on.
        }
        let saw_monster = self.can_see_monster(monster);
        let saw_place = self
            .display
            .vision
            .can_see_location(m.position.x, m.position.y);
        let sees_invisible = self.hero.has_property(SEE_INVIS);
        // Get a copy of monster's name before altering its visibility.
        let name = if sees_invisible {
            self.monster_name_upper(monster)
        } else {
            self.monster_name(monster)
        };
        let monster_type = self.catalog.monster_types[m.species.index()];
        let old = self.monsters.which_armor(&self.objects, monster, flag);
        if let Some(old) = old {
            let o = self.objects.get(old);
            if o.cursed || (flag == W_AMUL && o.kind != AMULET_OF_GUARDING) {
                return;
            }
        }
        let mut best = old;
        for object in self.objects.object_chain(m.inventory) {
            let o = self.objects.get(object);
            let armor_category = self.objects.armor_category(&self.catalog, object);
            match flag {
                W_AMUL => {
                    if o.class != AMULET_CLASS
                        || !matches!(
                            o.kind,
                            AMULET_OF_LIFE_SAVING | AMULET_OF_REFLECTION | AMULET_OF_GUARDING
                        )
                    {
                        continue;
                    }
                    if best.is_none() || o.kind != AMULET_OF_GUARDING {
                        best = Some(object);
                        if o.kind != AMULET_OF_GUARDING {
                            break;
                        }
                    }
                    continue;
                }
                W_ARMU => {
                    if armor_category != Some(ARM_SHIRT) {
                        continue;
                    }
                }
                W_ARMC => {
                    if armor_category != Some(ARM_CLOAK) {
                        continue;
                    }
                    if monster_type.size > MZ_HUMAN && o.kind != MUMMY_WRAPPING {
                        continue;
                    }
                    if m.invisible
                        && self.objects.worn_blocks(&self.hero_extras, object, W_ARMC) == INVIS
                        && !sees_invisible
                        && !creation
                    {
                        continue;
                    }
                }
                W_ARMH => {
                    if armor_category != Some(ARM_HELM) {
                        continue;
                    }
                    if o.kind == HELM_OF_OPPOSITE_ALIGNMENT && (m.is_priest || m.is_minion) {
                        continue;
                    }
                    let class = &self.catalog.object_types.types[o.kind.index()];
                    let flimsy = class.material <= LEATHER || o.kind == RUBBER_HOSE;
                    if monster_type.has_horns() && !flimsy {
                        continue;
                    }
                }
                W_ARMS => {
                    if armor_category != Some(ARM_SHIELD) {
                        continue;
                    }
                }
                W_ARMG => {
                    if armor_category != Some(ARM_GLOVES) {
                        continue;
                    }
                }
                W_ARMF => {
                    if armor_category != Some(ARM_BOOTS) {
                        continue;
                    }
                }
                W_ARM => {
                    if armor_category != Some(ARM_SUIT) {
                        continue;
                    }
                    if racial_exception
                        && self.racial_exception(
                            crate::monster::traits::Creature::Monster(monster),
                            object,
                        ) < 1
                    {
                        continue;
                    }
                }
                _ => {}
            }
            if !o.worn_mask.is_empty() {
                continue;
            }
            if let Some(b) = best
                && self.objects.armor_bonus(&self.catalog, b)
                    + self.monsters.extra_preference(&self.objects, monster, b)
                    >= self.objects.armor_bonus(&self.catalog, object)
                        + self
                            .monsters
                            .extra_preference(&self.objects, monster, object)
            {
                continue;
            }
            best = Some(object);
        }
        let Some(best) = best else { return };
        if Some(best) == old {
            return;
        }
        let b = self.objects.get(best);
        let always_cursed =
            (b.kind == HELM_OF_OPPOSITE_ALIGNMENT || b.kind == DUNCE_CAP) && !b.cursed;
        let delay_of = |g: &Self, o: ObjectId| {
            i32::from(g.catalog.object_types.types[g.objects.get(o).kind.index()].delay)
        };
        // If wearing a cloak, account for the time spent removing and
        // re-wearing it when putting on a suit or shirt.
        let mut delay = 0;
        if matches!(flag, W_ARM | W_ARMU) && m.worn_mask.contains(W_ARMC) {
            delay += 2;
        }
        let mut old_mask = WornSlots::empty();
        if let Some(old) = old {
            delay += delay_of(self, old);
            old_mask = self.objects.get(old).worn_mask; // Needed later by artifact_light().
            self.objects.get_mut(old).worn_mask = WornSlots::empty(); // Avoid doname() showing "(being worn)".
        }
        if !creation {
            if saw_monster {
                self.report_dressing(monster, old, best, always_cursed);
            }
            delay += delay_of(self, best);
            let m = self.monsters.get_mut(monster);
            m.frozen_timeout = delay as _;
            m.timed_sleep = false;
            if delay != 0 {
                m.can_move = false;
            }
        }
        if let Some(old) = old {
            self.update_monster_extrinsics(monster, old, false, creation);
            // Its mask was cleared above but artifact_light() expects it.
            self.objects.get_mut(old).worn_mask = old_mask;
            if self.objects.get(old).lit && self.objects.artifact_light(old) {
                self.end_burn(old, false);
            }
            self.objects.get_mut(old).worn_mask = WornSlots::empty();
        }
        self.monsters.get_mut(monster).worn_mask |= flag;
        self.objects.get_mut(best).worn_mask |= flag;
        if always_cursed {
            self.curse(best);
        }
        if self.objects.artifact_light(best) && !self.objects.get(best).lit {
            self.begin_burn(best, false);
            self.recalculate_vision(1);
            if !creation
                && self.objects.get(best).lit
                && self
                    .display
                    .vision
                    .can_see_location(m.position.x, m.position.y)
            {
                let how = self
                    .objects
                    .artifact_light_description(&self.hero_extras, best);
                let line = if saw_monster {
                    // Could already see monster.
                    let what = self.your_object_name_capitalized(best);
                    let begin = self.objects.object_tense(&self.catalog, best, "begin");
                    format!("{what} {begin} to shine {how}.")
                } else if self.can_see_monster(monster) {
                    // Didn't see it until new light.
                    let what = self.your_object_name_capitalized(best);
                    let are = self.objects.object_tense(&self.catalog, best, "are");
                    format!("{what} {are} shining {how}.")
                } else if saw_place {
                    // Saw location but not invisible monster.
                    format!("Something begins to shine {how}.")
                } else {
                    format!("Something is shining {how}.")
                };
                self.print_message(&line);
            }
        }
        self.update_monster_extrinsics(monster, best, true, creation);
        // If couldn't see it but now can, or vice versa.
        if !creation
            && saw_monster != self.can_see_monster(monster)
            && self.monsters.get(monster).invisible
            && !sees_invisible
        {
            self.print_message(&format!("Suddenly you cannot see {name}."));
            let kind = self.objects.get(best).kind;
            self.make_known(kind);
        }
    }

    /// Monster `monster` puts on `new`, instead of `old`.
    /// C: worn.c:m_dowear_type()
    fn report_dressing(
        &mut self,
        monster: MonsterId,
        old: Option<ObjectId>,
        new: ObjectId,
        always_cursed: bool,
    ) {
        let old_name = old.map(|old| self.distant_name(old, Game::full_object_name));
        let mut new_name = self.distant_name(new, Game::full_object_name);
        // A monster will swap an item of the same type as the one it is
        // replacing when the enchantment is better; substitute "another".
        if old_name
            .as_ref()
            .is_some_and(|old| old.eq_ignore_ascii_case(&new_name))
        {
            let start = new_name.get(..3).unwrap_or_default().to_ascii_lowercase();
            if start.starts_with("a ") {
                new_name = new_name.replacen("a ", "another ", 1);
            } else if start == "an " {
                new_name = new_name.replacen("an ", "another ", 1);
            }
        }
        let removes = old_name.map_or(String::new(), |old| format!(" removes {old} and"));
        let name = self.monster_name_upper(monster);
        self.print_monster_message(
            Some(monster),
            &format!("{name}{removes} puts on {new_name}."),
        );
        if always_cursed {
            let (name, black) = self.in_call_order(
                |g| g.monster_name_upper(monster),
                |g| g.hero.hallucination_color(&mut g.rng, Some("black")),
            );
            let whose = crate::object::names::grammar::possessive(&name);
            let what = self.simple_object_names(new);
            let glow = self.objects.object_tense(&self.catalog, new, "glow");
            self.print_message(&format!("{whose} {what} {glow} {black} for a moment."));
        }
    }

    /// Takes `object` out of whatever equipment slots it is in.
    /// C: worn.c:setnotworn()
    pub(crate) fn set_not_worn(&mut self, object: Option<ObjectId>) {
        let Some(o) = object else { return };
        if self.hero.two_weapon
            && (object == self.hero_extras.worn.weapon
                || object == self.hero_extras.worn.swap_weapon)
        {
            self.set_two_weapon(false);
        }
        let mut unworn = WornSlots::empty();
        for worn_mask in WORN_MASKS {
            if *self.hero_extras.worn_slot(worn_mask) != object {
                continue;
            }
            self.context.cancel_doff(&self.hero_extras, o, worn_mask);
            *self.hero_extras.worn_slot(worn_mask) = None;
            unworn |= worn_mask;
            let item = self.objects.get_mut(o);
            item.worn_mask &= !worn_mask;
            let (object_type, artifact) = (item.kind, item.artifact);
            let p = self.catalog.object_types.types[object_type.index()].property;
            self.hero.properties[p].extrinsic &= !worn_mask;
            // Remove this extrinsic from what monsters have seen.
            self.monsters_forget_resistance(
                crate::monster::monster_type::property_seen_resistance(p),
            );
            if artifact != 0 {
                self.set_artifact_powers(o, false, worn_mask);
            }
            let p = self.objects.worn_blocks(&self.hero_extras, o, worn_mask);
            if p != 0 {
                self.hero.properties[p].blocked &= !worn_mask;
            }
        }
        if self.hero_extras.worn.body_armor.is_none() {
            self.options.instance_flags.tux_penalty = false;
        }
        if (self.flags.weaponstatus && unworn.contains(W_WEP))
            || (self.flags.armorstatus && unworn.intersects(W_ARMOR))
        {
            self.display.state.update_status = true;
        }
        self.update_inventory();
        self.recalculate_telepathy_range();
    }

    /// Puts `object` (or nothing) in the hero's equipment slots `mask`.
    /// C: worn.c:setworn()
    pub(crate) fn set_worn(&mut self, object: Option<ObjectId>, mask: WornSlots) {
        if mask.contains(W_ARM | WornSlots::SPECIAL) {
            // Restoring saved game; no properties are conferred via skin.
            self.hero_extras.worn.skin = object;
            return;
        }
        for slot_mask in WORN_MASKS {
            if !slot_mask.intersects(mask) {
                continue;
            }
            if let Some(old_object) = *self.hero_extras.worn_slot(slot_mask) {
                let o = self.objects.get(old_object);
                let (worn_mask, artifact, object_type) = (o.worn_mask, o.artifact, o.kind);
                assert!(
                    worn_mask.intersects(slot_mask),
                    "Setworn: mask={slot_mask:#010x}."
                );
                if self.hero.two_weapon && worn_mask.intersects(W_WEP | W_SWAPWEP) {
                    self.set_two_weapon(false);
                }
                self.objects.get_mut(old_object).worn_mask &= !slot_mask;
                if slot_mask.intersects(!(W_SWAPWEP | W_QUIVER)) {
                    let p = self.catalog.object_types.types[object_type.index()].property;
                    self.hero.properties[p].extrinsic &= !slot_mask;
                    // If the hero removed an extrinsic-granting item, nearby
                    // monsters will notice and attempt attacks of that type
                    // again.
                    self.monsters_forget_resistance(
                        crate::monster::monster_type::property_seen_resistance(p),
                    );
                    let p = self
                        .objects
                        .worn_blocks(&self.hero_extras, old_object, mask);
                    if p != 0 {
                        self.hero.properties[p].blocked &= !slot_mask;
                    }
                    if artifact != 0 {
                        self.set_artifact_powers(old_object, false, mask);
                    }
                }
                self.context
                    .cancel_doff(&self.hero_extras, old_object, slot_mask);
            }
            *self.hero_extras.worn_slot(slot_mask) = object;
            if let Some(o) = object {
                self.objects.get_mut(o).worn_mask |= slot_mask;
                if slot_mask.intersects(!(W_SWAPWEP | W_QUIVER)) {
                    let item = self.objects.get(o);
                    if item.class == WEAPON_CLASS
                        || self.objects.is_weapon_tool(&self.catalog, o)
                        || mask != W_WEP
                    {
                        let p = self.catalog.object_types.types[item.kind.index()].property;
                        self.hero.properties[p].extrinsic |= slot_mask;
                        let p = self.objects.worn_blocks(&self.hero_extras, o, mask);
                        if p != 0 {
                            self.hero.properties[p].blocked |= slot_mask;
                        }
                    }
                    if self.objects.get(o).artifact != 0 {
                        self.set_artifact_powers(o, true, mask);
                    }
                }
            }
        }
        if let Some(o) = object
            && self.objects.get(o).worn_mask.intersects(W_ARMOR)
        {
            self.hero.roleplay.nudist = false;
        }
        self.options.instance_flags.tux_penalty = self.hero_extras.worn.body_armor.is_some()
            && self.hero_extras.role_is(PM_MONK)
            && self.hero_extras.role.spell_armor != 0;
        if (self.flags.weaponstatus && mask.contains(W_WEP))
            || (self.flags.armorstatus && mask.intersects(W_ARMOR))
        {
            self.display.state.update_status = true;
        }
        self.update_inventory();
        self.recalculate_telepathy_range();
    }

    /// C: worn.c:recalc_telepat_range()
    pub(crate) fn recalculate_telepathy_range(&mut self) {
        let mut object_count = 0;
        for worn_mask in WORN_MASKS {
            if let Some(o) = *self.hero_extras.worn_slot(worn_mask)
                && self.catalog.object_types.types[self.objects.get(o).kind.index()].property
                    == TELEPAT
            {
                object_count += 1;
            }
        }
        if self.hero.properties[TELEPAT].extrinsic.contains(W_ART) {
            object_count += 1;
        }
        self.hero.unblind_telepathy_range = if object_count != 0 {
            BOLT_LIM * BOLT_LIM * object_count
        } else {
            -1
        };
    }

    /// Clears the objects' bypass bits.
    /// C: worn.c:clear_bypasses()
    /// C: worn.c:clear_bypass()
    pub(crate) fn clear_bypasses(&mut self) {
        let mut heads = vec![
            self.level.floor_objects,
            self.hero_extras.inventory,
            self.off_level_lists.migrating_objects,
            self.level.buried_objects,
            self.off_level_lists.bill_objects,
        ];
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if m.is_dead() {
                continue;
            }
            heads.push(m.inventory);
            // Long worms created by polymorph have their corpse species set
            // to keep them from being polymorphed again by the same zap.
            if m.species == PM_LONG_WORM
                && let Some(x) = self.monsters.get_mut(id).extensions.as_mut()
            {
                x.corpse_species = i32::from(NON_PM.0);
            }
        }
        for list in [
            self.off_level_lists.migrating_monsters,
            self.off_level_lists.following_pets,
        ] {
            for id in self.monsters.monster_chain(list) {
                heads.push(self.monsters.get(id).inventory);
            }
        }
        while let Some(head) = heads.pop() {
            for id in self.objects.object_chain(head) {
                let o = self.objects.get_mut(id);
                o.bypass = false;
                heads.push(o.contents);
            }
        }
        for attached in [self.hero_extras.worn.ball, self.hero_extras.worn.chain]
            .into_iter()
            .flatten()
        {
            self.objects.get_mut(attached).bypass = false;
        }
        self.context.action.bypasses = false;
    }
}

impl ObjectStore {
    /// Marks `object` as already dealt with.
    /// C: worn.c:bypass_obj()
    pub(crate) fn bypass_object(&mut self, context: &mut Context, object: ObjectId) {
        self.get_mut(object).bypass = true;
        context.action.bypasses = true;
    }

    /// Marks the objects from `head` as already dealt with, or not.
    /// C: worn.c:bypass_objlist()
    pub(crate) fn bypass_object_list(
        &mut self,
        context: &mut Context,
        head: Option<ObjectId>,
        on: bool,
    ) {
        if on && head.is_some() {
            context.action.bypasses = true;
        }
        for object in self.object_chain(head) {
            self.get_mut(object).bypass = on;
        }
    }

    /// The next object from `head` not dealt with yet, which is now
    /// marked.
    /// C: worn.c:nxt_unbypassed_obj()
    /// C: worn.c:bypass_obj()
    pub(crate) fn next_unbypassed_object(
        &mut self,
        context: &mut Context,
        head: Option<ObjectId>,
    ) -> Option<ObjectId> {
        let object = self
            .object_chain(head)
            .into_iter()
            .find(|&o| !self.get(o).bypass)?;
        self.get_mut(object).bypass = true;
        context.action.bypasses = true;
        Some(object)
    }
}

impl MonsterStore {
    /// Extra preference for armor beyond its armor class (speed boots).
    /// C: worn.c:extra_pref()
    fn extra_preference(&self, objects: &ObjectStore, monster: MonsterId, object: ObjectId) -> i32 {
        if objects.get(object).kind == SPEED_BOOTS && self.get(monster).permanent_speed != MFAST {
            20
        } else {
            0
        }
    }

    /// The first object of monster `monster` worn in slot `flag` (`W_*`).
    /// C: worn.c:which_armor()
    pub fn which_armor(
        &self,
        objects: &ObjectStore,
        monster: crate::game::MonsterId,
        flag: WornSlots,
    ) -> Option<crate::game::ObjectId> {
        objects
            .object_chain(self.get(monster).inventory)
            .into_iter()
            .find(|&o| objects.get(o).worn_mask.intersects(flag))
    }
}

impl ObjectStore {
    /// The property `object` blocks when worn in `mask`.
    /// C macro: worn.c:w_blocks()
    pub(crate) fn worn_blocks(
        &self,
        hero_extras: &HeroExtras,
        object: ObjectId,
        mask: WornSlots,
    ) -> u8 {
        let o = self.get(object);
        if o.kind == MUMMY_WRAPPING && mask.contains(W_ARMC) {
            INVIS
        } else if o.kind == CORNUTHAUM
            && mask.contains(W_ARMH)
            && hero_extras.role.species != PM_WIZARD
        {
            CLAIRVOYANT
        } else if ArtifactNumber(i16::from(o.artifact)) == ART_EYES_OF_THE_OVERWORLD
            && mask.contains(W_TOOL)
        {
            BLINDED
        } else {
            0
        }
    }

    fn armor_category(&self, catalog: &Catalog, object: ObjectId) -> Option<i8> {
        let o = self.get(object);
        (o.class == ARMOR_CLASS).then(|| catalog.object_types.types[o.kind.index()].subtype)
    }

    /// C macro: hack.h:ARM_BONUS()
    pub(crate) fn armor_bonus(&self, catalog: &Catalog, object: ObjectId) -> i32 {
        let o = self.get(object);
        let armor_bonus = i32::from(catalog.object_types.types[o.kind.index()].armor_class());
        armor_bonus + i32::from(o.special) - i32::from(o.erosion.max(o.corrosion)).min(armor_bonus)
    }

    /// Whether `object` gives light without burning: worn gold dragon scales
    /// or Sunsword.
    /// C: artifact.c:artifact_light()
    pub(crate) fn artifact_light(&self, object: ObjectId) -> bool {
        let o = self.get(object);
        ((o.kind == GOLD_DRAGON_SCALE_MAIL || o.kind == GOLD_DRAGON_SCALES)
            && o.worn_mask.contains(W_ARM))
            || ArtifactNumber(i16::from(o.artifact)) == ART_SUNSWORD
    }
}

impl HeroExtras {
    /// The hero's slot for equipment mask `mask` (one `W_*` bit).
    fn worn_slot(&mut self, mask: WornSlots) -> &mut Option<ObjectId> {
        let w = &mut self.worn;
        match mask {
            W_ARM => &mut w.body_armor,
            W_ARMC => &mut w.cloak,
            W_ARMH => &mut w.helmet,
            W_ARMS => &mut w.shield,
            W_ARMG => &mut w.gloves,
            W_ARMF => &mut w.boots,
            W_ARMU => &mut w.shirt,
            W_RINGL => &mut w.left_ring,
            W_RINGR => &mut w.right_ring,
            W_WEP => &mut w.weapon,
            W_SWAPWEP => &mut w.swap_weapon,
            W_QUIVER => &mut w.quiver,
            W_AMUL => &mut w.amulet,
            W_TOOL => &mut w.blindfold,
            W_BALL => &mut w.ball,
            W_CHAIN => &mut w.chain,
            _ => unreachable!("callers pass one slot of WORN_MASKS, not {mask:#x}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;
    use crate::object::Object;
    use nethack_data::tables::OBJECTS;
    use nethack_data::tables::ObjectTypeId;

    fn put(
        objects: &mut ObjectStore,
        kind: ObjectTypeId,
        change: impl FnOnce(&mut Object),
    ) -> ObjectId {
        let mut object = Object {
            id: objects.len() as u32 + 1,
            kind,
            class: OBJECTS[kind.index()].class,
            quantity: 1,
            ..Object::default()
        };
        change(&mut object);
        objects.insert(object)
    }

    /// C's res_to_mr() in prop.h: the resistances from fire to stoning are
    /// the MR_* bits in order; others have none.
    #[test]
    fn resistances_map_to_monster_resistance_bits() {
        for (resistance, bit) in [
            (0, 0),
            (FIRE_RES, 0x01),
            (COLD_RES, 0x02),
            (SLEEP_RES, 0x04),
            (DISINT_RES, 0x08),
            (SHOCK_RES, 0x10),
            (POISON_RES, 0x20),
            (ACID_RES, 0x40),
            (STONE_RES, 0x80),
            (DRAIN_RES, 0),
            (INVIS, 0),
        ] {
            assert_eq!(
                resistance_to_monster_resistance(resistance),
                bit,
                "{resistance}"
            );
        }
    }

    /// C's ARM_BONUS() in hack.h: armor class plus enchantment, less the
    /// worst erosion but never more than the armor class.
    #[test]
    fn erosion_takes_off_at_most_the_armor_s_own_class() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        // Plate mail gives 7, leather gloves 1, a mummy wrapping 0.
        for (kind, special, erosion, corrosion, bonus) in [
            (PLATE_MAIL, 0, 0, 0, 7),
            (PLATE_MAIL, 2, 3, 0, 6),
            (PLATE_MAIL, 0, 1, 2, 5),
            (PLATE_MAIL, -2, 0, 0, 5),
            (LEATHER_GLOVES, 0, 3, 0, 0),
            (LEATHER_GLOVES, -3, 0, 0, -2),
            (LEATHER_GLOVES, 1, 0, 3, 1),
            (MUMMY_WRAPPING, 1, 2, 0, 1),
        ] {
            let object = put(&mut objects, kind, |o| {
                o.special = special;
                o.erosion = erosion;
                o.corrosion = corrosion;
            });
            assert_eq!(
                objects.armor_bonus(&catalog, object),
                bonus,
                "{kind:?} {special} {erosion} {corrosion}"
            );
        }
    }

    /// C's w_blocks() in worn.c: a worn mummy wrapping blocks invisibility,
    /// a cornuthaum clairvoyance for all but wizards, and the Eyes of the
    /// Overworld blindness.
    #[test]
    fn some_worn_things_block_a_property() {
        let mut objects = ObjectStore::default();
        let mut hero_extras = HeroExtras::default();
        hero_extras.role.species = PM_VALKYRIE;
        let wrapping = put(&mut objects, MUMMY_WRAPPING, |_| {});
        let hat = put(&mut objects, CORNUTHAUM, |_| {});
        let eyes = put(&mut objects, LENSES, |o| {
            o.artifact = ART_EYES_OF_THE_OVERWORLD.0 as i8
        });
        let lenses = put(&mut objects, LENSES, |_| {});
        let blocks = |objects: &ObjectStore, hero_extras: &HeroExtras, object, mask| {
            objects.worn_blocks(hero_extras, object, mask)
        };
        assert_eq!(blocks(&objects, &hero_extras, wrapping, W_ARMC), INVIS);
        assert_eq!(
            blocks(&objects, &hero_extras, wrapping, W_ARMC | W_ARM),
            INVIS
        );
        assert_eq!(blocks(&objects, &hero_extras, wrapping, W_ARM), 0);
        assert_eq!(blocks(&objects, &hero_extras, hat, W_ARMH), CLAIRVOYANT);
        assert_eq!(blocks(&objects, &hero_extras, hat, W_ARMC), 0);
        assert_eq!(blocks(&objects, &hero_extras, eyes, W_TOOL), BLINDED);
        assert_eq!(blocks(&objects, &hero_extras, lenses, W_TOOL), 0);
        assert_eq!(blocks(&objects, &hero_extras, eyes, W_ARMH), 0);
        hero_extras.role.species = PM_WIZARD;
        assert_eq!(blocks(&objects, &hero_extras, hat, W_ARMH), 0);
        assert_eq!(blocks(&objects, &hero_extras, wrapping, W_ARMC), INVIS);
    }

    /// C's artifact_light() in artifact.c: gold dragon armor worn as body
    /// armor, and Sunsword wherever it is.
    #[test]
    fn worn_gold_dragon_armor_and_sunsword_give_light() {
        let mut objects = ObjectStore::default();
        for (kind, artifact, slot, light) in [
            (GOLD_DRAGON_SCALE_MAIL, 0, W_ARM, true),
            (GOLD_DRAGON_SCALES, 0, W_ARM, true),
            (GOLD_DRAGON_SCALE_MAIL, 0, WornSlots::empty(), false),
            (RED_DRAGON_SCALE_MAIL, 0, W_ARM, false),
            (LONG_SWORD, ART_SUNSWORD.0, WornSlots::empty(), true),
            (LONG_SWORD, ART_EXCALIBUR.0, W_WEP, false),
        ] {
            let object = put(&mut objects, kind, |o| {
                o.artifact = artifact as i8;
                o.worn_mask = slot;
            });
            assert_eq!(objects.artifact_light(object), light, "{kind:?} {artifact}");
        }
    }

    /// C's which_armor() and extra_pref() in worn.c: the first of a
    /// monster's objects worn in a slot; speed boots are worth 20 more to a
    /// monster not already permanently fast.
    #[test]
    fn a_monster_s_armor_is_found_by_slot() {
        let mut objects = ObjectStore::default();
        let mut monsters = MonsterStore::default();
        let boots = put(&mut objects, SPEED_BOOTS, |o| o.worn_mask = W_ARMF);
        let helmet = put(&mut objects, HELMET, |o| o.worn_mask = W_ARMH);
        let spare = put(&mut objects, ORCISH_HELM, |o| o.worn_mask = W_ARMH);
        let low_boots = put(&mut objects, LOW_BOOTS, |_| {});
        objects.get_mut(boots).next = Some(helmet);
        objects.get_mut(helmet).next = Some(spare);
        let monster = monsters.insert(Monster {
            id: 1,
            inventory: Some(boots),
            ..Monster::default()
        });
        assert_eq!(
            monsters.which_armor(&objects, monster, W_ARMH),
            Some(helmet)
        );
        assert_eq!(monsters.which_armor(&objects, monster, W_ARMF), Some(boots));
        assert_eq!(
            monsters.which_armor(&objects, monster, W_ARMF | W_ARMH),
            Some(boots)
        );
        assert_eq!(monsters.which_armor(&objects, monster, W_ARMC), None);
        assert_eq!(monsters.extra_preference(&objects, monster, boots), 20);
        assert_eq!(monsters.extra_preference(&objects, monster, low_boots), 0);
        monsters.get_mut(monster).permanent_speed = MFAST;
        assert_eq!(monsters.extra_preference(&objects, monster, boots), 0);
    }

    /// C's bypass_objlist() and nxt_unbypassed_obj() in worn.c: marking a
    /// list sets the context flag only when turning the marks on for a
    /// list; each call then hands out the next unmarked object, marking it.
    #[test]
    fn unbypassed_objects_come_out_one_at_a_time() {
        let mut objects = ObjectStore::default();
        let mut context = Context::default();
        let first = put(&mut objects, DAGGER, |_| {});
        let second = put(&mut objects, DAGGER, |_| {});
        let third = put(&mut objects, DAGGER, |_| {});
        objects.get_mut(first).next = Some(second);
        objects.get_mut(second).next = Some(third);
        objects.bypass_object_list(&mut context, None, true);
        assert!(!context.action.bypasses);
        objects.bypass_object_list(&mut context, Some(first), false);
        assert!(!context.action.bypasses);
        objects.bypass_object_list(&mut context, Some(first), true);
        assert!(context.action.bypasses);
        assert!(
            [first, second, third]
                .iter()
                .all(|&o| objects.get(o).bypass)
        );
        objects.get_mut(second).bypass = false;
        objects.get_mut(third).bypass = false;
        context.action.bypasses = false;
        assert_eq!(
            objects.next_unbypassed_object(&mut context, Some(first)),
            Some(second)
        );
        assert!(context.action.bypasses);
        assert_eq!(
            objects.next_unbypassed_object(&mut context, Some(first)),
            Some(third)
        );
        assert_eq!(
            objects.next_unbypassed_object(&mut context, Some(first)),
            None
        );
        objects.bypass_object_list(&mut context, Some(first), false);
        assert!(
            ![first, second, third]
                .iter()
                .any(|&o| objects.get(o).bypass)
        );
        assert!(context.action.bypasses);
    }
}

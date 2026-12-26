// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mondata.c, mon.c, worn.c, shk.c,
// teleport.c, mthrowu.c and wizard.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (c) Robert Patrick Rankin, 2016.
// NetHack may be freely redistributed.  See license for details.

//! What a particular monster (or the hero, as C's `youmonst`) can do, sense
//! and resist: the functions of `mondata.c` that look beyond its type, and
//! the `monst.h` and `vision.h` macros.
//!
//! C: mondata.c
//! C: mon.c

use crate::display::Display;
use crate::game::Catalog;
use crate::game::HeroExtras;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::monster::monster_type::NATTK;
use crate::monster::{Monster, MonsterStore};
use crate::object::ObjectStore;
use nethack_data::tables::AttackKind;
use nethack_data::tables::DamageType;
use nethack_data::tables::MonsterType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// A participant in a fight or other effect: the hero, for whom C passes
/// `&youmonst`, or a monster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Creature {
    Hero,
    Monster(MonsterId),
}

impl Creature {
    pub(crate) fn is_hero(self) -> bool {
        self == Creature::Hero
    }

    /// The monster, when it is not the hero.
    pub(crate) fn monster(self) -> Option<MonsterId> {
        match self {
            Creature::Hero => None,
            Creature::Monster(id) => Some(id),
        }
    }
}

/// The part of `appearance_type` that is its kind.
/// C: M_AP_TYPMASK
const APPEARANCE_KIND_MASK: u8 = 0x7;

impl Monster {
    /// What kind of thing the monster poses as (`APPEARANCE_*`).
    /// C macro: monst.h:M_AP_TYPE()
    pub(crate) fn appearance_kind(&self) -> u8 {
        self.appearance_type & APPEARANCE_KIND_MASK
    }

    /// Asleep or unable to move.
    /// C macro: monst.h:helpless()
    pub(crate) fn is_helpless(&self) -> bool {
        self.sleeping || !self.can_move
    }

    /// A vault guard waiting at 0,0 for its corridor to go.
    /// C macro: monst.h:PARKEDMONSTER()
    pub(crate) fn is_parked(&self) -> bool {
        self.is_guard && self.position.x == 0
    }

    /// Asleep for a time (from a sleep attack, say), not paralysed.
    /// C macro: monst.h:timed_sleep()
    pub(crate) fn is_timed_asleep(&self) -> bool {
        self.timed_sleep && self.frozen_timeout != 0 && !self.can_move
    }

    /// Not on the map: dead, or on its way to another level.
    /// C macro: monst.h:mon_offmap()
    pub(crate) fn is_off_map(&self) -> bool {
        self.state & crate::monster::MON_OFF_MAP_BITS != 0
    }

    /// Blind for good.
    /// C macro: monst.h:mon_perma_blind()
    fn is_permanently_blind(&self) -> bool {
        !self.can_see && self.blinded_timeout == 0
    }
}

impl Game {
    /// Whether `monster` could see the hero from where it is.
    /// C macro: vision.h:m_canseeu()
    pub(crate) fn monster_can_see_hero(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        (!self.hero.invisible()
            || self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .perceives())
            && !self.underwater()
            && self.display.vision.could_see(m.position.x, m.position.y)
    }

    /// Creature `creature`'s current form.
    /// C: the `data` of a `struct monst`, `youmonst` included
    pub(crate) fn creature_type(&self, creature: Creature) -> MonsterType {
        match creature {
            Creature::Hero => self.catalog.monster_types[self.hero.current_species.index()],
            Creature::Monster(id) => self.monsters.monster_type_of(&self.catalog, id),
        }
    }

    /// What creature `creature` wears in slot `mask` (`W_*`).
    /// C: worn.c:which_armor(), for the hero too
    pub(crate) fn creature_armor(&self, creature: Creature, mask: WornSlots) -> Option<ObjectId> {
        match creature {
            Creature::Monster(id) => self.monsters.which_armor(&self.objects, id, mask),
            Creature::Hero => match mask {
                W_ARM => self.hero_extras.worn.body_armor,
                W_ARMC => self.hero_extras.worn.cloak,
                W_ARMH => self.hero_extras.worn.helmet,
                W_ARMS => self.hero_extras.worn.shield,
                W_ARMG => self.hero_extras.worn.gloves,
                W_ARMF => self.hero_extras.worn.boots,
                W_ARMU => self.hero_extras.worn.shirt,
                _ => None,
            },
        }
    }

    /// Whether monster `monster` sees the hero.
    /// C macro: vision.h:m_canseeu()
    pub(super) fn monster_sees_hero(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        (!self.hero.invisible() || self.catalog.monster_types[m.species.index()].perceives())
            && !self.underwater()
            && self.display.vision.could_see(m.position.x, m.position.y)
    }

    /// The level has Sokoban's rules.
    /// C macro: rm.h:Sokoban
    pub(crate) fn sokoban_rules(&self) -> bool {
        self.level.sokoban_rules
    }

    /// Whether the weapon or dragon scales of creature `creature` protect it
    /// from damage type `damage_type`.
    /// C: mondata.c:defended()
    pub(crate) fn is_defended(&self, creature: Creature, damage_type: DamageType) -> bool {
        let weapon = self.monsters.creature_weapon(&self.hero_extras, creature);
        if weapon.is_some_and(|w| {
            self.objects.get(w).artifact != 0 && self.objects.defends(&self.catalog, damage_type, w)
        }) {
            return true;
        }
        // A dragon form has the protection of its scales.
        let species = self.creature_type(creature).species_index_of();
        if (PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&species) {
            let scales = ObjectTypeId(GRAY_DRAGON_SCALES.0 + (species.0 - PM_GRAY_DRAGON.0));

            return crate::object::artifact::dragon_armor_defends(damage_type, scales);
        }
        self.creature_armor(creature, W_ARM).is_some_and(|armor| {
            crate::object::artifact::dragon_armor_defends(damage_type, self.objects.get(armor).kind)
        })
    }

    /// Whether disease does not harm the hero.
    /// C macro: youprop.h:Sick_resistance()
    pub(crate) fn resists_sickness(&self) -> bool {
        self.hero.has_property(SICK_RES) || self.is_defended(Creature::Hero, AD_DISE)
    }

    /// For the hero or a monster.
    /// C: mondata.c:Resists_Elem()
    fn creature_resists_element(&self, creature: Creature, property: u8) -> bool {
        match creature {
            Creature::Monster(id) => self.resists_element(id, property),
            Creature::Hero => {
                // Artifacts and worn things set the hero's properties too.
                let damage_type = DamageType(property + 1);
                self.hero.has_property(property)
                    || self.hero_extras.worn.weapon.is_some_and(|w| {
                        self.objects.get(w).artifact != 0
                            && self.objects.defends(&self.catalog, damage_type, w)
                    })
                    || self
                        .objects
                        .object_chain(self.hero_extras.inventory)
                        .into_iter()
                        .any(|o| {
                            self.objects.get(o).artifact != 0
                                && self
                                    .objects
                                    .defends_when_carried(&self.catalog, damage_type, o)
                        })
            }
        }
    }

    /// C macro: monst.h:resists_fire()
    pub(crate) fn resists_fire(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, FIRE_RES)
    }

    /// C macro: monst.h:resists_cold()
    pub(crate) fn resists_cold(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, COLD_RES)
    }

    /// C macro: monst.h:resists_sleep()
    pub(crate) fn resists_sleep(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, SLEEP_RES)
    }

    /// C macro: monst.h:resists_disint()
    pub(crate) fn resists_disintegration(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, DISINT_RES)
    }

    /// C macro: monst.h:resists_elec()
    pub(crate) fn resists_shock(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, SHOCK_RES)
    }

    /// C macro: monst.h:resists_poison()
    pub(crate) fn resists_poison(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, POISON_RES)
    }

    /// C macro: monst.h:resists_acid()
    pub(crate) fn resists_acid(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, ACID_RES)
    }

    /// C macro: monst.h:resists_ston()
    pub(crate) fn resists_stoning(&self, creature: Creature) -> bool {
        self.creature_resists_element(creature, STONE_RES)
    }

    /// Whether creature `creature` cannot lose levels to draining.
    /// C: mondata.c:resists_drli()
    pub(crate) fn resists_level_drain(&self, creature: Creature) -> bool {
        let monster_type = self.creature_type(creature);
        monster_type.is_undead()
            || monster_type.is_demon()
            || monster_type.is_were()
            || (creature.is_hero() && self.hero.lycanthropy >= LOW_PM)
            || monster_type.index == i32::from(PM_DEATH.0)
            || creature.monster().map_or_else(
                || self.hero.is_shifted_vampire(&self.catalog),
                |m| self.monsters.get(m).is_vampire_shapeshifter(),
            )
            || self.is_defended(creature, AD_DRLI)
    }

    /// Whether creature `creature` resists magic: by its form, its weapon, or
    /// what it wears or carries.
    /// C: mondata.c:resists_magm()
    pub(crate) fn resists_magic(&self, creature: Creature) -> bool {
        let monster_type = self.creature_type(creature);
        if monster_type.has_damage_type(AD_MAGM)
            || monster_type.index == i32::from(PM_BABY_GRAY_DRAGON.0)
            || monster_type.has_damage_type(AD_RBRE)
        {
            return true;
        }
        if self
            .monsters
            .creature_weapon(&self.hero_extras, creature)
            .is_some_and(|w| {
                self.objects.get(w).artifact != 0 && self.objects.defends(&self.catalog, AD_MAGM, w)
            })
        {
            return true;
        }
        let mut slots = W_ARMOR | W_ACCESSORY;
        let weapon_counts = !creature.is_hero()
            || self
                .hero_extras
                .worn
                .weapon
                .is_some_and(|w| self.objects.is_weapon_or_tool(&self.catalog, w));
        if weapon_counts {
            slots |= W_WEP;
        }
        if creature.is_hero() && self.hero.two_weapon {
            slots |= W_SWAPWEP;
        }
        self.objects
            .object_chain(
                self.monsters
                    .creature_inventory(&self.hero_extras, creature),
            )
            .into_iter()
            .any(|id| {
                let o = self.objects.get(id);
                (o.worn_mask.intersects(slots)
                    && self.catalog.object_types.types[o.kind.index()].property == ANTIMAGIC)
                    || (o.artifact != 0
                        && self
                            .objects
                            .defends_when_carried(&self.catalog, AD_MAGM, id))
            })
    }

    /// Whether light cannot blind creature `creature`, perhaps because it
    /// cannot see already.
    /// C: mondata.c:resists_blnd()
    pub(crate) fn resists_blinding(&mut self, creature: Creature) -> bool {
        let monster_type = self.creature_type(creature);
        let blind_already = match creature {
            Creature::Hero => self.hero.blind() || self.hero.unaware(&self.context),
            Creature::Monster(id) => {
                let m = self.monsters.get(id);
                m.blinded_timeout != 0
                    || !m.can_see
                    || !monster_type.has_eyes()
                    || m.sleeping
                    || m.is_timed_asleep()
            }
        };
        // Yellow lights and Archons blind others, not themselves.
        let resists = blind_already
            || monster_type
                .damage_type_from_attack(AD_BLND, Some(AT_EXPL))
                .is_some()
            || monster_type
                .damage_type_from_attack(AD_BLND, Some(AT_GAZE))
                .is_some()
            || self.resists_blinding_by_artifact(creature);
        // Only the player can give it to a hero without such a reason.
        if !resists && creature.is_hero() && self.hero.has_property(BLND_RES) {
            self.impossible("'Blnd_resist' but not resists_blnd()?");
            return true;
        }
        resists
    }

    /// Whether an artifact keeps light from blinding creature `creature`.
    /// C: mondata.c:resists_blnd_by_arti()
    pub(crate) fn resists_blinding_by_artifact(&self, creature: Creature) -> bool {
        self.monsters
            .creature_weapon(&self.hero_extras, creature)
            .is_some_and(|w| {
                self.objects.get(w).artifact != 0 && self.objects.defends(&self.catalog, AD_BLND, w)
            })
            || self
                .objects
                .object_chain(
                    self.monsters
                        .creature_inventory(&self.hero_extras, creature),
                )
                .into_iter()
                .any(|o| self.objects.defends_when_carried(&self.catalog, AD_BLND, o))
    }

    /// Whether `attacker` (or nobody in particular) can blind `defender` with
    /// an attack of type `attack_type`, perhaps with `object`.
    /// C: mondata.c:can_blnd()
    pub(crate) fn can_blind(
        &mut self,
        attacker: Option<Creature>,
        defender: Creature,
        attack_type: AttackKind,
        object: Option<ObjectId>,
    ) -> bool {
        let is_hero = defender.is_hero();
        if !self.creature_type(defender).has_eyes() {
            return false;
        }
        if defender
            .monster()
            .is_some_and(|m| self.monsters.get(m).is_permanently_blind())
        {
            return false;
        }
        // A raven's eye peck cannot blind another raven.
        let raven = i32::from(PM_RAVEN.0);
        if attacker.is_some_and(|a| self.creature_type(a).index == raven)
            && self.creature_type(defender).index == raven
        {
            return false;
        }
        let cancelled = attacker
            .and_then(Creature::monster)
            .is_some_and(|m| self.monsters.get(m).cancelled);
        let hero_engulfed_attack = attacker == Some(Creature::Hero) && self.hero.swallowed;
        let blindfolded = self.hero_extras.is_blindfolded(&self.objects);
        let mut check_visor = false;
        match attack_type {
            AT_EXPL | AT_BOOM | AT_GAZE | AT_MAGC | AT_BREA => {
                // Light-based: resisted by those who cannot see it.
                return !cancelled && !self.resists_blinding(defender);
            }
            AT_WEAP | AT_SPIT | AT_NONE => {
                match object.map(|o| self.objects.get(o).kind) {
                    Some(CREAM_PIE) => {
                        if is_hero && blindfolded {
                            return false;
                        }
                    }
                    Some(BLINDING_VENOM) => {
                        // All eyewear protects.
                        if is_hero
                            && (self.hero_extras.worn.blindfold.is_some() || self.hero.creamed != 0)
                        {
                            return false;
                        }
                        check_visor = true;
                    }
                    Some(POT_BLINDNESS) => return true,
                    _ => return false,
                }
                if hero_engulfed_attack {
                    return false;
                }
            }
            AT_ENGL => {
                if is_hero
                    && (blindfolded || self.hero.unaware(&self.context) || self.hero.creamed != 0)
                {
                    return false;
                }
                if defender
                    .monster()
                    .is_some_and(|m| self.monsters.get(m).sleeping)
                {
                    return false;
                }
            }
            AT_CLAW => {
                // A raven's peck, for example.
                if is_hero && self.hero_extras.worn.blindfold.is_some() {
                    return false;
                }
                if hero_engulfed_attack {
                    return false;
                }
                check_visor = true;
            }
            AT_TUCH | AT_STNG if cancelled => {
                return false;
            }
            _ => {}
        }
        if check_visor {
            let visor = self
                .objects
                .object_chain(
                    self.monsters
                        .creature_inventory(&self.hero_extras, defender),
                )
                .into_iter()
                .any(|id| {
                    let o = self.objects.get(id);
                    o.worn_mask.contains(W_ARMH)
                        && self.catalog.object_types.description(o.kind.index())
                            == Some("visored helmet")
                });
            if visor {
                return false;
            }
        }
        true
    }

    /// Whether creature `creature` can blow a horn or whistle.
    /// C: mondata.c:can_blow()
    pub(crate) fn can_blow(&self, creature: Creature) -> bool {
        let t = self.creature_type(creature);
        if (t.is_silent() || t.sound == MS_BUZZ)
            && (t.breathless() || t.is_very_small() || !t.has_head() || t.symbol == S_EEL)
        {
            return false;
        }
        !(creature.is_hero() && self.hero.has_property(STRANGLED))
    }

    /// Whether creature `creature` can recite spells and prayers.
    /// C: mondata.c:can_chant()
    pub(crate) fn can_chant(&self, creature: Creature) -> bool {
        let t = self.creature_type(creature);
        !((creature.is_hero() && self.hero.has_property(STRANGLED))
            || t.is_silent()
            || !t.has_head()
            || t.sound == MS_BUZZ
            || t.sound == MS_BURBLE)
    }

    /// Whether creature `creature` can be strangled.
    /// C: mondata.c:can_be_strangled()
    pub(crate) fn can_be_strangled(&self, creature: Creature) -> bool {
        let t = self.creature_type(creature);
        if !t.has_head() {
            return false;
        }
        let breathless = match creature {
            Creature::Hero => self.hero.breathless(&self.catalog),
            Creature::Monster(id) => {
                t.breathless()
                    || self
                        .monsters
                        .which_armor(&self.objects, id, W_AMUL)
                        .is_some_and(|a| self.objects.get(a).kind == AMULET_OF_MAGICAL_BREATHING)
            }
        };
        !t.mindless() || !breathless
    }

    /// The most damage `attacker` could take back from attacking `defender`.
    /// C: mondata.c:max_passive_dmg()
    pub(super) fn max_passive_damage(&self, defender: MonsterId, attacker: MonsterId) -> i32 {
        let attacker_type = self.monsters.monster_type_of(&self.catalog, attacker);
        let defender_type = self.monsters.monster_type_of(&self.catalog, defender);
        let attacks = attacker_type
            .attacks
            .iter()
            .filter(|a| {
                matches!(
                    a.kind,
                    AT_CLAW
                        | AT_BITE
                        | AT_KICK
                        | AT_BUTT
                        | AT_TUCH
                        | AT_STNG
                        | AT_HUGS
                        | AT_ENGL
                        | AT_TENT
                        | AT_WEAP
                )
            })
            .count() as i32;
        let me = Creature::Monster(attacker);
        for a in &defender_type.attacks[..NATTK] {
            if !matches!(a.kind, AT_NONE | AT_BOOM) {
                continue;
            }
            let mut damage = 0;
            let kind = a.damage_type;
            if (kind == AD_FIRE && attacker_type.completely_burns())
                || (kind == AD_DCAY && attacker_type.completely_rots())
                || (kind == AD_RUST && attacker_type.completely_rusts())
            {
                damage = self.monsters.get(attacker).hit_points;
            } else if (kind == AD_ACID && !self.resists_acid(me))
                || (kind == AD_COLD && !self.resists_cold(me))
                || (kind == AD_FIRE && !self.resists_fire(me))
                || (kind == AD_ELEC && !self.resists_shock(me))
                || kind == AD_PHYS
            {
                damage = i32::from(a.dice_count);
                if damage == 0 {
                    damage = i32::from(defender_type.level) + 1;
                }
                damage *= i32::from(a.dice_sides);
            }
            return damage * attacks;
        }
        0
    }

    /// Whether monster `monster`, next to the hero, follows to another level.
    /// C: mondata.c:levl_follower()
    /// C: shk.c:is_fshk()
    pub(super) fn is_level_follower(&self, monster: MonsterId) -> bool {
        if self.hero.steed == Some(monster) {
            return true;
        }
        let m = self.monsters.get(monster);
        // The Wizard does not bother to follow once he has the Amulet.
        if m.is_wizard && self.monsters.monster_has_amulet(&self.objects, monster) {
            return false;
        }
        // C macro: mextra.h:is_fshk()
        let following_shopkeeper = m.is_shopkeeper
            && m.extensions
                .as_ref()
                .and_then(|x| x.shopkeeper.as_ref())
                .is_some_and(|s| s.following);
        if m.tameness != 0 || m.is_wizard || following_shopkeeper {
            return true;
        }
        self.catalog.monster_types[m.species.index()]
            .flags2
            .intersects(M2_STALK)
            && (!m.fleeing || self.hero.special_items.amulet)
    }

    /// Monsters that see the hero learn that the hero resists `resistances`
    /// (`M_SEEN_*`).
    /// C: mondata.c:monstseesu()
    pub(crate) fn monsters_notice_resistance(&mut self, resistances: u64) {
        self.update_seen_resistances(resistances, true);
    }

    /// Monsters that see the hero learn that the hero does not resist
    /// `resistances` (`M_SEEN_*`).
    /// C: mondata.c:monstunseesu()
    pub(crate) fn monsters_forget_resistance(&mut self, resistances: u64) {
        self.update_seen_resistances(resistances, false);
    }

    fn update_seen_resistances(&mut self, resistances: u64, resists: bool) {
        if resistances == M_SEEN_NOTHING || self.hero.swallowed {
            return;
        }
        for id in self.monsters.monster_chain(self.level.monsters) {
            if !self.monsters.get(id).is_dead() && self.monster_sees_hero(id) {
                let m = self.monsters.get_mut(id);
                if resists {
                    m.seen_resistances |= resistances;
                } else {
                    m.seen_resistances &= !resistances;
                }
            }
        }
    }

    /// Whether monster `monster` resists the hero's conflict this time.
    /// C: mondata.c:resist_conflict()
    pub(crate) fn resists_conflict(&mut self, monster: MonsterId) -> bool {
        let charisma = i32::from(self.current_attribute(A_CHA));
        let level = i32::from(self.monsters.get(monster).level);
        let resist_chance = (charisma - level + self.hero.experience_level).min(19);
        self.rng.roll(20) > resist_chance
    }

    /// Monsters that can see trap `trap` learn of its kind.
    /// C: mondata.c:mons_see_trap()
    pub(crate) fn monsters_see_trap(&mut self, trap: usize) {
        let (position, kind) = {
            let t = &self.level.traps[trap];
            (t.position, i32::from(t.kind))
        };
        let lit = self
            .level
            .cell(position)
            .expect("a trap's spot is on the map")
            .lit;
        let max_distance = if lit { 7 * 7 } else { 2 };
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            let t = &self.catalog.monster_types[m.species.index()];
            if t.is_animal() || t.mindless() || !t.has_eyes() || !m.can_see {
                continue;
            }
            if nethack_data::support::util::distance_squared(m.position, position) > max_distance
                || !self
                    .monsters
                    .monster_sees_location(&self.display, id, position.x, position.y)
            {
                continue;
            }
            self.monsters.get_mut(id).monster_learns_traps(kind);
        }
    }

    /// Whether monster `monster` cannot teleport here, which the hero may see
    /// fail.
    /// C: teleport.c:tele_restrict()
    pub(crate) fn teleport_restricted(&mut self, monster: MonsterId) -> bool {
        if !self.no_teleport_level(monster) {
            return false;
        }
        if self.can_see_monster(monster) {
            let name = self.monster_name(monster);
            self.print_message(&format!(
                "A mysterious force prevents {name} from teleporting!"
            ));
        }
        true
    }

    /// Monster `monster`'s armor class, with what it wears.
    /// C: worn.c:find_mac()
    pub(crate) fn monster_armor_class(&self, monster: MonsterId) -> i32 {
        self.objects
            .armor_class_of(&self.catalog, self.monsters.get(monster))
    }

    /// Makes monster `monster` invisible for good (or, from a cursed potion,
    /// only until it is not).
    /// C: worn.c:mon_set_minvis()
    pub(crate) fn make_monster_invisible(&mut self, monster: MonsterId, cursed_potion: bool) {
        let m = self.monsters.get_mut(monster);
        m.permanently_invisible = !cursed_potion;
        if !m.invisibility_blocked {
            m.invisible = m.permanently_invisible;
            let (x, y, worm) = (m.position.x, m.position.y, m.worm_number != 0);
            self.update_location(x, y);
            if worm {
                self.see_worm_segments(monster);
            }
        }
    }

    /// C: mon.c:m_in_air()
    pub(crate) fn monster_in_air(&self, monster: &Monster) -> bool {
        let monster_type = &self.catalog.monster_types[monster.species.index()];
        monster_type.is_flyer()
            || monster_type.is_floater()
            || (monster_type.is_clinger()
                && self.topology.has_ceiling(self.hero.level)
                && monster.undetected)
    }
}

impl MonsterStore {
    /// The weapon creature `creature` wields.
    fn creature_weapon(&self, hero_extras: &HeroExtras, creature: Creature) -> Option<ObjectId> {
        match creature {
            Creature::Hero => hero_extras.worn.weapon,
            Creature::Monster(id) => self.get(id).weapon,
        }
    }

    /// The first object creature `creature` carries.
    pub(crate) fn creature_inventory(
        &self,
        hero_extras: &HeroExtras,
        creature: Creature,
    ) -> Option<ObjectId> {
        match creature {
            Creature::Hero => hero_extras.inventory,
            Creature::Monster(id) => self.get(id).inventory,
        }
    }

    /// Whether monster `monster` has a clear line of sight to (`x`, `y`).
    /// C macro: vision.h:m_cansee()
    pub(super) fn monster_sees_location(
        &self,
        display: &Display,
        monster: MonsterId,
        x: i16,
        y: i16,
    ) -> bool {
        let m = self.get(monster);
        display.vision.clear_path(
            i32::from(m.position.x),
            i32::from(m.position.y),
            i32::from(x),
            i32::from(y),
        )
    }

    /// Where creature `creature` is.
    pub(crate) fn creature_position(&self, hero: &Hero, creature: Creature) -> (i16, i16) {
        match creature {
            Creature::Hero => (hero.position.x, hero.position.y),
            Creature::Monster(id) => {
                let m = self.get(id);
                (m.position.x, m.position.y)
            }
        }
    }

    /// Whether monster `monster` is next to the hero.
    /// C macro: you.h:m_next2u()
    pub(crate) fn monster_next_to_hero(&self, hero: &Hero, monster: MonsterId) -> bool {
        self.monster_distance_to_hero(hero, monster) <= 2
    }

    /// The squared distance from monster `monster` to the hero.
    /// C macro: hack.h:mdistu()
    pub(crate) fn monster_distance_to_hero(&self, hero: &Hero, monster: MonsterId) -> i32 {
        let m = self.get(monster);
        hero.distance_to(m.position.x, m.position.y)
    }

    /// Gives monster `monster` the hero's intrinsic resistances.
    /// C: mondata.c:give_u_to_m_resistances()
    pub(crate) fn give_hero_resistances(&mut self, hero: &Hero, monster: MonsterId) {
        for property in FIRE_RES..=STONE_RES {
            if hero.properties[property].intrinsic & INTRINSIC != 0 {
                self.get_mut(monster).intrinsics |=
                    crate::object::worn::resistance_to_monster_resistance(property);
            }
        }
    }

    /// The first object of type `object_type` that monster `monster` carries.
    /// C: mthrowu.c:m_carrying()
    pub(crate) fn monster_carries(
        &self,
        objects: &ObjectStore,
        monster: MonsterId,
        object_type: ObjectTypeId,
    ) -> Option<ObjectId> {
        objects
            .object_chain(self.get(monster).inventory)
            .into_iter()
            .find(|&id| objects.get(id).kind == object_type)
    }

    /// Whether monster `monster` carries the Amulet of Yendor.
    /// C: wizard.c:mon_has_amulet()
    pub(crate) fn monster_has_amulet(&self, objects: &ObjectStore, monster: MonsterId) -> bool {
        self.monster_carries(objects, monster, AMULET_OF_YENDOR)
            .is_some()
    }
}

impl HeroExtras {
    /// The hero wears something that covers the eyes.
    /// C macro: youprop.h:Blindfolded
    pub(crate) fn is_blindfolded(&self, objects: &ObjectStore) -> bool {
        self.worn
            .blindfold
            .is_some_and(|b| objects.get(b).kind != LENSES)
    }

    /// Whether monsters of type `monster_type` can follow the hero's trail.
    /// C: mondata.c:can_track()
    pub(super) fn can_track(&self, objects: &ObjectStore, monster_type: &MonsterType) -> bool {
        self.wields_artifact(objects, ART_EXCALIBUR) || monster_type.has_eyes()
    }
}

impl ObjectStore {
    /// Whether `object` is made to fight with: a weapon or a weapon-tool.
    pub(crate) fn is_weapon_or_tool(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.get(object).class == WEAPON_CLASS || self.is_weapon_tool(catalog, object)
    }

    /// See [`Game::monster_armor_class`]; for a copy of a monster.
    pub(super) fn armor_class_of(&self, catalog: &Catalog, m: &Monster) -> i32 {
        let mut base = i32::from(catalog.monster_types[m.species.index()].armor_class);
        for id in self.object_chain(m.inventory) {
            let o = self.get(id);
            if o.worn_mask.intersects(m.worn_mask) {
                // An amulet of guarding has no armor class of its own.
                base -= if o.kind == AMULET_OF_GUARDING {
                    2
                } else {
                    self.armor_bonus(catalog, id)
                };
            }
        }
        base.clamp(-AC_MAX, AC_MAX)
    }
}

impl Hero {
    /// C macro: youprop.h:Displaced
    pub(crate) fn displaced(&self) -> bool {
        self.has_property(DISPLACED)
    }

    /// C macro: youprop.h:Conflict
    pub(crate) fn conflict(&self) -> bool {
        self.has_property(CONFLICT)
    }

    /// C macro: youprop.h:Aggravate_monster
    pub(super) fn aggravates_monsters(&self) -> bool {
        self.has_property(AGGRAVATE_MONSTER)
    }

    /// C macro: youprop.h:Protection_from_shape_changers
    pub(crate) fn protected_from_shape_changers(&self) -> bool {
        self.has_property(PROT_FROM_SHAPE_CHANGERS)
    }
}

impl MonsterStore {
    /// Whether monster `monster`'s disguise blocks light.
    /// C macro: monst.h:is_lightblocker_mappear()
    pub(super) fn appearance_blocks_light(&self, monster: MonsterId) -> bool {
        use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
        let m = self.get(monster);
        match m.appearance_kind() {
            APPEARANCE_OBJECT => m.appearance == BOULDER.0 as u32,
            APPEARANCE_FURNITURE => {
                m.appearance == S_hcdoor
                    || m.appearance == S_vcdoor
                    || m.appearance < S_ndoor
                    || m.appearance == S_tree
            }
            _ => false,
        }
    }

    /// Gains monster `monster` up to `amount` hit points, or raises its
    /// maximum by `over_maximum` if that is more than it can take. Returns
    /// the points gained.
    /// C: mon.c:healmon()
    pub(crate) fn heal_monster(
        &mut self,
        monster: MonsterId,
        amount: i32,
        over_maximum: i32,
    ) -> i32 {
        let m = self.get_mut(monster);
        let old = m.hit_points;
        if m.hit_points + amount > m.max_hit_points + over_maximum {
            m.max_hit_points += over_maximum;
            m.hit_points = m.max_hit_points;
        } else {
            m.hit_points += amount;
            m.max_hit_points = m.max_hit_points.max(m.hit_points);
        }
        m.hit_points - old
    }
}

impl Hero {
    /// Whether the hero is inside monster `monster`.
    /// C macro: monst.h:engulfing_u()
    pub(crate) fn is_engulfed_by(&self, monster: MonsterId) -> bool {
        self.swallowed && self.stuck_to == Some(monster)
    }
}

#[cfg(test)]
mod tests {
    use crate::game::MonsterId;
    use crate::monster::{Monster, MonsterStore};

    /// C's healmon() in mon.c for a monster: healing past the maximum plus
    /// the allowed overheal raises the maximum by the overheal and fills
    /// up; otherwise the maximum rises only to meet the new hit points.
    #[test]
    fn healing_raises_the_maximum_only_by_the_overheal() {
        // (hit points, maximum, amount, overheal) -> (gained, hit points, maximum)
        for ((hit_points, max_hit_points, amount, over_maximum), expected) in [
            ((5, 10, 3, 0), (3, 8, 10)),
            ((5, 10, 10, 0), (5, 10, 10)),
            ((5, 10, 10, 2), (7, 12, 12)),
            ((5, 10, 4, 5), (4, 9, 10)),
            ((9, 10, 3, 5), (3, 12, 12)),
            // A monster above its maximum is brought down to it.
            ((12, 10, 0, 0), (-2, 10, 10)),
        ] {
            let mut monsters = MonsterStore::default();
            let id = monsters.insert(Monster {
                id: 1,
                hit_points,
                max_hit_points,
                ..Monster::default()
            });
            let gained = monsters.heal_monster(id, amount, over_maximum);
            let m = monsters.get(MonsterId(1));
            assert_eq!((gained, m.hit_points, m.max_hit_points), expected);
        }
    }
}

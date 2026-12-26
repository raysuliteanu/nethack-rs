// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from weapon.c, artifact.c, mondata.c,
// uhitm.c, zap.c, mon.c and mhitu.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! How well weapons hit and how much they hurt, what armor protects from, and
//! what blows do to gear (`weapon.c`, parts of `mhitu.c`, `uhitm.c`, `zap.c`).
//!
//! C: weapon.c
//! C: artifact.c

use crate::game::Catalog;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::{EF_GREASE, EF_VERBOSE, ErosionOutcome, ErosionType};
use nethack_data::tables::Artifact;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::DamageType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// Monsters that spears are good against.
/// C: kebabable[]
const KEBABABLE: [i8; 5] = [S_XORN, S_DRAGON, S_JABBERWOCK, S_NAGA, S_GIANT];

/// Weight increment of heavy iron ball.
/// C: WT_IRON_BALL_INCR
const IRON_BALL_WEIGHT_STEP: i32 = 160;

impl Game {
    pub(super) fn hates_blessings(&self, creature: Creature) -> bool {
        match creature {
            Creature::Hero => {
                self.creature_type(creature).hates_blessings()
                    || self.hero.is_shifted_vampire(&self.catalog)
            }
            Creature::Monster(m) => self.monsters.get(m).hates_blessings(),
        }
    }

    /// Whether silver hurts `creature`.
    /// C: mondata.c:mon_hates_silver()
    pub(crate) fn creature_hates_silver(&self, creature: Creature) -> bool {
        match creature {
            Creature::Hero => {
                self.creature_type(creature).hates_silver()
                    || self.hero.is_shifted_vampire(&self.catalog)
            }
            Creature::Monster(m) => self.monsters.get(m).hates_silver(),
        }
    }

    /// Whether silver sears the hero, who may be a lycanthrope.
    /// C macro: youprop.h:Hate_silver
    pub(crate) fn hero_hates_silver(&self) -> bool {
        self.hero.lycanthropy >= LOW_PM || self.creature_type(Creature::Hero).hates_silver()
    }

    /// Whether artifact `artifact`'s special attack applies to `creature`.
    /// C: artifact.c:spec_applies()
    fn artifact_attack_applies(&mut self, artifact: &Artifact, creature: Creature) -> bool {
        let effects = artifact.special_effects;
        let damage_type = artifact.attack.damage_type;
        if !effects.intersects(SPFX_DBONUS | SPFX_ATTK) {
            return damage_type == AD_PHYS;
        }
        let t = self.creature_type(creature);
        let hero = creature.is_hero();
        if effects.contains(SPFX_DMONS) {
            t.index as u64 == artifact.target
        } else if effects.contains(SPFX_DCLAS) {
            t.symbol as u64 == artifact.target
        } else if effects.contains(SPFX_DFLAG1) {
            t.flags1.bits() & artifact.target != 0
        } else if effects.contains(SPFX_DFLAG2) {
            t.flags2.bits() & artifact.target != 0
                || (hero
                    && ((!self.hero.is_polymorphed()
                        && u64::from(self.hero_extras.race.self_mask as u32) & artifact.target
                            != 0)
                        || (artifact.target & M2_WERE.bits() != 0
                            && self.hero.lycanthropy >= LOW_PM)))
        } else if effects.contains(SPFX_DALIGN) {
            if hero {
                self.hero.alignment.kind != artifact.alignment
            } else {
                t.alignment == crate::game::A_NONE || t.alignment.signum() != artifact.alignment
            }
        } else if effects.contains(SPFX_ATTK) {
            if self.is_defended(creature, damage_type) {
                return false;
            }
            match damage_type {
                AD_FIRE => !self.resists_fire(creature),
                AD_COLD => !self.resists_cold(creature),
                AD_ELEC => !self.resists_shock(creature),
                AD_MAGM | AD_STUN if hero => !self.hero.has_property(ANTIMAGIC),
                AD_MAGM | AD_STUN => self.rng.below(100) >= i32::from(t.magic_resistance),
                AD_DRST => !self.resists_poison(creature),
                AD_DRLI if hero => !self.hero.has_property(DRAIN_RES),
                AD_DRLI => !self.resists_level_drain(creature),
                AD_STON => !self.resists_stoning(creature),
                _ => {
                    self.impossible("Weird weapon special attack.");
                    false
                }
            }
        } else {
            false
        }
    }

    /// The bonus to hit `creature` of artifact `object`.
    /// C: artifact.c:spec_abon()
    pub(super) fn artifact_to_hit_bonus(&mut self, object: ObjectId, creature: Creature) -> i32 {
        match self.objects.artifact_of(&self.catalog, object) {
            // NO_ATTK has no dice.
            Some(a) if a.attack.dice_count != 0 && self.artifact_attack_applies(&a, creature) => {
                self.rng.roll(i32::from(a.attack.dice_count))
            }
            _ => 0,
        }
    }

    /// The bonus to damage of artifact `object` against `creature`, at least
    /// `damage` for those that double it; `None` if it does not apply.
    /// C: artifact.c:spec_dbon()
    pub(super) fn artifact_damage_bonus(
        &mut self,
        object: ObjectId,
        creature: Creature,
        damage: i32,
    ) -> Option<i32> {
        let artifact = self.objects.artifact_of(&self.catalog, object)?;
        let attack = artifact.attack;
        if attack.damage_type == AD_PHYS && attack.dice_count == 0 && attack.dice_sides == 0 {
            return None; // NO_ATTK
        }
        // Grimtooth has SPFX settings to warn against elves but we want its
        // damage bonus to apply to all targets, so bypass spec_applies().
        let grimtooth = ArtifactNumber(self.objects.get(object).artifact as i16) == ART_GRIMTOOTH;
        if !grimtooth && !self.artifact_attack_applies(&artifact, creature) {
            return None;
        }
        Some(if attack.dice_sides != 0 {
            self.rng.roll(i32::from(attack.dice_sides))
        } else {
            damage.max(1)
        })
    }

    /// How much `object` adds to the chance to hit `creature`.
    /// C: weapon.c:hitval()
    pub(super) fn weapon_to_hit(&mut self, object: ObjectId, creature: Creature) -> i32 {
        let o = self.objects.get(object);
        let (kind, class, blessed, special) = (o.kind, o.class, o.blessed, i32::from(o.special));
        let is_artifact = o.artifact != 0;
        let t = self.creature_type(creature);
        let object_type = &self.catalog.object_types.types[kind.index()];
        let mut bonus = i32::from(object_type.to_hit_bonus());
        let is_spear = class == WEAPON_CLASS && object_type.subtype == P_SPEAR.0;
        if self.objects.is_weapon_or_tool(&self.catalog, object) {
            bonus += special;
            // Check specific weapon against specific monster: blessed weapons
            // used against undead or demons.
            if blessed && self.hates_blessings(creature) {
                bonus += 2;
            }
        }
        if is_spear && KEBABABLE.contains(&t.symbol) {
            bonus += 2;
        }
        // Trident is highly effective against swimmers.
        if kind == TRIDENT && t.is_swimmer() {
            let (x, y) = self.monsters.creature_position(&self.hero, creature);
            if self.is_pool(x, y) {
                bonus += 4;
            } else if matches!(t.symbol, S_EEL | S_SNAKE) {
                bonus += 2;
            }
        }
        // Picks used against xorns and earth elementals.
        if self.objects.is_pick(&self.catalog, object) && t.passes_walls() && t.thick_skinned() {
            bonus += 2;
        }
        if is_artifact {
            bonus += self.artifact_to_hit_bonus(object, creature);
        }
        bonus
    }

    /// The damage that `object` does to `creature`.
    /// C: weapon.c:dmgval()
    pub(crate) fn weapon_damage(&mut self, object: ObjectId, creature: Creature) -> i32 {
        let o = self.objects.get(object);
        let (kind, class, blessed, special) = (o.kind, o.class, o.blessed, i32::from(o.special));
        let (weight, is_artifact, lit) = (o.weight as i32, o.artifact != 0, o.lit);
        if kind == CREAM_PIE {
            return 0;
        }
        let t = self.creature_type(creature);
        let object_type = &self.catalog.object_types.types[kind.index()];
        let (small, large) = (
            i32::from(object_type.small_damage),
            i32::from(object_type.large_damage),
        );
        let material = object_type.material;
        let ball_weight = self.catalog.object_types.types[HEAVY_IRON_BALL.index()].weight as i32;
        let sides = if t.is_big() { large } else { small };
        let mut damage = if sides != 0 { self.rng.roll(sides) } else { 0 };
        damage += if t.is_big() {
            match kind {
                IRON_CHAIN | CROSSBOW_BOLT | MORNING_STAR | PARTISAN | RUNESWORD
                | ELVEN_BROADSWORD | BROADSWORD => 1,
                FLAIL | RANSEUR | VOULGE => self.rng.roll(4),
                ACID_VENOM | HALBERD | SPETUM => self.rng.roll(6),
                BATTLE_AXE | BARDICHE | TRIDENT => self.rng.dice(2, 4),
                TSURUGI | DWARVISH_MATTOCK | TWO_HANDED_SWORD => self.rng.dice(2, 6),
                _ => 0,
            }
        } else {
            match kind {
                IRON_CHAIN | CROSSBOW_BOLT | MACE | SILVER_MACE | WAR_HAMMER | FLAIL | SPETUM
                | TRIDENT => 1,
                BATTLE_AXE | BARDICHE | BILL_GUISARME | GUISARME | LUCERN_HAMMER | MORNING_STAR
                | RANSEUR | BROADSWORD | ELVEN_BROADSWORD | RUNESWORD | VOULGE => self.rng.roll(4),
                ACID_VENOM => self.rng.roll(6),
                _ => 0,
            }
        };
        let is_weapon = self.objects.is_weapon_or_tool(&self.catalog, object);
        if is_weapon {
            // Negative enchantment mustn't produce negative damage.
            damage = (damage + special).max(0);
        }
        if material <= LEATHER && t.thick_skinned() {
            damage = 0; // Thick skinned/scaled creatures don't feel it.
        }
        if t.index == i32::from(PM_SHADE.0) && !self.objects.hurts_shades(&self.catalog, object) {
            damage = 0;
        }
        // "Very heavy iron ball"; weight increase is in increments.
        if kind == HEAVY_IRON_BALL && damage > 0 && weight > ball_weight {
            let steps = (weight - ball_weight) / IRON_BALL_WEIGHT_STEP;
            damage = (damage + self.rng.roll(4 * steps)).min(25); // Objects[].oc_wldam
        }
        // Put weapon vs. monster type damage bonuses in below.
        if is_weapon || matches!(class, GEM_CLASS | BALL_CLASS | CHAIN_CLASS) {
            let mut bonus = 0;
            if blessed && self.hates_blessings(creature) {
                bonus += self.rng.roll(4);
            }
            if self.objects.is_axe(&self.catalog, object) && t.is_wooden() {
                bonus += self.rng.roll(4);
            }
            if material == SILVER && self.creature_hates_silver(creature) {
                bonus += self.rng.roll(20);
            }
            if lit && self.objects.artifact_light(object) && t.hates_light() {
                bonus += self.rng.roll(8);
            }
            // If the weapon is going to get a double damage bonus, adjust this
            // bonus so that effectively it's added after the doubling.
            if bonus > 1
                && is_artifact
                && self
                    .artifact_damage_bonus(object, creature, 25)
                    .unwrap_or(0)
                    >= 25
            {
                bonus = (bonus + 1) / 2;
            }
            damage += bonus;
        }
        if damage > 0 {
            // It's debateable whether a rusted blunt instrument should do less
            // damage than a pristine one, since it will hit with essentially
            // the same impact, but there ought to some penalty for using
            // damaged gear so always subtract erosion even for blunt weapons.
            damage = (damage - self.objects.greatest_erosion(object)).max(1);
        }
        damage
    }

    /// Erodes a random piece of armor of monster `monster`, or with nothing in
    /// the place drawn, perhaps another.
    /// C: uhitm.c:erode_armor()
    pub(crate) fn erode_monster_armor(&mut self, monster: MonsterId, kind: ErosionType) {
        loop {
            let mask = match self.rng.below(5) {
                0 => W_ARMH,
                1 => {
                    let target = [W_ARMC, W_ARM, W_ARMU]
                        .into_iter()
                        .find_map(|mask| self.monsters.which_armor(&self.objects, monster, mask));
                    if let Some(target) = target {
                        let name = self.object_name(target);
                        self.erode_object(target, Some(&name), kind, EF_GREASE | EF_VERBOSE);
                    }
                    return;
                }
                2 => W_ARMS,
                3 => W_ARMG,
                _ => W_ARMF,
            };
            if let Some(target) = self.monsters.which_armor(&self.objects, monster, mask) {
                let name = self.object_name(target);
                if self.erode_object(target, Some(&name), kind, EF_GREASE)
                    != ErosionOutcome::Nothing
                {
                    return;
                }
            }
        }
    }

    /// The hero's spell does `damage`, more or less for their intelligence.
    /// C: zap.c:spell_damage_bonus()
    pub(crate) fn spell_damage_with_bonus(&self, damage: i32) -> i32 {
        let intelligence = self.current_attribute(A_INT);
        let level = self.hero.experience_level;
        // Punish low intelligence before low level else low intelligence gets
        // punished only when high level.
        match intelligence {
            ..=9 if damage > 1 => (damage - 3).max(1),
            ..=9 => damage,
            10..=13 => damage,
            _ if level < 5 => damage,
            14..=18 => damage + 1,
            19..=24 => damage + 2,
            _ if level < 14 => damage + 2,
            _ => damage + 3,
        }
    }

    /// How much better the hero's spell `spell` hits.
    /// C: zap.c:spell_hit_bonus()
    pub(crate) fn spell_to_hit_bonus(&self, spell: ObjectTypeId) -> i32 {
        let bonus = match self.hero.skill_level(self.catalog.spell_skill_type(spell)) {
            P_ISRESTRICTED | P_UNSKILLED => -4,
            P_SKILLED => 2,
            P_EXPERT => 3,
            _ => 0,
        };
        let dexterity = i32::from(self.current_attribute(A_DEX));
        bonus
            + match dexterity {
                ..4 => -3,
                4..6 => -2,
                6..8 => -1,
                8..14 => 0,
                _ => dexterity - 14,
            }
    }

    /// Whether monster `monster` resists magic of class `class` (a wand,
    /// scroll, ...), which then does half of `damage`; it may die of it.
    /// C: zap.c:resist()
    pub(crate) fn monster_resists(
        &mut self,
        monster: MonsterId,
        class: i8,
        damage: i32,
        tell: bool,
    ) -> bool {
        let m = self.monsters.get(monster);
        let t = self.catalog.monster_types[m.species.index()];
        // Fake players always pass resistance test against Conflict.
        if class == RING_CLASS && damage == 0 && !tell && t.is_player_monster() {
            return true;
        }
        let hero_level = self.hero.experience_level;
        let attack_level = match class {
            WAND_CLASS => 12,
            TOOL_CLASS | WEAPON_CLASS => 10, // Instrument, artifact.
            SCROLL_CLASS => 9,
            POTION_CLASS => 6,
            RING_CLASS => 5,
            _ => hero_level, // Spell.
        };
        let defense_level = match i32::from(m.level) {
            0 if t.is_player_monster() => hero_level,
            level => level.clamp(1, 50),
        };
        let resisted =
            self.rng.below(100 + attack_level - defense_level) < i32::from(t.magic_resistance);
        let mut damage = damage;
        if resisted {
            if tell {
                self.shield_monster(monster);
            }
            damage = (damage + 1) / 2;
        }
        if damage != 0 {
            let m = self.monsters.get_mut(monster);
            m.hit_points -= damage;
            if m.is_dead() {
                if self.context.fight_state.monster_uses_item {
                    self.monster_killed(monster, Some(""), i32::from(AD_RBRE.0));
                } else {
                    self.hero_killed(monster);
                }
            }
        }
        resisted
    }

    /// Fire, cold or electricity heals or slows a golem.
    /// C: mon.c:golemeffects()
    pub(crate) fn golem_absorbs(
        &mut self,
        monster: MonsterId,
        damage_type: DamageType,
        damage: i32,
    ) {
        let m = self.monsters.get(monster);
        let (x, y, speed) = (m.position.x, m.position.y, m.speed);
        let (heal, slow) = match (m.species, damage_type) {
            (PM_FLESH_GOLEM, AD_ELEC) => ((damage + 5) / 6, false),
            (PM_FLESH_GOLEM, AD_FIRE | AD_COLD) | (PM_IRON_GOLEM, AD_ELEC) => (0, true),
            (PM_IRON_GOLEM, AD_FIRE) => (damage, false),
            _ => return,
        };
        if slow && speed != crate::object::worn::MSLOW {
            self.monster_adjust_speed(monster, -1);
        }
        if heal != 0
            && self.monsters.heal_monster(monster, heal, 0) != 0
            && self.display.vision.can_see_location(x, y)
        {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} seems healthier."));
        }
    }

    /// How well `creature`'s armor protects from magical attacks, 0 to 3.
    /// C: mhitu.c:magic_negation()
    pub(crate) fn magic_negation(&self, creature: Creature) -> i32 {
        let species = Species(self.creature_type(creature).index as i16);
        let hero = creature.is_hero();
        let protection = &self.hero.properties[PROTECTION];
        // Hero's external protection, or a high priest's inborn one.
        let mut protected = if hero {
            !protection.extrinsic.is_empty()
        } else {
            species == PM_HIGH_CLERIC
        };
        let (mut negation, mut guarding) = (0, false);
        for id in self.objects.object_chain(
            self.monsters
                .creature_inventory(&self.hero_extras, creature),
        ) {
            let o = self.objects.get(id);
            // A_can field is only applicable for armor (which must be worn).
            if o.worn_mask.intersects(W_ARMOR) {
                let t = &self.catalog.object_types.types[o.kind.index()];
                negation = negation.max(i32::from(t.magic_cancellation()));
            } else if o.worn_mask.contains(W_AMUL) {
                guarding = o.kind == AMULET_OF_GUARDING;
            }
            // If we've already confirmed Protection, skip additional checks.
            if hero || protected {
                continue;
            }
            // Omit W_SWAPWEP+W_QUIVER; W_ART+W_ARTI handled by protects().
            let mut mask = W_ARMOR | W_ACCESSORY;
            if self.objects.is_weapon_or_tool(&self.catalog, id) {
                mask |= W_WEP;
            }
            protected =
                self.objects
                    .object_protects(&self.catalog, id, o.worn_mask.intersects(mask));
        }
        if protected {
            // Extrinsic Protection increases mc by 1 (2 for amulet).
            negation = (negation + if guarding { 2 } else { 1 }).min(3);
        } else if negation < 1 {
            // Intrinsic Protection is weaker (play balance; obtaining
            // divine/spell protection is too easy); it confers minimum mc 1
            // instead of 0.
            let blessed = hero
                && ((protection.intrinsic != 0 && self.hero.divine_protection > 0)
                    || self.hero.spell_protection != 0);
            // Aligned priests and angels have innate intrinsic Protection,
            // and so does a hero in such a form.
            let innate = species == PM_ALIGNED_CLERIC || self.creature_type(creature).is_minion();
            negation = i32::from(blessed || innate);
        }
        negation
    }
}

impl ObjectStore {
    /// Whether `object` can hurt shades.
    /// C: artifact.c:shade_glare()
    pub(super) fn hurts_shades(&self, catalog: &Catalog, object: ObjectId) -> bool {
        // Any silver object is effective, and non-silver artifacts with bonus
        // against undead.
        self.material(catalog, object) == SILVER
            || self.artifact_of(catalog, object).is_some_and(|a| {
                a.special_effects.contains(SPFX_DFLAG2) && a.target == M2_UNDEAD.bits()
            })
    }

    /// Whether `object` protects whoever wears it, or carries it.
    /// C: artifact.c:protects()
    fn object_protects(&self, catalog: &Catalog, object: ObjectId, worn: bool) -> bool {
        let o = self.get(object);
        if worn
            && i32::from(catalog.object_types.types[o.kind.index()].property) == PROTECTION as i32
        {
            return true;
        }
        self.artifact_of(catalog, object).is_some_and(|a| {
            a.carried_special_effects.contains(SPFX_PROTECT)
                || (worn && a.special_effects.contains(SPFX_PROTECT))
        })
    }

    /// How eroded `object` is, the worse of its two kinds of erosion.
    /// C macro: obj.h:greatest_erosion()
    pub(crate) fn greatest_erosion(&self, object: ObjectId) -> i32 {
        let o = self.get(object);
        i32::from(o.erosion.max(o.corrosion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;
    use crate::object::Object;

    /// A game whose hero has `value` in attribute `attribute`, and nothing
    /// else adding to it.
    fn game_with_attribute(attribute: usize, value: i8) -> Game {
        let mut game = Game::new(1, 1);
        game.hero.attributes.values[attribute] = value;
        game.hero.attribute_bonus.values[attribute] = 0;
        game.hero.attribute_temporary.values[attribute] = 0;
        game
    }

    /// C's dbon() in weapon.c: -1 below 6, 0 to 15, 1 for 16 and 17, 2 for
    /// 18, then 3 to 18/75, 4 to 18/90, 5 to 18/99 and 6 from 18/100
    /// (STR18(x) is 18 + x). Strength is the hero's, read through ACURR(),
    /// which needs a whole `Game`.
    #[test]
    fn strength_adds_to_damage_by_steps() {
        for (strength, bonus) in [
            (3, -1),
            (5, -1),
            (6, 0),
            (15, 0),
            (16, 1),
            (17, 1),
            (18, 2),
            (19, 3),
            (93, 3),
            (94, 4),
            (108, 4),
            (109, 5),
            (117, 5),
            (118, 6),
            (125, 6),
        ] {
            let game = game_with_attribute(A_STR, strength);
            assert_eq!(game.strength_damage_bonus(), bonus, "strength {strength}");
        }
    }

    /// C's dbon() in weapon.c: a polymorphed hero (Upolyd) gets no bonus.
    /// Needs a whole `Game`, as above.
    #[test]
    fn a_polymorphed_hero_gets_no_strength_bonus() {
        let mut game = game_with_attribute(A_STR, 118);
        game.hero.original_species = PM_HUMAN;
        game.hero.current_species = PM_JACKAL;
        assert_eq!(game.strength_damage_bonus(), 0);
    }

    /// C's spell_damage_bonus() in zap.c: low intelligence takes 3 (not
    /// below 1, and 0 stays 0); 14 and up adds 1, 19 and up 2 and 25 adds
    /// 3, but only from level 5, and 3 only from level 14. Intelligence
    /// and level are the hero's, which need a whole `Game`.
    #[test]
    fn intelligence_and_level_change_spell_damage() {
        // (intelligence, level, damage, result)
        for (intelligence, level, damage, result) in [
            (9, 1, 0, 0),
            (9, 1, 1, 1),
            (9, 1, 2, 1),
            (9, 1, 3, 1),
            (9, 1, 4, 1),
            (9, 1, 10, 7),
            (3, 30, 10, 7),
            (10, 30, 10, 10),
            (13, 30, 10, 10),
            (14, 4, 10, 10),
            (25, 4, 10, 10),
            (14, 5, 10, 11),
            (18, 5, 10, 11),
            (19, 5, 10, 12),
            (24, 30, 10, 12),
            (25, 13, 10, 12),
            (25, 14, 10, 13),
        ] {
            let mut game = game_with_attribute(A_INT, intelligence);
            game.hero.experience_level = level;
            assert_eq!(
                game.spell_damage_with_bonus(damage),
                result,
                "intelligence {intelligence}, level {level}, damage {damage}"
            );
        }
    }

    /// C's spell_hit_bonus() in zap.c: -4 restricted or unskilled, 0 basic,
    /// 2 skilled, 3 expert in the spell's school; then -3 for dexterity
    /// below 4, -2 below 6, -1 below 8, nothing to 13 and dexterity - 14
    /// from 14. Needs a whole `Game` for the hero's skills and dexterity.
    #[test]
    fn skill_and_dexterity_change_spell_to_hit() {
        // (skill in attack spells, dexterity, bonus)
        for (skill, dexterity, bonus) in [
            (P_ISRESTRICTED, 10, -4),
            (P_UNSKILLED, 10, -4),
            (P_BASIC, 10, 0),
            (P_SKILLED, 10, 2),
            (P_EXPERT, 10, 3),
            (P_BASIC, 3, -3),
            (P_BASIC, 4, -2),
            (P_BASIC, 5, -2),
            (P_BASIC, 6, -1),
            (P_BASIC, 7, -1),
            (P_BASIC, 8, 0),
            (P_BASIC, 13, 0),
            (P_BASIC, 14, 0),
            (P_BASIC, 18, 4),
            (P_UNSKILLED, 3, -7),
            (P_EXPERT, 25, 14),
        ] {
            let mut game = game_with_attribute(A_DEX, dexterity);
            game.hero.weapon_skills[P_ATTACK_SPELL.index()].skill = skill.into();
            assert_eq!(
                game.spell_to_hit_bonus(SPE_FORCE_BOLT),
                bonus,
                "skill {skill}, dexterity {dexterity}"
            );
        }
    }

    /// C's hitval() in weapon.c, for objects that are no artifacts (so no
    /// die is rolled): enchantment of weapons and weapon-tools, the type's
    /// to-hit bonus, 2 for blessed weapons against undead, 2 for spears
    /// against S_XORN, S_DRAGON..., 2 for a trident against eels and
    /// snakes out of water, 2 for picks against wall-passing thick-skinned
    /// monsters. WEPTOOL() in objects.h puts a tool's direction (PIERCE 1,
    /// WHACK 4) in its to-hit bonus, so a pick-axe has +4 and a unicorn
    /// horn +1. Needs a whole `Game`: hitval() takes the defender's terrain
    /// for the trident.
    #[test]
    fn weapons_hit_better_against_some_monsters() {
        // (weapon, enchantment, blessed, defender, bonus)
        let cases = [
            (LONG_SWORD, 0, false, PM_NEWT, 0),
            (LONG_SWORD, 3, false, PM_NEWT, 3),
            (LONG_SWORD, -3, false, PM_NEWT, -3),
            (LONG_SWORD, 0, true, PM_KOBOLD_ZOMBIE, 2),
            (LONG_SWORD, 0, true, PM_NEWT, 0),
            (DAGGER, 0, false, PM_NEWT, 2),
            (ELVEN_DAGGER, 1, false, PM_NEWT, 3),
            (SPEAR, 0, false, PM_RED_DRAGON, 2),
            (SPEAR, 0, false, PM_NEWT, 0),
            (JAVELIN, 0, false, PM_XORN, 2),
            (TRIDENT, 0, false, PM_GIANT_EEL, 2),
            (TRIDENT, 0, false, PM_NEWT, 0),
            (TRIDENT, 0, false, PM_XORN, 0),
            (PICK_AXE, 0, false, PM_XORN, 6),
            (PICK_AXE, 0, false, PM_NEWT, 4),
            (DWARVISH_MATTOCK, 0, false, PM_XORN, 1),
            (UNICORN_HORN, 0, false, PM_NEWT, 1),
            (TOWEL, 5, true, PM_KOBOLD_ZOMBIE, 0),
            (ROCK, 0, true, PM_KOBOLD_ZOMBIE, 0),
        ];
        for (i, (kind, special, blessed, species, bonus)) in cases.into_iter().enumerate() {
            let mut game = Game::new(1, 1);
            let id = 100 + i as u32;
            let class = game.catalog.object_types.types[kind.index()].class;
            let object = game.objects.insert(Object {
                id,
                kind,
                class,
                special,
                blessed,
                quantity: 1,
                ..Object::default()
            });
            let monster = game.monsters.insert(Monster {
                id,
                species,
                shapeshifter_species: NON_PM,
                ..Monster::default()
            });
            assert_eq!(
                game.weapon_to_hit(object, Creature::Monster(monster)),
                bonus,
                "{kind:?} {special} blessed {blessed} against {species:?}"
            );
        }
    }

    /// C's shade_glare() in artifact.c: silver hurts shades, and so do
    /// artifacts that do extra damage to undead (SPFX_DFLAG2, M2_UNDEAD).
    #[test]
    fn silver_and_undead_slayers_hurt_shades() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        let cases = [
            (LONG_SWORD, 0, false),
            (SILVER_SABER, 0, true),
            (SILVER_DAGGER, 0, true),
            (LONG_SWORD, ART_SUNSWORD.0, true),
            (LONG_SWORD, ART_GIANTSLAYER.0, false),
            (LONG_SWORD, ART_EXCALIBUR.0, false),
            (SILVER_MACE, ART_DEMONBANE.0, true),
        ];
        for (i, (kind, artifact, hurts)) in cases.into_iter().enumerate() {
            let object = store.insert(Object {
                id: i as u32 + 1,
                kind,
                class: WEAPON_CLASS,
                artifact: artifact as i8,
                quantity: 1,
                ..Object::default()
            });
            assert_eq!(
                store.hurts_shades(&catalog, object),
                hurts,
                "{kind:?} artifact {artifact}"
            );
        }
    }
}

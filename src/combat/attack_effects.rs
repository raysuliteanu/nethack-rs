// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from uhitm.c, mhitm.c, timeout.c, mon.c,
// eat.c, muse.c and mhitu.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (C) 1990 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! What each type of damage does when a monster's attack hits (`uhitm.c`'s
//! `mhitm_ad_*()`), to the hero or to another monster. The hero's own attacks
//! in another form use those of `hero_form_attacks.rs`.
//!
//! C: uhitm.c

use crate::combat::monster_attacks_hero::{LEFT_SIDE, RIGHT_SIDE};
use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::dungeon::level::Terrain;
use crate::dungeon::level::is_on_map;
use crate::dungeon::teleport::{RLOC_MSG, RLOC_NOMSG};
use crate::game::Catalog;
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::LEG;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::ErosionType;
use crate::object::names::grammar::possessive;
use crate::object::worn::MSLOW;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::sign_of;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::Attack;
use nethack_data::tables::DamageType;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// What an attack that hit does.
/// C: struct mhitm_data
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AttackResult {
    pub(crate) damage: i32,
    /// C: hitflags
    pub(crate) flags: AttackOutcome,
    /// Part of the damage lowers the hero's maximum hit points.
    /// C: permdmg
    pub(crate) permanent: bool,
    /// C: dieroll
    pub(crate) die_roll: i32,
    /// There is no more to do.
    pub(crate) done: bool,
}

impl AttackResult {
    /// The attack ends here, with `flags`.
    fn finish(&mut self, flags: AttackOutcome) {
        self.flags = flags;
        self.done = true;
    }
}

impl Game {
    /// Whether `defender`'s armor keeps `aggressor`'s attack from having its
    /// magical effect.
    /// C: uhitm.c:mhitm_mgc_atk_negated()
    fn magic_attack_negated(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        verbosely: bool,
    ) -> bool {
        if self.monsters.get(aggressor).cancelled {
            return true; // No message if attacker has been cancelled.
        }
        // Armor's magic cancellation factor: 1, 2 or 3 negate 30%, 60%, 90%.
        let protection = self.magic_negation(defender);
        if self.rng.below(10) >= 3 * protection {
            return false;
        }
        // Attacker has been negated.
        if verbosely {
            match defender {
                Creature::Hero => self.you("avoid harm."),
                Creature::Monster(d)
                    if self.context.fight_state.visible && self.can_see_monster(d) =>
                {
                    self.report_monster(d, "avoids harm.");
                }
                Creature::Monster(_) => {}
            }
        }
        true
    }

    fn report_monster(&mut self, monster: MonsterId, what: &str) {
        let name = self.monster_name_upper(monster);
        self.print_monster_message(Some(monster), &format!("{name} {what}"));
    }

    /// Whether the hero sees the fight and `monster` in it.
    fn sees_fighter(&self, monster: MonsterId) -> bool {
        self.context.fight_state.visible && self.can_see_monster(monster)
    }

    /// Monster `defender` has died of `aggressor`'s attack, which may grow.
    fn aggressor_killed(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        result: &mut AttackResult,
    ) {
        let alive = self.grow_up_monster(aggressor, Some(defender));
        result.finish(
            AttackOutcome::DEFENDER_DIED
                | if alive {
                    AttackOutcome::empty()
                } else {
                    AttackOutcome::AGGRESSOR_DIED
                },
        );
    }

    /// The attack `attack` of monster `aggressor` that hit `defender` has its
    /// effect.
    /// C: uhitm.c:mhitm_adtyping()
    /// C: uhitm.c:mhitm_ad_samu()
    /// C: uhitm.c:mhitm_ad_pest()
    pub(super) fn attack_has_effect(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        match attack.damage_type {
            AD_STUN => self.attack_stuns(aggressor, defender, attack, result),
            AD_LEGS => self.attack_hurts_legs(aggressor, defender, attack, result),
            AD_WERE => self.attack_spreads_lycanthropy(aggressor, defender, attack, result),
            AD_HEAL => self.attack_heals(aggressor, defender, attack, result),
            AD_PHYS => self.attack_hurts(aggressor, defender, attack, result),
            AD_FIRE => self.attack_burns(aggressor, defender, attack, result),
            AD_COLD => self.attack_freezes(aggressor, defender, attack, result),
            AD_ELEC => self.attack_shocks(aggressor, defender, attack, result),
            AD_ACID => self.attack_splashes_acid(aggressor, defender, attack, result),
            AD_STON => self.attack_petrifies(aggressor, defender, attack, result),
            AD_SSEX => self.attack_seduces(aggressor, defender, attack, result),
            AD_SITM | AD_SEDU => self.attack_steals(aggressor, defender, attack, result),
            AD_SGLD => self.attack_steals_gold(aggressor, defender, attack, result),
            AD_TLPT => self.attack_teleports(aggressor, defender, attack, result),
            AD_BLND => self.attack_blinds(aggressor, defender, attack, result),
            AD_CURS => self.attack_curses(aggressor, defender, attack, result),
            AD_DRLI => self.attack_drains_life(aggressor, defender, attack, result),
            AD_RUST => self.attack_rusts(aggressor, defender, attack, result),
            AD_CORR => self.attack_corrodes(aggressor, defender, attack, result),
            AD_DCAY => self.attack_rots(aggressor, defender, attack, result),
            AD_DREN => self.attack_drains_energy(aggressor, defender, attack, result),
            AD_DRST | AD_DRDX | AD_DRCO => {
                self.attack_poisons(aggressor, defender, attack, result);
            }
            AD_DRIN => self.attack_eats_brain(aggressor, defender, attack, result),
            AD_STCK => self.attack_sticks(aggressor, defender, attack, result),
            AD_WRAP => self.attack_wraps(aggressor, defender, attack, result),
            AD_PLYS => self.attack_paralyzes(aggressor, defender, attack, result),
            AD_SLEE => self.attack_puts_to_sleep(aggressor, defender, attack),
            AD_SLIM => self.attack_slimes(aggressor, defender, attack, result),
            AD_ENCH => self.attack_disenchants(aggressor, defender, attack),
            AD_SLOW => self.attack_slows(aggressor, defender, attack),
            AD_CONF => self.attack_confuses(aggressor, defender, attack, result),
            AD_POLY => self.attack_polymorphs(aggressor, defender, attack, result),
            AD_DISE => self.attack_infects(aggressor, defender, attack, result),
            AD_SAMU => {
                if defender.is_hero() {
                    self.report_hit(aggressor, attack);
                    // When the Wiz hits, 1/20 steals the amulet.
                    if self.rng.below(20) == 0 {
                        self.monster_steals_special_item(aggressor);
                    }
                } else {
                    result.damage = 0;
                }
            }
            AD_DETH => self.attack_is_deadly(aggressor, defender, attack, result),
            AD_PEST => {
                if defender.is_hero() {
                    self.report_monster(aggressor, "reaches out, and you feel fever and chills.");
                    self.monster_infects_hero(aggressor); // Plus the normal damage.
                } else {
                    self.attack_infects(aggressor, defender, attack, result);
                }
            }
            AD_FAMN => self.attack_starves(aggressor, defender, result),
            AD_DGST => self.attack_digests(aggressor, defender, result),
            AD_HALU => self.attack_dazzles(aggressor, defender, result),
            _ => result.damage = 0,
        }
    }

    /// C: uhitm.c:mhitm_ad_rust()
    fn attack_rusts(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        self.attack_spoils_armor(
            aggressor,
            defender,
            attack,
            result,
            ErosionType::Rust,
            AD_RUST,
        );
    }

    /// C: uhitm.c:mhitm_ad_corr()
    fn attack_corrodes(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let kind = ErosionType::Corrode;
        self.attack_spoils_armor(aggressor, defender, attack, result, kind, AD_CORR);
    }

    /// C: uhitm.c:mhitm_ad_dcay()
    fn attack_rots(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        self.attack_spoils_armor(
            aggressor,
            defender,
            attack,
            result,
            ErosionType::Rot,
            AD_DCAY,
        );
    }

    /// Rust, corrosion and decay, which destroy some golems.
    fn attack_spoils_armor(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
        kind: ErosionType,
        damage_type: DamageType,
    ) {
        let cancelled = self.monsters.get(aggressor).cancelled;
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if !cancelled {
                self.erode_hero_armor(kind);
            }
            return;
        };
        if cancelled {
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, d);
        let falls_apart = match damage_type {
            AD_RUST => t.completely_rusts(),
            AD_DCAY => t.completely_rots(),
            _ => false,
        };
        if falls_apart {
            // PM_IRON_GOLEM, or PM_WOOD_GOLEM and PM_LEATHER_GOLEM.
            if self.sees_fighter(d) {
                let how = if self.monster_life_saver(d).is_none() {
                    "falls"
                } else {
                    "starts to fall"
                };
                self.report_monster(d, &format!("{how} to pieces!"));
            }
            self.monster_killed(d, None, i32::from(damage_type.0));
            if !self.monsters.get(d).is_dead() {
                result.finish(AttackOutcome::MISSED);
                return;
            }
            self.aggressor_killed(aggressor, d, result);
            return;
        }
        self.erode_monster_armor(d, kind);
        self.monsters.stop_waiting(d);
        result.damage = 0;
    }

    /// C: uhitm.c:mhitm_ad_dren()
    fn attack_drains_energy(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let negated = self.magic_attack_negated(aggressor, defender, false);
        if defender.is_hero() {
            self.report_hit(aggressor, attack);
        }
        if !negated && self.rng.below(4) == 0 {
            match defender {
                Creature::Hero => self.drain_hero_energy(result.damage, false),
                Creature::Monster(d) => {
                    let message = self.context.fight_state.visible
                        && self.can_spot_monster(d)
                        && attack.kind != AT_ENGL;
                    self.drain_monster_energy(d, message);
                }
            }
        }
        result.damage = 0;
    }

    /// Drains a monster's energy, so that it cannot use its magic for a while.
    /// C: mhitm.c:xdrainenergym()
    pub(super) fn drain_monster_energy(&mut self, monster: MonsterId, message: bool) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Limit draining.
        if self.monsters.get(monster).special_attack_timeout < 20
            && (t.has_attack_type(AT_MAGC) || t.has_attack_type(AT_BREA))
        {
            let turns = self.rng.dice(2, 2);
            self.monsters.get_mut(monster).special_attack_timeout += turns;
            if message {
                self.report_monster(monster, "seems lethargic.");
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_drli()
    fn attack_drains_life(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if self.rng.below(3) == 0
                && !self.hero.has_property(DRAIN_RES)
                && !self.magic_attack_negated(aggressor, defender, true)
            {
                self.lose_experience_level(Some("life drainage"));
            }
            return;
        };
        // Mhitm_ad_deth gets redirected here for Death's touch.
        let deadly = attack.damage_type == AD_DETH;
        if !(deadly
            || (self.rng.below(3) == 0
                && !(self.resists_level_drain(defender) || self.is_defended(defender, AD_DRLI))
                && !self.magic_attack_negated(aggressor, defender, true)))
        {
            return;
        }
        if !deadly {
            result.damage = self.rng.dice(2, 6); // Stormbringer uses monhp_per_lvl.
        }
        if self.context.fight_state.visible && self.can_spot_monster(d) {
            self.report_monster(d, "becomes weaker!");
        }
        let m = self.monsters.get_mut(d);
        let level = i32::from(m.level);
        if m.max_hit_points - result.damage > level {
            m.max_hit_points -= result.damage;
        } else if m.max_hit_points > level {
            // Limit floor of mhpmax reduction to current m_lev + 1; avoid
            // increasing it if somehow already less than that.
            m.max_hit_points = level + 1;
        }
        if level == 0 {
            // Automatic kill if drained past level 0.
            result.damage = m.hit_points;
        } else {
            m.level -= 1;
        }
    }

    /// Elemental damage shared by fire, cold and electricity; false if it ends
    /// here.
    fn attack_fire_burns_away(&mut self, aggressor: MonsterId, d: MonsterId) -> Option<bool> {
        let t = self.monsters.monster_type_of(&self.catalog, d);
        if !t.completely_burns() {
            return None;
        }
        // Paper golem or straw golem.
        if self.sees_fighter(d) {
            let how = if self.monster_life_saver(d).is_none() {
                "burns completely!"
            } else {
                "is totally engulfed in flames!"
            };
            self.report_monster(d, how);
        }
        self.monster_killed(d, None, i32::from(AD_FIRE.0));
        let _ = aggressor;
        Some(self.monsters.get(d).is_dead())
    }

    /// C: uhitm.c:mhitm_ad_fire()
    /// C: timeout.c:burn_away_slime()
    fn attack_burns(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let original = result.damage;
        if defender.is_hero() {
            self.report_hit(aggressor, attack);
        }
        if self.magic_attack_negated(aggressor, defender, true) {
            result.damage = 0;
            return;
        }
        let how = self.creature_type(defender).on_fire(attack);
        let Creature::Monster(d) = defender else {
            self.print_message(&format!("You're {how}!"));
            if self.creature_type(defender).completely_burns() {
                // Paper or straw golem.
                self.you("go up in flames!");
                // This is okay with unchanging.
                self.return_to_own_form();
                return;
            }
            if self.resists_fire(defender) {
                self.print_message_the("fire doesn't feel hot!");
                self.monsters_notice_resistance(M_SEEN_FIRE);
                result.damage = 0;
            } else {
                self.monsters_forget_resistance(M_SEEN_FIRE);
            }
            self.destroy_hero_items_sometimes(aggressor, AD_FIRE, original);
            if self.hero.properties[SLIMED].intrinsic != 0 {
                self.make_slimed(0, Some("The slime that covers you is burned away!"));
            }
            return;
        };
        if self.sees_fighter(d) {
            self.report_monster(d, &format!("is {how}!"));
        }
        match self.attack_fire_burns_away(aggressor, d) {
            Some(true) => return self.aggressor_killed(aggressor, d, result),
            Some(false) => return result.finish(AttackOutcome::MISSED),
            None => {}
        }
        if self.resists_fire(defender) || self.is_defended(defender, AD_FIRE) {
            if self.sees_fighter(d) {
                let name = self.monster_name(d);
                self.print_message_the(&format!("fire doesn't seem to burn {name}!"));
            }
            let m = self.monsters.get(d);
            let (x, y) = (m.position.x, m.position.y);
            self.shield_effect(x, y);
            self.golem_absorbs(d, AD_FIRE, result.damage);
            result.damage = 0;
        }
        result.damage += self.destroy_monster_items(d, AD_FIRE, original);
        let inventory = self.monsters.get(d).inventory;
        self.ignite_items(inventory);
    }

    /// A hit of fire, cold or electricity on the hero may destroy things.
    fn destroy_hero_items_sometimes(
        &mut self,
        aggressor: MonsterId,
        damage_type: DamageType,
        damage: i32,
    ) {
        if i32::from(self.monsters.get(aggressor).level) > self.rng.below(20) {
            self.destroy_items(damage_type, damage);
            if damage_type == AD_FIRE {
                let inventory = self.hero_extras.inventory;
                self.ignite_items(inventory);
            }
        }
    }

    /// Shows and says that monster `monster`'s resistance protects it.
    /// C: mon.c:shieldeff_mon()
    pub(crate) fn shield_monster(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.shield_effect(x, y);
        // Does not depend on seeing the monster; the shield effect is visible.
        if self.display.vision.can_see_location(x, y) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} resists!"));
        }
    }

    /// C: uhitm.c:mhitm_ad_cold()
    fn attack_freezes(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let original = result.damage;
        if defender.is_hero() {
            self.report_hit(aggressor, attack);
        }
        if self.magic_attack_negated(aggressor, defender, true) {
            result.damage = 0;
            return;
        }
        let Creature::Monster(d) = defender else {
            self.print_message("You're covered in frost!");
            if self.resists_cold(defender) {
                self.print_message_the("frost doesn't seem cold!");
                self.monsters_notice_resistance(M_SEEN_COLD);
                result.damage = 0;
            } else {
                self.monsters_forget_resistance(M_SEEN_COLD);
            }
            self.destroy_hero_items_sometimes(aggressor, AD_COLD, original);
            return;
        };
        if self.sees_fighter(d) {
            self.report_monster(d, "is covered in frost!");
        }
        if self.resists_cold(defender) || self.is_defended(defender, AD_COLD) {
            if self.sees_fighter(d) {
                let name = self.monster_name(d);
                self.print_message_the(&format!("frost doesn't seem to chill {name}!"));
            }
            let m = self.monsters.get(d);
            let (x, y) = (m.position.x, m.position.y);
            self.shield_effect(x, y);
            self.golem_absorbs(d, AD_COLD, result.damage);
            result.damage = 0;
        }
        result.damage += self.destroy_monster_items(d, AD_COLD, original);
    }

    /// C: uhitm.c:mhitm_ad_elec()
    fn attack_shocks(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let original = result.damage;
        if defender.is_hero() {
            self.report_hit(aggressor, attack);
        }
        if self.magic_attack_negated(aggressor, defender, true) {
            result.damage = 0;
            return;
        }
        let Creature::Monster(d) = defender else {
            self.you("get zapped!");
            if self.resists_shock(defender) {
                self.print_message_the("zap doesn't shock you!");
                self.monsters_notice_resistance(M_SEEN_ELEC);
                result.damage = 0;
            } else {
                self.monsters_forget_resistance(M_SEEN_ELEC);
            }
            self.destroy_hero_items_sometimes(aggressor, AD_ELEC, original);
            return;
        };
        if self.sees_fighter(d) {
            self.report_monster(d, "gets zapped!");
        }
        if self.resists_shock(defender) || self.is_defended(defender, AD_ELEC) {
            if self.sees_fighter(d) {
                let name = self.monster_name(d);
                self.print_message_the(&format!("zap doesn't shock {name}!"));
            }
            let m = self.monsters.get(d);
            let (x, y) = (m.position.x, m.position.y);
            self.shield_effect(x, y);
            self.golem_absorbs(d, AD_ELEC, result.damage);
            result.damage = 0;
        }
        result.damage += self.destroy_monster_items(d, AD_ELEC, original);
    }

    /// C: uhitm.c:mhitm_ad_acid()
    fn attack_splashes_acid(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let cancelled = self.monsters.get(aggressor).cancelled;
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if cancelled || self.rng.below(3) != 0 {
                result.damage = 0;
                return;
            }
            let acid = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "acid");
            if self.resists_acid(defender) {
                self.print_message(&format!("You're covered in {acid}, but it seems harmless."));
                self.monsters_notice_resistance(M_SEEN_ACID);
                result.damage = 0;
            } else {
                self.print_message(&format!("You're covered in {acid}!  It burns!"));
                self.exercise(A_STR, false);
                self.monsters_forget_resistance(M_SEEN_ACID);
            }
            return;
        };
        if cancelled {
            result.damage = 0;
            return;
        }
        let seen = self.sees_fighter(d);
        if self.resists_acid(defender) || self.is_defended(defender, AD_ACID) {
            if seen {
                let (name, acid) = self.in_call_order(
                    |g| g.monster_name_upper(d),
                    |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "acid"),
                );
                self.print_message(&format!(
                    "{name} is covered in {acid}, but it seems harmless."
                ));
            }
            result.damage = 0;
        } else if seen {
            let (name, acid) = self.in_call_order(
                |g| g.monster_name_upper(d),
                |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "acid"),
            );
            self.print_monster_message(Some(d), &format!("{name} is covered in {acid}!"));
            let name = self.monster_name(d);
            self.print_message(&format!("It burns {name}!"));
        }
        if self.rng.below(30) == 0 {
            self.erode_monster_armor(d, ErosionType::Corrode);
        }
        if self.rng.below(6) == 0
            && let Some(weapon) = self.monsters.get(d).weapon
        {
            self.acid_damages(weapon);
        }
    }

    /// C: uhitm.c:mhitm_ad_sgld()
    fn attack_steals_gold(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let cancelled = self.monsters.get(aggressor).cancelled;
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            // Leprechauns don't steal from their own kind.
            let same = self.creature_type(defender).symbol
                == self
                    .monsters
                    .monster_type_of(&self.catalog, aggressor)
                    .symbol;
            if !same && !cancelled {
                self.monster_steals_gold(aggressor);
            }
            return;
        };
        result.damage = 0;
        if cancelled {
            return;
        }
        // Technically incorrect; no check for stealing gold from between
        // mdef's feet...
        let Some(gold) = self.objects.gold_in(self.monsters.get(d).inventory) else {
            return;
        };
        self.extract_object(gold);
        self.add_to_monster_inventory(aggressor, gold);
        self.monsters.stop_waiting(d);
        let name = self.monster_name_upper(aggressor);
        if self.sees_fighter(d) {
            let other = self.monster_name(d);
            self.print_message(&format!("{name} steals some gold from {other}."));
        }
        if !self.teleport_restricted(aggressor) {
            self.thief_teleports(aggressor, &name, result);
        }
    }

    /// Thief `aggressor`, called `name`, teleports away after its theft.
    fn thief_teleports(&mut self, aggressor: MonsterId, name: &str, result: &mut AttackResult) {
        let spotted = self.can_spot_monster(aggressor);
        result.flags = AttackOutcome::AGGRESSOR_DONE;
        self.relocate_monster_with(aggressor, RLOC_NOMSG);
        if self.context.fight_state.visible && spotted && !self.can_spot_monster(aggressor) {
            self.print_message(&format!("{name} suddenly disappears!"));
        }
    }

    /// C: uhitm.c:mhitm_ad_tlpt()
    fn attack_teleports(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if self.magic_attack_negated(aggressor, defender, false) {
                self.you("are not affected.");
                return;
            }
            self.attack_teleports_hero(result);
            return;
        };
        let m = self.monsters.get(d);
        if self.monsters.get(aggressor).cancelled
            || result.damage >= m.hit_points
            || self.teleport_restricted(d)
        {
            return; // Works only if hit points left.
        }
        if self.magic_attack_negated(aggressor, defender, true) {
            if self.context.fight_state.visible {
                self.report_monster(d, "is not affected.");
            }
            return;
        }
        let seen = self.can_spot_monster(d);
        // Save the name before monster teleports, otherwise we'll get "it" in
        // the suddenly disappears message.
        let name = (self.context.fight_state.visible && seen).then(|| self.monster_name_upper(d));
        self.monsters.stop_waiting(d);
        self.relocate_monster_with(d, RLOC_NOMSG);
        if let Some(name) = name
            && !self.can_spot_monster(d)
            && self.hero.steed != Some(d)
        {
            self.print_message(&format!("{name} suddenly disappears!"));
        }
        let m = self.monsters.get_mut(d);
        if result.damage >= m.hit_points {
            // See hitmu(mhitu.c).
            if m.hit_points == 1 {
                m.hit_points += 1;
            }
            result.damage = m.hit_points - 1;
        }
    }

    /// C: uhitm.c:mhitm_ad_blnd()
    fn attack_blinds(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        match defender {
            Creature::Hero => {
                let kind = attack.kind;
                if self.can_blind(Some(Creature::Monster(aggressor)), defender, kind, None) {
                    if !self.hero.blind() {
                        let name = self.monster_name_upper(aggressor);
                        self.print_message(&format!("{name} blinds you!"));
                    }
                    let already =
                        self.hero.properties[BLINDED].intrinsic & crate::hero::attributes::TIMEOUT;
                    self.make_blinded(already + i64::from(result.damage), false);
                    if !self.hero.blind() {
                        self.your("vision quickly clears.");
                    }
                }
            }
            Creature::Monster(d) => self.monster_blinds_monster(aggressor, d, attack),
        }
        result.damage = 0;
    }

    /// Monster `aggressor` blinds `defender`, if it can.
    /// C: uhitm.c:mhitm_ad_blnd()
    pub(super) fn monster_blinds_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
    ) {
        let kind = attack.kind;
        let (a, d) = (Creature::Monster(aggressor), Creature::Monster(defender));
        if !self.can_blind(Some(a), d, kind, None) {
            return;
        }
        let m = self.monsters.get(defender);
        if self.context.fight_state.visible && m.can_see && self.can_spot_monster(defender) {
            // Feedback for becoming blinded is given if observed telepathically
            // (canspotmon suffices) but additional info about archon's glow is
            // only given if seen. C asks whether the *defender* is an Archon.
            let name = self.monster_name_upper(defender);
            let believed_y = if self.monsters.get(defender).species == PM_ARCHON
                && self.can_see_monster(defender)
            {
                let whose = possessive(&self.monster_name(aggressor));
                format!(" by {whose} radiance")
            } else {
                String::new()
            };
            self.print_message(&format!("{name} is blinded{believed_y}."));
        }
        let turns = self
            .rng
            .dice(i32::from(attack.dice_count), i32::from(attack.dice_sides));
        let m = self.monsters.get_mut(defender);
        m.blinded_timeout = (turns + i32::from(m.blinded_timeout)).min(127) as _;
        m.can_see = false;
        self.monsters.stop_waiting(defender);
    }

    /// C: uhitm.c:mhitm_ad_curs()
    fn attack_curses(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        if defender.is_hero() {
            self.report_hit(aggressor, attack);
        }
        let a = self.monsters.get(aggressor);
        let (gremlin, cancelled) = (a.species == PM_GREMLIN, a.cancelled);
        if !self.clock.night() && gremlin {
            return;
        }
        if cancelled || self.rng.below(10) != 0 {
            return;
        }
        let Creature::Monster(d) = defender else {
            if !self.hero.deaf() {
                if self.hero.blind() {
                    self.you_hear("laughter.");
                } else {
                    let name = self.monster_name_upper(aggressor);
                    self.print_monster_message(Some(aggressor), &format!("{name} chuckles."));
                }
            }
            if self.hero.current_species == PM_CLAY_GOLEM {
                self.print_message("Some writing vanishes from your head!");
                // This is okay with unchanging.
                self.return_to_own_form();
                return;
            }
            let lost = self.lose_random_intrinsic();
            self.give_monster_property(aggressor, lost);
            return;
        };
        self.monsters.get_mut(d).cancelled = true; // Cancelled regardless of lifesave.
        self.monsters.stop_waiting(d);
        let t = self.monsters.monster_type_of(&self.catalog, d);
        if t.is_were() && t.symbol != S_HUMAN {
            self.change_were(d);
        }
        if t.index == i32::from(PM_CLAY_GOLEM.0) {
            if self.sees_fighter(d) {
                let whose = possessive(&self.monster_name(d));
                self.print_message(&format!("Some writing vanishes from {whose} head!"));
                self.report_monster(d, "is destroyed!");
            }
            self.monster_dies(d);
            let m = self.monsters.get(d);
            if !m.is_dead() {
                result.finish(AttackOutcome::MISSED);
                return;
            } else if m.tameness != 0 && !self.context.fight_state.visible {
                self.have_feeling("strangely sad");
            }
            self.aggressor_killed(aggressor, d, result);
            return;
        }
        if !self.hero.deaf() {
            if !self.context.fight_state.visible {
                self.you_hear("laughter.");
            } else if self.can_see_monster(aggressor) {
                self.report_monster(aggressor, "chuckles.");
            }
        }
    }

    /// Monster `aggressor`'s attack poisons monster `defender`.
    /// C: uhitm.c:mhitm_really_poison()
    fn attack_really_poisons(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let visible = self.context.fight_state.visible;
        let aggressor_seen = visible && self.can_spot_monster(aggressor);
        if aggressor_seen {
            let whose = possessive(&self.monster_name_upper(aggressor));
            let what = self
                .monsters
                .poisonous_part(&self.objects, aggressor, attack);
            self.print_message(&format!("{whose} {what} was poisoned!"));
        }
        if self.resists_poison(Creature::Monster(defender)) {
            if aggressor_seen && self.can_spot_monster(defender) {
                let name = self.monster_name(defender);
                self.print_message_the(&format!("poison doesn't seem to affect {name}."));
            }
        } else {
            result.damage += self.rng.range(10, 6);
            if result.damage >= self.monsters.get(defender).hit_points
                && visible
                && self.can_spot_monster(defender)
            {
                self.print_message_the("poison was deadly...");
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_drst()
    fn attack_poisons(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let negated = self.magic_attack_negated(aggressor, defender, false);
        match defender {
            Creature::Hero => {
                let attribute = match attack.damage_type {
                    AD_DRDX => A_DEX,
                    AD_DRCO => A_CON,
                    _ => A_STR,
                };
                self.report_hit(aggressor, attack);
                if !negated && self.rng.below(8) == 0 {
                    let whose = possessive(&self.monster_name_upper(aggressor));
                    let what = self
                        .monsters
                        .poisonous_part(&self.objects, aggressor, attack);
                    self.monster_poisons_hero(aggressor, &format!("{whose} {what}"), attribute, 30);
                }
            }
            Creature::Monster(d) => {
                if !negated && self.rng.below(8) == 0 {
                    self.attack_really_poisons(aggressor, d, attack, result);
                }
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_drin()
    fn attack_eats_brain(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let Creature::Monster(d) = defender else {
            self.attack_eats_hero_brain(aggressor, attack, result);
            return;
        };
        if self.context.not_on_head || !self.monsters.monster_type_of(&self.catalog, d).has_head() {
            if self.context.fight_state.visible && self.can_spot_monster(d) {
                self.report_monster(d, "doesn't seem harmed.");
            }
            // Not clear what to do for green slimes.
            result.damage = 0;
            // Don't bother with additional DRIN attacks since they wouldn't be
            // able to hit target on head either.
            self.context.fight_state.skip_brain_eating = true;
            return;
        }
        if self.monsters.get(d).worn_mask.contains(W_ARMH) && self.rng.below(8) != 0 {
            if self.context.fight_state.visible
                && self.can_spot_monster(aggressor)
                && self.can_see_monster(d)
            {
                let whose = possessive(&self.monster_name_upper(d));
                let other = possessive(&self.monster_name(aggressor));
                let his = self.monster_his(d);
                self.print_message(&format!(
                    "{whose} helmet blocks {other} attack to {his} head."
                ));
            }
            return;
        }
        let saving = |g: &Self| {
            g.monsters
                .which_armor(&g.objects, d, W_AMUL)
                .is_some_and(|a| g.objects.get(a).kind == AMULET_OF_LIFE_SAVING)
        };
        let had_life_saving = saving(self);
        result.flags = self.monster_eats_monster_brain(aggressor, d, &mut result.damage);
        // Skip further AD_DRIN if amulet of life-saving got used up.
        if had_life_saving
            && self
                .monsters
                .which_armor(&self.objects, d, W_AMUL)
                .is_none()
        {
            self.context.fight_state.skip_brain_eating = true;
        }
    }

    /// C: uhitm.c:mhitm_ad_drin()
    fn attack_eats_hero_brain(
        &mut self,
        aggressor: MonsterId,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        self.report_hit(aggressor, attack);
        let defends = self
            .hero_extras
            .worn
            .weapon
            .is_some_and(|w| self.objects.defends(&self.catalog, AD_DRIN, w));
        if defends || !self.creature_type(Creature::Hero).has_head() {
            self.you("don't seem harmed.");
            // Attacker should skip remaining AT_TENT+AD_DRIN attacks.
            self.context.fight_state.skip_brain_eating = true;
            return;
        }
        if self.hero_slips_free(aggressor, attack) {
            return;
        }
        if let Some(helmet) = self.hero_extras.worn.helmet
            && self.rng.below(8) != 0
        {
            let name = self.armor_simple_name(helmet);
            self.your(&format!("{name} blocks the attack to your head."));
            return;
        }
        // Negative armor class doesn't reduce this damage.
        if self.hero.has_property(HALF_PHDAM) {
            result.damage = (result.damage + 1) / 2;
        }
        self.monster_damages_hero(aggressor, result.damage);
        result.damage = 0; // Don't inflict a second dose.
        let dunce = self
            .hero_extras
            .worn
            .helmet
            .is_some_and(|h| self.objects.get(h).kind == DUNCE_CAP);
        if !dunce {
            let deaths = self.hero.deaths;
            self.monster_eats_hero_brain(aggressor);
            // Skip further brain eating if the hero just died and came back.
            if self.hero.deaths > deaths {
                self.context.fight_state.skip_brain_eating = true;
            }
        }
        // Gives dunce cap message when appropriate.
        let loss = self.rng.roll(2);
        self.adjust_attribute(A_INT, -loss, 0);
        if self.rng.below(5) == 0 {
            self.lose_spells();
            self.context.fight_state.skip_brain_eating = true;
        }
        if self.rng.below(5) == 0 {
            let levels = self.rng.roll(2);
            self.drain_weapon_skill(levels);
            self.context.fight_state.skip_brain_eating = true;
        }
    }

    /// Mind flayer `monster` eats the hero's brain.
    /// C: eat.c:eat_brains()
    fn monster_eats_hero_brain(&mut self, monster: MonsterId) {
        self.rng.roll(10); // The extra damage is for monsters.
        if self.monsters.get(monster).is_dead() {
            return;
        }
        self.your("brain is eaten!");
        if i32::from(self.hero.attributes.values[A_INT])
            <= self.hero_extras.attribute_minimum(A_INT)
        {
            if self.hero.has_property(LIFESAVED) {
                self.hero_dies(
                    crate::end_of_game::Death::Died,
                    crate::end_of_game::Killer::By("brainlessness"),
                );
                // Amulet of life saving has now been used up.
                self.print_message("Unfortunately your brain is still gone.");
                self.hero.properties[LIFESAVED].extrinsic = WornSlots::empty();
                self.hero.properties[LIFESAVED].intrinsic = 0;
            } else {
                self.your("last thought fades away.");
            }
            self.hero_dies(
                crate::end_of_game::Death::Died,
                crate::end_of_game::Killer::By("brainlessness"),
            );
            // Can only get here when opting to survive dying in wizard mode.
            let least = self.hero_extras.attribute_minimum(A_INT) as i8;
            self.hero.attributes.values[A_INT] = least + 2;
            self.you_feel("like a scarecrow.");
        }
        self.exercise(A_WIS, false);
        self.monsters.brain_feeds_pet(&mut self.rng, monster);
    }

    /// Mind flayer `aggressor` eats `defender`'s brain, for extra `damage`.
    /// C: eat.c:eat_brains()
    fn monster_eats_monster_brain(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        damage: &mut i32,
    ) -> AttackOutcome {
        let t = self.monsters.monster_type_of(&self.catalog, defender);
        let extra = self.rng.roll(10);
        // Previous tentacle attack might have triggered fatal passive
        // counterattack.
        if self.monsters.get(aggressor).is_dead() {
            return AttackOutcome::AGGRESSOR_DIED;
        }
        let visible = self.context.fight_state.visible;
        if t.noncorporeal() {
            if visible {
                let whose = possessive(&self.monster_name_upper(defender));
                self.print_message(&format!("{whose} brain is unharmed."));
            }
            return AttackOutcome::MISSED;
        }
        if visible && self.can_spot_monster(defender) {
            let whose = possessive(&self.monster_name_upper(defender));
            self.print_message(&format!("{whose} brain is eaten!"));
        }
        if t.flesh_petrifies() {
            if visible && self.can_see_monster(aggressor) {
                self.report_monster(aggressor, "turns to stone!");
            }
            self.monster_turns_to_stone(aggressor);
            if !self.monsters.get(aggressor).is_dead() {
                return AttackOutcome::MISSED; // Life-saved.
            }
            if self.monsters.get(aggressor).tameness != 0 && !visible {
                self.you("have a sad thought for a moment, then it passes.");
            }
            return AttackOutcome::AGGRESSOR_DIED;
        }
        if t.mindless() {
            if visible && self.can_spot_monster(defender) {
                self.report_monster(defender, "doesn't notice.");
            }
            return AttackOutcome::MISSED;
        }
        *damage += extra;
        if t.is_rider() {
            self.monster_dies(aggressor);
            return if self.monsters.get(aggressor).is_dead() {
                AttackOutcome::AGGRESSOR_DIED
            } else {
                AttackOutcome::HIT
            };
        }
        if *damage >= self.monsters.get(defender).hit_points
            && visible
            && self.can_spot_monster(defender)
        {
            let whose = possessive(&self.monster_name_upper(defender));
            self.print_message(&format!("{whose} last thought fades away..."));
        }
        self.monsters.brain_feeds_pet(&mut self.rng, aggressor);
        AttackOutcome::HIT
    }

    /// C: uhitm.c:mhitm_ad_stck()
    fn attack_sticks(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let negated = self.magic_attack_negated(aggressor, defender, false);
        if !defender.is_hero() {
            if negated {
                result.damage = 0;
            }
            return;
        }
        self.report_hit(aggressor, attack);
        if !negated && self.hero.stuck_to.is_none() && !self.creature_type(defender).sticks() {
            self.hero.set_stuck_to(&mut self.display, Some(aggressor));
            if self.monsters.get(aggressor).species == PM_BARBED_DEVIL {
                self.print_message("The barbs stick to you!");
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_wrap()
    fn attack_wraps(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let t = self.monsters.monster_type_of(&self.catalog, aggressor);
        let a = self.monsters.get(aggressor);
        let (cancelled, x, y) = (a.cancelled, a.position.x, a.position.y);
        if let Creature::Monster(d) = defender {
            if cancelled {
                result.damage = 0;
            }
            if result.damage == 0 && (self.can_see_monster(aggressor) || self.can_see_monster(d)) {
                let (name, other) = self.in_call_order(
                    |g| g.monster_name_or_someone_upper(aggressor),
                    |g| g.monster_name_or_someone(d),
                );
                self.print_message(&format!("{name} brushes against {other}."));
            }
            return;
        }
        let holds = self.hero.stuck_to == Some(aggressor);
        if (cancelled && !holds) || self.creature_type(defender).sticks() {
            result.damage = 0;
            return;
        }
        let coils = t.slithy() && matches!(t.symbol, S_SNAKE | S_NAGA);
        if self.hero.stuck_to.is_none() && self.rng.below(10) == 0 {
            if self.hero_slips_free(aggressor, attack) {
                result.damage = 0;
            } else {
                self.hero.set_stuck_to(&mut self.display, Some(aggressor)); // Before message, for botl update.
                let name = self.monster_name_or_someone_upper(aggressor);
                let verb = if coils { "coils" } else { "swings" };
                self.urgent_message(&format!("{name} {verb} itself around you!"));
            }
        } else if holds {
            let breathes = self.hero.has_property(SWIMMING)
                || self.hero.amphibious(&self.catalog)
                || self.hero.breathless(&self.catalog);
            if self.is_pool(x, y) && !breathes {
                let name = self.monster_name_upper(aggressor);
                self.urgent_message(&format!("{name} drowns you..."));
                let moat = self.level.terrain_at(x, y) != Terrain::Pool
                    && !self.level.is_water_wall(x, y)
                    && !self.topology.is_named(self.hero.level, "medusa")
                    && !self.topology.is_named(self.hero.level, "water");
                let place = if moat { "moat" } else { "pool of water" };
                let female = self.monsters.get(aggressor).female;
                let believed_y = crate::object::names::grammar::an(
                    crate::monster::names::species_name(&t, female),
                );
                let killer = format!("{place} by {believed_y}");
                self.hero_dies(
                    crate::end_of_game::Death::Drowned,
                    crate::end_of_game::Killer::An(&killer),
                );
            } else if attack.kind == AT_HUGS {
                self.you("are being crushed.");
            }
        } else {
            result.damage = 0;
            if self.flags.verbose {
                if coils {
                    self.report_monster(aggressor, "brushes against you.");
                } else {
                    let leg = self.hero.body_part(&self.catalog, LEG);
                    self.report_monster(aggressor, &format!("brushes against your {leg}."));
                }
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_plys()
    fn attack_paralyzes(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let _ = result;
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if self.context.multi_turn >= 0
                && self.rng.below(3) == 0
                && !self.magic_attack_negated(aggressor, defender, true)
            {
                if self.hero.has_property(FREE_ACTION) {
                    self.you("momentarily stiffen.");
                } else {
                    if self.hero.blind() {
                        self.you("are frozen!");
                    } else {
                        let name = self.monster_name(aggressor);
                        self.you(&format!("are frozen by {name}!"));
                    }
                    self.context.loop_state.can_move_message =
                        Some("You can move again.".to_owned());
                    let turns = self.rng.roll(10);
                    self.set_multi_turn(-turns);
                    self.set_helpless_reason(aggressor, "paralyzed", false);
                    self.exercise(A_DEX, false);
                }
            }
            return;
        };
        if self.monsters.get(d).can_move
            && self.rng.below(3) == 0
            && !self.magic_attack_negated(aggressor, defender, true)
        {
            if self.context.fight_state.visible && self.can_spot_monster(d) {
                let name = self.monster_name_upper(d);
                let other = self.monster_name(aggressor);
                self.print_message(&format!("{name} is frozen by {other}."));
            }
            let turns = self.rng.roll(10);
            self.monsters.paralyze_monster(d, turns);
        }
    }

    /// Why the hero cannot move, for the disclosure of a death.
    /// C: uhitm.c:dynamic_multi_reason()
    pub(super) fn set_helpless_reason(&mut self, monster: MonsterId, verb: &str, by_gaze: bool) {
        use crate::monster::names::{
            Article, SUPPRESS_HALLUCINATION, SUPPRESS_INVISIBLE, SUPPRESS_IT, SUPPRESS_NAME,
            SUPPRESS_SADDLE,
        };
        // Combination of noname_monnam() and m_monnam(), more or less;
        // accurate regardless of visibility or hallucination (only seen if
        // game ends) and without personal name.
        let flags = SUPPRESS_IT
            | SUPPRESS_INVISIBLE
            | SUPPRESS_HALLUCINATION
            | SUPPRESS_SADDLE
            | SUPPRESS_NAME;
        let who = self.monster_name_with(monster, Article::A, None, flags, false);
        let id = self.monsters.get(monster).id;
        let reason = if by_gaze {
            format!("{verb} by {} gaze", possessive(&who))
        } else {
            format!("{verb} by {who}")
        };
        self.context.loop_state.helpless_cause = Some((id, reason.clone()));
        self.context.loop_state.multi_reason = Some(reason);
    }

    /// C: uhitm.c:mhitm_ad_slee()
    fn attack_puts_to_sleep(&mut self, aggressor: MonsterId, defender: Creature, attack: &Attack) {
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if self.context.multi_turn >= 0
                && self.rng.below(5) == 0
                && !self.magic_attack_negated(aggressor, defender, true)
            {
                if self.resists_sleep(defender) {
                    self.monsters_notice_resistance(M_SEEN_SLEEP);
                    return;
                }
                self.monsters_forget_resistance(M_SEEN_SLEEP);
                let turns = self.rng.roll(10);
                self.fall_asleep(-turns, true);
                if self.hero.blind() {
                    self.you("are put to sleep!");
                } else {
                    let name = self.monster_name(aggressor);
                    self.you(&format!("are put to sleep by {name}!"));
                }
            }
            return;
        };
        if self.monsters.get(d).sleeping {
            return;
        }
        // C puts it to sleep twice; the second time fails, for it can no
        // longer move, unless the first had no effect.
        for _ in 0..2 {
            let turns = self.rng.roll(10);
            if !self.put_monster_to_sleep(d, turns, None) {
                return;
            }
        }
        if self.context.fight_state.visible && self.can_spot_monster(d) {
            let name = self.monster_name_upper(d);
            let other = self.monster_name(aggressor);
            self.print_message(&format!("{name} is put to sleep by {other}."));
        }
        self.monsters.stop_waiting(d);
        self.sleeper_lets_go(d);
    }

    /// C: uhitm.c:mhitm_ad_slim()
    fn attack_slimes(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let negated = self.magic_attack_negated(aggressor, defender, false);
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if negated {
                if !self.monsters.get(aggressor).cancelled {
                    self.you("escape harm.");
                }
                return;
            }
            let t = self.creature_type(defender);
            if t.flaming() {
                self.print_message_the("slime burns away!");
                result.damage = 0;
            } else if self.hero.has_property(UNCHANGING)
                || t.noncorporeal()
                || t.index == i32::from(PM_GREEN_SLIME.0)
            {
                self.you("are unaffected.");
                result.damage = 0;
            } else if self.hero.properties[SLIMED].intrinsic == 0 {
                self.you("don't feel very well.");
                self.make_slimed(10, None);
                let species = self.monsters.monster_type_of(&self.catalog, aggressor);
                let female = self.monsters.get(aggressor).female;
                let killer = crate::monster::names::species_name(&species, female);
                self.context
                    .delayed_killer(SLIMED, crate::end_of_game::Killer::An(killer));
            } else {
                self.print_message("Yuck!");
            }
            return;
        };
        if negated {
            return; // Physical damage only.
        }
        if self.rng.below(4) == 0 && !self.monsters.monster_type_of(&self.catalog, d).slimeproof() {
            if !self.monster_cures_slime(d, false) && !self.monsters.get(d).is_dead() {
                let seen = self.sees_fighter(d);
                self.change_shape(d, Some(PM_GREEN_SLIME), seen, false);
                self.monsters.stop_waiting(d);
                result.flags = AttackOutcome::HIT;
            }
            // Munslime attempt could have been fatal, potentially to multiple
            // monsters (SCR_FIRE).
            if self.monsters.get(aggressor).is_dead() {
                result.flags |= AttackOutcome::AGGRESSOR_DIED;
            }
            if self.monsters.get(d).is_dead() {
                result.flags |= AttackOutcome::DEFENDER_DIED;
            }
            result.damage = 0;
        }
    }

    /// C: uhitm.c:mhitm_ad_ench()
    fn attack_disenchants(&mut self, aggressor: MonsterId, defender: Creature, attack: &Attack) {
        if !defender.is_hero() {
            return; // There's no msomearmor() function, so just do damage.
        }
        let negated = self.magic_attack_negated(aggressor, defender, false);
        self.report_hit(aggressor, attack);
        // Uncancelled is sufficient enough; please don't make this attack less
        // frequent.
        if negated {
            return;
        }
        let target = match self.hero_extras.some_armor(&mut self.rng) {
            Some(armor) => Some(armor),
            // Some rings are susceptible; amulets and blindfolds aren't (at
            // present).
            None => match self.rng.below(5) {
                1 => self.hero_extras.worn.right_ring,
                2 => self.hero_extras.worn.left_ring,
                3 => self.hero_extras.worn.amulet,
                4 => self.hero_extras.worn.blindfold,
                _ => None,
            },
        };
        if let Some(object) = target
            && self.drain_item(object, true)
        {
            let what = self.your_object_with_verb_capitalized(object, Some("seem"));
            self.print_message(&format!("{what} less effective."));
        }
    }

    /// C: uhitm.c:mhitm_ad_slow()
    fn attack_slows(&mut self, aggressor: MonsterId, defender: Creature, attack: &Attack) {
        let negated = self.magic_attack_negated(aggressor, defender, false);
        if self.is_defended(defender, AD_SLOW) {
            return;
        }
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if !negated && self.hero.properties[FAST].intrinsic != 0 && self.rng.below(4) == 0 {
                self.hero_slows_down();
            }
            return;
        };
        let old_speed = self.monsters.get(d).speed;
        if !negated && old_speed != MSLOW {
            self.monster_adjust_speed(d, -1);
            self.monsters.stop_waiting(d);
            if self.monsters.get(d).speed != old_speed
                && self.context.fight_state.visible
                && self.can_spot_monster(d)
            {
                self.report_monster(d, "slows down.");
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_conf()
    fn attack_confuses(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            let a = self.monsters.get(aggressor);
            let (cancelled, waiting) = (a.cancelled, a.special_attack_timeout != 0);
            if !cancelled && self.rng.below(4) == 0 && !waiting {
                let more = self.rng.below(6);
                self.monsters.get_mut(aggressor).special_attack_timeout += result.damage + more;
                self.you(if self.hero.confusion() {
                    "are getting even more confused."
                } else {
                    "are getting confused."
                });
                let already = self.hero.properties[CONFUSION].intrinsic;
                self.make_confused(already + i64::from(result.damage), false);
            }
            result.damage = 0;
            return;
        };
        // Since confusing another monster doesn't have a real time limit,
        // setting spec_used would not really be right (though we still should
        // check for it).
        let a = self.monsters.get(aggressor);
        if !a.cancelled && !self.monsters.get(d).confused && a.special_attack_timeout == 0 {
            if self.sees_fighter(d) {
                self.report_monster(d, "looks confused.");
            }
            self.monsters.get_mut(d).confused = true;
            self.monsters.stop_waiting(d);
        }
    }

    /// C: uhitm.c:mhitm_ad_poly()
    fn attack_polymorphs(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        // Mspec_used is negated if it's nonzero.
        let negated = self.magic_attack_negated(aggressor, defender, false)
            || self.monsters.get(aggressor).special_attack_timeout != 0;
        match defender {
            Creature::Hero => {
                self.report_hit(aggressor, attack);
                let damage = self.hero.maybe_half_physical_damage(result.damage);
                if damage < self.hero.current_hit_points() {
                    if !negated {
                        self.monster_polymorphs_hero(aggressor, result);
                    } else if self.monsters.get(aggressor).cancelled {
                        self.you("aren't transformed.");
                    }
                }
            }
            Creature::Monster(d) => {
                if result.damage < self.monsters.get(d).hit_points && !negated {
                    result.damage = self.monster_polymorphs_monster(
                        Creature::Monster(aggressor),
                        d,
                        result.damage,
                    );
                    if self.monsters.get(d).is_dead() {
                        result.flags |= AttackOutcome::DEFENDER_DIED;
                    }
                    result.finish(result.flags | AttackOutcome::HIT);
                }
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_famn()
    fn attack_starves(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        result: &mut AttackResult,
    ) {
        /// C: FAINTED
        const FAINTED: u32 = 5;
        if defender.is_hero() {
            self.report_monster(aggressor, "reaches out, and your body shrivels.");
            self.exercise(A_CON, false);
            if self.hero.hunger_state != FAINTED {
                let hunger = self.rng.range(40, 40);
                self.more_hungry(hunger);
            }
            // Plus the normal damage.
            return;
        }
        let t = self.creature_type(defender);
        if !(t.carnivorous() || t.herbivorous() || t.metallivorous()) {
            result.damage = 0; // Not an eater.
        }
    }

    /// C: uhitm.c:mhitm_ad_deth()
    fn attack_is_deadly(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let undead = self.creature_type(defender).is_undead();
        if !defender.is_hero() {
            if undead && result.damage > 1 {
                result.damage = self.rng.roll(result.damage / 2);
            }
            // Simulate Death's touch with drain life attack.
            return self.attack_drains_life(aggressor, defender, attack, result);
        }
        self.report_monster(aggressor, "reaches out with its deadly touch.");
        if undead {
            // Still does some damage.
            result.damage = (result.damage + 1) / 2;
            self.print_message("Was that the touch of death?");
            return;
        }
        let roll = self.rng.below(20);
        let resists = self.hero.has_property(ANTIMAGIC);
        match roll {
            17..=19 if !resists => {
                self.hero_touched_by_death(aggressor);
                result.damage = 0;
            }
            0..=4 => {
                if resists {
                    let hero = self.hero.position;
                    self.shield_effect(hero.x, hero.y);
                }
                self.print_message("Lucky for you, it didn't work!");
                result.damage = 0;
            }
            _ => {
                // Case 16: ... case 5:
                self.you_feel("your life force draining away...");
                result.permanent = true; // Actual damage done by caller.
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_halu()
    fn attack_dazzles(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        result: &mut AttackResult,
    ) {
        if let Creature::Monster(d) = defender
            && !self.monsters.get(aggressor).cancelled
            && self.monsters.monster_type_of(&self.catalog, d).has_eyes()
            && self.monsters.get(d).can_see
        {
            if self.sees_fighter(d) {
                let more = if self.monsters.get(d).confused {
                    "more "
                } else {
                    ""
                };
                self.report_monster(d, &format!("looks {more}confused."));
            }
            self.monsters.get_mut(d).confused = true;
            self.monsters.stop_waiting(d);
        }
        result.damage = 0;
    }

    /// Monster `defender` is being turned to stone.
    /// C: uhitm.c:do_stone_mon()
    fn attack_turns_to_stone(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        // May die from the acid if it eats a stone-curing corpse.
        if !self.monster_cures_stoning(defender, false) {
            if self.monsters.golem_when_stoned(&self.catalog, defender) {
                self.golem_turns_to_stone(defender);
                result.damage = 0;
                return;
            }
            if self.resists_stoning(Creature::Monster(defender)) {
                result.damage = i32::from(attack.damage_type != AD_STON);
                return;
            }
            if self.sees_fighter(defender) {
                self.report_monster(defender, "turns to stone!");
            }
            self.monster_turns_to_stone(defender);
        }
        let m = self.monsters.get(defender);
        if !m.is_dead() {
            result.finish(AttackOutcome::MISSED);
            return;
        } else if m.tameness != 0 && !self.context.fight_state.visible {
            self.have_feeling("peculiarly sad");
        }
        self.aggressor_killed(aggressor, defender, result);
    }

    /// Monster `monster` eats or drinks something that cures stoning, if it
    /// has it.
    /// C: muse.c:munstone()
    pub(super) fn monster_cures_stoning(&mut self, monster: MonsterId, by_hero: bool) -> bool {
        if self.resists_stoning(Creature::Monster(monster)) {
            return false;
        }
        let m = self.monsters.get(monster);
        if m.eating_timeout != 0 || m.is_helpless() {
            return false;
        }
        self.monsters.stop_waiting(monster);
        let Some(cure) = self.find_stoning_cure(monster) else {
            return false;
        };
        self.monster_eats_cure(monster, cure, by_hero, true);
        true
    }

    /// Plain damage, with a weapon or without.
    /// C: uhitm.c:mhitm_ad_phys()
    fn attack_hurts(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        match defender {
            Creature::Hero => self.attack_hurts_hero(aggressor, attack, result),
            Creature::Monster(d) => self.attack_hurts_monster(aggressor, d, attack, result),
        }
    }

    /// C: uhitm.c:mhitm_ad_phys()
    fn attack_hurts_hero(
        &mut self,
        aggressor: MonsterId,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let kind = attack.kind;
        let holds = self.hero.stuck_to == Some(aggressor);
        if kind == AT_HUGS && !self.creature_type(Creature::Hero).sticks() {
            if self.hero.stuck_to.is_none() && self.rng.below(2) != 0 {
                if self.hero_slips_free(aggressor, attack) {
                    result.damage = 0;
                } else {
                    self.hero.set_stuck_to(&mut self.display, Some(aggressor)); // Before message, for botl.
                    self.report_monster(aggressor, "grabs you!");
                    result.flags |= AttackOutcome::HIT;
                }
            } else if holds {
                self.exercise(A_STR, false);
                let how = if self.monsters.get(aggressor).species == PM_ROPE_GOLEM {
                    "choked"
                } else {
                    "crushed"
                };
                self.you(&format!("are being {how}."));
            }
            return;
        }
        // Hand to hand weapon.
        let Some(weapon) = self
            .monsters
            .get(aggressor)
            .weapon
            .filter(|_| kind == AT_WEAP)
        else {
            if kind != AT_TUCH || result.damage != 0 || !holds {
                self.report_hit(aggressor, attack);
                result.flags |= AttackOutcome::HIT;
            }
            return;
        };
        let o = self.objects.get(weapon);
        // Weapon might wear off poison or be destroyed.
        let poisoned = o.poisoned() || self.objects.is_permanently_poisoned(weapon);
        let is_artifact = o.artifact != 0;
        if self.objects.is_petrifying_corpse(&self.catalog, weapon) {
            result.damage = 1;
            let name = self.monster_name_upper(aggressor);
            let species = self.objects.get(weapon).corpse_species;
            let what = self.catalog.monster_types[species as usize].names[2]
                .expect("every monster type has a neutral name");
            self.print_monster_message(
                Some(aggressor),
                &format!("{name} hits you with the {what} corpse."),
            );
            if self.monster_starts_petrifying_hero(aggressor) {
                result.finish(AttackOutcome::HIT);
                return;
            }
        }
        result.damage += self.weapon_damage(weapon, Creature::Hero);
        result.damage += self
            .monsters
            .gauntlets_bonus(&self.objects, &mut self.rng, aggressor);
        result.damage = result.damage.max(1);
        let roll = self.context.fight_state.die_roll;
        if !is_artifact
            || !self.artifact_hits(
                Some(Creature::Monster(aggressor)),
                Creature::Hero,
                weapon,
                &mut result.damage,
                roll,
            )
        {
            self.report_hit(aggressor, attack);
            result.flags |= AttackOutcome::HIT;
        }
        if result.damage == 0 {
            return;
        }
        if self.objects.material(&self.catalog, weapon) == SILVER && self.hero_hates_silver() {
            self.print_message_the("silver sears your flesh!");
            self.exercise(A_CON, false);
        }
        // This redundancy necessary because you have to take the damage
        // _before_ being cloned; need to have at least 2 hp left to split.
        let mut taken = result.damage;
        if self.hero.armor_class < 0 {
            let protection = -i32::from(self.hero.armor_class);
            taken -= self.rng.roll(protection);
        }
        let taken = self.hero.maybe_half_physical_damage(taken.max(1));
        if self.hero.polymorph_hit_points - taken > 1
            && matches!(self.objects.material(&self.catalog, weapon), IRON | METAL)
            && matches!(
                self.hero.current_species,
                PM_BLACK_PUDDING | PM_BROWN_PUDDING
            )
        {
            if taken > 1 {
                self.exercise(A_STR, false);
            }
            // Inflict damage now; we know it can't be fatal.
            self.hero.polymorph_hit_points -= taken;
            self.display.state.update_status = true;
            result.damage = 0; // Don't inflict more damage below.
            if self.clone_hero().is_some() {
                let name = self.monster_name(aggressor);
                self.you(&format!("divide as {name} hits you!"));
            }
        }
        self.defender_damages_weapon(Creature::Hero, weapon);
        // The initial damage roll was for hitting; poison works on a low one.
        if poisoned && self.context.fight_state.die_roll <= 5 {
            let whose = possessive(&self.monster_name_upper(aggressor));
            let what = self
                .monsters
                .poisonous_part(&self.objects, aggressor, attack);
            self.monster_poisons_hero(aggressor, &format!("{whose} {what}"), A_STR, 10);
        }
    }

    /// C: uhitm.c:mhitm_ad_phys()
    fn attack_hurts_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let kind = attack.kind;
        let seen = self.can_see_monster(aggressor) && self.can_see_monster(defender);
        let weapon = self
            .monsters
            .get(aggressor)
            .weapon
            .filter(|_| matches!(kind, AT_WEAP | AT_CLAW));
        let (a, d) = (Creature::Monster(aggressor), Creature::Monster(defender));
        if self.misses_shade(a, d, weapon, false, seen) {
            result.damage = 0;
            return;
        }
        if kind == AT_KICK
            && self
                .monsters
                .monster_type_of(&self.catalog, defender)
                .thick_skinned()
        {
            // [no 'kicking boots' check needed; monsters with kick attacks
            // can't wear boots and monsters that wear boots don't kick].
            result.damage = 0;
            return;
        }
        let Some(weapon) = weapon else {
            // Hack to enhance mm_aggression(); we don't want purple worm's
            // bite attack to kill a shrieker because then it won't swallow the
            // corpse; but if the target survives, the subsequent engulf attack
            // should accomplish that.
            let hit_points = self.monsters.get(defender).hit_points;
            if self.monsters.get(aggressor).species == PM_PURPLE_WORM
                && self.monsters.get(defender).species == PM_SHRIEKER
                && result.damage >= hit_points
                && hit_points > 1
            {
                result.damage = hit_points - 1;
            }
            return;
        };
        let o = self.objects.get(weapon);
        if o.kind == CORPSE
            && self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()
        {
            self.attack_turns_to_stone(aggressor, defender, attack, result);
            if result.done {
                return;
            }
        }
        result.damage += self.weapon_damage(weapon, d);
        result.damage += self
            .monsters
            .gauntlets_bonus(&self.objects, &mut self.rng, aggressor);
        // Is this still needed?  Dmgval() handles negative enchantment.
        result.damage = result.damage.max(1);
        if self.objects.get(weapon).artifact != 0 {
            // The usual 'hit' message was left out in case this gives one.
            let roll = result.die_roll;
            if !self.artifact_hits(Some(a), d, weapon, &mut result.damage, roll) {
                if self.context.fight_state.visible {
                    let (name, whom) = self.in_call_order(
                        |g| g.monster_name_upper(aggressor),
                        |g| g.monster_name_or_itself(defender, aggressor),
                    );
                    self.print_monster_message(Some(aggressor), &format!("{name} hits {whom}."));
                }
                result.flags |= AttackOutcome::HIT;
            }
            // It does no damage itself, but might cause carried items to be
            // destroyed and they might do so.
            if self.monsters.get(defender).is_dead() {
                let lives = self.grow_up_monster(aggressor, Some(defender));
                result.finish(
                    AttackOutcome::DEFENDER_DIED
                        | if lives {
                            AttackOutcome::empty()
                        } else {
                            AttackOutcome::AGGRESSOR_DIED
                        },
                );
                return;
            }
        }
        if result.damage != 0 {
            self.defender_damages_weapon(d, weapon);
        }
        let poisoned =
            self.objects.get(weapon).poisoned() || self.objects.is_permanently_poisoned(weapon);
        // 1/4 chance of weapon poison applying is the same as in uhitm.c.
        if poisoned && self.rng.below(4) == 0 {
            self.attack_really_poisons(aggressor, defender, attack, result);
        }
    }

    /// C: uhitm.c:mhitm_ad_ston()
    fn attack_petrifies(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let cancelled = self.monsters.get(aggressor).cancelled;
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if self.rng.below(3) != 0 {
                return;
            }
            if cancelled {
                if !self.hero.deaf() {
                    let name = self.monster_name(aggressor);
                    self.you_hear(&format!("a cough from {name}!"));
                }
                return;
            }
            if self.hero.hallucination() && !self.hero.blind() {
                self.you_hear("hissing."); // You_hear() deals with Deaf/!Deaf.
                let name = self.monster_name_upper(aggressor);
                self.print_message(&format!("{name} appears to be blowing you a kiss..."));
            } else if !self.hero.deaf() {
                let whose = possessive(&self.monster_name(aggressor));
                self.you_hear(&format!("{whose} hissing!"));
            } else if !self.hero.blind() {
                let name = self.monster_name_upper(aggressor);
                self.print_message(&format!("{name} seems to grimace."));
            }
            // 7/30 chance; at new moon, 1/3 chance.
            const NEW_MOON: u32 = 0;
            if self.rng.below(10) == 0 || self.flags.moon_phase == NEW_MOON {
                self.monster_starts_petrifying_hero(aggressor);
            }
            return;
        };
        if !cancelled {
            self.attack_turns_to_stone(aggressor, d, attack, result);
        }
    }

    /// C: uhitm.c:mhitm_ad_were()
    fn attack_spreads_lycanthropy(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        if !defender.is_hero() {
            return self.attack_hurts(aggressor, defender, attack, result);
        }
        self.report_hit(aggressor, attack);
        if self.rng.below(4) == 0
            && self.hero.lycanthropy == NON_PM
            && !self.hero.protected_from_shape_changers()
            && !self
                .hero_extras
                .worn
                .weapon
                .is_some_and(|w| self.objects.defends(&self.catalog, AD_WERE, w))
            && !self.magic_attack_negated(aggressor, defender, true)
        {
            self.urgent_message("You feel feverish.");
            self.exercise(A_CON, false);
            let species = self.monsters.get(aggressor).species;
            self.set_hero_lycanthropy(species);
            self.retouch_equipment(crate::object::artifact_powers::DropUntouchable::Weapons);
        }
    }

    /// C: uhitm.c:mhitm_ad_heal()
    fn attack_heals(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        if !defender.is_hero() {
            return self.attack_hurts(aggressor, defender, attack, result);
        }
        // A cancelled nurse is just an ordinary monster, nurses don't heal
        // those that cause petrification.
        let petrifies =
            self.hero.is_polymorphed() && self.creature_type(Creature::Hero).touch_petrifies();
        if self.monsters.get(aggressor).cancelled || petrifies {
            self.report_hit(aggressor, attack);
            return;
        }
        // Weapon in hand, or armor, prevents healing.
        let w = &self.hero_extras.worn;
        let armed = w
            .weapon
            .is_some_and(|w| self.objects.is_weapon_or_tool(&self.catalog, w));
        let dressed = [
            w.shirt,
            w.body_armor,
            w.cloak,
            w.shield,
            w.gloves,
            w.boots,
            w.helmet,
        ]
        .iter()
        .any(Option::is_some);
        if armed || dressed {
            if self.hero_extras.role.species == PM_HEALER {
                if !self.hero.deaf() && self.clock.moves % 5 == 0 {
                    self.verbalize("Doc, I can't help you unless you cooperate.");
                }
                result.damage = 0;
            } else {
                self.report_hit(aggressor, attack);
            }
            return;
        }
        self.nurse_heals_hero(aggressor, result);
    }

    /// `nurse` heals the undressed hero.
    /// C: uhitm.c:mhitm_ad_heal()
    fn nurse_heals_hero(&mut self, nurse: MonsterId, result: &mut AttackResult) {
        let name = self.monster_name_upper(nurse);
        self.print_monster_message(
            Some(nurse),
            &format!("{name} hits!  (I hope you don't mind.)"),
        );
        let healing = self.rng.roll(7);
        let mut leaves = false;
        if self.hero.is_polymorphed() {
            self.hero.polymorph_hit_points += healing;
            if self.rng.below(7) == 0 {
                // No upper limit necessary; effect is temporary.
                self.hero.polymorph_max_hit_points += 1;
                leaves = self.rng.below(13) == 0;
            }
            let hero = &mut self.hero;
            hero.polymorph_hit_points =
                hero.polymorph_hit_points.min(hero.polymorph_max_hit_points);
        } else {
            self.hero.hit_points += healing;
            if self.rng.below(7) == 0 {
                // Hard upper limit via nurse care: 25 * level.
                let level = self.hero.experience_level;
                let limit = 5 * level + self.rng.dice(2 * level, 10);
                let hero = &mut self.hero;
                if hero.max_hit_points < limit {
                    hero.max_hit_points += 1;
                    hero.peak_hit_points = hero.peak_hit_points.max(hero.max_hit_points);
                }
                leaves = self.rng.below(13) == 0;
            }
            let hero = &mut self.hero;
            hero.hit_points = hero.hit_points.min(hero.max_hit_points);
        }
        if self.rng.below(3) == 0 {
            self.exercise(A_STR, true);
        }
        if self.rng.below(3) == 0 {
            self.exercise(A_CON, true);
        }
        if self.hero.properties[SICK].intrinsic != 0 {
            self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
        }
        self.display.state.update_status = true;
        if leaves {
            self.remove_monster(nurse);
            result.finish(AttackOutcome::DEFENDER_DIED);
            return;
        }
        if self.rng.below(33) == 0 {
            if !self.teleport_restricted(nurse) {
                self.relocate_monster_with(nurse, RLOC_MSG);
            }
            let turns = self.rng.dice(3, 6);
            self.monster_flees(nurse, turns, true, false);
            result.finish(AttackOutcome::HIT | AttackOutcome::DEFENDER_DIED);
            return;
        }
        result.damage = 0;
    }

    /// C: uhitm.c:mhitm_ad_stun()
    fn attack_stuns(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let cancelled = self.monsters.get(aggressor).cancelled;
        let Creature::Monster(d) = defender else {
            self.report_hit(aggressor, attack);
            if !cancelled && self.rng.below(4) == 0 {
                let already =
                    self.hero.properties[STUNNED].intrinsic & crate::hero::attributes::TIMEOUT;
                self.make_stunned(already + i64::from(result.damage), true);
                result.damage /= 2;
            }
            return;
        };
        if cancelled {
            return;
        }
        if self.can_see_monster(d) {
            let verb = self
                .monsters
                .monster_type_of(&self.catalog, d)
                .stagger("stagger");
            let verb = crate::object::names::grammar::verb_tense(None, verb);
            self.report_monster(d, &format!("{verb} for a moment."));
        }
        self.monsters.get_mut(d).stunned = true;
        self.attack_hurts(aggressor, defender, attack, result);
    }

    /// C: uhitm.c:mhitm_ad_legs()
    fn attack_hurts_legs(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let cancelled = self.monsters.get(aggressor).cancelled;
        if !defender.is_hero() {
            if cancelled {
                result.damage = 0;
            } else {
                self.attack_hurts(aggressor, defender, attack, result);
            }
            return;
        }
        let (side, side_name) = if self.rng.below(2) != 0 {
            (RIGHT_SIDE, "right")
        } else {
            (LEFT_SIDE, "left")
        };
        let name = self.monster_name_upper(aggressor);
        let leg = self.hero.body_part(&self.catalog, LEG);
        // This case is too obvious to ignore, but Nethack is not in general
        // very good at considering height--most short monsters still _can_
        // attack you when you're flying or mounted.
        let above = self.hero.steed.is_some() || self.hero.levitation() || self.flying();
        if above
            && !self
                .monsters
                .monster_type_of(&self.catalog, aggressor)
                .is_flyer()
        {
            self.print_message(&format!("{name} tries to reach your {side_name} {leg}!"));
            result.damage = 0;
            return;
        }
        if cancelled {
            self.report_monster(
                aggressor,
                &format!("nuzzles against your {side_name} {leg}!"),
            );
            result.damage = 0;
            return;
        }
        if let Some(boots) = self.hero_extras.worn.boots {
            let low = matches!(self.objects.get(boots).kind, LOW_BOOTS | IRON_SHOES);
            if self.rng.below(2) != 0 && low {
                self.print_message(&format!(
                    "{name} pricks the exposed part of your {side_name} {leg}!"
                ));
            } else if self.rng.below(5) == 0 {
                self.print_message(&format!("{name} pricks through your {side_name} boot!"));
            } else {
                self.print_message(&format!("{name} scratches your {side_name} boot!"));
                result.damage = 0;
                return;
            }
        } else {
            self.print_message(&format!("{name} pricks your {side_name} {leg}!"));
        }
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let turns = self.rng.roll(60 - dexterity);
        self.set_wounded_legs(side, turns);
        self.exercise(A_STR, false);
        self.exercise(A_DEX, false);
    }

    /// C: uhitm.c:mhitm_ad_dgst()
    fn attack_digests(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        result: &mut AttackResult,
    ) {
        let Creature::Monster(d) = defender else {
            result.damage = 0;
            return;
        };
        let t = self.monsters.monster_type_of(&self.catalog, d);
        // Eating a Rider or its corpse is fatal.
        if t.is_rider() {
            if self.sees_fighter(aggressor) {
                let how = match Species(t.index as i16) {
                    PM_FAMINE => "belches feebly, shrivels up and dies!",
                    PM_PESTILENCE => "coughs spasmodically and collapses!",
                    _ => "vomits violently and drops dead!",
                };
                self.report_monster(aggressor, how);
            }
            self.monster_dies(aggressor);
            let a = self.monsters.get(aggressor);
            if !a.is_dead() {
                result.finish(AttackOutcome::MISSED); // Lifesaved.
                return;
            } else if a.tameness != 0 && !self.context.fight_state.visible {
                self.have_feeling("queasy");
            }
            result.finish(AttackOutcome::AGGRESSOR_DIED);
            return;
        }
        if self.flags.verbose && !self.hero.deaf() {
            self.verbalize("Burrrrp!");
        }
        let a = self.monsters.get(aggressor);
        let (x, y) = (a.position.x, a.position.y);
        self.wake_monsters_near(x, y, 2 * 2);
        result.damage = self.monsters.get(d).hit_points;
        // Use up amulet of life saving.
        if let Some(amulet) = self.monster_life_saver(d) {
            self.monster_uses_up(d, amulet);
        }
        // Is a corpse for nutrition possible?  It may kill magr.
        if !self.leaves_corpse(d, Some(Creature::Monster(aggressor)), true)
            || self.monsters.get(aggressor).is_dead()
        {
            return;
        }
        // Pets get nutrition from swallowing monster whole. No nutrition from
        // G_NOCORPSE monster, eg, undead. DGST monsters don't die from undead
        // corpses.
        let species = Species(t.index as i16);
        if self.monsters.tame_pet_memory(aggressor).is_some()
            && !self.catalog.monster_vitals[species.index()]
                .flags
                .intersects(STATUS_NO_CORPSE)
        {
            let corpse = self.make_object(CORPSE, false, false);
            self.set_corpse_species(corpse, i32::from(species.0));
            let mut nutrition = self.pet_nutrition(aggressor, corpse);
            self.free_object_tree(corpse);
            // Only 50% nutrition, 25% of normal eating time.
            let a = self.monsters.get_mut(aggressor);
            if a.eating_timeout > 1 {
                a.eating_timeout = (a.eating_timeout + 3) / 4;
            }
            if nutrition > 1 {
                nutrition /= 2;
            }
            self.monsters
                .tame_pet_memory_mut(aggressor)
                .expect("the pet checked above stays tame while it eats")
                .hungry_time += i64::from(nutrition);
        }
    }

    /// C: uhitm.c:mhitm_ad_dise()
    fn attack_infects(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        if defender.is_hero() {
            self.report_hit(aggressor, attack);
            if !self.monster_infects_hero(aggressor) {
                result.damage = 0;
            }
            return;
        }
        let t = self.creature_type(defender);
        if t.symbol == S_FUNGUS
            || t.index == i32::from(PM_GHOUL.0)
            || self.is_defended(defender, AD_DISE)
        {
            result.damage = 0;
        }
        // Else does ordinary damage.
    }

    /// C: uhitm.c:mhitm_ad_ssex()
    fn attack_seduces(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        if !defender.is_hero() || !self.options.system.seduce {
            return self.attack_steals(aggressor, defender, attack, result);
        }
        if self.could_seduce(Creature::Monster(aggressor), defender, Some(attack)) == 1
            && !self.monsters.get(aggressor).cancelled
            && self.monster_seduces_hero(aggressor)
        {
            result.finish(AttackOutcome::AGGRESSOR_DONE);
        }
    }

    /// C: uhitm.c:mhitm_ad_sedu()
    fn attack_steals(
        &mut self,
        aggressor: MonsterId,
        defender: Creature,
        attack: &Attack,
        result: &mut AttackResult,
    ) {
        let t = self.monsters.monster_type_of(&self.catalog, aggressor);
        let cancelled = self.monsters.get(aggressor).cancelled;
        let Creature::Monster(d) = defender else {
            if t.is_animal() {
                self.report_hit(aggressor, attack);
                if cancelled {
                    return;
                }
                // Continue below.
            } else if [AD_SEDU, AD_SSEX]
                .iter()
                .any(|&kind| self.creature_type(Creature::Hero).has_damage_type(kind))
            {
                let name = self.monster_name_upper(aggressor);
                let how = if self.hero.deaf() {
                    "says something but you can't hear it"
                } else if self.monsters.get(aggressor).inventory.is_some() {
                    "brags about the goods some dungeon explorer provided"
                } else {
                    "makes some remarks about how difficult theft is lately"
                };
                self.print_message(&format!("{name} {how}."));
                if !self.teleport_restricted(aggressor) {
                    self.relocate_monster_with(aggressor, crate::dungeon::teleport::RLOC_MSG);
                }
                result.finish(AttackOutcome::AGGRESSOR_DONE);
                return;
            } else if cancelled {
                if !self.hero.blind() {
                    let name = self.monster_name_with_adjective(aggressor, "plain");
                    let (verb, how) = if self.flags.female {
                        ("charm", "unaffected")
                    } else {
                        ("seduce", "uninterested")
                    };
                    self.print_message(&format!("{name} tries to {verb} you, but you seem {how}."));
                }
                if self.rng.below(3) != 0 {
                    if !self.teleport_restricted(aggressor) {
                        self.relocate_monster_with(aggressor, RLOC_MSG);
                    }
                    result.finish(AttackOutcome::AGGRESSOR_DONE);
                }
                return;
            }
            match self.monster_steals(aggressor) {
                crate::combat::theft::Theft::Stays => {}
                crate::combat::theft::Theft::ThiefDied => {
                    result.finish(AttackOutcome::AGGRESSOR_DIED)
                }
                crate::combat::theft::Theft::Leaves(what) => {
                    self.thief_runs_off(aggressor, what);
                    result.finish(AttackOutcome::AGGRESSOR_DONE);
                }
            }
            return;
        };
        if cancelled {
            return;
        }
        // Find an object to steal, non-cursed if magr is tame.
        let tame = self.monsters.get(aggressor).tameness != 0;
        let inventory = self.monsters.get(d).inventory;
        let loot = self
            .objects
            .object_chain(inventory)
            .into_iter()
            .find(|&o| !tame || !self.objects.get(o).cursed);
        if let Some(object) = loot {
            // Make a special x_monnam() call that never omits the saddle, and
            // save it for later messages.
            let other = self.monster_name_with(
                d,
                crate::monster::names::Article::The,
                None,
                crate::monster::names::NameSuppression::empty(),
                false,
            );
            if self.hero.steed == Some(d)
                && self.monsters.which_armor(&self.objects, d, W_SADDLE) == Some(object)
            {
                // "You can no longer ride <steed>."
                self.dismount(crate::monster::death::DismountReason::Polymorph);
            }
            self.extract_from_monster_inventory(d, object, true);
            let visible = self.context.fight_state.visible;
            let what = if visible {
                self.full_object_name(object)
            } else {
                String::new()
            };
            self.add_to_monster_inventory(aggressor, object);
            // In case hero is able to see `magr' steal something, name it
            // before it teleports.
            let name = self.monster_name_upper(aggressor);
            if self.sees_fighter(d) {
                self.print_message(&format!("{name} steals {what} from {other}!"));
            }
            self.monster_may_unwield(d, false);
            self.monsters.stop_waiting(d);
            self.monster_self_touch(d, None, false);
            if self.monsters.get(d).is_dead() {
                self.aggressor_killed(aggressor, d, result);
                return;
            }
            if t.symbol == S_NYMPH && !self.teleport_restricted(aggressor) {
                self.thief_teleports(aggressor, &name, result);
            }
        }
        result.damage = 0;
    }

    /// Whether an attack goes through a shade, with a message if `verbose`.
    /// C: uhitm.c:shade_miss()
    /// C: uhitm.c:shade_aware()
    pub(super) fn misses_shade(
        &mut self,
        aggressor: Creature,
        defender: Creature,
        object: Option<ObjectId>,
        thrown: bool,
        verbose: bool,
    ) -> bool {
        // We're using dmgval() for zero/not-zero, not for actual damage amount.
        if self.creature_type(defender).index != i32::from(PM_SHADE.0)
            || object.is_some_and(|o| self.weapon_damage(o, defender) != 0)
        {
            return false;
        }
        let visible = match defender {
            Creature::Hero => true,
            Creature::Monster(d) => {
                let m = self.monsters.get(d);
                self.display
                    .vision
                    .can_see_location(m.position.x, m.position.y)
                    || self.senses_monster(d)
                    || (aggressor.is_hero() && self.monsters.monster_next_to_hero(&self.hero, d))
            }
        };
        if verbose && visible {
            let aware = object.is_none_or(|o| {
                matches!(
                    self.objects.get(o).kind,
                    BOULDER | HEAVY_IRON_BALL | IRON_CHAIN | MIRROR | CLOVE_OF_GARLIC
                ) || self.objects.material(&self.catalog, o) == SILVER
            });
            let what = match object {
                Some(o) if !aware => self.object_name_with_corpse(o),
                _ => "attack".to_owned(),
            };
            let target = match defender {
                Creature::Hero => "you".to_owned(),
                Creature::Monster(d) => self.monster_name(d),
            };
            let pass = crate::object::names::grammar::verb_tense(Some(&what), "pass");
            let whose = if thrown {
                self.catalog.the_upper(&mut self.program, &what)
            } else {
                let whose = match aggressor {
                    Creature::Hero => "Your".to_owned(),
                    Creature::Monster(a) => possessive(&self.monster_name_upper(a)),
                };
                format!("{whose} {what}")
            };
            self.print_message(&format!("{whose} {pass} harmlessly through {target}."));
            if let Creature::Monster(d) = defender
                && !self.can_spot_monster(d)
            {
                let m = self.monsters.get(d);
                let (x, y) = (m.position.x, m.position.y);
                self.map_invisible(x, y);
            }
        }
        if let Creature::Monster(d) = defender {
            self.monsters.get_mut(d).sleeping = false;
        }
        true
    }

    /// Whether `creature` cannot be knocked back.
    /// C: uhitm.c:m_is_steadfast()
    pub(crate) fn is_steadfast(&self, creature: Creature) -> bool {
        let (weapon, airborne) = match creature {
            Creature::Hero => (
                self.hero_extras.worn.weapon,
                self.flying() || self.hero.levitation(),
            ),
            Creature::Monster(m) => {
                let t = self.monsters.monster_type_of(&self.catalog, m);
                (self.monsters.get(m).weapon, t.is_flyer() || t.is_floater())
            }
        };
        let hero = self.hero.position;
        // Must be on the ground (or in water).
        if airborne
            || self.topology.is_named(self.hero.level, "air")
            || (self.topology.is_named(self.hero.level, "water") && !self.is_pool(hero.x, hero.y))
        {
            return false;
        }
        weapon.is_some_and(|w| ArtifactNumber(self.objects.get(w).artifact as i16) == ART_GIANTSLAYER)
            // Steadfast if carrying any loadstone (and not floating or
            // flying); 'is_you' gets an explicit check for riding.
            || self
                .objects
                .object_chain(self.monsters.creature_inventory(&self.hero_extras, creature))
                .into_iter()
                .any(|o| self.objects.get(o).kind == LOADSTONE)
            || (creature.monster().is_some()
                && creature.monster() == self.hero.steed
                && self.hero_extras.carrying(&self.objects, LOADSTONE).is_some())
    }

    /// A quantum mechanic's touch teleports the hero, but never kills.
    /// C: uhitm.c:mhitm_ad_tlpt()
    fn attack_teleports_hero(&mut self, result: &mut AttackResult) {
        if self.flags.verbose {
            let controlled = self.hero.has_property(TELEPORT_CONTROL)
                && !self.hero.stunned()
                && !self.hero.unconscious(&self.context);
            let very = if controlled { "" } else { "very " };
            self.your(&format!("position suddenly seems {very}uncertain!"));
        }
        self.teleport_hero(None);
        let halved = self.hero.has_property(HALF_PHDAM);
        let damage = if halved {
            (result.damage - 1) / 2
        } else {
            result.damage
        };
        let left = self.hero.current_hit_points();
        if damage >= left {
            result.damage = (left - 1) * if halved { 2 } else { 1 };
            if result.damage < 1 {
                result.damage = 1;
                // This might increase current HP beyond maximum HP but it will
                // be immediately reduced by caller.
                if left == 1 && self.hero.is_polymorphed() {
                    self.hero.polymorph_hit_points += 1;
                } else if left == 1 {
                    self.hero.hit_points += 1;
                }
            }
        }
    }

    /// Monster `aggressor` touches the hero, who changes shape.
    /// C: mhitm.c:mon_poly()
    fn monster_polymorphs_hero(&mut self, aggressor: MonsterId, result: &mut AttackResult) {
        let old = self.hero.current_species;
        if self.hero.has_property(ANTIMAGIC) {
            let hero = self.hero.position;
            self.shield_effect(hero.x, hero.y);
        } else if !self.hero.unchanging() {
            // System shock might take place in polymorph_hero().
            let lycanthropy = self.hero.lycanthropy;
            if lycanthropy == NON_PM {
                self.you("are subjected to a freakish metamorphosis.");
                self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
            } else if old != lycanthropy {
                self.you_feel("an unnatural urge coming on.");
                self.hero_turns_beast();
            } else {
                self.you_feel("a natural urge coming on.");
                self.hero_turns_back(false);
            }
            result.damage = 0;
        }
        // When a transformation has happened, can't attack again for poly
        // effect during next turn or two.
        if self.hero.current_species != old {
            let turns = self.rng.roll(2);
            self.monsters.get_mut(aggressor).special_attack_timeout += turns;
        }
        result.finish(result.flags | AttackOutcome::HIT);
    }

    /// Monster `aggressor` touches monster `defender`, which changes shape.
    /// Returns the damage that is still to be done.
    /// C: mhitm.c:mon_poly()
    pub(super) fn monster_polymorphs_monster(
        &mut self,
        aggressor: Creature,
        defender: MonsterId,
        damage: i32,
    ) -> i32 {
        use crate::monster::names::{Article, SUPPRESS_INVISIBLE, SUPPRESS_IT, SUPPRESS_NAME};
        let mut damage = damage;
        let old = self.monsters.get(defender).species;
        let before = self.monster_name_upper(defender);
        let seen = self.context.fight_state.visible;
        if self.resists_magic(Creature::Monster(defender)) {
            if seen {
                self.shield_monster(defender);
            }
        } else if self.monster_resists(defender, WAND_CLASS, 0, true) {
            // General resistance to magic...
        } else if self.rng.below(25) == 0 && {
            let m = self.monsters.get(defender);
            m.shapeshifter_species == NON_PM
                && (m.cancelled
                    || crate::monster::shapechange::shapeshifter_of(m.species).is_some())
        } {
            // System shock; this variation takes away half of its HP rather
            // than kill outright.
            if seen {
                self.print_message(&format!("{before} shudders!"));
            }
            let m = self.monsters.get_mut(defender);
            m.hit_points -= damage + (m.max_hit_points + 1) / 2;
            damage = 0;
            if self.monsters.get(defender).is_dead() {
                if aggressor.is_hero() {
                    self.hero_kills_monster(
                        defender,
                        crate::monster::death::XKILL_GIVEMSG
                            | crate::monster::death::XKILL_NOCORPSE,
                    );
                } else {
                    self.monster_killed(defender, Some(""), i32::from(AD_RBRE.0));
                }
            }
        } else if self.change_shape(defender, None, false, false) {
            if seen {
                // Either seen or adjacent.
                let was_seen = !before.eq_ignore_ascii_case("It");
                let verbosely = self.flags.verbose || !was_seen;
                let freaky = " undergoes a freakish metamorphosis";
                if self.can_spot_monster(defender) {
                    let flags = SUPPRESS_NAME | SUPPRESS_IT | SUPPRESS_INVISIBLE;
                    let name = self.monster_name_with(defender, Article::A, None, flags, false);
                    let how = if verbosely {
                        format!("{freaky} and")
                    } else {
                        String::new()
                    };
                    self.print_message(&format!("{before}{how} turns into {name}."));
                } else if was_seen {
                    self.print_message(&format!("{before}{freaky} and disappears."));
                } else if aggressor.is_hero() {
                    self.print_message(&format!("{before}{freaky}."));
                }
            }
            damage = 0;
            if self.creature_type(aggressor).can_teleport() {
                match aggressor {
                    Creature::Hero => self.teleport_hero(None),
                    Creature::Monster(a) => {
                        if !self.teleport_restricted(a) {
                            self.relocate_monster_with(a, RLOC_MSG);
                        }
                    }
                }
            }
        } else if seen && self.flags.verbose {
            self.print_message("Nothing happens.");
        }
        // When a transformation has happened, can't attack again for poly
        // effect during next turn or two; not enforced for the hero.
        if let Creature::Monster(a) = aggressor
            && self.monsters.get(defender).species != old
        {
            let turns = self.rng.roll(2);
            self.monsters.get_mut(a).special_attack_timeout += turns;
        }
        damage
    }

    /// Whether a blow of `aggressor`'s knocks `defender` back, or out of the
    /// saddle.
    /// C: uhitm.c:mhitm_knockback()
    pub(super) fn attack_knocks_back(
        &mut self,
        aggressor: Creature,
        defender: Creature,
        attack: &Attack,
        flags: &mut AttackOutcome,
        weapon_used: bool,
    ) -> bool {
        // 67%: 1 step, 33%: 2 steps; default chance of it happening is 1/6.
        let distance = if self.rng.below(3) != 0 { 1 } else { 2 };
        let weapon = match aggressor {
            Creature::Hero => self.hero_extras.worn.weapon,
            Creature::Monster(m) => self.monsters.get(m).weapon,
        }
        .filter(|_| weapon_used);
        let ogresmasher = weapon.is_some_and(|w| {
            ArtifactNumber(self.objects.get(w).artifact as i16) == ART_OGRESMASHER
        });
        if self.rng.below(if ogresmasher { 2 } else { 6 }) != 0 {
            return false;
        }
        // Only certain attacks qualify for knockback.
        if attack.damage_type != AD_PHYS
            || !matches!(attack.kind, AT_CLAW | AT_KICK | AT_BUTT | AT_WEAP)
        {
            return false;
        }
        let a = self.creature_type(aggressor);
        // Don't knockback if attacker also wants to grab or engulf.
        if a.has_attack_type(AT_ENGL) || a.has_attack_type(AT_HUGS) || a.sticks() {
            return false;
        }
        // Decide where the first step will place the target; not accurate for
        // being knocked out of saddle but doesn't need to be; used for
        // test_move() and for message before actual hurtle.
        let (x, y) = self.monsters.creature_position(&self.hero, defender);
        let (aggressor_x, aggressor_y) = self.monsters.creature_position(&self.hero, aggressor);
        let dx = sign_of(i32::from(x - aggressor_x)) as i16;
        let dy = sign_of(i32::from(y - aggressor_y)) as i16;
        // Can't move most targets into or out of a doorway diagonally.
        match defender {
            Creature::Hero => {
                if !self.test_move(x, y, dx, dy, crate::hero::movement::TEST_MOVE) {
                    return false;
                }
            }
            Creature::Monster(_) => {
                // Subset of test_move().
                if !is_on_map(x + dx, y + dy) {
                    return false;
                }
                let doorway =
                    self.level.terrain_at(x, y) == Terrain::Door && !self.doorless_door(x, y);
                // For a hero's blow, C compares with gy.youmonst.mx and .my,
                // which stay 0 (UB-045, bug-compatible with C).
                let diagonal = aggressor.is_hero() || (x != aggressor_x && y != aggressor_y);
                if doorway && diagonal {
                    return false;
                }
            }
        }
        let dead = |c: Creature| c.monster().is_some_and(|m| self.monsters.get(m).is_dead());
        // If hero is stuck to a cursed saddle, knock the steed back; if the
        // saddle is not cursed, knock hero out of it.
        let mut dismount = false;
        let mut with_rider = None;
        let mut defender = defender;
        if let Some(steed) = self.hero.steed.filter(|_| defender.is_hero()) {
            if self.saddle_is_cursed() {
                defender = Creature::Monster(steed);
                with_rider = Some(steed);
            } else {
                dismount = true;
            }
        }
        let d = self.creature_type(defender);
        if dead(aggressor) || dead(defender) {
            return false;
        }
        let dead_now =
            |g: &Game, c: Creature| c.monster().is_some_and(|m| g.monsters.get(m).is_dead());
        // Attacker must be much larger than defender.
        if a.size <= d.size + 1 {
            return false;
        }
        // No knockback with a flimsy or non-blunt weapon.
        if weapon.is_some_and(|w| {
            self.objects.is_flimsy(&self.catalog, w)
                || !self.objects.is_blunt_weapon(&self.catalog, w)
        }) {
            return false;
        }
        // Needs a solid physical hit.
        if a.unsolid() {
            return false;
        }
        // The attack must have hit; mon-vs-mon code path doesn't set up
        // hitflags.
        if (aggressor.is_hero() || defender.is_hero()) && !flags.contains(AttackOutcome::HIT) {
            return false;
        }
        // Steadfast defender cannot be pushed around.
        if self.is_steadfast(defender) {
            match defender {
                Creature::Monster(m) if self.hero.steed != Some(m) => {
                    if self.can_see_monster(m) {
                        let name = self.monster_name_upper(m);
                        self.print_message(&format!("{name} doesn't budge."));
                    }
                }
                _ => {
                    let and = match self.hero.steed {
                        Some(steed) => format!("and {} ", self.monster_name_your(steed)),
                        None => String::new(),
                    };
                    self.you(&format!("{and}don't budge."));
                }
            }
            return false;
        }
        // Subtly vary the message text if monster won't actually move.
        let moves = match defender {
            Creature::Hero => {
                let at = Coord {
                    x: x + dx,
                    y: y + dy,
                };
                is_on_map(at.x, at.y)
                    && d.size < MZ_HUGE
                    && self.hero_good_position(at.x, at.y, true)
            }
            Creature::Monster(m) => self.monster_can_hurtle(m, x + dx, y + dy),
        };
        let how = if dismount {
            "out of your saddle"
        } else if moves {
            "backward"
        } else {
            "back"
        };
        let seen = defender.monster().is_none_or(|m| self.can_see_monster(m));
        if seen {
            let who = match aggressor {
                Creature::Hero => "You".to_owned(),
                Creature::Monster(m) => self.monster_name_upper(m),
            };
            let whom = match (defender, with_rider) {
                (_, Some(steed)) => format!("you and {}", self.monster_name_your(steed)),
                (Creature::Hero, None) => "you".to_owned(),
                (Creature::Monster(m), None) => self.monster_name_your(m),
            };
            let knock = crate::object::names::grammar::verb_tense(Some(&who), "knock");
            // Both draws are arguments of one C call, so their order is the
            // compiler's (UB-022).
            let (first, second) = (self.rng.below(2) != 0, self.rng.below(2) != 0);
            let (forceful, blow) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                (second, first)
            } else {
                (first, second)
            };
            let strength = if forceful { "forceful" } else { "powerful" };
            let blow = if blow { "blow" } else { "strike" };
            self.print_message(&format!(
                "{who} {knock} {whom} {how} with a {strength} {blow}!"
            ));
        } else if let (Creature::Hero, Creature::Monster(m)) = (aggressor, defender) {
            // Hero knocks unseen foe back; noticed by touch.
            let whom = self.monster_name_or_someone(m);
            self.you_feel(&format!("{whom} be knocked {how}!"));
        }
        if let Some(stuck) = self.hero.stuck_to
            && (aggressor.is_hero() || defender.is_hero())
        {
            self.unstick_monster(stuck);
        }
        // Do the actual knockback effect.
        match defender {
            Creature::Hero => {
                if dismount {
                    // The direction is for the landing spot.
                    self.hero.dx = i32::from(dx);
                    self.hero.dy = i32::from(dy);
                    self.dismount(crate::monster::death::DismountReason::Knocked);
                } else {
                    self.hurtle(i32::from(dx), i32::from(dy), distance, false);
                    *flags |= AttackOutcome::HIT;
                }
                if let Creature::Monster(m) = aggressor {
                    // Update its idea of where you are.
                    self.set_believed_hero_position(m);
                }
                if !self.hero.stunned() && self.rng.below(4) == 0 {
                    self.make_stunned(i64::from(distance + 1), true); // 2 or 3
                }
            }
            Creature::Monster(m) => {
                self.monster_hurtles(m, i32::from(dx), i32::from(dy), distance);
                if !aggressor.is_hero() {
                    *flags |= AttackOutcome::HIT;
                }
                if self.monsters.get(m).is_dead() {
                    if with_rider.is_none() {
                        *flags |= AttackOutcome::DEFENDER_DIED;
                    }
                } else if self.rng.below(4) == 0 {
                    self.monsters.get_mut(m).stunned = true;
                    // If steed and hero were knocked back, update attacker's
                    // idea of where hero is.
                    if let Creature::Monster(a) = aggressor
                        && self.hero.steed == Some(m)
                    {
                        self.set_believed_hero_position(a);
                    }
                }
            }
        }
        if dead_now(self, aggressor) {
            *flags |= AttackOutcome::AGGRESSOR_DIED;
        }
        true
    }
}

impl MonsterStore {
    /// What poisons: a weapon, a bite and so on.
    /// C: mhitu.c:mpoisons_subj()
    fn poisonous_part(
        &self,
        objects: &ObjectStore,
        aggressor: MonsterId,
        attack: &Attack,
    ) -> &'static str {
        match attack.kind {
            AT_WEAP => {
                let weapon = self.get(aggressor).weapon;
                // "Foo's attack was poisoned." is pretty lame, but at least it's
                // better than "sting" when not a stinging attack...
                if weapon.is_some_and(|w| objects.get(w).poisoned()) {
                    "weapon"
                } else {
                    "attack"
                }
            }
            AT_TUCH => "contact",
            AT_GAZE => "gaze",
            AT_BITE => "bite",
            _ => "sting",
        }
    }

    /// The bonus of gauntlets of power to a monster's damage.
    fn gauntlets_bonus(
        &self,
        objects: &ObjectStore,
        rng: &mut GameRng,
        aggressor: MonsterId,
    ) -> i32 {
        let powerful = self
            .which_armor(objects, aggressor, W_ARMG)
            .is_some_and(|g| objects.get(g).kind == GAUNTLETS_OF_POWER);
        if powerful {
            rng.range(4, 3) // 3..6
        } else {
            0
        }
    }
}

impl ObjectStore {
    /// C macro: obj.h:is_flimsy()
    pub(crate) fn is_flimsy(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.material(catalog, object) <= LEATHER || self.get(object).kind == RUBBER_HOSE
    }

    /// C macro: obj.h:is_blunt_weapon()
    fn is_blunt_weapon(&self, catalog: &Catalog, object: ObjectId) -> bool {
        const WHACK: u8 = 4;
        let o = self.get(object);
        self.is_weapon_or_tool(catalog, object)
            && catalog.object_types.types[o.kind.index()].direction & WHACK != 0
    }
}

impl MonsterStore {
    fn stop_waiting(&mut self, monster: MonsterId) {
        self.get_mut(monster).strategy &= !STRAT_WAITFORU;
    }

    /// Eating a brain feeds a tame `monster`, in case it is a conflicted pet.
    /// C: eat.c:eat_brains()
    fn brain_feeds_pet(&mut self, rng: &mut GameRng, monster: MonsterId) {
        let m = self.get(monster);
        if m.tameness != 0 && !m.is_minion {
            let turns = i64::from(rng.roll(60));
            if let Some(pet) = self.tame_pet_memory_mut(monster) {
                pet.hungry_time += turns;
            }
            self.get_mut(monster).confused = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;
    use crate::object::Object;
    use nethack_data::tables::ObjectTypeId;

    /// Adds an object of type `kind` with id `id` to `store`.
    fn add(store: &mut ObjectStore, catalog: &Catalog, id: u32, kind: ObjectTypeId) -> ObjectId {
        store.insert(Object {
            id,
            kind,
            class: catalog.object_types.types[kind.index()].class,
            quantity: 1,
            ..Object::default()
        })
    }

    /// C's mpoisons_subj() in mhitu.c: a weapon attack is the "weapon"
    /// only if the wielded weapon is poisoned, else the "attack"; touch,
    /// gaze and bite have their words, and anything else is a "sting".
    #[test]
    fn poison_comes_from_the_attacking_part() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let plain = add(&mut objects, &catalog, 1, ORCISH_DAGGER);
        let poisoned = add(&mut objects, &catalog, 2, ORCISH_DAGGER);
        objects.get_mut(poisoned).set_poisoned(true);
        let mut monsters = MonsterStore::default();
        // (attack, wielded, word)
        let cases = [
            (AT_WEAP, None, "attack"),
            (AT_WEAP, Some(plain), "attack"),
            (AT_WEAP, Some(poisoned), "weapon"),
            (AT_TUCH, Some(poisoned), "contact"),
            (AT_GAZE, None, "gaze"),
            (AT_BITE, None, "bite"),
            (AT_STNG, None, "sting"),
            (AT_CLAW, None, "sting"),
        ];
        for (i, (kind, weapon, word)) in cases.into_iter().enumerate() {
            let monster = monsters.insert(Monster {
                id: i as u32 + 1,
                species: PM_SOLDIER_ANT,
                weapon,
                ..Monster::default()
            });
            let attack = Attack {
                kind,
                damage_type: AD_DRST,
                dice_count: 1,
                dice_sides: 4,
            };
            assert_eq!(
                monsters.poisonous_part(&objects, monster, &attack),
                word,
                "{kind:?} {weapon:?}"
            );
        }
    }

    /// C's is_flimsy() and is_blunt_weapon() in obj.h: flimsy is leather
    /// or softer, or a rubber hose; blunt is a weapon or weapon-tool that
    /// can whack.
    #[test]
    fn flimsy_and_blunt_objects_are_known_by_material_and_blow() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        // (kind, flimsy, blunt)
        let cases = [
            (CLUB, false, true),
            (AKLYS, false, true),
            (FLAIL, false, true),
            (LONG_SWORD, false, false),
            (DAGGER, false, false),
            (ELVEN_DAGGER, false, false),
            (BULLWHIP, true, false),
            (RUBBER_HOSE, true, true),
            (PICK_AXE, false, true),
            (UNICORN_HORN, false, false),
            (TOWEL, true, false),
            (HEAVY_IRON_BALL, false, false),
            (APPLE, true, false),
            (LEATHER_GLOVES, true, false),
        ];
        for (i, (kind, flimsy, blunt)) in cases.into_iter().enumerate() {
            let object = add(&mut store, &catalog, i as u32 + 1, kind);
            assert_eq!(store.is_flimsy(&catalog, object), flimsy, "flimsy {kind:?}");
            assert_eq!(
                store.is_blunt_weapon(&catalog, object),
                blunt,
                "blunt {kind:?}"
            );
        }
    }
}

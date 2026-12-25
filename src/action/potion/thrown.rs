// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from potion.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Potions that break against somebody.
//!
//! C: potion.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::body_parts::HEAD;
use crate::monster::names::{Article, SUPPRESS_IT, SUPPRESS_SADDLE};
use crate::monster::traits::Creature;
use crate::object::names::grammar::possessive;
use nethack_data::tables::ids::*;

/// How a potion came to hit somebody.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PotionSource {
    /// The hero hit with it or threw it.
    /// C: POTHIT_HERO_BASH
    /// C: POTHIT_HERO_THROW
    Hero,
    /// C: POTHIT_MONST_THROW
    Monster,
    /// Some other means propelled it, such as an explosion.
    /// C: POTHIT_OTHER_THROW
    Other,
}

impl Game {
    /// Potion `potion` breaks on the `saddle` of `monster`.
    /// C: potion.c:potionhit()
    fn potion_wets_saddle(&mut self, monster: MonsterId, potion: ObjectId, saddle: ObjectId) {
        use crate::monster::names::{Article, SUPPRESS_IT, SUPPRESS_SADDLE};
        let m = self.monsters.get(monster);
        let sees = !self.hero.blind()
            && self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
            && self.can_see_monster(monster);
        let name = self.monster_name_with(
            monster,
            Article::The,
            None,
            SUPPRESS_IT | SUPPRESS_SADDLE,
            false,
        );
        let whose = crate::object::names::grammar::capitalized(
            crate::object::names::grammar::possessive(&name),
        );
        let mut affected = false;
        if self.objects.get(potion).kind == POT_WATER {
            let glows = self.object_name_with_verb(saddle, Some("glow"));
            let glows = format!("{whose} {glows}");
            affected = self.water_potion_dip(potion, saddle, sees, &glows);
        }
        if sees && !affected {
            let gets = self.object_name_with_verb(saddle, Some("get"));
            self.print_message(&format!("{whose} {gets} wet."));
        }
    }

    /// Potion `potion` breaks against `target`, and is used up.
    /// C: potion.c:potionhit()
    pub(crate) fn potion_hits(&mut self, target: Creature, potion: ObjectId, source: PotionSource) {
        let bottle = self.hero.bottle_name(&mut self.rng);
        let mut hits_saddle = None;
        let (x, y) = self.monsters.creature_position(&self.hero, target);
        let distance;
        match target {
            Creature::Hero => {
                distance = 0;
                let head = self.hero.body_part(&self.catalog, HEAD);
                self.print_message_the(&format!(
                    "{bottle} crashes on your {head} and breaks into shards."
                ));
                let damage = self.rng.roll(2);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    if source == PotionSource::Other {
                        "propelled potion"
                    } else {
                        "thrown potion"
                    },
                );
            }
            Creature::Monster(monster) => {
                hits_saddle = self.potion_hits_saddle(monster, potion);
                distance = self.hero.distance_to(x, y);
                self.report_potion_breaking(monster, bottle, hits_saddle.is_some(), x, y);
                if self.rng.below(5) != 0
                    && self.monsters.get(monster).hit_points > 1
                    && hits_saddle.is_none()
                {
                    self.monsters.get_mut(monster).hit_points -= 1;
                }
            }
        }
        // Oil doesn't instantly evaporate; neither does a saddle hit.
        let kind = self.objects.get(potion).kind;
        if kind != POT_OIL && hits_saddle.is_none() && self.display.vision.can_see_location(x, y) {
            let evaporates = self.the_object_with_verb(potion, Some("evaporate"));
            self.print_message(&format!("{evaporates}."));
        }
        match target {
            Creature::Hero => self.potion_breaks_on_hero(potion),
            Creature::Monster(monster) => {
                if let Some(saddle) = hits_saddle {
                    self.potion_wets_saddle(monster, potion, saddle);
                } else {
                    self.potion_breaks_on_monster(monster, potion, source == PotionSource::Hero);
                }
            }
        }
        // The hero may breathe the vapors.
        let t = self.creature_type(Creature::Hero);
        let near = distance == 0
            || (distance < 3 && {
                let dexterity = i32::from(self.current_attribute(A_DEX));
                self.rng.below((1 + dexterity) / 2) == 0
            });
        if near && (!t.breathless() || t.has_eyes()) {
            self.potion_vapors(potion);
        } else if self.objects.get(potion).description_known
            && self.display.vision.can_see_location(x, y)
        {
            self.try_call(potion);
        }
        if self.hero.shops[0] != 0 && self.objects.get(potion).unpaid {
            let hero = self.hero.position;
            match self.shopkeeper_of(self.hero.shops[0]) {
                None => self.objects.get_mut(potion).unpaid = false,
                // Thrown by a monster.
                Some(shopkeeper) if self.context.action.monster_moving => {
                    self.take_off_bill(potion, shopkeeper);
                }
                Some(shopkeeper) => {
                    let peaceful = self.monsters.get(shopkeeper).peaceful;
                    self.steal_from_shop(potion, hero.x, hero.y, peaceful, false);
                }
            }
        }
        self.delete_object(potion, None);
    }

    /// The saddle of monster `monster`, if potion `potion` hits that.
    /// C: potion.c:potionhit()
    fn potion_hits_saddle(&mut self, monster: MonsterId, potion: ObjectId) -> Option<ObjectId> {
        let saddle = self
            .monsters
            .which_armor(&self.objects, monster, W_SADDLE)?;
        let o = self.objects.get(potion);
        let (water, cursed, blessed) = (o.kind == POT_WATER, o.cursed, o.blessed);
        let luck = self.luck();
        let hits = self.rng.below(10) == 0
            || (water
                && ((self.rng.luck_adjusted(10, luck) > 7 && cursed)
                    || (self.rng.luck_adjusted(10, luck) < 4 && blessed)
                    || self.rng.below(3) == 0));
        hits.then_some(saddle)
    }

    /// C: potion.c:potionhit()
    fn report_potion_breaking(
        &mut self,
        monster: MonsterId,
        bottle: &str,
        on_saddle: bool,
        x: i16,
        y: i16,
    ) {
        if !self.display.vision.can_see_location(x, y) {
            self.print_message("Crash!");
            return;
        }
        let name = self.monster_name(monster);
        let where_ = if on_saddle {
            let flags = SUPPRESS_IT | SUPPRESS_SADDLE;
            let name = self.monster_name_with(monster, Article::The, None, flags, false);
            format!("{} saddle", possessive(&name))
        } else if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .has_head()
        {
            let part = if self.context.not_on_head {
                "body"
            } else {
                "head"
            };
            format!("{} {part}", possessive(&name))
        } else {
            name
        };
        self.print_message_the(&format!(
            "{bottle} crashes on {where_} and breaks into shards."
        ));
    }

    /// What potion `potion` does to the hero it wets.
    /// C: potion.c:potionhit()
    fn potion_breaks_on_hero(&mut self, potion: ObjectId) {
        let o = self.objects.get(potion);
        let (kind, lit, cursed, blessed) = (o.kind, o.lit, o.cursed, o.blessed);
        match kind {
            POT_OIL if lit => {
                let hero = self.hero.position;
                self.explode_oil(potion, hero.x, hero.y);
            }
            POT_POLYMORPH => {
                let how = if self.hero.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you_feel(&format!("a little {how}."));
                if !self.hero.has_property(UNCHANGING) && !self.hero.has_property(ANTIMAGIC) {
                    self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
                }
            }
            POT_ACID if !self.hero.has_property(ACID_RES) => {
                let much = if blessed {
                    " a little"
                } else if cursed {
                    " a lot"
                } else {
                    ""
                };
                self.print_message(&format!("This burns{much}!"));
                let damage = self
                    .rng
                    .dice(if cursed { 2 } else { 1 }, if blessed { 4 } else { 8 });
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "potion of acid");
            }
            _ => {}
        }
    }

    /// What potion `potion` does to monster `monster`, which it wets.
    /// C: potion.c:potionhit()
    fn potion_breaks_on_monster(&mut self, monster: MonsterId, potion: ObjectId, by_hero: bool) {
        let o = self.objects.get(potion);
        let (kind, lit, cursed, blessed) = (o.kind, o.lit, o.cursed, o.blessed);
        let creature = Creature::Monster(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let pestilence = t.index == i32::from(PM_PESTILENCE.0);
        let mut angers = by_hero;
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        match kind {
            POT_FULL_HEALING | POT_EXTRA_HEALING | POT_HEALING if pestilence => {
                self.potion_sickens_monster(monster);
            }
            POT_SICKNESS if !pestilence => {
                if t.has_damage_type(AD_DISE)
                    || t.has_damage_type(AD_PEST)
                    || self.resists_poison(creature)
                {
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_message(&format!("{name} looks unharmed."));
                    }
                } else {
                    self.potion_sickens_monster(monster);
                }
            }
            POT_FULL_HEALING | POT_EXTRA_HEALING | POT_HEALING | POT_RESTORE_ABILITY
            | POT_GAIN_ABILITY | POT_SICKNESS => {
                angers = false;
                let m = self.monsters.get(monster);
                let missing = m.max_hit_points;
                if m.hit_points < m.max_hit_points {
                    self.monsters.heal_monster(monster, missing, 0);
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_message(&format!("{name} looks sound and hale again."));
                    }
                }
                let cures_blindness = match kind {
                    POT_FULL_HEALING => true,
                    POT_EXTRA_HEALING => !cursed,
                    POT_HEALING => blessed,
                    _ => false,
                };
                if cures_blindness {
                    let seen = self.can_see_monster(monster);
                    self.cure_monster_blindness(monster, seen);
                }
            }
            POT_CONFUSION | POT_BOOZE => {
                if !self.monster_resists(monster, POTION_CLASS, 0, false) {
                    self.monsters.get_mut(monster).confused = true;
                }
            }
            POT_INVISIBILITY => {
                let spotted = self.can_spot_monster(monster);
                angers = self.monsters.get(monster).invisible && cursed;
                self.make_monster_invisible(monster, cursed);
                if spotted && !self.can_spot_monster(monster) {
                    if self.display.vision.can_see_location(x, y) {
                        self.map_invisible(x, y);
                    }
                } else if spotted && cursed {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} briefly seems to be transparent."));
                } else if !spotted && self.can_spot_monster(monster) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} appears!"));
                }
            }
            POT_SLEEPING => {
                // Waking doesn't rouse victims of temporary sleep.
                let turns = self.rng.roll(12);
                if self.put_monster_to_sleep(monster, turns, Some(POTION_CLASS)) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} falls asleep."));
                    self.sleeper_lets_go(monster);
                }
            }
            POT_PARALYSIS => {
                if self.monsters.get(monster).can_move {
                    let turns = self.rng.roll(25);
                    self.monsters.paralyze_monster(monster, turns);
                }
            }
            POT_SPEED => {
                angers = false;
                self.monster_changes_speed(monster, 1, Some(potion), false);
            }
            POT_BLINDNESS => {
                let m = self.monsters.get(monster);
                // C macro: monst.h:mon_perma_blind()
                let for_good = !m.can_see && m.blinded_timeout == 0;
                if t.has_eyes() && !for_good {
                    let mut turns = 64 + self.rng.below(32);
                    // One draw is multiplied by whether the other fails, and
                    // C leaves their order to the compiler.
                    let more = self.rng.below(32);
                    if !self.monster_resists(monster, POTION_CLASS, 0, false) {
                        turns += more;
                    }
                    let m = self.monsters.get_mut(monster);
                    turns += i32::from(m.blinded_timeout);
                    m.blinded_timeout = turns.min(127) as u8;
                    m.can_see = false;
                }
            }
            POT_WATER => {
                if self.water_breaks_on_monster(monster, potion) {
                    angers = false;
                }
            }
            POT_OIL if lit => self.explode_oil(potion, x, y),
            POT_ACID => {
                if !self.resists_acid(creature)
                    && !self.monster_resists(monster, POTION_CLASS, 0, false)
                {
                    self.potion_pains_monster(monster);
                    let damage = self
                        .rng
                        .dice(if cursed { 2 } else { 1 }, if blessed { 4 } else { 8 });
                    self.monsters.get_mut(monster).hit_points -= damage;
                    if self.monsters.get(monster).is_dead() {
                        if by_hero {
                            self.hero_killed(monster);
                        } else {
                            self.monster_killed(monster, Some(""), i32::from(AD_ACID.0));
                        }
                    }
                }
            }
            POT_POLYMORPH => {
                self.zap_hits_monster(monster, potion);
            }
            _ => {}
        }
        // Target might have been killed.
        if !self.monsters.get(monster).is_dead() {
            if angers {
                self.wake_up(monster, true);
            } else {
                self.monsters.get_mut(monster).sleeping = false;
            }
        }
    }

    /// C: potion.c:potionhit()
    fn potion_sickens_monster(&mut self, monster: MonsterId) {
        let m = self.monsters.get_mut(monster);
        if m.hit_points > 2 {
            m.hit_points /= 2;
            if self.can_see_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} looks rather ill."));
            }
        }
    }

    /// Monster `monster` cries out in pain at what a potion does.
    /// C: potion.c:potionhit()
    fn potion_pains_monster(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let name = self.monster_name_upper(monster);
        let how = if t.is_silent() { "writhes" } else { "shrieks" };
        self.print_message(&format!("{name} {how} in pain!"));
        if !t.is_silent() {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.wake_monsters_near(x, y, i32::from(t.level) * 10);
        }
    }

    /// What a potion of water does to monster `monster`: true if that does not
    /// anger it.
    /// C: potion.c:potionhit()
    fn water_breaks_on_monster(&mut self, monster: MonsterId, potion: ObjectId) -> bool {
        let mut calms = false;
        let o = self.objects.get(potion);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let m = self.monsters.get(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if m.hates_blessings() || t.is_were() || m.is_vampire_shapeshifter() {
            if blessed {
                self.potion_pains_monster(monster);
                let damage = self.rng.dice(2, 6);
                self.monsters.get_mut(monster).hit_points -= damage;
                // Should only be by you.
                if self.monsters.get(monster).is_dead() {
                    self.hero_killed(monster);
                } else if t.is_were() && !t.is_human() {
                    self.change_were(monster); // Revert to human.
                }
            } else if cursed {
                calms = true;
                if self.can_see_monster(monster) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} looks healthier."));
                }
                let amount = self.rng.dice(2, 6);
                self.monsters.heal_monster(monster, amount, 0);
                if t.is_were() && t.is_human() && !self.hero.protected_from_shape_changers() {
                    self.change_were(monster); // Transform into beast.
                }
            }
        } else if t.index == i32::from(PM_GREMLIN.0) {
            calms = true;
            self.split_monster(Creature::Monster(monster), None);
        } else if t.index == i32::from(PM_IRON_GOLEM.0) {
            if self.can_see_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} rusts."));
            }
            let damage = self.rng.dice(1, 6);
            self.monsters.get_mut(monster).hit_points -= damage;
            if self.monsters.get(monster).is_dead() {
                self.hero_killed(monster);
            }
        }
        calms
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from artifact.c. The Git history records
// each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! What artifacts do to those they hit, beyond the damage of the weapon:
//! fire, frost, lightning, beheading, draining life, and Magicbane's magic.
//!
//! C: artifact.c

use crate::game::{Game, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::monster::body_parts::NECK;
use crate::monster::traits::Creature;
use crate::object::names::grammar::{capitalized, verb_tense};
use nethack_data::rng::GameRng;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::DamageType;
use nethack_data::tables::ids::*;

/// Added to twice the victim's hit points for a blow that should kill.
/// C: FATAL_DAMAGE_MODIFIER
const FATAL_DAMAGE: i32 = 200;
/// Rolls above this aren't magical.
/// C: MB_MAX_DIEROLL
const MAGICBANE_MAX_ROLL: i32 = 8;

/// One hit with an artifact.
struct ArtifactHit {
    /// `None` for an artifact that comes back to who threw it.
    attacker: Option<Creature>,
    defender: Creature,
    artifact: ObjectId,
    /// 1 to 20; low ones are lucky.
    roll: i32,
    /// The artifact's bonus damage applies to the defender.
    /// C: gs.spec_dbon_applies
    bonus_applies: bool,
    /// The hero sees it happen.
    visible: bool,
    /// The defender's name.
    /// C: hittee
    victim: String,
}

/// Magicbane's attacks, from the mildest.
/// C: MB_INDEX_PROBE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MagicbaneEffect {
    Probe,
    Stun,
    Scare,
    Cancel,
}

impl MagicbaneEffect {
    /// C: mb_verb
    fn verb(self, hallucinating: bool) -> &'static str {
        match (self, hallucinating) {
            (Self::Probe, false) => "probe",
            (Self::Stun, false) => "stun",
            (Self::Scare, false) => "scare",
            (Self::Cancel, false) => "cancel",
            (Self::Probe, true) => "prod",
            (Self::Stun, true) => "amaze",
            (Self::Scare, true) => "tickle",
            (Self::Cancel, true) => "purge",
        }
    }
}

impl Game {
    /// `artifact` hits `defender` with `roll`: adds its special damage to
    /// `damage` and does what else it does, except that nobody loses hit
    /// points yet. True if it told of the hit.
    /// C: artifact.c:artifact_hit()
    pub(super) fn artifact_hits(
        &mut self,
        attacker: Option<Creature>,
        defender: Creature,
        artifact: ObjectId,
        damage: &mut i32,
        roll: i32,
    ) -> bool {
        let sees = |g: &Self, creature: Creature| match creature {
            Creature::Hero => false,
            Creature::Monster(m) => {
                let m = g.monsters.get(m);
                g.display
                    .vision
                    .can_see_location(m.position.x, m.position.y)
            }
        };
        let hero_attacks = attacker == Some(Creature::Hero);
        let inside = matches!(defender, Creature::Monster(m) if self.hero.is_engulfing_hero(m));
        let visible = attacker.is_some_and(|a| sees(self, a))
            || sees(self, defender)
            || (hero_attacks && inside && !self.hero.blind());
        let victim = match defender {
            Creature::Hero => "you".to_owned(),
            Creature::Monster(m) => self.monster_name(m),
        };
        let bonus = self.artifact_damage_bonus(artifact, defender, *damage);
        *damage += bonus.unwrap_or(0);
        let mut hit = ArtifactHit {
            attacker,
            defender,
            artifact,
            roll,
            bonus_applies: bonus.is_some(),
            visible,
            victim,
        };
        // The effect is felt even if not seen.
        let held = matches!(defender, Creature::Monster(m) if self.hero.stuck_to == Some(m));
        let realizes = defender.is_hero() || visible || (hero_attacks && held);
        let element = self
            .objects
            .artifact_of(&self.catalog, artifact)
            .map(|a| a.attack.damage_type);
        if let Some(element @ (AD_FIRE | AD_COLD | AD_ELEC | AD_MAGM)) = element {
            self.elemental_artifact_hits(&hit, element, realizes, damage);
            return realizes;
        }
        if element == Some(AD_STUN) && roll <= MAGICBANE_MAX_ROLL {
            return self.magicbane_hits(&mut hit, damage);
        }
        if !hit.bonus_applies {
            // No further attacks have side-effects on inventory.
            return false;
        }
        if self
            .objects
            .has_special_ability(&self.catalog, artifact, SPFX_BEHEAD)
            && let Some(told) = self.artifact_cuts(&hit, damage)
        {
            return told;
        }
        if self
            .objects
            .has_special_ability(&self.catalog, artifact, SPFX_DRLI)
        {
            return self.artifact_drains_life(&hit, damage);
        }
        false
    }

    /// The four basic attacks: fire, cold, shock and missiles.
    /// C: artifact.c:artifact_hit()
    fn elemental_artifact_hits(
        &mut self,
        hit: &ArtifactHit,
        element: DamageType,
        realizes: bool,
        damage: &mut i32,
    ) {
        let applies = hit.bonus_applies;
        let victim = &hit.victim;
        if realizes {
            let end = if applies { '!' } else { '.' };
            let water = matches!(hit.defender, Creature::Monster(m)
                if self.monsters.get(m).species == PM_WATER_ELEMENTAL);
            let what = match element {
                AD_FIRE if !applies => "fiery blade hits",
                AD_FIRE if water => "fiery blade vaporizes part of",
                AD_FIRE => "fiery blade burns",
                AD_COLD if !applies => "ice-cold blade hits",
                AD_COLD => "ice-cold blade freezes",
                AD_ELEC if !applies => "massive hammer hits",
                AD_ELEC => "massive hammer hits!  Lightning strikes",
                _ if !applies => "imaginary widget hits",
                _ => "imaginary widget hits!  A hail of magic missiles strikes",
            };
            self.print_message_the(&format!("{what} {victim}{end}"));
        }
        if element == AD_MAGM {
            return;
        }
        if element == AD_ELEC && applies {
            let (x, y) = self.monsters.creature_position(&self.hero, hit.defender);
            self.wake_monsters_near(x, y, 4 * 4);
        }
        let odds = if element == AD_ELEC { 5 } else { 4 };
        if self.rng.below(odds) == 0 {
            let destroyed = self.destroy_carried_items(hit.defender, element, *damage);
            if let Creature::Monster(m) = hit.defender {
                *damage += destroyed;
                if element == AD_FIRE {
                    let head = self.monsters.get(m).inventory;
                    self.ignite_items(head);
                }
            }
        }
        if element == AD_FIRE
            && hit.defender.is_hero()
            && self.hero.properties[SLIMED].intrinsic != 0
        {
            self.burn_away_slime();
        }
    }

    /// A very lucky hit with the Tsurugi of Muramasa or Vorpal Blade: whether
    /// it was told of, or `None` if nothing special happens.
    /// C: artifact.c:artifact_hit()
    fn artifact_cuts(&mut self, hit: &ArtifactHit, damage: &mut i32) -> Option<bool> {
        let number = ArtifactNumber(i16::from(self.objects.get(hit.artifact).artifact));
        let hero_attacks = hit.attacker == Some(Creature::Hero);
        let t = self.creature_type(hit.defender);
        let engulfer =
            matches!(hit.defender, Creature::Monster(m) if self.hero.is_engulfing_hero(m));
        let hit_points = match hit.defender {
            Creature::Hero => self.hero.current_hit_points(),
            Creature::Monster(m) => self.monsters.get(m).hit_points,
        };
        let fatal = 2 * hit_points + FATAL_DAMAGE;
        if number == ART_TSURUGI_OF_MURAMASA && hit.roll == 1 {
            let blade = "The razor-sharp blade";
            let big = t.size >= MZ_LARGE;
            // Not really beheading, but so close.
            let Creature::Monster(m) = hit.defender else {
                if big {
                    let who = match hit.attacker {
                        Some(Creature::Monster(a)) => self.monster_name_upper(a),
                        _ => blade.to_owned(),
                    };
                    self.print_message(&format!("{who} cuts deeply into you!"));
                    *damage *= 2;
                } else {
                    // Enough that a low armor class does not prevent death.
                    *damage = fatal;
                    self.print_message(&format!("{blade} cuts you in half!"));
                    self.observe_object(hit.artifact);
                }
                return Some(true);
            };
            if hero_attacks && engulfer {
                let name = self.monster_name(m);
                self.you(&format!("slice {name} wide open!"));
                *damage = fatal;
                return Some(true);
            }
            if self.context.not_on_head {
                return Some(false); // Allow a normal cut to add extra damage.
            }
            if big {
                if hero_attacks {
                    let name = self.monster_name(m);
                    self.you(&format!("slice deeply into {name}!"));
                } else if hit.visible
                    && let Some(Creature::Monster(a)) = hit.attacker
                {
                    let who = self.monster_name_upper(a);
                    self.print_message(&format!("{who} cuts deeply into {}!", hit.victim));
                }
                *damage *= 2;
                return Some(true);
            }
            *damage = fatal;
            let name = self.monster_name(m);
            self.print_message(&format!("{blade} cuts {name} in half!"));
            self.observe_object(hit.artifact);
            return Some(true);
        }
        let jabberwock = matches!(hit.defender, Creature::Monster(m)
            if self.monsters.get(m).species == PM_JABBERWOCK);
        if number != ART_VORPAL_BLADE || !(hit.roll == 1 || jabberwock) {
            return None;
        }
        if hero_attacks && engulfer {
            return Some(false);
        }
        let blade = self
            .objects
            .artifact_of(&self.catalog, hit.artifact)
            .and_then(|a| a.name)
            .unwrap_or_default();
        let bodiless = t.noncorporeal() || t.amorphous();
        let Creature::Monster(m) = hit.defender else {
            if !t.has_head() {
                let who = match hit.attacker {
                    Some(Creature::Monster(a)) => self.monster_name(a),
                    _ => blade.to_owned(),
                };
                self.print_message(&format!("Somehow, {who} misses you wildly."));
                *damage = 0;
            } else if bodiless {
                let neck = self.hero.body_part(&self.catalog, NECK);
                self.print_message(&format!("{blade} slices through your {neck}."));
            } else {
                *damage = fatal;
                let verb = beheading_verb(&mut self.rng);
                self.print_message(&format!("{blade} {verb} you!"));
                self.observe_object(hit.artifact);
            }
            return Some(true);
        };
        if !t.has_head() || self.context.not_on_head || self.hero.swallowed {
            if hero_attacks {
                let name = self.monster_name(m);
                self.print_message(&format!("Somehow, you miss {name} wildly."));
            } else if hit.visible
                && let Some(Creature::Monster(a)) = hit.attacker
            {
                let who = self.monster_name(a);
                self.print_message(&format!("Somehow, {who} misses wildly."));
            }
            *damage = 0;
            return Some(hero_attacks || hit.visible);
        }
        if bodiless {
            let whose = crate::object::names::grammar::possessive(&self.monster_name(m));
            let neck = self.monsters.monster_body_part(&self.catalog, m, NECK);
            self.print_message(&format!("{blade} slices through {whose} {neck}."));
            return Some(true);
        }
        *damage = fatal;
        let verb = beheading_verb(&mut self.rng);
        let name = self.monster_name(m);
        self.print_message(&format!("{blade} {verb} {name}!"));
        if self.hero.hallucination() && !self.flags.female {
            self.print_message("Good job Henry, but that wasn't Anne.");
        }
        self.observe_object(hit.artifact);
        Some(true)
    }

    /// Stormbringer or the Staff of Aesculapius draws life; true if that was
    /// told.
    /// C: artifact.c:artifact_hit()
    fn artifact_drains_life(&mut self, hit: &ArtifactHit, damage: &mut i32) -> bool {
        let stormbringer =
            ArtifactNumber(i16::from(self.objects.get(hit.artifact).artifact)) == ART_STORMBRINGER;
        // Some non-living creatures are vulnerable to life drain effects.
        let life = if self.creature_type(hit.defender).nonliving() {
            "animating force"
        } else {
            "life"
        };
        let Creature::Monster(m) = hit.defender else {
            let before = self.hero.max_hit_points;
            if self.hero.blind() {
                let what = if stormbringer {
                    "unholy blade"
                } else {
                    "object"
                };
                self.you_feel(&format!("an {what} drain your {life}!"));
            } else {
                // Naming it might have side-effects even if the result won't
                // be printed.
                let name = self.distant_name(hit.artifact, Game::object_name);
                if stormbringer {
                    let black = self.hero.hallucination_color(&mut self.rng, Some("black"));
                    self.print_message_the(&format!("{black} blade drains your {life}!"));
                } else {
                    let name = self.catalog.the_upper(&mut self.program, &name);
                    self.print_message(&format!("{name} drains your {life}!"));
                }
            }
            self.lose_experience_level(Some("life drainage"));
            if let Some(Creature::Monster(a)) = hit.attacker {
                let m = self.monsters.get(a);
                if m.hit_points < m.max_hit_points {
                    let lost = (before - self.hero.max_hit_points).abs();
                    self.monsters.heal_monster(a, (lost + 1) / 2, 0);
                }
            }
            return true;
        };
        let target = self.monsters.get(m);
        let (level, most) = (i32::from(target.level), target.max_hit_points);
        // The attacker of a life-draining bite doesn't get healed, but that of
        // an artifact does.
        let mut drain = self.monster_level_hit_points(hit.defender);
        // Stop draining hit points if they drop too low (it still drains the
        // level).
        if most - drain <= level {
            drain = (most - (level + 1)).max(0);
        }
        if hit.visible {
            let name = self.distant_name(hit.artifact, Game::object_name);
            if stormbringer {
                let (black, whom) = self.in_call_order(
                    |g| g.hero.hallucination_color(&mut g.rng, Some("black")),
                    |g| g.monster_name(m),
                );
                self.print_message_the(&format!("{black} blade draws the {life} from {whom}!"));
            } else {
                let name = self.catalog.the_upper(&mut self.program, &name);
                let whom = self.monster_name(m);
                self.print_message(&format!("{name} draws the {life} from {whom}!"));
            }
        }
        let target = self.monsters.get_mut(m);
        if level == 0 {
            // Losing a level when at 0 is fatal.
            *damage = 2 * target.hit_points + FATAL_DAMAGE;
        } else {
            *damage += drain;
            target.max_hit_points -= drain;
            target.level -= 1;
        }
        if drain > 0 {
            // What was the target's damage now heals the attacker by half.
            let healing = (drain + 1) / 2;
            match hit.attacker {
                Some(Creature::Hero) => self.heal_up(healing, 0, false, false),
                Some(Creature::Monster(a)) => {
                    self.monsters.heal_monster(a, healing, 0);
                }
                None => {}
            }
        }
        hit.visible
    }

    /// Magicbane hits; true if that was told.
    /// C: artifact.c:Mb_hit()
    fn magicbane_hits(&mut self, hit: &mut ArtifactHit, damage: &mut i32) -> bool {
        let special = i32::from(self.objects.get(hit.artifact).special);
        let hero_attacks = hit.attacker == Some(Creature::Hero);
        let mut roll = hit.roll;
        // The most severe effects are less likely at higher enchantment.
        let mut scare_roll = MAGICBANE_MAX_ROLL / 2;
        if special >= 3 {
            scare_roll /= 1 << (special / 3);
        }
        // If target successfully resisted the artifact damage bonus, reduce
        // overall likelihood of the assorted special effects.
        if !hit.bonus_applies {
            roll += 1;
        }
        // Might stun even when attempting a more severe effect, but in that
        // case it will only happen if the other effect fails.
        let sides = if hit.bonus_applies { 11 } else { 7 };
        let mut stuns = special.max(0) < self.rng.below(sides);
        // The special effects also boost physical damage.
        let mut effect = MagicbaneEffect::Probe;
        *damage += self.rng.roll(4);
        if stuns {
            effect = MagicbaneEffect::Stun;
            *damage += self.rng.roll(4);
        }
        if roll <= scare_roll {
            effect = MagicbaneEffect::Scare;
            *damage += self.rng.roll(4);
        }
        if roll <= scare_roll / 2 {
            effect = MagicbaneEffect::Cancel;
            *damage += self.rng.roll(4);
        }
        // Give the hit message prior to inflicting the effects.
        let verb = effect.verb(self.hero.hallucination());
        let told = hero_attacks || hit.defender.is_hero() || hit.visible;
        if told {
            let verbs = verb_tense(None, verb);
            let victim = &hit.victim;
            self.print_message_the(&format!("magic-absorbing blade {verbs} {victim}!"));
            // Assume that probing has some sort of noticeable feedback.
            if effect == MagicbaneEffect::Probe
                && let Creature::Monster(m) = hit.defender
                && !self.can_spot_monster(m)
            {
                let (x, y) = self.monsters.creature_position(&self.hero, hit.defender);
                self.map_invisible(x, y);
            }
        }
        let mut resisted = false;
        match effect {
            MagicbaneEffect::Cancel => {
                resisted = !self.magicbane_cancels(hit, damage);
                if !resisted {
                    stuns = false;
                }
            }
            MagicbaneEffect::Scare => {
                match hit.defender {
                    Creature::Hero if self.hero.has_property(ANTIMAGIC) => resisted = true,
                    Creature::Hero => {
                        self.set_multi_turn(-3);
                        self.context.loop_state.multi_reason =
                            Some("being scared stiff".to_owned());
                        self.context.loop_state.can_move_message = Some(String::new());
                        if let Some(Creature::Monster(a)) = hit.attacker
                            && self.hero.stuck_to == Some(a)
                            && self.creature_type(Creature::Hero).sticks()
                        {
                            self.hero.set_hero_stuck_to(&mut self.display, None);
                            let name = self.monster_name(a);
                            self.you(&format!("release {name}!"));
                        }
                    }
                    Creature::Monster(m) => {
                        if self.rng.below(2) != 0 && self.monster_resists(m, WEAPON_CLASS, 0, false)
                        {
                            resisted = true;
                        } else {
                            let lives = self.monsters.get(m).hit_points > *damage;
                            self.monster_flees(m, 3, false, lives);
                        }
                    }
                }
                if !resisted {
                    stuns = false;
                }
            }
            MagicbaneEffect::Stun => stuns = true,
            MagicbaneEffect::Probe => {
                if hero_attacks && (special == 0 || self.rng.below(3 * special.abs()) == 0) {
                    self.print_message_the(&format!("{verb} is insightful."));
                    if let Creature::Monster(m) = hit.defender {
                        self.probing_shows_monster(m); // Status before the damage.
                    }
                }
            }
        }
        // Stun if that was selected and a worse effect didn't occur.
        if stuns {
            match hit.defender {
                Creature::Hero => {
                    let turns = self.hero.properties[STUNNED].intrinsic & TIMEOUT;
                    self.make_stunned(turns + 3, false);
                }
                Creature::Monster(m) => self.monsters.get_mut(m).stunned = true,
            }
            // Avoid an extra stun message below.
            if effect == MagicbaneEffect::Stun {
                stuns = false;
            }
        }
        // Lastly, all this magic can be confusing...
        let confuses = self.rng.below(12) == 0;
        if confuses {
            match hit.defender {
                Creature::Hero => {
                    let turns = self.hero.properties[CONFUSION].intrinsic & TIMEOUT;
                    self.make_confused(turns + 4, false);
                }
                Creature::Monster(m) => self.monsters.get_mut(m).confused = true,
            }
        }
        if told {
            // The fake name keeps an assigned name ending in 's' from looking
            // plural.
            let subject = if hit.defender.is_hero() { "you" } else { "mon" };
            let victim = capitalized(std::mem::take(&mut hit.victim));
            if resisted {
                let resists = verb_tense(Some(subject), "resist");
                self.print_message(&format!("{victim} {resists}!"));
                let (x, y) = self.monsters.creature_position(&self.hero, hit.defender);
                self.shield_effect(x, y);
            }
            if (stuns || confuses) && self.flags.verbose {
                let how = match (stuns, confuses) {
                    (true, true) => "stunned and confused!",
                    (true, false) => "stunned.",
                    _ => "confused.",
                };
                let are = verb_tense(Some(subject), "are");
                self.print_message(&format!("{victim} {are} {how}"));
            }
        }
        told
    }

    /// Magicbane cancels the defender; false if that was resisted.
    /// C: artifact.c:Mb_hit()
    fn magicbane_cancels(&mut self, hit: &mut ArtifactHit, damage: &mut i32) -> bool {
        // Even a cancelled monster can be polymorphed into a golem, and some
        // magical energy remains in spellcasters to be absorbed later.
        let Creature::Monster(m) = hit.defender else {
            if self.hero.has_property(ANTIMAGIC) {
                return false;
            }
            let species = self.hero.current_species;
            self.cancel_hero_form();
            if self.hero.current_species != species {
                *damage = 0; // Rehumanized, so no more damage.
            }
            if self.hero.max_energy > 0 {
                self.hero.max_energy -= 1;
                if self.hero.energy > 0 {
                    self.hero.energy -= 1;
                }
                self.display.state.update_status = true;
                self.you("lose magical energy!");
            }
            return true;
        };
        let species = self.monsters.get(m).species;
        if !self.cancel_monster(m, WEAPON_CLASS, None) {
            return false;
        }
        // A cancelled shapeshifter may have changed forms, so update its name.
        if self.monsters.get(m).species != species {
            hit.victim = self.monster_name(m);
        }
        if self.monsters.get(m).species == PM_CLAY_GOLEM {
            self.monsters.get_mut(m).hit_points = 1; // It will die.
        }
        if hit.attacker == Some(Creature::Hero)
            && self
                .monsters
                .monster_type_of(&self.catalog, m)
                .has_attack_type(AT_MAGC)
        {
            let hero = &mut self.hero;
            hero.max_energy += 1;
            hero.peak_energy = hero.peak_energy.max(hero.max_energy);
            hero.energy += 1;
            self.display.state.update_status = true;
            self.you("absorb magical energy!");
        }
        true
    }
}

/// C: behead_msg
fn beheading_verb(rng: &mut GameRng) -> &'static str {
    if rng.below(2) == 0 {
        "beheads"
    } else {
        "decapitates"
    }
}

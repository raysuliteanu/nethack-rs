// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mcastu.c, wizard.c, zap.c, minion.c and
// makemon.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2008.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The spells that monsters cast at the hero.
//!
//! C: mcastu.c
//! C: wizard.c

use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::end_of_game::{Death, Killer};
use crate::game::{Game, MonsterId};
use crate::monster::body_parts::{EYE, HEAD};
use crate::monster::traits::Creature;
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::coord::Coord;
use nethack_data::tables::Attack;
use nethack_data::tables::DamageType;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// Most of the creatures that one summoning makes; some come in groups.
/// C: MAXNASTIES
const MAX_NASTIES: i32 = 10;

/// What monsters can cast.
/// C: enum mcast_spells
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Spell {
    PsiBolt,
    OpenWounds,
    CureSelf,
    HasteSelf,
    ConfuseHero,
    StunHero,
    Disappear,
    Paralyze,
    BlindHero,
    WeakenHero,
    DestroyArmor,
    Insects,
    CurseItems,
    Lightning,
    FirePillar,
    Geyser,
    Aggravation,
    SummonMonsters,
    CloneWizard,
    DeathTouch,
}

/// C: mon_cleric_spells[]
const CLERIC_SPELLS: [Spell; 10] = [
    Spell::OpenWounds,
    Spell::CureSelf,
    Spell::ConfuseHero,
    Spell::Paralyze,
    Spell::BlindHero,
    Spell::Insects,
    Spell::CurseItems,
    Spell::Lightning,
    Spell::FirePillar,
    Spell::Geyser,
];

/// C: mon_wizard_spells[]
const WIZARD_SPELLS: [Spell; 12] = [
    Spell::PsiBolt,
    Spell::CureSelf,
    Spell::HasteSelf,
    Spell::StunHero,
    Spell::Disappear,
    Spell::WeakenHero,
    Spell::DestroyArmor,
    Spell::CurseItems,
    Spell::Aggravation,
    Spell::SummonMonsters,
    Spell::CloneWizard,
    Spell::DeathTouch,
];

impl Spell {
    /// How hard it is to cast.
    /// C: mcast_data[].level
    fn level(self) -> i32 {
        match self {
            Spell::PsiBolt | Spell::OpenWounds => 0,
            Spell::CureSelf => 1,
            Spell::HasteSelf | Spell::ConfuseHero => 2,
            Spell::StunHero => 3,
            Spell::Disappear | Spell::Paralyze => 4,
            Spell::BlindHero | Spell::WeakenHero => 6,
            Spell::DestroyArmor | Spell::Insects => 8,
            Spell::CurseItems => 10,
            Spell::Lightning => 11,
            Spell::FirePillar => 12,
            Spell::Geyser | Spell::Aggravation => 13,
            Spell::SummonMonsters => 15,
            Spell::CloneWizard => 18,
            Spell::DeathTouch => 20,
        }
    }

    /// Whether it is cast at nobody.
    /// C: mcastu.c:is_undirected_spell()
    fn is_undirected(self) -> bool {
        matches!(
            self,
            Spell::CureSelf
                | Spell::HasteSelf
                | Spell::Disappear
                | Spell::Insects
                | Spell::Aggravation
                | Spell::SummonMonsters
                | Spell::CloneWizard
        )
    }

    /// Whether only hostile monsters that see the hero cast it.
    /// C: MCF_HOSTILE and MCF_SIGHT, which go together
    fn needs_victim(self) -> bool {
        !matches!(self, Spell::CureSelf | Spell::HasteSelf | Spell::Disappear)
    }
}

impl Game {
    /// Whether what monster `monster` does lands near the hero, unseen by it,
    /// or at their displaced image: where, if either.
    fn misplaced_hero(&self, monster: MonsterId) -> Option<Misplaced> {
        let m = self.monsters.get(monster);
        if self
            .hero
            .is_at(m.believed_hero_position.x, m.believed_hero_position.y)
        {
            None
        } else if self.hero.invisible()
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .perceives()
        {
            Some(Misplaced::Near)
        } else if self.hero.displaced() {
            Some(Misplaced::Image)
        } else {
            None
        }
    }

    /// Spellcaster `monster` fails to cast, and curses.
    /// C: mcastu.c:cursetxt()
    pub(crate) fn report_curse(&mut self, monster: MonsterId, undirected: bool) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if self.can_see_monster(monster) && self.display.vision.could_see(x, y) {
            let how = if undirected {
                "all around, then curses"
            } else if self.hero.undetected || self.misplaced_hero(monster) == Some(Misplaced::Near)
            {
                "and curses in your general direction"
            } else if self.misplaced_hero(monster) == Some(Misplaced::Image) {
                "and curses at your displaced image"
            } else {
                "at you, then curses"
            };
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} points {how}."));
        } else if (self.clock.moves % 4 == 0 || self.rng.below(4) == 0) && !self.hero.deaf() {
            self.message_no_repeat("You hear a mumbled curse.");
        }
    }

    /// The spell that monster `monster` chooses, for an attack of
    /// `damage_type`.
    /// C: mcastu.c:choose_monster_spell()
    fn choose_monster_spell(&mut self, monster: MonsterId, damage_type: DamageType) -> Spell {
        let list: &[Spell] = if damage_type == AD_SPEL {
            &WIZARD_SPELLS
        } else {
            &CLERIC_SPELLS
        };
        let highest = list[list.len() - 1].level();
        let mut value = self.rng.below(i32::from(self.monsters.get(monster).level));
        if value > highest && self.rng.below(highest) != 0 {
            value = self.rng.below(highest);
        }
        for &spell in list.iter().rev() {
            if spell.level() <= value && !self.monster_spell_is_useless(monster, spell) {
                return spell;
            }
        }
        list[0]
    }

    /// Some spells are useless under some circumstances.
    /// C: mcastu.c:spell_would_be_useless()
    fn monster_spell_is_useless(&mut self, monster: MonsterId, spell: Spell) -> bool {
        let m = self.monsters.get(monster);
        if spell.needs_victim()
            && (m.peaceful || !self.display.vision.could_see(m.position.x, m.position.y))
        {
            return true;
        }
        match spell {
            Spell::DeathTouch => {
                (self.hero.has_property(ANTIMAGIC) || self.hero.hallucination())
                    && self.rng.below(2) == 0
            }
            Spell::Geyser => self.rng.below(5) == 0,
            Spell::CloneWizard => !m.is_wizard || self.context.action.wizard_count > 1,
            // Aggravation (global wakeup) when everyone is already active.
            // If nothing needs to be awakened then this spell is useless but
            // caster might not realize that [chance to pick it then must be
            // very small otherwise caster's many retry attempts will
            // eventually end up picking it too often].
            Spell::Aggravation => !self.has_sleepers_to_rouse(monster) && self.rng.below(100) != 0,
            Spell::HasteSelf => m.permanent_speed == crate::object::worn::MFAST,
            Spell::Disappear => {
                m.invisible
                    || m.invisibility_blocked
                    // Peaceful monster won't cast invisibility if you can't
                    // see invisible, same as when monsters drink potions of
                    // invisibility.
                    || (m.peaceful && !self.hero.has_property(SEE_INVIS))
            }
            Spell::CureSelf => m.hit_points == m.max_hit_points,
            // Blindness spell on blinded player.
            Spell::BlindHero => self.hero.eyes_blinded(),
            _ => false,
        }
    }

    /// Whether a monster would be roused if monster `monster` roused all.
    /// C: wizard.c:has_aggravatables()
    fn has_sleepers_to_rouse(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let in_tower = self.in_wizards_tower(m.position);
        let hero = self.hero.position;
        if in_tower != self.in_wizards_tower(hero) {
            return false;
        }
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .any(|id| {
                let m = self.monsters.get(id);
                !m.is_dead()
                    && in_tower == self.in_wizards_tower(m.position)
                    && (m.strategy.intersects(STRAT_WAITFORU) || m.is_helpless())
            })
    }

    /// Monster `monster` casts a spell at the hero, or thinks so. It knows
    /// where the hero is if `found_hero`.
    /// C: mcastu.c:castmu()
    pub(crate) fn monster_casts_spell(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        thinks_it_found_hero: bool,
        found_hero: bool,
    ) -> AttackOutcome {
        let damage_type = attack.damage_type;
        let level = i32::from(self.monsters.get(monster).level);
        let casts = damage_type == AD_SPEL || damage_type == AD_CLRC;
        // Three cases: monster is attacking you; search for a useful spell.
        // Monster thinks it's attacking you; if the monster doesn't cast
        // directed spells. Monster doesn't think it's attacking you.
        let mut spell = Spell::PsiBolt;
        if casts && level != 0 {
            let mut tries = 40;
            loop {
                spell = self.choose_monster_spell(monster, damage_type);
                // Not trying to attack? Don't allow directed spells.
                if !thinks_it_found_hero {
                    if !spell.is_undirected() || self.monster_spell_is_useless(monster, spell) {
                        return AttackOutcome::MISSED;
                    }
                    break;
                }
                tries -= 1;
                if tries == 0 || !self.monster_spell_is_useless(monster, spell) {
                    break;
                }
            }
            if tries == 0 {
                return AttackOutcome::MISSED;
            }
        }
        // Monster unable to cast spells?
        let m = self.monsters.get(monster);
        let resisted =
            crate::monster::monster_type::damage_type_seen_resistance(attack.damage_type);
        if m.cancelled
            || m.special_attack_timeout != 0
            || level == 0
            || m.seen_resistances & resisted != 0
        {
            self.report_curse(monster, spell.is_undirected());
            return AttackOutcome::MISSED;
        }
        if casts {
            self.monsters.get_mut(monster).special_attack_timeout =
                if level < 8 { 10 - level } else { 2 };
        }
        // Monster can cast spells, but is casting a directed spell at the
        // wrong place? If so, give a message, and return. Do this *after*
        // penalizing it.
        let seen = self.can_see_monster(monster);
        if !found_hero && thinks_it_found_hero && !spell.is_undirected() {
            let name = if seen {
                self.monster_name_upper(monster)
            } else {
                "Something".to_owned()
            };
            let m = self.monsters.get(monster);
            let what = if self
                .level
                .is_water_wall(m.believed_hero_position.x, m.believed_hero_position.y)
            {
                "empty water"
            } else {
                "thin air"
            };
            self.print_monster_message(Some(monster), &format!("{name} casts a spell at {what}!"));
            return AttackOutcome::MISSED;
        }
        self.set_multi_turn(0);
        let fumbles = if self.monsters.get(monster).confused {
            100
        } else {
            20
        };
        if self.rng.below(level * 10) < fumbles {
            // Fumbled attack.
            if self.can_see_monster(monster) && !self.hero.deaf() {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.interface.set_message_location(x, y);
                let name = self.monster_name(monster);
                self.print_message_the(&format!("air crackles around {name}."));
            }
            return AttackOutcome::MISSED;
        }
        let spotted = self.can_spot_monster(monster);
        if spotted || !spell.is_undirected() {
            let name = if spotted {
                self.monster_name_upper(monster)
            } else {
                "Something".to_owned()
            };
            let at = if spell.is_undirected() {
                ""
            } else {
                match self.misplaced_hero(monster) {
                    Some(Misplaced::Near) => " at a spot near you",
                    Some(Misplaced::Image) => " at your displaced image",
                    None => " at you",
                }
            };
            self.print_monster_message(Some(monster), &format!("{name} casts a spell{at}!"));
        }
        // As these are spells, the damage is related to the level of the
        // monster casting the spell.
        let sides = i32::from(attack.dice_sides);
        let mut damage = if !found_hero {
            if !casts {
                return AttackOutcome::MISSED;
            }
            0
        } else if sides != 0 {
            self.rng
                .dice(level / 2 + i32::from(attack.dice_count), sides)
        } else {
            self.rng.dice(level / 2 + 1, 6)
        };
        if self.hero.has_property(HALF_SPDAM) {
            damage = (damage + 1) / 2;
        }
        match damage_type {
            AD_FIRE => {
                self.print_message("You're enveloped in flames.");
                if self.hero_resists_spell(FIRE_RES, M_SEEN_FIRE) {
                    damage = 0;
                }
                self.burn_away_slime();
                self.monster_spell_hits_spot(AD_FIRE);
            }
            AD_COLD => {
                self.print_message("You're covered in frost.");
                if self.hero_resists_spell(COLD_RES, M_SEEN_COLD) {
                    damage = 0;
                }
                self.monster_spell_hits_spot(AD_COLD);
            }
            AD_MAGM => {
                self.you("are hit by a shower of missiles!");
                if self.hero.has_property(ANTIMAGIC) {
                    self.shield_hero();
                    self.print_message_the("missiles bounce off!");
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                    damage = 0;
                } else {
                    let level = i32::from(self.monsters.get(monster).level);
                    damage = self.rng.dice(level / 2 + 1, 6);
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                }
                // Shower of missiles scuffs engraving.
                self.monster_spell_hits_spot(AD_MAGM);
            }
            AD_SPEL | AD_CLRC => {
                self.monster_spell_works(monster, damage, spell);
                damage = 0; // Done by the spell casting functions.
            }
            _ => {}
        }
        if damage != 0 {
            self.monster_damages_hero(monster, damage);
        }
        AttackOutcome::HIT
    }

    /// A shield flashes around the hero.
    fn shield_hero(&mut self) {
        let Coord { x, y } = self.hero.position;
        self.shield_effect(x, y);
    }

    /// Whether the hero's `property` guards them from a monster's fire or
    /// frost, as the monsters see.
    /// C: mcastu.c:castmu()
    fn hero_resists_spell(&mut self, property: u8, seen: u64) -> bool {
        if !self.hero.has_property(property) {
            self.monsters_forget_resistance(seen);
            return false;
        }
        self.shield_hero();
        self.print_message("But you resist the effects.");
        self.monsters_notice_resistance(seen);
        true
    }

    /// A monster's spell of `damage_type` hits what is where the hero is.
    /// C: zap.c:mon_spell_hits_spot()
    fn monster_spell_hits_spot(&mut self, damage_type: DamageType) {
        let Coord { x, y } = self.hero.position;
        if (damage_type == AD_MAGM || damage_type == AD_ACID)
            && let Some(index) = self.level.engraving_at(x, y)
        {
            // Thoroughly clobber an engraving (unless its type makes it be
            // scuff-protected).
            let length = self.level.engravings[index].actual.len() as i32;
            let count = length + self.rng.dice(6, 6);
            self.level
                .wipe_engraving_at(&mut self.rng, x, y, count as i16, true);
        }
        self.zap_over_floor(x, y, -(10 + i32::from(damage_type.0) - 1), true, None);
    }

    /// The hero is touched by death: damage that also lowers what they can
    /// have.
    /// C: mcastu.c:touch_of_death()
    pub(crate) fn hero_touched_by_death(&mut self, monster: MonsterId) {
        let mut damage = 50 + self.rng.dice(8, 6);
        let drain = damage / 2;
        self.you_feel("drained...");
        let story = self.monsters.death_by_monster(
            &self.catalog,
            "the touch of death",
            "inflicted",
            monster,
        );
        if self.hero.is_polymorphed() {
            self.hero.polymorph_hit_points = 0;
            self.return_to_own_form(); // Fatal if unchanging.
            return;
        }
        let most = self.hero.max_hit_points;
        if drain >= most {
            self.hero_dies(Death::Died, Killer::By(&story));
            return;
        }
        let before = self.hero.hit_points;
        let least = self.hero.least_max_hit_points(3);
        self.hero
            .set_max_hit_points(&mut self.display, (most - drain).max(least));
        // Reduce pending damage if reduction in max HP has lowered hit points.
        damage = self.hero.loss_after_lower_maximum(damage, before);
        self.lose_hit_points(damage, Killer::By(&story));
    }

    /// `spell` of monster `monster` takes effect, for up to `damage`.
    /// C: mcastu.c:mcast_spell()
    /// C: mcastu.c:m_cure_self()
    /// C: mcastu.c:mcast_death_touch()
    /// C: mcastu.c:mcast_disappear()
    /// C: mcastu.c:mcast_destroy_armor()
    /// C: mcastu.c:mcast_geyser()
    /// C: mcastu.c:mcast_blind_you()
    /// C: mcastu.c:mcast_clone_wiz()
    fn monster_spell_works(&mut self, monster: MonsterId, damage: i32, spell: Spell) {
        if damage == 0 && !spell.is_undirected() {
            self.impossible("cast directed spell with dmg=0?");
            return;
        }
        let resists = self.hero.has_property(ANTIMAGIC);
        let mut damage = damage;
        let mut hurts = false;
        match spell {
            Spell::DeathTouch => {
                let he = self.monster_he(monster);
                self.print_message(&format!("Oh no, {he}'s using the touch of death!"));
                let t = self.creature_type(Creature::Hero);
                let level = i32::from(self.monsters.get(monster).level);
                if t.nonliving() || t.is_demon() {
                    self.you("seem no deader than before.");
                } else if !resists && self.rng.below(level) > 12 {
                    if self.hero.hallucination() {
                        self.you("have an out of body experience.");
                    } else {
                        self.hero_touched_by_death(monster);
                    }
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                } else {
                    if resists {
                        self.shield_hero();
                        self.monsters_notice_resistance(M_SEEN_MAGR);
                    }
                    self.print_message("Lucky for you, it didn't work!");
                }
            }
            Spell::CloneWizard => {
                if self.monsters.get(monster).is_wizard && self.context.action.wizard_count == 1 {
                    self.print_message("Double Trouble...");
                    self.clone_wizard();
                } else {
                    self.impossible("bad wizard cloning?");
                }
            }
            Spell::SummonMonsters => self.monster_summons_nasties(monster),
            Spell::Aggravation => {
                self.you_feel("that monsters are aware of your presence.");
                self.aggravate();
            }
            Spell::CurseItems => {
                self.you_feel("as if you need some help.");
                self.random_curse();
            }
            Spell::DestroyArmor => {
                if resists {
                    self.shield_hero();
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                    self.print_message("A field of force surrounds you!");
                } else if self.destroy_arm() {
                    // Monsters only realize you aren't magic-protected if
                    // armor is actually destroyed.
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                } else {
                    self.your("skin itches.");
                }
            }
            Spell::WeakenHero => self.monster_weakens_hero(monster),
            Spell::Disappear => {
                // Makes self invisible.
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                if self.can_see_monster(monster) {
                    let name = self.monster_name_upper(monster);
                    let how = if self.hero.has_property(SEE_INVIS) {
                        "becomes transparent"
                    } else {
                        "disappears"
                    };
                    self.print_monster_message(Some(monster), &format!("{name} suddenly {how}!"));
                }
                self.make_monster_invisible(monster, false);
                if self.display.vision.can_see_location(x, y) && !self.can_spot_monster(monster) {
                    self.map_invisible(x, y);
                }
            }
            Spell::StunHero => self.monster_stuns_hero(),
            Spell::HasteSelf => self.monster_changes_speed(monster, 1, None, false),
            Spell::CureSelf => {
                let m = self.monsters.get(monster);
                if m.hit_points < m.max_hit_points {
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(Some(monster), &format!("{name} looks better."));
                    }
                    // Note: player healing does 6d4; this used to do 1d8.
                    let points = self.rng.dice(3, 6);
                    self.monsters.heal_monster(monster, points, 0);
                } else {
                    hurts = true; // C passes the damage on if there is nothing to heal.
                }
            }
            Spell::PsiBolt => {
                // Prior to 3.4.0 Antimagic was setting the damage to 1--this
                // made the spell virtually harmless to players with magic
                // resistance.
                damage = self.half_if_resisted(damage);
                let head = self.hero.body_part(&self.catalog, HEAD);
                match damage {
                    ..=5 => self.you(&format!("get a slight {head}ache.")),
                    6..=10 => self.your("brain is on fire!"),
                    11..=20 => self.your(&format!("{head} suddenly aches painfully!")),
                    _ => self.your(&format!("{head} suddenly aches very painfully!")),
                }
                hurts = true;
            }
            Spell::OpenWounds => {
                damage = self.half_if_resisted(damage);
                match damage {
                    ..=5 => self.your("skin itches badly for a moment."),
                    6..=10 => self.print_message("Wounds appear on your body!"),
                    11..=20 => self.print_message("Severe wounds appear on your body!"),
                    _ => self.your("body is covered with painful wounds!"),
                }
                hurts = true;
            }
            Spell::Geyser => {
                // This is physical damage (force not heat), not magical damage
                // or fire damage.
                self.print_message("A sudden geyser slams into you from nowhere!");
                let dice = self.rng.dice(8, 6);
                damage = self.hero.maybe_half_physical_damage(dice);
                hurts = true;
            }
            Spell::FirePillar => {
                damage = self.pillar_of_fire();
                hurts = true;
            }
            Spell::Lightning => {
                damage = self.lightning_strikes_hero();
                hurts = true;
            }
            Spell::Insects => self.monster_summons_insects(monster),
            Spell::BlindHero if self.hero.eyes_blinded() => {
                self.impossible("no reason for monster to cast blindness spell?");
            }
            Spell::BlindHero => {
                // Note: resists_blnd() doesn't apply here.
                let eye = self.hero.body_part(&self.catalog, EYE);
                let eyes = if self.creature_type(Creature::Hero).eye_count() == 1 {
                    eye.to_owned()
                } else {
                    crate::object::names::grammar::plural(eye)
                };
                self.print_message(&format!("Scales cover your {eyes}!"));
                let turns = if self.hero.has_property(HALF_SPDAM) {
                    100
                } else {
                    200
                };
                self.make_blinded(turns, false);
                if !self.hero.blind() {
                    self.your("vision quickly clears.");
                }
            }
            Spell::Paralyze => {
                damage = self.monster_freezes_hero(monster);
                hurts = true;
            }
            Spell::ConfuseHero => self.monster_confuses_hero(monster),
        }
        if hurts && damage != 0 {
            self.monster_damages_hero(monster, damage);
        }
    }

    /// `damage`, half of it if the hero resists magic, which monsters see.
    /// C: mcastu.c:mcast_psi_bolt()
    /// C: mcastu.c:mcast_open_wounds()
    fn half_if_resisted(&mut self, damage: i32) -> i32 {
        if self.hero.has_property(ANTIMAGIC) {
            self.shield_hero();
            self.monsters_notice_resistance(M_SEEN_MAGR);
            (damage + 1) / 2
        } else {
            self.monsters_forget_resistance(M_SEEN_MAGR);
            damage
        }
    }

    /// C: mcastu.c:mcast_weaken_you()
    fn monster_weakens_hero(&mut self, monster: MonsterId) {
        if self.hero.has_property(ANTIMAGIC) {
            self.shield_hero();
            self.monsters_notice_resistance(M_SEEN_MAGR);
            self.you_feel("momentarily weakened.");
            return;
        }
        self.you("suddenly feel weaker!");
        let mut most = (i32::from(self.monsters.get(monster).level) - 6).max(1);
        if self.hero.has_property(HALF_SPDAM) {
            most = (most + 1) / 2;
        }
        // C calls rnd() and death_inflicted_by() as arguments, but only the
        // first draws from the RNG.
        let loss = self.rng.roll(most);
        let story =
            self.monsters
                .death_by_monster(&self.catalog, "strength loss", "inflicted", monster);
        self.lose_strength(loss, crate::end_of_game::Killer::By(&story));
        self.monsters_forget_resistance(M_SEEN_MAGR);
    }

    /// C: mcastu.c:mcast_stun_you()
    fn monster_stuns_hero(&mut self) {
        if self.hero.has_property(ANTIMAGIC) || self.hero.has_property(FREE_ACTION) {
            self.shield_hero();
            self.monsters_notice_resistance(M_SEEN_MAGR);
            if !self.hero.stunned() {
                self.you_feel("momentarily disoriented.");
            }
            self.make_stunned(1, false);
            return;
        }
        self.you(if self.hero.stunned() {
            "struggle to keep your balance."
        } else {
            "reel..."
        });
        let dice = if self.current_attribute(A_DEX) < 12 {
            6
        } else {
            4
        };
        let mut turns = self.rng.dice(dice, 4);
        if self.hero.has_property(HALF_SPDAM) {
            turns = (turns + 1) / 2;
        }
        let before = self.hero.intrinsic_timeout_of(STUNNED);
        self.make_stunned(before + i64::from(turns), false);
        self.monsters_forget_resistance(M_SEEN_MAGR);
    }

    /// C: mcastu.c:mcast_paralyze()
    fn monster_freezes_hero(&mut self, monster: MonsterId) -> i32 {
        let damage = if self.hero.has_property(ANTIMAGIC) || self.hero.has_property(FREE_ACTION) {
            self.shield_hero();
            self.monsters_notice_resistance(M_SEEN_MAGR);
            if self.context.multi_turn >= 0 {
                self.you("stiffen briefly.");
            }
            1 // To produce nomul(-1), not actual damage.
        } else {
            if self.context.multi_turn >= 0 {
                self.you("are frozen in place!");
            }
            let turns = 4 + i32::from(self.monsters.get(monster).level);
            self.monsters_forget_resistance(M_SEEN_MAGR);
            if self.hero.has_property(HALF_SPDAM) {
                (turns + 1) / 2
            } else {
                turns
            }
        };
        self.set_multi_turn(-damage);
        self.context.loop_state.multi_reason = Some("paralyzed by a monster".to_owned());
        self.context.loop_state.can_move_message = None;
        damage
    }

    /// C: mcastu.c:mcast_confuse_you()
    fn monster_confuses_hero(&mut self, monster: MonsterId) {
        if self.hero.has_property(ANTIMAGIC) {
            self.shield_hero();
            self.monsters_notice_resistance(M_SEEN_MAGR);
            self.you_feel("momentarily dizzy.");
            return;
        }
        let was_confused = self.hero.confusion();
        let mut turns = i32::from(self.monsters.get(monster).level);
        if self.hero.has_property(HALF_SPDAM) {
            turns = (turns + 1) / 2;
        }
        let before = self.hero.properties[CONFUSION].intrinsic;
        self.make_confused(before + i64::from(turns), true);
        if self.hero.hallucination() {
            let how = if was_confused { "trippier" } else { "trippy" };
            self.you_feel(&format!("{how}!"));
        } else {
            let more = if was_confused { "more " } else { "" };
            self.you_feel(&format!("{more}confused!"));
        }
        self.monsters_forget_resistance(M_SEEN_MAGR);
    }

    /// C: mcastu.c:mcast_fire_pillar()
    fn pillar_of_fire(&mut self) -> i32 {
        self.print_message("A pillar of fire strikes all around you!");
        let original = self.rng.dice(8, 6);
        let mut damage = original;
        if self.hero.has_property(FIRE_RES) {
            self.shield_hero();
            self.monsters_notice_resistance(M_SEEN_FIRE);
            damage = 0;
        } else {
            self.monsters_forget_resistance(M_SEEN_FIRE);
        }
        if self.hero.has_property(HALF_SPDAM) {
            damage = (damage + 1) / 2;
        }
        self.burn_away_slime();
        self.burn_armor(Creature::Hero);
        self.destroy_items(AD_FIRE, original);
        self.ignite_items(self.hero_extras.inventory);
        // Burn up flammable items on the floor, melt ice terrain.
        self.monster_spell_hits_spot(AD_FIRE);
        damage
    }

    /// C: mcastu.c:mcast_lightning()
    fn lightning_strikes_hero(&mut self) -> i32 {
        self.print_message("A bolt of lightning strikes down at you from above!");
        let reflects = self.hero_reflects("It bounces off your", ".");
        let original = self.rng.dice(8, 6);
        let mut damage = original;
        if reflects || self.hero.has_property(SHOCK_RES) {
            self.shield_hero();
            damage = 0;
            if reflects {
                self.monsters_notice_resistance(M_SEEN_REFL);
                return 0;
            }
            self.monsters_forget_resistance(M_SEEN_REFL);
            self.monsters_notice_resistance(M_SEEN_ELEC);
        } else {
            self.monsters_forget_resistance(M_SEEN_ELEC | M_SEEN_REFL);
        }
        if self.hero.has_property(HALF_SPDAM) {
            damage = (damage + 1) / 2;
        }
        self.destroy_items(AD_ELEC, original);
        // Lightning might destroy iron bars if hero is on such a spot;
        // reflection protects terrain here [execution won't get here due to
        // 'if (reflects) return' above] but hero resistance doesn't.
        self.monster_spell_hits_spot(AD_ELEC);
        // Blind hero; no effect if already blind.
        let turns = self.rng.roll(100);
        self.flash_burn(i64::from(turns), true);
        damage
    }

    /// How many monsters there are, or that the hero can spot.
    /// C: minion.c:monster_census()
    pub(crate) fn monster_census(&self, spotted: bool) -> i32 {
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .filter(|&id| {
                let m = self.monsters.get(id);
                !m.is_dead() && !m.is_parked() && (!spotted || self.can_spot_monster(id))
            })
            .count() as i32
    }

    /// C: mcastu.c:mcast_insects()
    fn monster_summons_insects(&mut self, monster: MonsterId) {
        // Try for insects, and if there are none left, go for (sticks to)
        // snakes.
        let class = if self
            .random_species_of_class(S_ANT, GenerationFlags::empty())
            .is_some()
        {
            S_ANT
        } else {
            S_SNAKE
        };
        let before = self.monster_census(true);
        let m = self.monsters.get(monster);
        let (level, species) = (i32::from(m.level), m.species);
        let count = if level < 4 {
            1
        } else {
            self.rng.roll(level / 4)
        }
        .max(2);
        let mut success = false;
        for _ in 0..=count {
            let m = self.monsters.get(monster);
            let (x, y) = (m.believed_hero_position.x, m.believed_hero_position.y);
            let Some(spot) = self.nearby_position(Coord { x, y }, species) else {
                return;
            };
            if let Some(kind) = self.random_species_of_class(class, GenerationFlags::empty())
                && let Some(made) = self.make_monster(Some(kind), spot, MM_ANGRY | MM_NOMSG)
            {
                success = true;
                let m = self.monsters.get_mut(made);
                m.sleeping = false;
                m.peaceful = false;
                m.tameness = 0;
                self.set_malign(made);
            }
        }
        let after = self.monster_census(true);
        // Not canspotmon() which includes unseen things sensed via warning.
        let sees_caster = self.can_see_monster(monster)
            || self.telepathy_senses_monster(monster)
            || self.hero.detect_monsters();
        let mut what = if class == S_SNAKE {
            "snakes"
        } else {
            "insects"
        }
        .to_owned();
        if self.hero.hallucination() {
            what = crate::object::names::grammar::plural(
                &self.program.bogus_monster_name(&mut self.rng),
            );
        }
        if !sees_caster {
            // Unseen caster fails or summons unseen critters, or unconscious
            // hero ("You dream that you hear...").
            if after <= before || self.hero.unaware(&self.context) {
                self.you_hear(&format!("someone summoning {what}."));
                return;
            }
            // Unseen caster summoned seen critter(s).
            let what = if after == before + 1 {
                let one = crate::object::names::grammar::make_singular(what.as_bytes());
                an(&String::from_utf8_lossy(&one))
            } else {
                what
            };
            let appear = crate::object::names::grammar::verb_tense(Some(&what), "appear");
            if self.hero.deaf() {
                self.print_message(&format!("{} {appear}.", capitalized(what)));
            } else {
                self.you_hear(&format!(
                    "someone summoning something, and {what} {appear}."
                ));
            }
            return;
        }
        // Seen caster, possibly producing unseen--or just one--critters; hero
        // is told what the caster is doing and doesn't necessarily observe
        // complete accuracy of that caster's results.
        let name = self.monster_name_upper(monster);
        let text = if !success {
            format!("{name} casts at a clump of sticks, but nothing happens.")
        } else if class == S_SNAKE {
            format!("{name} transforms a clump of sticks into {what}!")
        } else {
            let place = match self.misplaced_hero(monster) {
                Some(Misplaced::Near) => " around a spot near you",
                Some(Misplaced::Image) => " around your displaced image",
                None => "",
            };
            format!("{name} summons {what}{place}!")
        };
        self.print_monster_message(Some(monster), &text);
    }

    /// C: mcastu.c:mcast_summon_mons()
    fn monster_summons_nasties(&mut self, monster: MonsterId) {
        let count = self.summon_nasties(Some(monster));
        if count == 0 {
            // Nothing was created.
        } else if self.monsters.get(monster).is_wizard {
            let s = if count == 1 { "" } else { "s" };
            self.verbalize(&format!("Destroy the thief, my pet{s}!"));
        } else {
            self.report_summoned_nasties(monster, count == 1);
        }
        // Prevent repeated rapid summoning of monsters; this leads to a
        // positive feedback loop because the created monsters block the
        // hero's path to kill the caster, allowing it to summon more and
        // more, which can rapidly get out of control.
        let limit = self.rng.below(10);
        let m = self.monsters.get_mut(monster);
        if m.special_attack_timeout < limit {
            m.special_attack_timeout += 4;
        }
    }

    /// C: mcastu.c:mcast_summon_mons()
    fn report_summoned_nasties(&mut self, monster: MonsterId, one: bool) {
        let appear = if one {
            "A monster appears"
        } else {
            "Monsters appear"
        };
        // Messages not quite right if plural monsters created but only a
        // single monster is seen.
        let around = if one { "at" } else { "around" };
        let beside = if one { "by" } else { "around" };
        let text = match self.misplaced_hero(monster) {
            Some(Misplaced::Near) => format!("{appear} {around} a spot near you!"),
            Some(Misplaced::Image) => format!("{appear} {beside} your displaced image!"),
            None => format!("{appear} from nowhere!"),
        };
        self.print_message(&text);
    }

    /// Creates nasty creatures around the hero, or where `summoner` thinks the
    /// hero is: how many there are more.
    /// C: wizard.c:nasty()
    pub(super) fn summon_nasties(&mut self, summoner: Option<MonsterId>) -> i32 {
        let flags = if summoner.is_some() {
            MM_NOMSG
        } else {
            NO_MM_FLAGS
        };
        // Some candidates may be created in groups, so simple count of
        // creations is inadequate.
        let census = self.monster_census(false);
        let in_hell = self.topology.in_hell(self.hero.level);
        if self.rng.below(10) == 0 && in_hell {
            // This might summon a demon prince or lord.
            return match self.summon_kin(None) {
                0 => 0,
                _ => self.monster_census(false) - census,
            };
        }
        let caster = summoner.map(|m| self.monsters.monster_type_of(&self.catalog, m));
        let caster_class = caster.map_or(0, |t| t.symbol);
        let mut hardest = caster.map_or(0, |t| i32::from(t.difficulty)); // Spellcasters.
        let alignment = caster.map_or(0, |t| t.alignment.signum());
        let level = self.hero.experience_level;
        let rounds = if level > 3 { level / 3 } else { 1 };
        let mut spot = self.hero.position;
        let mut count = 0;
        // The factions that won't come together.
        let enemies = |class: i8| {
            (caster_class == S_DEMON && class == S_ANGEL)
                || (caster_class == S_ANGEL && class == S_DEMON)
        };
        let mut round = self.rng.roll(rounds);
        while round > 0 && count < MAX_NASTIES {
            round -= 1;
            'next: for _ in 0..20 {
                // Don't create more spellcasters of the monster's level or
                // higher--avoids chain summoners filling up the level.
                let mut tries = 10 + 1;
                let species = loop {
                    tries -= 1;
                    if tries == 0 {
                        continue 'next;
                    }
                    let species = self.pick_nasty(hardest);
                    let t = self.catalog.monster_types[species.index()];
                    let chains = hardest > 0
                        && i32::from(t.difficulty) >= hardest
                        && t.has_attack_type(AT_MAGC);
                    if !chains && !enemies(t.symbol) {
                        break species;
                    }
                };
                // Do this after picking the monster to place.
                if let Some(summoner) = summoner {
                    let m = self.monsters.get(summoner);
                    let (x, y) = (m.believed_hero_position.x, m.believed_hero_position.y);
                    let Some(near) = self.nearby_position(Coord { x, y }, species) else {
                        continue;
                    };
                    spot = near;
                }
                // This honors genocide but overrides extinction; it ignores
                // inside-hell-only & outside-hell-only.
                let made = if let Some(made) = self.make_monster(Some(species), spot, flags) {
                    let m = self.monsters.get_mut(made);
                    m.sleeping = false;
                    m.peaceful = false;
                    m.tameness = 0;
                    self.set_malign(made);
                    Some(made)
                } else {
                    // Random monster to substitute for geno'd selection;
                    // unlike direct choice, not forced to be hostile; limit
                    // spellcasters to inhibit chain summoning.
                    self.make_monster(None, spot, flags).filter(|&made| {
                        let t = self.monsters.monster_type_of(&self.catalog, made);
                        let odds = if self.topology.in_endgame(self.hero.level) {
                            3
                        } else {
                            7
                        };
                        let chains = hardest > 0
                            && i32::from(t.difficulty) >= hardest
                            && self.rng.below(odds) != 0
                            && t.has_attack_type(AT_MAGC);
                        if chains || enemies(t.symbol) {
                            self.unmake_monster(made);
                            return false;
                        }
                        true
                    })
                };
                let Some(made) = made else { continue };
                let t = self.monsters.monster_type_of(&self.catalog, made);
                // If creating an arch-lich or Archon, further directly selected
                // nasties will have to be less difficult.
                if [PM_ARCH_LICH, PM_ARCHON].contains(&Species(t.index as i16)) {
                    let cap = self.catalog.monster_types[PM_ARCHON.index()]
                        .difficulty
                        .min(self.catalog.monster_types[PM_ARCH_LICH.index()].difficulty);
                    let cap = i32::from(cap);
                    if hardest == 0 || hardest > cap {
                        hardest = cap; // Rest must be lower difficulty.
                    }
                }
                // Delay first use of spell or breath attack.
                let wait = self.rng.roll(4);
                self.monsters.get_mut(made).special_attack_timeout = wait;
                count += 1;
                if count >= MAX_NASTIES || t.alignment == 0 || t.alignment.signum() == alignment {
                    break;
                }
            }
        }
        if count != 0 {
            count = self.monster_census(false) - census;
        }
        count
    }

    /// Takes back monster `monster`, as if it had not been made.
    /// C: makemon.c:unmakemon()
    fn unmake_monster(&mut self, monster: MonsterId) {
        let species = self.monsters.get(monster).species;
        let unique = self.catalog.monster_types[species.index()]
            .generation_flags
            .intersects(G_UNIQ);
        let vitals = &mut self.catalog.monster_vitals[species.index()];
        // If count has reached the limit of 255, we don't know whether that
        // just happened when creating this monster.
        if (1..255).contains(&vitals.born) {
            vitals.born -= 1;
        }
        if unique {
            vitals.flags &= !G_EXTINCT;
        }
        self.monsters.get_mut(monster).hit_points = 0;
        self.discard_monster_inventory(monster, true);
        self.remove_monster(monster);
    }
}

/// Where a monster that does not know the hero's place takes them to be.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Misplaced {
    /// Near, as the hero is invisible.
    Near,
    /// At their displaced image.
    Image,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_are_listed_from_easy_to_hard() {
        // choose_monster_spell() takes the last as the hardest.
        for list in [&CLERIC_SPELLS[..], &WIZARD_SPELLS[..]] {
            assert!(list.is_sorted_by_key(|spell| spell.level()));
        }
    }

    /// C's mcast_data[] in mcastu.h, with is_undirected_spell() in
    /// mcastu.c reading MCF_INDIRECT and spell_would_be_useless() reading
    /// MCF_HOSTILE and MCF_SIGHT.
    #[test]
    fn spells_carry_c_s_levels_and_flags() {
        // (spell, level, MCF_INDIRECT, MCF_HOSTILE | MCF_SIGHT)
        for (spell, level, undirected, needs_victim) in [
            (Spell::PsiBolt, 0, false, true),
            (Spell::OpenWounds, 0, false, true),
            (Spell::CureSelf, 1, true, false),
            (Spell::HasteSelf, 2, true, false),
            (Spell::ConfuseHero, 2, false, true),
            (Spell::StunHero, 3, false, true),
            (Spell::Disappear, 4, true, false),
            (Spell::Paralyze, 4, false, true),
            (Spell::BlindHero, 6, false, true),
            (Spell::WeakenHero, 6, false, true),
            (Spell::DestroyArmor, 8, false, true),
            (Spell::Insects, 8, true, true),
            (Spell::CurseItems, 10, false, true),
            (Spell::Lightning, 11, false, true),
            (Spell::FirePillar, 12, false, true),
            (Spell::Geyser, 13, false, true),
            (Spell::Aggravation, 13, true, true),
            (Spell::SummonMonsters, 15, true, true),
            (Spell::CloneWizard, 18, true, true),
            (Spell::DeathTouch, 20, false, true),
        ] {
            assert_eq!(spell.level(), level, "{spell:?}");
            assert_eq!(spell.is_undirected(), undirected, "{spell:?}");
            assert_eq!(spell.needs_victim(), needs_victim, "{spell:?}");
        }
    }
}

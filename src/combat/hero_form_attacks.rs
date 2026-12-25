// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from uhitm.c, weapon.c and eat.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The attacks of a hero in another form: claws, bites, hugs, engulfing.
//!
//! C: uhitm.c

use crate::combat::explosions::{BlastLook, BlastSource};
use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::display::{DISP_ALWAYS, DISP_END};
use crate::end_of_game::{Death, Killer};
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::game_loop::AfterMove;
use crate::monster::MonsterStore;
use crate::monster::body_parts::{LEG, STOMACH};
use crate::monster::death::{XKILL_GIVEMSG, XKILL_NOCORPSE, XKILL_NOMSG};
use crate::monster::monster_type::NATTK;
use crate::monster::names::{Article, species_name};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::ErosionType;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{an, capitalized, verb_tense};
use crate::object::worn::MSLOW;
use nethack_data::tables::Attack;
use nethack_data::tables::DamageType;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What one of the hero's attacks that hit does.
/// C: struct mhitm_data
#[derive(Clone, Copy, Debug)]
struct FormAttack {
    damage: i32,
    flags: AttackOutcome,
    /// A bonus for blessed or silver things on the hero.
    /// C: specialdmg
    special_damage: i32,
    /// There is no more to do.
    done: bool,
}

/// What an attack of the hero's did, as far as the rest of the turn cares.
enum Strike {
    /// The monster may respond.
    Made { result: AttackOutcome },
    /// Neither it nor the rest of the hero's attacks go on.
    Skipped,
    /// The weapon cut a worm in two; no more attacks.
    CutWorm,
    /// The hero exploded.
    Exploded { result: AttackOutcome },
}

impl Game {
    /// The hero, in another form, uses all its attacks on `monster`.
    /// C: uhitm.c:hmonas()
    pub(super) fn hero_attacks_in_form(&mut self, monster: MonsterId) {
        // Not used here but many of the attacks' effects need this.
        self.context.fight_state.visible = self.can_see_monster(monster)
            || self.monsters.monster_next_to_hero(&self.hero, monster);
        // With just one touch/claw/weapon attack, both rings matter; with more
        // than one, alternate right and left.
        let defender = Creature::Monster(monster);
        let mut results = [AttackOutcome::MISSED; NATTK];
        let (mut claws, mut weapons) = (0, 0);
        for i in 0..NATTK {
            let previous = if i > 0 {
                results[i - 1]
            } else {
                AttackOutcome::MISSED
            };
            let kind = self
                .choose_attack(Creature::Hero, defender, i, previous)
                .attack
                .kind;
            weapons += i32::from(kind == AT_WEAP);
            claws += i32::from(matches!(kind, AT_WEAP | AT_CLAW | AT_TUCH));
        }
        let mut turn = FormTurn {
            many_claws: claws > 1,
            many_weapons: weapons > 1,
            odd_claw: true,
            other_weapon: false,
            weapon_used: false,
            first: true,
            weapon: None,
        };
        self.context.fight_state.hand = 0;
        self.context.fight_state.skip_brain_eating = false;
        let at = self.context.projectile_position;
        for i in 0..NATTK {
            // Target might have been knocked back so no longer in range, or
            // moved by reverting to a vampire.
            if i > 0
                && (self.level.monster_at_position(at.x, at.y) != Some(monster)
                    || self.monsters.get(monster).is_dead())
            {
                continue;
            }
            let previous = if i > 0 {
                results[i - 1]
            } else {
                AttackOutcome::MISSED
            };
            let attack = self
                .choose_attack(Creature::Hero, defender, i, previous)
                .attack;
            if self.context.fight_state.skip_brain_eating
                && attack.kind == AT_TENT
                && attack.damage_type == AD_DRIN
            {
                continue;
            }
            turn.weapon = None;
            let strike = self.form_strikes(monster, &attack, i, &results, &mut turn);
            let mut cut = false;
            match strike {
                Strike::Skipped => continue,
                Strike::CutWorm => cut = true,
                Strike::Exploded { result } => {
                    results[i] = result;
                    self.hero.polymorph_hit_points = -1; // Dead in the current form.
                    self.return_to_own_form();
                }
                Strike::Made { result } => results[i] = result,
            }
            if !cut {
                let died = results[i] == AttackOutcome::DEFENDER_DIED;
                let hit = died || results[i] != AttackOutcome::MISSED;
                let kind = attack.kind;
                self.monster_responds_to_hero(monster, turn.weapon, hit, !died, kind, false);
                if self.attack_knocks_back(
                    Creature::Hero,
                    defender,
                    &attack,
                    &mut results[i],
                    turn.weapon_used,
                ) {
                    break;
                }
            }
            // When using dual weapons, cursed secondary weapon doesn't weld, it
            // gets dropped; do the same when multiple attacks simulate it.
            if let Some(second) = self.hero_extras.worn.swap_weapon
                && turn.weapon == Some(second)
                && self.objects.get(second).cursed
            {
                self.drop_swap_weapon();
                break;
            }
            // No extra attacks if no longer a monster, or if paralyzed while
            // attacking, i.e. a floating eye.
            if cut
                || self.monsters.get(monster).is_dead()
                || !self.hero.is_polymorphed()
                || self.context.multi_turn < 0
            {
                break;
            }
        }
        self.context.fight_state.visible = false;
        self.context.fight_state.hand = 0;
    }

    /// Attack `index` of the hero's form.
    /// C: uhitm.c:hmonas()
    fn form_strikes(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        index: usize,
        results: &[AttackOutcome; NATTK],
        turn: &mut FormTurn,
    ) -> Strike {
        let t = self.creature_type(Creature::Hero);
        let kind = attack.kind;
        let armed = self.hero_extras.worn.weapon.is_some();
        let weapon_instead = !turn.weapon_used
            && match kind {
                AT_CLAW if armed && !t.cant_wield() => true,
                AT_CLAW | AT_TUCH => armed && t.symbol == S_LICH,
                AT_MAGC => matches!(t.symbol, S_KOBOLD | S_ORC | S_GNOME),
                _ => false,
            };
        if kind == AT_WEAP || weapon_instead {
            let previous = if index > 0 {
                results[index - 1]
            } else {
                AttackOutcome::MISSED
            };
            return self.form_uses_weapon(monster, attack, previous, turn);
        }
        match kind {
            AT_KICK
                if self.hero.trap_turns != 0
                    && self.hero.trap_type == crate::dungeon::trap::TT_PIT =>
            {
                Strike::Skipped
            }
            AT_CLAW | AT_TUCH | AT_KICK | AT_BITE | AT_STNG | AT_BUTT | AT_TENT => {
                self.form_uses_body(monster, attack, turn)
            }
            AT_HUGS => self.form_hugs(monster, attack, index, results),
            AT_EXPL => {
                // Automatic hit if next to.
                self.wake_up(monster, true);
                self.you("explode!");
                let result = self.hero_form_explodes(Some(monster), attack);
                Strike::Exploded { result }
            }
            AT_ENGL => self.form_engulfs(monster, attack, index, turn),
            // All done using #monster command.
            AT_BREA | AT_SPIT | AT_GAZE => Strike::Made {
                result: AttackOutcome::MISSED,
            },
            // Avoid passive attacks from enemy.
            _ => Strike::Skipped,
        }
    }

    /// C: uhitm.c:hmonas()
    fn form_uses_weapon(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        previous: AttackOutcome,
        turn: &mut FormTurn,
    ) -> Strike {
        turn.odd_claw = !turn.odd_claw;
        // If we've already hit with a two-handed weapon, we don't get to make
        // another weapon attack.
        if turn.weapon_used
            && previous > AttackOutcome::MISSED
            && self
                .hero_extras
                .worn
                .weapon
                .is_some_and(|w| self.objects.bimanual(&self.catalog, w))
        {
            return Strike::Skipped;
        }
        // Monsters who don't use weapons have hands or claws as heroes. If
        // monster has multiple claw attacks, only one can use weapon.
        turn.weapon_used = true;
        let second = turn.other_weapon && self.hero_extras.worn.swap_weapon.is_some();
        if self.second_weapon_can_strike() {
            turn.other_weapon = !turn.other_weapon; // Toggle for next attack.
        }
        let slot = |g: &Self| {
            if second {
                g.hero_extras.worn.swap_weapon
            } else {
                g.hero_extras.worn.weapon
            }
        };
        let weapon = slot(self);
        let bare = weapon.is_none();
        let (needed, penalty) = self.roll_to_hit(monster, AT_WEAP, weapon, turn.first);
        turn.first = false;
        self.monsters
            .maybe_unparalyze_monster(&mut self.rng, monster);
        let roll = self.rng.roll(20);
        let mut hit = needed > roll || self.hero.swallowed;
        if turn.many_weapons {
            self.context.fight_state.hand += 1;
        }
        let alive = self.hero_lands_blow(monster, weapon, &mut hit, needed + penalty, attack, roll);
        // The weapon might have been destroyed during the hit. Without one, the
        // gloves might receive passive erosion.
        turn.weapon = if bare {
            self.hero_extras.worn.gloves
        } else {
            slot(self)
        };
        if !alive {
            return Strike::Made {
                result: AttackOutcome::DEFENDER_DIED,
            };
        }
        let mut result = if hit {
            AttackOutcome::HIT
        } else {
            AttackOutcome::MISSED
        };
        // Might be a worm that gets cut in half; if so, early return.
        let hero = self.hero.position;
        let target = (hero.x + self.hero.dx as i16, hero.y + self.hero.dy as i16);
        if self.level.monster_at_position(target.0, target.1) != Some(monster) {
            return Strike::CutWorm;
        }
        // Do not print "You hit" message; that is done already.
        let damage_type = attack.damage_type;
        if hit && damage_type != AD_SPEL && damage_type != AD_PHYS {
            result = self.form_attack_hits(monster, attack, 0);
        }
        Strike::Made { result }
    }

    /// Whether the hero's alternate weapon would do for a second blow.
    /// C: uhitm.c:hmonas()
    fn second_weapon_can_strike(&self) -> bool {
        let (Some(first), Some(second)) = (
            self.hero_extras.worn.weapon,
            self.hero_extras.worn.swap_weapon,
        ) else {
            return false;
        };
        let is_weapon = |o: ObjectId| {
            self.objects.get(o).class == WEAPON_CLASS
                || self.objects.is_weapon_tool(&self.catalog, o)
        };
        is_weapon(first)
            && !self.objects.bimanual(&self.catalog, first)
            // Shield limitation is iffy since still get extra swings if
            // polyform has them, but it matches twoweap behavior.
            && self.hero_extras.worn.shield.is_none()
            && self.objects.get(second).artifact == 0
            && is_weapon(second)
            && !(self.objects.is_launcher(&self.catalog, second) || self.objects.is_ammo(&self.catalog, second) || self.objects.is_missile(&self.catalog, second))
            && !self.objects.bimanual(&self.catalog, second)
            && !(self.objects.material(&self.catalog, second) == SILVER && self.hero_hates_silver())
    }

    /// C: uhitm.c:hmonas()
    fn form_uses_body(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        turn: &mut FormTurn,
    ) -> Strike {
        let kind = attack.kind;
        let (needed, penalty) = self.roll_to_hit(monster, kind, None, turn.first);
        turn.first = false;
        self.monsters
            .maybe_unparalyze_monster(&mut self.rng, monster);
        let roll = self.rng.roll(20);
        let missed = Strike::Made {
            result: AttackOutcome::MISSED,
        };
        if needed <= roll && !self.hero.swallowed {
            self.hero_misses(monster, attack, needed + penalty > roll);
            return missed;
        }
        let made = |result| Strike::Made { result };
        if !self.hero.swallowed {
            let seduces =
                self.could_seduce(Creature::Hero, Creature::Monster(monster), Some(attack));
            if seduces != 0 {
                let looks = self.monsters.get(monster).can_see
                    && self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .has_eyes();
                let how = if looks { "smile at" } else { "talk to" };
                let manner = if seduces == 2 {
                    "engagingly"
                } else {
                    "seductively"
                };
                let name = self.monster_name(monster);
                self.you(&format!("{how} {name} {manner}."));
                // Doesn't anger it; no wakeup().
                return made(self.form_attack_hits(monster, attack, 0));
            }
        }
        self.wake_up(monster, true);
        let (mut verb, special, silver) = match kind {
            AT_CLAW | AT_TUCH => {
                // For attacks that alternate right/left, 'even' ones use the
                // dominant hand.
                turn.odd_claw = !turn.odd_claw;
                let left = turn.odd_claw || !turn.many_claws;
                let right = !turn.odd_claw || !turn.many_claws;
                let (bonus, silver) = self.form_hands_bonus(monster, left, right);
                let verb = if kind == AT_TUCH { "touch" } else { "claws" };
                (verb, bonus, silver)
            }
            AT_TENT => ("tentacles", 0, (false, false)),
            AT_KICK => (
                "kick",
                self.form_armor_bonus(monster, self.hero_extras.worn.boots),
                (false, false),
            ),
            AT_BUTT => (
                "head butt",
                self.form_armor_bonus(monster, self.hero_extras.worn.helmet),
                (false, false),
            ),
            AT_BITE => ("bite", 0, (false, false)),
            _ => ("sting", 0, (false, false)),
        };
        let name = self.monster_name(monster);
        if self.monsters.get(monster).species == PM_SHADE && special == 0 {
            if kind == AT_CLAW
                && self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .humanoid()
            {
                verb = "attack";
            }
            let pass = verb_tense(Some(verb), "pass");
            self.your(&format!("{verb} {pass} harmlessly through {name}."));
            return Strike::Made {
                result: AttackOutcome::MISSED,
            };
        }
        // Other unsolid monsters are immune to AT_TUCH+AD_WRAP.
        if self.grab_fails(Creature::Hero, Creature::Monster(monster), attack) {
            return Strike::Made {
                result: AttackOutcome::MISSED,
            };
        }
        if kind == AT_TENT {
            self.your(&format!("tentacles suck {name}."));
        } else {
            let verb = if kind == AT_CLAW { "hit" } else { verb };
            self.you(&format!("{verb} {name}."));
            self.silver_rings_sear(monster, silver);
        }
        made(self.form_attack_hits(monster, attack, special))
    }

    /// The bonus of the hero's gloves or rings to a claw attack, and which of
    /// the silver rings hurt.
    fn form_hands_bonus(
        &mut self,
        monster: MonsterId,
        left: bool,
        right: bool,
    ) -> (i32, (bool, bool)) {
        let (bonus, left, right) = self.glove_or_ring_damage(monster, left, right);
        (bonus, (left, right))
    }

    /// The bonus of `armor`, if any, when it hits `monster`.
    /// C: weapon.c:special_dmgval(), for the hero's armor
    fn form_armor_bonus(&mut self, monster: MonsterId, armor: Option<ObjectId>) -> i32 {
        let Some(armor) = armor else { return 0 };
        let mut bonus = 0;
        if self.objects.get(armor).blessed && self.monsters.get(monster).hates_blessings() {
            bonus += self.rng.roll(4);
        }
        if self.objects.material(&self.catalog, armor) == SILVER
            && self.creature_hates_silver(Creature::Monster(monster))
        {
            bonus += self.rng.roll(20);
        }
        bonus
    }

    /// Says that the hero's silver rings, on the left or right hand, hurt
    /// `monster`.
    /// C: weapon.c:silver_sears()
    fn silver_rings_sear(&mut self, monster: MonsterId, (left, right): (bool, bool)) {
        if !(left || right) || !self.flags.verbose {
            return;
        }
        let ring = |g: &Self, worn: Option<ObjectId>, sears: bool| {
            let known = worn.is_some_and(|r| g.objects.get(r).description_known);
            let kind = worn
                .filter(|_| sears)
                .map_or(STRANGE_OBJECT, |r| g.objects.get(r).kind);
            let silver = g.catalog.object_types.types[kind.index()].material == SILVER && known;
            (kind, known, silver)
        };
        let (left_kind, left_known, left_silver) =
            ring(self, self.hero_extras.worn.left_ring, left);
        let (right_kind, right_known, right_silver) =
            ring(self, self.hero_extras.worn.right_ring, right);
        let both =
            (left_kind == right_kind && left_known == right_known) || (left_silver && right_silver);
        let which = if left_silver || right_silver {
            "silver "
        } else if both {
            ""
        } else if left {
            "left "
        } else {
            "right "
        };
        let rings = if both { "rings" } else { "ring" };
        let sear = verb_tense(Some(rings), "sear");
        let name = self.monster_name(monster);
        self.your(&format!("{which}{rings} {sear} {name}!"));
    }

    /// C: uhitm.c:hmonas()
    fn form_hugs(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        index: usize,
        results: &[AttackOutcome; NATTK],
    ) -> Strike {
        let t = self.creature_type(Creature::Hero);
        let target = self.monsters.monster_type_of(&self.catalog, monster);
        let by_hand = t.hug_throttles(); // Rope golem.
        let mut unconcerned = by_hand && !self.can_be_strangled(Creature::Monster(monster));
        if target.sticks()
            || self.hero.swallowed
            || self.context.not_on_head
            || (by_hand && (self.hero_extras.worn.weapon.is_some() || !target.has_head()))
        {
            // Can't hold a holder, hug an engulfer from inside or a worm's
            // tail, or choke something that lacks a head or with a weapon.
            if by_hand
                && self.hero_extras.worn.weapon.is_some()
                && let Some(held) = self.hero.stuck_to
                && !(self.monsters.monster_type_of(&self.catalog, held).sticks()
                    || self.hero.swallowed)
            {
                self.release_held_monster();
            }
            return Strike::Skipped; // Bypass passive counter-attack.
        }
        // Automatic if previous two attacks succeed, or if already grabbed in
        // a previous attack.
        self.wake_up(monster, true);
        // Choking hug uses hands; normal hug uses outermost of cloak, suit and
        // shirt.
        let (special, silver) = if by_hand {
            self.form_hands_bonus(monster, true, true)
        } else {
            let w = &self.hero_extras.worn;
            let outer = w.cloak.or(w.body_armor).or(w.shirt);
            (self.form_armor_bonus(monster, outer), (false, false))
        };
        let mut attack = *attack;
        if unconcerned {
            // Not strangling but still doing [minimal] physical damage.
            attack.dice_count = 1;
            attack.dice_sides = 1;
            // Don't give feedback if there is extra damage or if it is nearly
            // destroyed or can't be concerned in the first place.
            if special != 0
                || target.mindless()
                || self.monsters.get(monster).hit_points
                    <= 1 + i32::from(self.hero.damage_bonus).max(1)
            {
                unconcerned = false;
            }
        }
        let mut result = AttackOutcome::MISSED;
        if target.index == i32::from(PM_SHADE.0) {
            let verb = if by_hand { "grasp" } else { "hug" };
            let name = self.monster_name(monster);
            if special != 0 {
                let mark = crate::combat::monster_missiles::exclamation(special);
                self.you(&format!("{verb} {name}{mark}"));
                self.silver_rings_sear(monster, silver);
                result = self.form_attack_hits(monster, &attack, special);
            } else {
                self.your(&format!("{verb} passes harmlessly through {name}."));
            }
        } else if self.grab_fails(Creature::Hero, Creature::Monster(monster), &attack) {
            // Can't grab unsolid creatures.
        } else if self.hero.stuck_to == Some(monster) {
            let name = self.monster_name_upper(monster);
            let how = if by_hand { "throttled" } else { "crushed" };
            let but = if unconcerned {
                " but doesn't seem concerned"
            } else {
                ""
            };
            self.print_message(&format!("{name} is being {how}{but}."));
            self.silver_rings_sear(monster, silver);
            result = self.form_attack_hits(monster, &attack, special);
        } else if index >= 2
            && results[index - 1] > AttackOutcome::MISSED
            && results[index - 2] > AttackOutcome::MISSED
        {
            // In case we're hugging a new target while already holding
            // something else.
            if self.hero.stuck_to.is_some() {
                self.release_held_monster();
            }
            let name = self.monster_name(monster);
            self.you(&format!("grab {name}!"));
            self.hero.set_stuck_to(&mut self.display, Some(monster));
            self.silver_rings_sear(monster, silver);
            result = self.form_attack_hits(monster, &attack, special);
        }
        Strike::Made { result }
    }

    /// C: uhitm.c:hmonas()
    fn form_engulfs(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        index: usize,
        turn: &mut FormTurn,
    ) -> Strike {
        let kind = attack.kind;
        let (needed, _) = self.roll_to_hit(monster, kind, None, turn.first);
        turn.first = false;
        self.monsters
            .maybe_unparalyze_monster(&mut self.rng, monster);
        if needed <= self.rng.roll(20 + index as i32) {
            self.hero_misses(monster, attack, false);
            return Strike::Made {
                result: AttackOutcome::MISSED,
            };
        }
        self.wake_up(monster, true);
        let mut result = AttackOutcome::MISSED;
        let target = self.monsters.monster_type_of(&self.catalog, monster);
        // Can't engulf unsolid creatures.
        if target.index == i32::from(PM_SHADE.0) {
            let name = self.monster_name(monster);
            self.your(&format!("attempt to surround {name} is harmless."));
        } else if !self.grab_fails(Creature::Hero, Creature::Monster(monster), attack) {
            result = self.hero_engulfs_monster(monster, attack);
            let symbol = self.monsters.monster_type_of(&self.catalog, monster).symbol;
            if result == AttackOutcome::DEFENDER_DIED
                && matches!(symbol, S_ZOMBIE | S_MUMMY)
                && self.rng.below(5) != 0
                && !self.resists_sickness()
            {
                let very = if self.hero.properties[SICK].intrinsic != 0 {
                    "very "
                } else {
                    ""
                };
                self.you_feel(&format!("{very}sick."));
                let damage = self.rng.roll(8);
                self.monster_damages_hero(monster, damage);
            }
        }
        Strike::Made { result }
    }

    /// The hero explodes, at `target` if any.
    /// C: uhitm.c:explum()
    pub(crate) fn hero_form_explodes(
        &mut self,
        target: Option<MonsterId>,
        attack: &Attack,
    ) -> AttackOutcome {
        let damage = self
            .rng
            .dice(attack.dice_count.into(), attack.dice_sides.into());
        let damage_type = attack.damage_type;
        let hero = self.hero.position;
        match (damage_type, target) {
            (AD_BLND, Some(target)) if !self.resists_blinding(Creature::Monster(target)) => {
                let name = self.monster_name_upper(target);
                self.print_message(&format!("{name} is blinded by your flash of light!"));
                let m = self.monsters.get_mut(target);
                m.blinded_timeout = (i32::from(m.blinded_timeout) + damage).min(127) as _;
                m.can_see = false;
            }
            (AD_HALU, Some(target))
                if self
                    .monsters
                    .monster_type_of(&self.catalog, target)
                    .has_eyes()
                    && self.monsters.get(target).can_see =>
            {
                let name = self.monster_name_upper(target);
                self.print_message(&format!("{name} is affected by your flash of light!"));
                self.monsters.get_mut(target).confused = true;
            }
            (AD_COLD | AD_FIRE | AD_ELEC, _) => {
                // The player is causing the explosion, so it should be in the
                // +20 to +29 range instead of negative.
                self.explode(
                    hero.x,
                    hero.y,
                    i32::from(damage_type.0) - 1 + 20,
                    damage,
                    BlastSource::Hero,
                    BlastLook::of_damage(damage_type),
                    false,
                );
                if target.is_some_and(|t| self.monsters.get(t).is_dead()) {
                    return AttackOutcome::DEFENDER_DIED;
                }
            }
            _ => {}
        }
        self.wake_monsters_near(hero.x, hero.y, 7 * 7); // Same as exploding monster.
        AttackOutcome::HIT
    }

    /// The hero's natural attack `attack` hits `monster`: what came of it.
    /// C: uhitm.c:damageum()
    pub(crate) fn form_attack_hits(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        special: i32,
    ) -> AttackOutcome {
        let damage = self
            .rng
            .dice(attack.dice_count.into(), attack.dice_sides.into());
        let mut hit = FormAttack {
            damage,
            flags: AttackOutcome::MISSED,
            special_damage: special,
            done: false,
        };
        let t = self.creature_type(Creature::Hero);
        if t.is_demon()
            && self.rng.below(13) == 0
            && self.hero_extras.worn.weapon.is_none()
            && !matches!(self.hero.current_species, PM_AMOROUS_DEMON | PM_BALROG)
        {
            self.demon_hero_gets_help();
            return AttackOutcome::MISSED;
        }
        self.form_attack_has_effect(monster, attack, &mut hit);
        if hit.done {
            return hit.flags;
        }
        let m = self.monsters.get_mut(monster);
        m.strategy &= !STRAT_WAITFORU; // In case player is very fast.
        m.hit_points -= hit.damage;
        if !m.is_dead() {
            return AttackOutcome::HIT;
        }
        let (x, y, tame) = (m.position.x, m.position.y, m.tameness != 0);
        // Troll killed by Trollsbane won't auto-revive.
        if matches!(attack.kind, AT_WEAP | AT_CLAW) {
            self.context.corpses_never_revive =
                self.monsters.monster_type_of(&self.catalog, monster).symbol == S_TROLL
                    && self
                        .hero_extras
                        .wields_artifact(&self.objects, ART_TROLLSBANE);
        }
        // Dead without damage means already killed.
        if tame && !self.display.vision.can_see_location(x, y) {
            self.you_feel("embarrassed for a moment.");
            if hit.damage != 0 {
                self.hero_kills_monster(monster, XKILL_NOMSG);
            }
        } else if !self.flags.verbose {
            self.you("destroy it!");
            if hit.damage != 0 {
                self.hero_kills_monster(monster, XKILL_NOMSG);
            }
        } else if hit.damage != 0 {
            self.hero_killed(monster);
        }
        self.context.corpses_never_revive = false;
        AttackOutcome::DEFENDER_DIED
    }

    /// C: uhitm.c:demonpet()
    fn demon_hero_gets_help(&mut self) {
        self.print_message("Some hell-p has arrived!");
        let mut species = self.hero.current_species;
        if self.rng.below(6) == 0 {
            let alignment = self.hero.alignment.kind;
            if let Some(other) = self.random_ordinary_demon(alignment) {
                species = other;
            }
        }
        let hero = self.hero.position;
        if let Some(demon) = self.make_monster(Some(species), hero, NO_MM_FLAGS) {
            self.tame_monster(demon, None, false);
        }
        self.exercise(A_WIS, true);
    }

    /// Whether armor's magic keeps the hero's attack from having its magical
    /// effect on `monster`.
    /// C: uhitm.c:mhitm_mgc_atk_negated()
    fn form_attack_negated(&mut self, monster: MonsterId, verbosely: bool) -> bool {
        let protection = self.magic_negation(Creature::Monster(monster));
        if self.rng.below(10) >= 3 * protection {
            return false;
        }
        if verbosely && self.context.fight_state.visible && self.can_see_monster(monster) {
            self.form_target(monster, "avoids harm.");
        }
        true
    }

    fn form_target(&mut self, monster: MonsterId, what: &str) {
        let name = self.monster_name_upper(monster);
        self.print_message(&format!("{name} {what}"));
    }

    /// C: uhitm.c:mhitm_adtyping()
    fn form_attack_has_effect(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        hit: &mut FormAttack,
    ) {
        match attack.damage_type {
            AD_PHYS | AD_WERE | AD_HEAL | AD_LEGS => self.form_hurts(monster, attack, hit),
            AD_STUN => {
                if !self.hero.blind() {
                    let staggers = plural(
                        self.monsters
                            .monster_type_of(&self.catalog, monster)
                            .stagger("stagger"),
                    );
                    self.form_target(monster, &format!("{staggers} for a moment."));
                }
                self.monsters.get_mut(monster).stunned = true;
                self.form_hurts(monster, attack, hit);
            }
            AD_FIRE | AD_COLD | AD_ELEC => self.form_burns(monster, attack, hit),
            AD_ACID => {
                let creature = Creature::Monster(monster);
                if self.resists_acid(creature) || self.is_defended(creature, AD_ACID) {
                    hit.damage = 0;
                }
            }
            AD_STON => {
                if !self.monster_cures_stoning(monster, true) {
                    self.petrify_monster(monster, true);
                }
                hit.damage = 0;
            }
            AD_SSEX | AD_SITM | AD_SEDU => {
                self.hero_steals_things(monster, attack);
                hit.damage = 0;
            }
            AD_SGLD => {
                self.hero_steals_gold(monster);
                hit.damage = 0;
            }
            AD_TLPT => self.form_teleports(monster, hit),
            AD_BLND => {
                let kind = attack.kind;
                if self.can_blind(Some(Creature::Hero), Creature::Monster(monster), kind, None) {
                    if !self.hero.blind() && self.monsters.get(monster).can_see {
                        self.form_target(monster, "is blinded.");
                    }
                    let m = self.monsters.get_mut(monster);
                    m.can_see = false;
                    m.blinded_timeout = (hit.damage + i32::from(m.blinded_timeout)).min(127) as _;
                }
                hit.damage = 0;
            }
            AD_CURS => {
                if self.clock.night()
                    && self.rng.below(10) == 0
                    && !self.monsters.get(monster).cancelled
                {
                    if self.monsters.get(monster).species == PM_CLAY_GOLEM {
                        if !self.hero.blind() {
                            let whose = possessive(&self.monster_name(monster));
                            self.print_message(&format!(
                                "Some writing vanishes from {whose} head!"
                            ));
                        }
                        self.hero_kills_monster(monster, XKILL_NOMSG);
                    } else {
                        self.monsters.get_mut(monster).cancelled = true;
                        self.you("chuckle.");
                    }
                }
                hit.damage = 0;
            }
            AD_DRLI => self.form_drains_life(monster, hit),
            AD_RUST | AD_DCAY | AD_CORR => self.form_wastes(monster, attack, hit),
            AD_DREN => {
                if !self.form_attack_negated(monster, false) && self.rng.below(4) == 0 {
                    self.drain_monster_energy(monster, true);
                }
                hit.damage = 0;
            }
            AD_DRST | AD_DRDX | AD_DRCO => self.form_poisons(monster, attack, hit),
            AD_DRIN => self.hero_eats_brain(monster, attack, hit),
            AD_STCK => {
                let barbs = self.hero.current_species == PM_BARBED_DEVIL;
                if !self.form_attack_negated(monster, false)
                    && !self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .sticks()
                    && self.monsters.monster_next_to_hero(&self.hero, monster)
                {
                    self.hero.set_stuck_to(&mut self.display, Some(monster)); // It's now stuck to you.
                    if barbs {
                        let name = self.monster_name_your(monster);
                        self.your(&format!("barbs stick to {name}!"));
                    }
                }
            }
            AD_WRAP => self.form_wraps(monster, attack, hit),
            AD_PLYS => {
                if self.rng.below(3) == 0
                    && hit.damage < self.monsters.get(monster).hit_points
                    && !self.form_attack_negated(monster, true)
                {
                    if !self.hero.blind() {
                        self.form_target(monster, "is frozen by you!");
                    }
                    let turns = self.rng.roll(10);
                    self.monsters.paralyze_monster(monster, turns);
                }
            }
            AD_SLEE => {
                if !self.monsters.get(monster).sleeping && !self.form_attack_negated(monster, false)
                {
                    let turns = self.rng.roll(10);
                    if self.put_monster_to_sleep(monster, turns, None) {
                        if !self.hero.blind() {
                            self.form_target(monster, "is put to sleep by you!");
                        }
                        self.sleeper_lets_go(monster);
                    }
                }
            }
            AD_SLIM => self.form_slimes(monster, hit),
            // There's no msomearmor() function, so just do damage.
            AD_ENCH => {}
            AD_SLOW => {
                let before = self.monsters.get(monster).speed;
                if !self.form_attack_negated(monster, false) && before != MSLOW {
                    self.monster_adjust_speed(monster, -1);
                    if self.monsters.get(monster).speed != before && self.can_see_monster(monster) {
                        self.form_target(monster, "slows down.");
                    }
                }
            }
            AD_CONF => {
                if !self.monsters.get(monster).confused {
                    if self.can_see_monster(monster) {
                        self.form_target(monster, "looks confused.");
                    }
                    self.monsters.get_mut(monster).confused = true;
                }
            }
            AD_POLY => {
                let negated = self.form_attack_negated(monster, false);
                // Require weaponless attack.
                if self.hero_extras.worn.weapon.is_none()
                    && hit.damage < self.monsters.get(monster).hit_points
                {
                    if negated {
                        self.form_target(monster, "is not transformed.");
                    } else {
                        hit.damage =
                            self.monster_polymorphs_monster(Creature::Hero, monster, hit.damage);
                        if self.monsters.get(monster).is_dead() {
                            hit.flags |= AttackOutcome::DEFENDER_DIED;
                        }
                        hit.flags |= AttackOutcome::HIT;
                        hit.done = true;
                    }
                }
            }
            // HALU, DGST, SAMU and anything that is not a natural attack.
            _ => hit.damage = 0,
        }
    }

    /// C: uhitm.c:mhitm_ad_phys()
    fn form_hurts(&mut self, monster: MonsterId, attack: &Attack, hit: &mut FormAttack) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.index == i32::from(PM_SHADE.0) {
            hit.damage = 0;
        }
        hit.damage += hit.special_damage;
        let kind = attack.kind;
        match kind {
            // Resolve_blow() has done the damage already.
            AT_WEAP => hit.damage = 0,
            AT_KICK | AT_CLAW | AT_TUCH | AT_HUGS => {
                if t.thick_skinned() {
                    hit.damage = if kind == AT_KICK {
                        0
                    } else {
                        (hit.damage + 1) / 2
                    };
                }
                // Add ring(s) of increase damage.
                let bonus = i32::from(self.hero.damage_bonus);
                if bonus > 0 {
                    hit.damage += bonus;
                } else if hit.damage > 0 {
                    // Allow negative ring(s) to reduce damage, but not below 1.
                    hit.damage = (hit.damage + bonus).max(1);
                }
            }
            _ => {}
        }
    }

    /// C: uhitm.c:mhitm_ad_fire()
    /// C: uhitm.c:mhitm_ad_cold()
    /// C: uhitm.c:mhitm_ad_elec()
    fn form_burns(&mut self, monster: MonsterId, attack: &Attack, hit: &mut FormAttack) {
        let original = hit.damage;
        if self.form_attack_negated(monster, true) {
            hit.damage = 0;
            return;
        }
        let creature = Creature::Monster(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let damage_type = attack.damage_type;
        let seen = !self.hero.blind();
        if seen {
            let what = match damage_type {
                AD_FIRE => {
                    let how = t.on_fire(attack);
                    format!("is {how}!")
                }
                AD_COLD => "is covered in frost!".to_owned(),
                _ => "is zapped!".to_owned(),
            };
            self.form_target(monster, &what);
        }
        if damage_type == AD_FIRE && t.completely_burns() {
            // Paper golem or straw golem.
            if seen {
                let saved = self.monster_life_saver(monster).is_some();
                self.form_target(
                    monster,
                    if saved {
                        "is totally engulfed in flames!"
                    } else {
                        "burns completely!"
                    },
                );
            } else {
                let what = match Species(t.index as i16) {
                    PM_PAPER_GOLEM => " paper",
                    PM_STRAW_GOLEM => " straw",
                    _ => "",
                };
                self.you(&format!("smell burning{what}."));
            }
            self.hero_kills_monster(monster, XKILL_NOMSG | XKILL_NOCORPSE);
            hit.damage = 0;
            return;
        }
        let resists = match damage_type {
            AD_FIRE => self.resists_fire(creature),
            AD_COLD => self.resists_cold(creature),
            _ => self.resists_shock(creature),
        };
        if resists || self.is_defended(creature, damage_type) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let cold = damage_type == AD_COLD;
            if cold {
                self.shield_effect(x, y);
            }
            if seen {
                let name = self.monster_name(monster);
                self.print_message_the(&match damage_type {
                    AD_FIRE => format!("fire doesn't heat {name}!"),
                    AD_COLD => format!("frost doesn't chill {name}!"),
                    _ => format!("zap doesn't shock {name}!"),
                });
            }
            self.golem_absorbs(monster, damage_type, hit.damage);
            if !cold {
                self.shield_effect(x, y);
            }
            hit.damage = 0;
        }
        hit.damage += self.destroy_monster_items(monster, damage_type, original);
        if damage_type == AD_FIRE {
            let head = self.monsters.get(monster).inventory;
            self.ignite_items(head);
        }
    }

    /// C: uhitm.c:mhitm_ad_tlpt()
    fn form_teleports(&mut self, monster: MonsterId, hit: &mut FormAttack) {
        hit.damage = hit.damage.max(1);
        if self.form_attack_negated(monster, true) {
            self.form_target(monster, "is not affected.");
            return;
        }
        // Record the name before losing sight of monster.
        let name = self.monster_name_upper(monster);
        let sees = |g: &Self| g.can_see_monster(monster) || g.hero.is_engulfed_by(monster);
        let saw = sees(self);
        if self.hero_teleports_monster(monster, false) && saw && !sees(self) {
            self.print_message(&format!("{name} suddenly disappears!"));
        }
        let m = self.monsters.get_mut(monster);
        if hit.damage >= m.hit_points {
            // See hitmu(mhitu.c).
            m.hit_points = m.hit_points.max(2);
            hit.damage = m.hit_points - 1;
        }
    }

    /// C: uhitm.c:mhitm_ad_drli()
    fn form_drains_life(&mut self, monster: MonsterId, hit: &mut FormAttack) {
        let creature = Creature::Monster(monster);
        if self.rng.below(3) != 0
            || self.resists_level_drain(creature)
            || self.is_defended(creature, AD_DRLI)
            || self.form_attack_negated(monster, true)
        {
            return;
        }
        hit.damage = self.rng.dice(2, 6);
        self.form_target(monster, "becomes weaker!");
        let m = self.monsters.get_mut(monster);
        let level = i32::from(m.level);
        if m.max_hit_points - hit.damage > level {
            m.max_hit_points -= hit.damage;
        } else if m.max_hit_points > level {
            // Limit floor of max hit points reduction to current level + 1;
            // avoid increasing it if already below that.
            m.max_hit_points = level + 1;
        }
        m.hit_points -= hit.damage;
        // Level 0 monsters die if drained.
        if m.is_dead() || level == 0 {
            let dies = if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .nonliving()
            {
                "expires!"
            } else {
                "dies!"
            };
            self.form_target(monster, dies);
            self.hero_kills_monster(monster, XKILL_NOMSG);
        } else {
            m.level -= 1;
        }
        hit.damage = 0; // Damage has already been inflicted.
    }

    /// C: uhitm.c:mhitm_ad_rust()
    /// C: uhitm.c:mhitm_ad_dcay()
    /// C: uhitm.c:mhitm_ad_corr()
    fn form_wastes(&mut self, monster: MonsterId, attack: &Attack, hit: &mut FormAttack) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let damage_type = attack.damage_type;
        let (falls, kind) = match damage_type {
            AD_RUST => (t.completely_rusts(), ErosionType::Rust),
            AD_DCAY => (t.completely_rots(), ErosionType::Rot),
            _ => (false, ErosionType::Corrode),
        };
        if falls {
            let what = if self.monster_life_saver(monster).is_some() {
                "starts to fall to pieces!"
            } else {
                "falls to pieces!"
            };
            self.form_target(monster, what);
            self.hero_kills_monster(monster, XKILL_NOMSG);
            if damage_type == AD_RUST {
                hit.flags |= AttackOutcome::DEFENDER_DIED;
            }
        }
        self.erode_monster_armor(monster, kind);
        hit.damage = 0;
    }

    /// C: uhitm.c:mhitm_ad_drst()
    fn form_poisons(&mut self, monster: MonsterId, attack: &Attack, hit: &mut FormAttack) {
        if self.form_attack_negated(monster, false) || self.rng.below(8) != 0 {
            return;
        }
        let what = match attack.kind {
            AT_WEAP => {
                if self
                    .hero_extras
                    .worn
                    .weapon
                    .is_some_and(|w| self.objects.get(w).poisoned())
                {
                    "weapon"
                } else {
                    "attack"
                }
            }
            AT_TUCH => "contact",
            AT_GAZE => "gaze",
            AT_BITE => "bite",
            _ => "sting",
        };
        self.your(&format!("{what} was poisoned!"));
        if self.resists_poison(Creature::Monster(monster)) {
            let name = self.monster_name(monster);
            self.print_message_the(&format!("poison doesn't seem to affect {name}."));
        } else if self.rng.below(10) == 0 {
            self.your("poison was deadly...");
            hit.damage = self.monsters.get(monster).hit_points;
        } else {
            hit.damage += self.rng.range(10, 6);
        }
    }

    /// Whether `monster`'s greased clothes keep the hero from holding it.
    /// C: uhitm.c:m_slips_free()
    fn monster_slips_free(&mut self, monster: MonsterId, attack: &Attack) -> bool {
        let damage_type = attack.damage_type;
        let object = if damage_type == AD_DRIN {
            // Intelligence drain attacks the head.
            self.monsters.which_armor(&self.objects, monster, W_ARMH)
        } else {
            // Grabbing attacks the body.
            self.monsters
                .which_armor(&self.objects, monster, W_ARMC)
                .or_else(|| self.monsters.which_armor(&self.objects, monster, W_ARM))
                .or_else(|| self.monsters.which_armor(&self.objects, monster, W_ARMU))
        };
        let Some(object) = object else { return false };
        let o = self.objects.get(object);
        let (greased, kind) = (o.greased, o.kind);
        if !(greased || kind == OILSKIN_CLOAK) || (o.cursed && self.rng.below(3) == 0) {
            return false;
        }
        let how = if damage_type == AD_WRAP {
            "slip off of"
        } else {
            "grab, but cannot hold onto"
        };
        let whose = possessive(&self.monster_name(monster));
        let why = if greased { "greased" } else { "slippery" };
        // Avoid "slippery slippery cloak" for undiscovered oilskin cloak.
        let what = if greased || self.catalog.object_types.types[kind.index()].name_known {
            self.object_name(object)
        } else {
            self.armor_simple_name(object)
        };
        self.you(&format!("{how} {whose} {why} {what}!"));
        if greased && self.rng.below(2) == 0 {
            self.print_message_the("grease wears off.");
            self.objects.get_mut(object).greased = false;
        }
        true
    }

    /// C: uhitm.c:mhitm_ad_drin()
    /// C: eat.c:eat_brains()
    fn hero_eats_brain(&mut self, monster: MonsterId, attack: &Attack, hit: &mut FormAttack) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.context.not_on_head || !t.has_head() {
            self.form_target(monster, "doesn't seem harmed.");
            // Skip remaining attacks because they'll be just as harmless.
            self.context.fight_state.skip_brain_eating = true;
            hit.damage = 0;
            if !self.hero.unchanging()
                && t.index == i32::from(PM_GREEN_SLIME.0)
                && self.hero.properties[SLIMED].intrinsic == 0
            {
                self.you("suck in some slime and don't feel very well.");
                self.make_slimed(10, None);
            }
            return;
        }
        if self.monster_slips_free(monster, attack) {
            return;
        }
        if let Some(helmet) = self.monsters.which_armor(&self.objects, monster, W_ARMH)
            && self.rng.below(8) != 0
        {
            let whose = possessive(&self.monster_name_upper(monster));
            let name = self.armor_simple_name(helmet);
            let his = self.monster_his(monster);
            self.print_message(&format!("{whose} {name} blocks your attack to {his} head."));
            return;
        }
        let had_life_saving = self
            .monsters
            .monster_wears_life_saving(&self.objects, monster);
        let extra = self.rng.roll(10);
        if t.noncorporeal() {
            let whose = possessive(&self.monster_name_upper(monster));
            self.print_message(&format!("{whose} brain is unharmed."));
        } else {
            let whose = possessive(&self.monster_name(monster));
            self.you(&format!("eat {whose} brain!"));
            let species = Species(t.index as i16);
            let name = species_name(&t, self.monsters.get(monster).female);
            // Most likely Medusa.
            if t.flesh_petrifies()
                && !self.resists_stoning(Creature::Hero)
                && self.hero.properties[STONED].intrinsic == 0
            {
                self.make_stoned(5, None, Some(Killer::An(name)));
            }
            self.eating_conducts(species);
            if t.mindless() {
                // Cannibalism not possible here.
                self.form_target(monster, "doesn't notice.");
            } else {
                if t.is_rider() {
                    self.print_message("Ingesting that is fatal.");
                    let cause = format!("unwisely ate the brain of {name}");
                    self.hero_dies(Death::Died, Killer::Plain(&cause));
                    // Life-saving needed to reach here.
                    self.exercise(A_WIS, false);
                } else {
                    let nutrition = self.rng.roll(30);
                    self.more_hungry(-nutrition); // Cannot choke.
                    let most = self.hero.attribute_max.values[A_INT];
                    if self.hero.attributes.values[A_INT] < most {
                        // Recover lost intelligence.
                        let more = self.rng.roll(4) as i8;
                        let value = &mut self.hero.attributes.values[A_INT];
                        *value = (*value + more).min(most);
                        self.display.state.update_status = true;
                    }
                    self.exercise(A_WIS, true);
                }
                hit.damage += extra;
                // Targeting another mind flayer or your own underlying species
                // is cannibalism.
                self.maybe_cannibal(species, true);
            }
        }
        // Skip further attacks if amulet of life-saving got used up.
        if had_life_saving
            && self
                .monsters
                .which_armor(&self.objects, monster, W_AMUL)
                .is_none()
        {
            self.context.fight_state.skip_brain_eating = true;
        }
    }

    /// C: uhitm.c:mhitm_ad_wrap()
    fn form_wraps(&mut self, monster: MonsterId, attack: &Attack, hit: &mut FormAttack) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let you = self.creature_type(Creature::Hero);
        // Salamanders and eels coil.
        let coils = you.slithy() && (you.symbol == S_SNAKE || you.symbol == S_NAGA);
        if t.sticks() {
            hit.damage = 0;
            return;
        }
        // UB-042, bug-compatible with C: `tailmiss` is the wrong way round, so
        // the hero can only wrap around a long worm's tail.
        let tail_miss = !self.context.not_on_head;
        if self.hero.stuck_to.is_none() && !tail_miss && self.rng.below(10) == 0 {
            if self.monster_slips_free(monster, attack) {
                hit.damage = 0;
            } else {
                let verb = if coils { "coil" } else { "swing" };
                let name = self.monster_name(monster);
                self.you(&format!("{verb} yourself around {name}!"));
                self.hero.set_stuck_to(&mut self.display, Some(monster));
            }
        } else if self.hero.stuck_to == Some(monster) && !tail_miss {
            // Monsters don't wear amulets of magical breathing.
            let hero = self.hero.position;
            if self.is_pool(hero.x, hero.y) && !t.cant_drown() {
                let name = self.monster_name(monster);
                self.you(&format!("drown {name}..."));
                hit.damage = self.monsters.get(monster).hit_points;
            } else if attack.kind == AT_HUGS {
                self.form_target(monster, "is being crushed.");
            }
        } else {
            hit.damage = 0;
            if self.flags.verbose {
                let name = self.monster_name(monster);
                if coils && !tail_miss {
                    self.you(&format!("brush against {name}."));
                } else {
                    let part = if tail_miss {
                        "tail"
                    } else {
                        self.monsters.monster_body_part(&self.catalog, monster, LEG)
                    };
                    self.you(&format!("brush against {} {part}.", possessive(&name)));
                }
            }
        }
    }

    /// C: uhitm.c:mhitm_ad_slim()
    fn form_slimes(&mut self, monster: MonsterId, hit: &mut FormAttack) {
        if self.form_attack_negated(monster, false) {
            return; // Physical damage only.
        }
        if self.rng.below(4) != 0
            || self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .slimeproof()
        {
            return;
        }
        if !self.monster_cures_slime(monster, true) && !self.monsters.get(monster).is_dead() {
            let name = self.monster_name(monster);
            self.you(&format!("turn {name} into slime."));
            self.change_shape(monster, Some(PM_GREEN_SLIME), false, false);
        }
        // Monster attempted to cure itself and died, or was killed by slime.
        if self.monsters.get(monster).is_dead() {
            hit.flags = AttackOutcome::DEFENDER_DIED;
            hit.done = true;
            return;
        }
        hit.damage = 0;
    }

    /// C: uhitm.c:mhitm_ad_sgld()
    fn hero_steals_gold(&mut self, monster: MonsterId) {
        // [Coins might not be merged into a single stack.]
        if let Some(gold) = self.objects.gold_in(self.monsters.get(monster).inventory) {
            self.extract_object(gold);
            if self.merge_choice(gold).is_some()
                || self.hero_extras.inventory_count(&self.objects, false) < 52
            {
                self.add_to_inventory(gold);
                self.your("purse feels heavier.");
            } else {
                let name = self.monster_name(monster);
                self.you(&format!(
                    "grab {name}'s gold, but find no room in your knapsack."
                ));
                self.drop_free(gold, false);
            }
        }
        self.exercise(A_DEX, true);
    }

    /// The hero, as a nymph or the like, takes something from `monster`, or
    /// everything.
    /// C: uhitm.c:steal_it()
    /// C: uhitm.c:theft_petrifies()
    fn hero_steals_things(&mut self, monster: MonsterId, attack: &Attack) {
        let coins = |g: &Self, o: ObjectId| g.objects.get(o).class == COIN_CLASS;
        let things = |g: &Self| g.objects.object_chain(g.monsters.get(monster).inventory);
        match things(self)[..] {
            [] => return,
            [only] if coins(self, only) => return, // Nothing to take.
            _ => {}
        }
        // Look for worn body armor, and move it to end of inventory.
        let seduces = self.could_seduce(Creature::Hero, Creature::Monster(monster), Some(attack))
            != 0
            && self.monsters.get(monster).can_move;
        let suit = if seduces {
            self.monsters.which_armor(&self.objects, monster, W_ARM)
        } else {
            None
        };
        if let Some(suit) = suit {
            self.monsters
                .move_to_end_of_inventory(&mut self.objects, monster, suit);
        }
        let mut gold = self.objects.gold_in(self.monsters.get(monster).inventory);
        if suit.is_some() {
            // We will be taking everything.
            let name = self.monster_name(monster);
            let (he, his) =
                self.in_call_order(|g| g.monster_he(monster), |g| g.monster_his(monster));
            let gender = self
                .monsters
                .get(monster)
                .gender(&self.catalog.monster_types);
            let nymph = self.creature_type(Creature::Hero).symbol == S_NYMPH;
            if nymph && gender == i32::from(self.hero.own_female) {
                let he = capitalized(he.to_string());
                let most = if gold.is_some() { "most of " } else { "" };
                self.you(&format!(
                    "charm {name}.  {he} gladly hands over {most}{his} possessions."
                ));
            } else {
                self.you(&format!(
                    "seduce {name} and {he} starts to take off {his} clothes."
                ));
            }
        }
        // Keep gold from being stolen, so that stealing items isn't a superset
        // of stealing gold.
        if let Some(gold) = gold {
            self.extract_object(gold);
        }
        while let Some(&object) = things(self).first() {
            if let Some(gold) = gold.take() {
                self.monster_pick_up(monster, gold);
            }
            if !self.hero.is_polymorphed() {
                break; // No longer have ability to steal.
            }
            let worn = self.objects.get(object).worn_mask;
            if self.objects.get(object).artifact != 0 && !self.hero.blind() {
                self.find_artifact(object);
            }
            self.extract_from_monster_inventory(monster, object, true);
            // Special message for final item.
            if suit == Some(object) {
                let his = self.monster_his(monster);
                self.form_target(monster, &format!("finishes taking off {his} suit."));
            }
            // Give the object to the character.
            let name = self.full_object_name(object);
            let dropped = format!("You snatched but dropped {name}.");
            let held = self.hold_another_object(object, Some(&dropped), Some("You steal: "));
            // Might have dropped it, and it might have broken or left level.
            let Some(object) = held.filter(|&o| self.objects.carried(o)) else {
                continue;
            };
            if self.hero_extras.worn.gloves.is_none()
                && self.objects.is_petrifying_corpse(&self.catalog, object)
                && !self.resists_stoning(Creature::Hero)
            {
                // Stealing this corpse is fatal...
                let name = self.objects.object_monster_name(&self.catalog, object);
                self.petrify_hero(&format!("a stolen {name} corpse"));
                break;
            }
            // More take-away handling, after theft message.
            if worn.contains(W_WEP) {
                self.monster_may_unwield(monster, false);
            } else if worn.contains(W_ARMG) {
                self.monster_self_touch(monster, None, true);
                if self.monsters.get(monster).is_dead() {
                    break; // It's now a statue.
                }
            }
            if suit.is_none() {
                break; // Only taking one item.
            }
            gold = self.objects.gold_in(self.monsters.get(monster).inventory);
            if let Some(gold) = gold {
                self.extract_object(gold);
            }
        }
        if let Some(gold) = gold {
            self.monster_pick_up(monster, gold);
        }
    }

    /// The hero engulfs `monster`, and lets it out after one round, or digests
    /// it.
    /// C: uhitm.c:gulpum()
    fn hero_engulfs_monster(&mut self, monster: MonsterId, attack: &Attack) -> AttackOutcome {
        let creature = Creature::Monster(monster);
        let damage = self
            .rng
            .dice(attack.dice_count.into(), attack.dice_sides.into());
        let you = self.creature_type(Creature::Hero);
        let (digests, enfolds) = (you.digests(), you.enfolds());
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let expel = if digests {
            "regurgitate"
        } else if enfolds {
            "release"
        } else {
            "expel"
        };
        // We arbitrarily kill the monster immediately for digesting and we
        // regurgitate them after exactly 1 round of attack otherwise.
        if !self.can_engulf(Creature::Hero, creature)
            || (digests && self.hero.nutrition >= 1500)
            || self.hero.swallowed
        {
            return AttackOutcome::MISSED;
        }
        if !you.flaming() {
            for object in self
                .objects
                .object_chain(self.monsters.get(monster).inventory)
            {
                self.snuff_lit(object);
            }
        }
        // Force vampire in bat, cloud, or wolf form to revert back to vampire
        // form now instead of dealing with that when it dies.
        let m = self.monsters.get(monster);
        if m.is_vampire_shapeshifter() {
            let vampire = m.shapeshifter_species;
            if self.change_shape(monster, Some(vampire), false, false) {
                let verb = if digests {
                    "swallow"
                } else if enfolds {
                    "enclose"
                } else {
                    "engulf"
                };
                self.you(&format!("{verb} it, then {expel} it."));
                if self.can_spot_monster(monster) {
                    let suppress = crate::monster::names::SUPPRESS_NAME
                        | crate::monster::names::SUPPRESS_IT
                        | crate::monster::names::SUPPRESS_INVISIBLE;
                    let name = self.monster_name_with(monster, Article::A, None, suppress, false);
                    self.print_message(&format!("It turns into {name}."));
                } else {
                    let m = self.monsters.get(monster);
                    let (x, y) = (m.position.x, m.position.y);
                    self.map_invisible(x, y);
                }
                return AttackOutcome::HIT;
            }
        }
        let eats = attack.damage_type == AD_DGST;
        let slow = self.hero.has_property(SLOW_DIGESTION);
        let petrifying = (t.touch_petrifies() || (eats && t.index == i32::from(PM_MEDUSA.0)))
            && !self.resists_stoning(Creature::Hero);
        // Engulfing a cockatrice or digesting a Rider or Medusa.
        let fatal = petrifying || (eats && t.is_rider());
        let species = Species(t.index as i16);
        if eats && (!slow || fatal) {
            self.eating_conducts(species);
        }
        let name = self.monster_name(monster);
        if fatal && !t.is_rider() {
            let kind = species_name(&t, self.monsters.get(monster).female);
            let kind = if t.type_is_proper_name() {
                kind.to_owned()
            } else {
                an(kind)
            };
            let (verb, gerund, whole) = if digests {
                ("englut", "swallowing", " whole")
            } else if enfolds {
                ("engulf", "enclosing", "")
            } else {
                ("engulf", "engulfing", "")
            };
            self.you(&format!("{verb} {name}."));
            self.petrify_hero(&format!("{gerund} {kind}{whole}"));
            return AttackOutcome::MISSED;
        }
        self.show_hero_engulfing(monster);
        let damage = match attack.damage_type {
            AD_DGST => {
                if t.is_rider() {
                    self.print_message("Unfortunately, digesting any of it is fatal.");
                    self.end_hero_engulfing();
                    let kind = species_name(&t, self.monsters.get(monster).female);
                    let cause = format!("unwisely tried to eat {kind}");
                    self.hero_dies(Death::Died, Killer::Plain(&cause));
                    return AttackOutcome::MISSED; // Lifesaved.
                }
                if !slow {
                    self.hero_digests_monster(monster);
                    return AttackOutcome::DEFENDER_DIED;
                }
                0
            }
            damage_type => self.engulfing_hurts(monster, attack, damage_type, damage),
        };
        self.end_hero_engulfing();
        self.monsters.get_mut(monster).hit_points -= damage;
        if self.monsters.get(monster).is_dead() {
            self.hero_killed(monster);
            if self.monsters.get(monster).is_dead() {
                return AttackOutcome::DEFENDER_DIED;
            }
        }
        let name = self.monster_name(monster);
        self.you(&format!("{expel} {name}!"));
        if (slow || you.is_animal()) && digests {
            let whose = possessive(&name);
            self.print_message(&format!("Obviously, you didn't like {whose} taste."));
        }
        AttackOutcome::MISSED
    }

    /// What `monster` suffers inside the hero: the damage left.
    /// C: uhitm.c:gulpum()
    fn engulfing_hurts(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        damage_type: DamageType,
        damage: i32,
    ) -> i32 {
        let creature = Creature::Monster(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let you = self.creature_type(Creature::Hero);
        match damage_type {
            AD_PHYS if self.hero.current_species == PM_FOG_CLOUD => {
                self.form_target(monster, "is laden with your moisture.");
                if (t.breathless() || t.amphibious()) && !t.flaming() {
                    self.form_target(monster, "seems unharmed.");
                    return 0;
                }
                damage
            }
            AD_PHYS => {
                let how = if you.enfolds() {
                    "is being squashed!"
                } else {
                    "is pummeled with your debris!"
                };
                self.form_target(monster, how);
                damage
            }
            AD_ACID => {
                self.form_target(monster, "is covered with your goo!");
                if self.resists_acid(creature) {
                    let name = self.monster_name(monster);
                    self.print_message(&format!("It seems harmless to {name}."));
                    return 0;
                }
                damage
            }
            AD_BLND => {
                if self.can_blind(Some(Creature::Hero), creature, attack.kind, None) {
                    if self.monsters.get(monster).can_see {
                        self.form_target(monster, "can't see in there!");
                    }
                    let m = self.monsters.get_mut(monster);
                    m.can_see = false;
                    m.blinded_timeout = (damage + i32::from(m.blinded_timeout)).min(127) as _;
                }
                0
            }
            AD_ELEC | AD_COLD | AD_FIRE => {
                if self.rng.below(2) == 0 {
                    return 0;
                }
                let (resists, unhurt, hurt) = match damage_type {
                    AD_ELEC => {
                        let name = self.monster_name(monster);
                        self.print_message_the(&format!(
                            "air around {name} crackles with electricity."
                        ));
                        (self.resists_shock(creature), "seems unhurt.", "")
                    }
                    AD_COLD => (
                        self.resists_cold(creature),
                        "seems mildly chilly.",
                        "is freezing to death!",
                    ),
                    _ => (
                        self.resists_fire(creature),
                        "seems mildly hot.",
                        "is burning to a crisp!",
                    ),
                };
                let what = if resists { unhurt } else { hurt };
                if !what.is_empty() {
                    self.form_target(monster, what);
                }
                let damage = if resists { 0 } else { damage };
                self.golem_absorbs(monster, damage_type, damage);
                damage
            }
            AD_DREN => {
                if self.rng.below(4) == 0 {
                    self.drain_monster_energy(monster, true);
                }
                0
            }
            _ => damage,
        }
    }

    /// The hero digests swallowed `monster`.
    /// C: uhitm.c:gulpum()
    fn hero_digests_monster(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let species = Species(t.index as i16);
        // Use up amulet of life saving.
        if let Some(amulet) = self.monster_life_saver(monster) {
            self.monster_uses_up(monster, amulet);
        }
        self.update_hunger_state(false);
        self.context.death_state.swallower = Some(Creature::Hero);
        self.hero_kills_monster(monster, XKILL_GIVEMSG | XKILL_NOCORPSE);
        if !self.monsters.get(monster).is_dead() {
            // Monster lifesaved.
            let stomach = self.hero.body_part(&self.catalog, STOMACH);
            self.you(&format!(
                "hurriedly regurgitate the sizzling in your {stomach}."
            ));
        } else {
            let mut turns = 1 + (t.corpse_weight as i32 >> 8);
            let no_corpse = self.catalog.monster_vitals[species.index()]
                .flags
                .intersects(STATUS_NO_CORPSE);
            if self.leaves_corpse(monster, Some(Creature::Hero), true) && !no_corpse {
                // Nutrition only if there can be a corpse.
                self.hero.nutrition += (t.corpse_nutrition as i32 + 1) / 2;
            } else {
                turns = 0;
            }
            let name = self.monster_name(monster);
            let mut finished = format!("You totally digest {name}.");
            if turns != 0 {
                self.you(&format!("digest {name}."));
                if self.hero.has_property(SLOW_DIGESTION) {
                    turns *= 2;
                }
                self.set_multi_turn(-turns);
                self.context.loop_state.multi_reason = Some("digesting something".to_owned());
                // Possible intrinsic once totally digested.
                self.context.loop_state.after_move = Some(AfterMove::FinishDigestion(species));
            } else {
                self.print_message(&finished);
            }
            if species == PM_GREEN_SLIME {
                let kind = species_name(&t, self.monsters.get(monster).female);
                let the = self.catalog.the_upper(&mut self.program, kind);
                finished = format!("{the} isn't sitting well with you.");
                if !self.hero.unchanging() {
                    self.make_slimed(5, None);
                }
            } else {
                self.exercise(A_CON, true);
            }
            if turns != 0 {
                self.context.loop_state.can_move_message = Some(finished);
            }
        }
        self.context.death_state.swallower = None;
        self.end_hero_engulfing();
    }

    /// C: uhitm.c:start_engulf()
    fn show_hero_engulfing(&mut self, monster: MonsterId) {
        let you = self.creature_type(Creature::Hero);
        let visible = !self.hero.is_unseen_by_self();
        if visible {
            let hero = self.hero.position;
            self.map_location(hero.x, hero.y, true);
            let glyph = self.hero.as_monster_glyph(&mut self.rng);
            self.temporary_glyph_at(DISP_ALWAYS, glyph as i16);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.temporary_glyph_at(x, y);
        }
        let name = self.monster_name(monster);
        let (verb, whole) = if you.digests() {
            ("swallow", " whole")
        } else if you.enfolds() {
            ("enclose", "")
        } else {
            ("engulf", "")
        };
        self.you(&format!("{verb} {name}{whole}!"));
        self.window.delay_output();
        self.window.delay_output();
    }

    /// C: uhitm.c:end_engulf()
    fn end_hero_engulfing(&mut self) {
        if !self.hero.is_unseen_by_self() {
            self.temporary_glyph_at(DISP_END, 0);
            let hero = self.hero.position;
            self.update_location(hero.x, hero.y);
        }
    }
}

impl MonsterStore {
    fn monster_wears_life_saving(&self, objects: &ObjectStore, monster: MonsterId) -> bool {
        self.which_armor(objects, monster, W_AMUL)
            .is_some_and(|a| objects.get(a).kind == AMULET_OF_LIFE_SAVING)
    }

    /// Moves `object` behind everything else that `monster` carries.
    fn move_to_end_of_inventory(
        &mut self,
        objects: &mut ObjectStore,
        monster: MonsterId,
        object: ObjectId,
    ) {
        let chain = objects.object_chain(self.get(monster).inventory);
        let mut order: Vec<_> = chain.into_iter().filter(|&o| o != object).collect();
        order.push(object);
        self.get_mut(monster).inventory = order.first().copied();
        for (i, &o) in order.iter().enumerate() {
            objects.get_mut(o).next = order.get(i + 1).copied();
        }
    }
}

impl Hero {
    /// Whether the hero is invisible and can't see that.
    /// C macro: youprop.h:Invisible
    fn is_unseen_by_self(&self) -> bool {
        self.hero_invisible() && !self.see_invisible()
    }
}

/// How the hero's attacks of this turn have gone.
struct FormTurn {
    many_claws: bool,
    many_weapons: bool,
    /// This claw attack uses the other hand.
    odd_claw: bool,
    /// The next weapon attack is with the alternate weapon.
    /// C: altwep
    other_weapon: bool,
    weapon_used: bool,
    /// No attack has been made yet.
    /// C: attknum
    first: bool,
    /// What a passive response might affect.
    weapon: Option<ObjectId>,
}

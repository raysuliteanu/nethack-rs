// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mhitm.c, uhitm.c, mhitu.c, muse.c and
// mondata.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (C) 1990 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! Monsters fighting monsters (`mhitm.c`), and what any monster's attack is
//! (`getmattk()`).
//!
//! C: mhitm.c

use crate::combat::attack_effects::AttackResult;
use crate::dungeon::level::Terrain;
use crate::dungeon::trap::is_pit;
use crate::game::Catalog;
use crate::game::{Game, MonsterId, ObjectId};
use crate::game_loop::NORMAL_SPEED;
use crate::interface::message::PLNMSG_HIDE_UNDER;
use crate::monster::MonsterStore;
use crate::monster::creation::{APPEARANCE_MONSTER, APPEARANCE_NOTHING};
use crate::monster::monster_type::NATTK;
use crate::monster::movement::{NEED_HTH_WEAPON, NEED_WEAPON, NO_TRAP_FLAGS, TrapResult};
use crate::monster::names::{Article, SUPPRESS_INVISIBLE, SUPPRESS_IT, SUPPRESS_NAME};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::{EF_GREASE, EF_VERBOSE, ErosionType};
use crate::object::names::grammar::plural;
use crate::object::names::grammar::possessive;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::chebyshev_distance;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::Attack;
use nethack_data::tables::AttackKind;
use nethack_data::tables::DamageType;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

bitflags::bitflags! {
    /// What came of an attack, as bits. A miss is no bit at all. Results
    /// order as C's `int`s do, for its tests of `> M_ATTK_MISS`.
    /// C: M_ATTK_*
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd)]
    pub(crate) struct AttackOutcome: i32 {
        /// C: M_ATTK_HIT
        const HIT = 0x1;
        /// C: M_ATTK_DEF_DIED
        const DEFENDER_DIED = 0x2;
        /// C: M_ATTK_AGR_DIED
        const AGGRESSOR_DIED = 0x4;
        /// The aggressor is done with its turn.
        /// C: M_ATTK_AGR_DONE
        const AGGRESSOR_DONE = 0x8;
        const _ = !0;
    }
}

impl AttackOutcome {
    /// The aggressor missed.
    /// C: M_ATTK_MISS
    pub(crate) const MISSED: Self = Self::empty();
}

/// What C keeps in globals while monsters fight.
#[derive(Clone, Debug, Default)]
pub(crate) struct FightState {
    /// The hero sees the fight between two monsters.
    /// C: gv.vis
    pub(crate) visible: bool,
    /// No more tentacle attacks this time: there is no brain to eat.
    /// C: gs.skipdrin
    pub(crate) skip_brain_eating: bool,
    /// The last fight the hero heard was far away.
    /// C: gf.far_noise
    pub(crate) far_noise: bool,
    /// When the hero last heard a fight.
    /// C: gn.noisetime
    pub(crate) noise_time: i64,
    /// The last blow at the hero that was told of: the monster's id and
    /// species, and which of its attacks if it was an unmodified one, with its
    /// type.
    /// C: gh.hitmsg_mid, gh.hitmsg_prev
    pub(crate) last_hit: Option<(u32, Species, Option<usize>, AttackKind)>,
    /// The next swing of Cleaver goes clockwise.
    /// C: uhitm.c:hitum_cleave(), clockwise
    pub(crate) cleaves_clockwise: bool,
    /// The last die roll of the attacks that a monster is making on the hero.
    /// C: mhitu.c:mattacku(), j
    pub(crate) attack_roll: i32,
    /// The die roll of a weapon attack on the hero.
    /// C: gm.mhitu_dieroll
    pub(crate) die_roll: i32,
    /// Which of its type's attacks the monster is making on the hero.
    pub(crate) attack_index: Option<usize>,
    /// Stormbringer attacks a peaceful monster without asking.
    /// C: go.override_confirmation
    pub(crate) bloodthirsty: bool,
    /// Which of two blows the hero makes: 0 for a single one.
    /// C: gt.twohits
    pub(crate) hand: u8,
    /// The missiles in flight.
    /// C: gm.m_shot
    pub(crate) volley: crate::combat::monster_missiles::Volley,
    /// The monster shooting at another, and the one it aims at.
    /// C: gm.marcher, gm.mtarget
    pub(crate) archer: Option<MonsterId>,
    pub(crate) missile_target: Option<MonsterId>,
    /// The hero was told that a missile missed.
    /// C: gm.mesg_given
    pub(crate) missile_reported: bool,
    /// When the hero was last told of a weapon returning to a monster.
    /// C: do_not_annoy
    pub(crate) return_reported: i64,
    /// What a monster attacks the hero with.
    /// C: mon_currwep
    pub(crate) weapon: Option<ObjectId>,
    /// The hero saw the monster whose wand does something.
    /// C: gz.zap_oseen
    pub(crate) zap_seen: bool,
    /// A monster is using an item, so that the hero is not to blame.
    /// C: gm.m_using
    pub(crate) monster_uses_item: bool,
}

/// An attack a monster makes, perhaps changed from its type's.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChosenAttack {
    pub(crate) attack: Attack,
    /// Its place in the type's attacks, if it was not changed. C compares
    /// pointers.
    pub(crate) table_index: Option<usize>,
}

/// The attacks of incubi and succubi if sysconf's SEDUCE is off.
/// C: c_sa_no[]
const ATTACKS_INSTEAD_OF_SEDUCTION: [Attack; NATTK] = {
    const fn attack(
        kind: AttackKind,
        damage_type: DamageType,
        dice_count: u8,
        dice_sides: u8,
    ) -> Attack {
        Attack {
            kind,
            damage_type,
            dice_count,
            dice_sides,
        }
    }
    let none = attack(AT_NONE, AD_PHYS, 0, 0);
    [
        attack(AT_CLAW, AD_PHYS, 1, 3),
        attack(AT_CLAW, AD_PHYS, 1, 3),
        attack(AT_BITE, AD_DRLI, 2, 6),
        none,
        none,
        none,
    ]
};

impl Game {
    /// A fight the hero does not see is heard.
    /// C: mhitm.c:noises()
    fn hear_fight(&mut self, aggressor: MonsterId, attack: &Attack) {
        let far = self
            .monsters
            .monster_distance_to_hero(&self.hero, aggressor)
            > 15;
        if !self.hero.deaf()
            && (far != self.context.fight_state.far_noise
                || self.clock.moves - self.context.fight_state.noise_time > 10)
        {
            self.context.fight_state.far_noise = far;
            self.context.fight_state.noise_time = self.clock.moves;
            let what = if attack.kind == AT_EXPL {
                "an explosion"
            } else {
                "some noises"
            };
            let place = if far { " in the distance" } else { "" };
            self.you_hear(&format!("{what}{place}."));
        }
    }

    /// Two monsters about to fight come out of hiding, and the hero notices
    /// them.
    /// C: mhitm.c:pre_mm_attack()
    fn reveal_fighters(&mut self, aggressor: MonsterId, defender: MonsterId) {
        let visible = self.context.fight_state.visible;
        let mut show = false;
        // Unhiding or unmimicking happens even if hero can't see it because
        // the formerly concealed monster is now in action.
        for monster in [defender, aggressor] {
            let m = self.monsters.get_mut(monster);
            if m.appearance_kind() != APPEARANCE_NOTHING {
                self.reveal_mimic(monster);
                show |= visible;
            } else if m.undetected {
                m.undetected = false;
                show |= visible;
            }
        }
        if !visible {
            return;
        }
        for monster in [aggressor, defender] {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if !self.can_spot_monster(monster) {
                self.map_invisible(x, y);
            } else if show {
                self.update_location(x, y);
            }
        }
    }

    /// Monster `aggressor` misses `defender`.
    /// C: mhitm.c:missmm()
    fn monster_misses_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
    ) {
        self.reveal_fighters(aggressor, defender);
        if !self.context.fight_state.visible {
            self.hear_fight(aggressor, attack);
            return;
        }
        let seduces = !self.monsters.get(aggressor).cancelled
            && self.could_seduce(
                Creature::Monster(aggressor),
                Creature::Monster(defender),
                Some(attack),
            ) != 0;
        let how = if seduces {
            "pretends to be friendly to"
        } else {
            "misses"
        };
        let (name, other) = self.in_call_order(
            |g| g.monster_name_upper(aggressor),
            |g| g.monster_name_or_itself(defender, aggressor),
        );
        self.print_message(&format!("{name} {how} {other}."));
    }

    /// In a fit of conflict, monster `monster` attacks another next to it;
    /// true if it did something.
    /// C: mhitm.c:fightm()
    pub(crate) fn fight_any_monster(&mut self, monster: MonsterId) -> bool {
        // Perhaps the monster will resist Conflict.
        if self.resists_conflict(monster) {
            return false;
        }
        if self.hero.stuck_to == Some(monster) && self.is_stuck_to_hero(monster) {
            return false;
        }
        let has_swallowed = self.hero.is_engulfed_by(monster);
        let mut next = self.level.monsters;
        while let Some(other) = next {
            next = self.monsters.get(other).next;
            // Be careful to ignore monsters that are already dead, since we
            // might be calling this before we've cleaned them up.
            if next == Some(monster) {
                next = self.monsters.get(monster).next;
            }
            let o = self.monsters.get(other);
            let (x, y) = (o.position.x, o.position.y);
            if other == monster
                || o.is_dead()
                || !self.monsters.is_near_monster(monster, Coord { x, y })
            {
                continue;
            }
            if !self.hero.swallowed && self.hero.stuck_to == Some(monster) {
                if self.rng.below(4) != 0 {
                    break;
                }
                self.hero.set_stuck_to(&mut self.display, None);
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} releases you!"));
            }
            // Mtmp can be killed.
            self.context.projectile_position = Coord { x, y };
            self.context.not_on_head = false;
            let result = self.monster_attacks_monster(monster, other);
            if result.contains(AttackOutcome::AGGRESSOR_DIED) {
                return true; // Mtmp died.
            }
            // If mtmp has the hero swallowed, lie and say there was no attack
            // (this allows mtmp to digest the hero).
            if has_swallowed {
                return false;
            }
            // Allow attacked monsters a chance to hit back. Primarily to allow
            // monsters that resist conflict to respond.
            if result & (AttackOutcome::HIT | AttackOutcome::DEFENDER_DIED) == AttackOutcome::HIT
                && self.rng.below(4) != 0
                && i32::from(self.monsters.get(other).movement) > self.rng.below(NORMAL_SPEED)
            {
                let o = self.monsters.get_mut(other);
                o.movement = if i32::from(o.movement) > NORMAL_SPEED {
                    o.movement - NORMAL_SPEED as i16
                } else {
                    0
                };
                let m = self.monsters.get(monster);
                self.context.projectile_position = m.position;
                self.context.not_on_head = false;
                self.monster_attacks_monster(other, monster); // Return attack.
            }
            return result.contains(AttackOutcome::HIT);
        }
        false
    }

    /// Monster `aggressor` moves `defender` out of its way and takes its
    /// place; what came of it.
    /// C: mhitm.c:mdisplacem()
    pub(crate) fn displace_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        quietly: bool,
    ) -> AttackOutcome {
        if aggressor == defender {
            return AttackOutcome::MISSED;
        }
        let (a, d) = (self.monsters.get(aggressor), self.monsters.get(defender));
        let (from_x, from_y, to_x, to_y) = (a.position.x, a.position.y, d.position.x, d.position.y);
        let a_type = self.monsters.monster_type_of(&self.catalog, aggressor);
        if self.level.monster_at_position(from_x, from_y) != Some(aggressor)
            || self.level.monster_at_position(to_x, to_y) != Some(defender)
        {
            return AttackOutcome::MISSED;
        }
        // The 1 in 7 failure below matches the chance in do_attack() for pet
        // displacement.
        if self.rng.below(7) == 0 {
            return AttackOutcome::MISSED;
        }
        // Grid bugs cannot displace at an angle.
        if a_type.index == i32::from(PM_GRID_BUG.0) && from_x != to_x && from_y != to_y {
            return AttackOutcome::MISSED;
        }
        // Undetected monster becomes un-hidden if it is displaced.
        let d = self.monsters.get_mut(defender);
        d.undetected = false;
        if !matches!(d.appearance_kind(), APPEARANCE_NOTHING | APPEARANCE_MONSTER) {
            self.reveal_mimic(defender);
        }
        // Wake up the displaced defender.
        let d = self.monsters.get_mut(defender);
        d.sleeping = false;
        d.strategy &= !STRAT_WAITMASK;
        self.finish_monster_meal(defender);

        // Set up the visibility of action.
        self.context.fight_state.visible =
            self.can_spot_monster(aggressor) && self.can_spot_monster(defender);
        let visible = self.context.fight_state.visible;
        let way = |g: &mut Game| {
            if a_type.is_rider() {
                "the".to_owned()
            } else {
                g.monster_his(aggressor).to_owned()
            }
        };
        // Didn't have to check for this in attack code, since touching is how
        // displacement works.
        if self
            .monsters
            .monster_type_of(&self.catalog, defender)
            .touch_petrifies()
            && !self.resists_stoning(Creature::Monster(aggressor))
            && self
                .monsters
                .which_armor(&self.objects, aggressor, W_ARMG)
                .is_none()
        {
            if self.monsters.golem_when_stoned(&self.catalog, aggressor) {
                self.golem_turns_to_stone(aggressor);
                return AttackOutcome::HIT; // No damage during the polymorph.
            }
            if !quietly && self.can_spot_monster(aggressor) {
                if visible {
                    let (name, other) = self.in_call_order(
                        |g| g.monster_name_upper(aggressor),
                        |g| g.monster_name(defender),
                    );
                    let the = way(self);
                    self.print_message(&format!("{name} tries to move {other} out of {the} way."));
                }
                let name = self.monster_name_upper(aggressor);
                self.print_monster_message(Some(aggressor), &format!("{name} turns to stone!"));
            }
            return self.aggressor_petrified(aggressor, visible);
        }
        self.level.take_monster_off_map(from_x, from_y); // Pick up from orig position.
        if self.monsters.get(defender).worm_number != 0 {
            self.remove_worm(defender);
        } else {
            self.level.take_monster_off_map(to_x, to_y);
        }
        self.monsters
            .place_monster(&mut self.level, aggressor, to_x, to_y); // Put down at target spot.
        self.monsters
            .place_monster(&mut self.level, defender, from_x, from_y);
        if self.monsters.get(defender).worm_number != 0 {
            self.place_worm_tail_randomly(
                defender,
                Coord {
                    x: from_x,
                    y: from_y,
                },
            );
        }
        self.level.update_monster_regions(&self.monsters, aggressor);
        self.level.update_monster_regions(&self.monsters, defender);
        if visible && !quietly {
            let (name, other) = self.in_call_order(
                |g| g.monster_name_upper(aggressor),
                |g| g.monster_name(defender),
            );
            let the = way(self);
            self.print_message(&format!("{name} moves {other} out of {the} way!"));
        }
        self.update_location(from_x, from_y); // See it.
        self.update_location(to_x, to_y); // All happen.
        self.flush_screen(false); // Make sure it shows up.
        AttackOutcome::HIT
    }

    /// Monster `aggressor` has touched what petrifies.
    /// C: mhitm.c:mdamagem()
    fn aggressor_petrified(&mut self, aggressor: MonsterId, visible: bool) -> AttackOutcome {
        self.monster_turns_to_stone(aggressor);
        let m = self.monsters.get(aggressor);
        if !m.is_dead() {
            return AttackOutcome::HIT; // Lifesaved.
        }
        if m.tameness != 0 && !visible {
            self.have_feeling("peculiarly sad");
        }
        AttackOutcome::AGGRESSOR_DIED
    }

    /// The hero feels what became of a pet out of sight.
    /// C: brief_feeling[]
    pub(super) fn have_feeling(&mut self, feeling: &str) {
        self.you(&format!(
            "have a {feeling} feeling for a moment, then it passes."
        ));
    }

    /// Attack number `index` of `aggressor` on `defender`, as it is in this
    /// case; `previous` is what came of the one before.
    /// C: mhitu.c:getmattk()
    pub(super) fn choose_attack(
        &self,
        aggressor: Creature,
        defender: Creature,
        index: usize,
        previous: AttackOutcome,
    ) -> ChosenAttack {
        let t = self.creature_type(aggressor);
        let mut a = t.attacks[index];
        let mut substituted = false;
        if !self.options.system.seduce {
            // All attacks of an incubus change, but of others only that one.
            if t.attacks[0].damage_type == AD_SSEX {
                a = ATTACKS_INSTEAD_OF_SEDUCTION[index];
                substituted = true;
            } else if a.damage_type == AD_SSEX {
                a.damage_type = AD_DRLI;
                substituted = true;
            }
        }
        let kind = a.kind;
        let damage_type = a.damage_type;
        let defends_hero = defender.is_hero();
        let a_monster = aggressor.monster().map(|m| self.monsters.get(m));
        let special_used = a_monster.is_some_and(|m| m.special_attack_timeout != 0);
        let mut changed = true;
        let cold_resistant = self.resists_cold(defender);
        // Prevent a monster with two consecutive disease or hunger attacks
        // from hitting with both of them on the same turn; if the first has
        // already hit, switch to a stun attack for the second.
        if index > 0
            && previous > AttackOutcome::MISSED
            && matches!(damage_type, AD_DISE | AD_PEST | AD_FAMN)
            && a.damage_type == t.attacks[index - 1].damage_type
        {
            a.damage_type = AD_STUN;
        } else if damage_type == AD_DREN && defends_hero {
            // Make drain-energy damage be somewhat in proportion to energy.
            let level = self.hero.experience_level.max(6);
            let (energy, maximum) = (self.hero.energy, self.hero.max_energy);
            if energy <= 5 * level && a.dice_count > 1 {
                a.dice_count -= 1; // Low energy: 2d6 -> 1d6.
                if maximum <= 2 * level && a.dice_sides > 3 {
                    a.dice_sides -= 3; // Very low energy: 1d6 -> 1d3.
                }
            } else if energy > 12 * level {
                a.dice_count += 1; // High energy: 2d6 -> 3d6.
                if maximum > 20 * level {
                    a.dice_sides += 3; // Very high energy: 3d6 -> 3d9.
                }
            }
        } else if special_used
            && (matches!(kind, AT_ENGL | AT_HUGS) || matches!(damage_type, AD_STCK | AD_POLY))
        {
            // Holders/engulfers who release the hero have mspec_used set to
            // rnd(2) and can't re-hold/re-engulf until it has been decremented
            // to 0. Likewise, polymorphers can't re-poly.
            let wimpy = a.dice_sides == 0; // Lichen, violet fungus.
            if matches!(damage_type, AD_ACID | AD_ELEC | AD_COLD | AD_FIRE) {
                a.kind = AT_TUCH;
            } else {
                // Neither touch nor claw attacks.
                a.kind = AT_CLAW;
                a.damage_type = AD_PHYS;
            }
            a.dice_count = 1; // Relatively weak: 1d6.
            a.dice_sides = 6;
            if wimpy && a.kind == AT_CLAW {
                a.kind = AT_TUCH;
                a.dice_count = 0;
                a.dice_sides = 0;
            }
        } else if index == 0
            && let Some(m) = a_monster
            && kind == AT_WEAP
            && damage_type != AD_PHYS
            && !(t.attacks[1].kind == AT_WEAP && t.attacks[1].damage_type == AD_PHYS)
            && (m.cancelled
                || m.weapon
                    .is_some_and(|w| self.objects.overrides_weapon_attack(&self.catalog, w)))
        {
            // Cancelled monsters, and those that wield something with an
            // effect of its own, use the weapon's.
            a.damage_type = AD_PHYS;
        } else if index == 0
            && kind == AT_TUCH
            && damage_type == AD_COLD
            && cold_resistant
            && self.creature_type(defender).index != i32::from(PM_SHADE.0)
        {
            // Barrow wight, Nazgul, erinys: cold touch does half physical.
            a.damage_type = AD_PHYS;
            a.dice_count = a.dice_count.div_ceil(2);
            if a.dice_sides == 10 {
                a.dice_sides = 6;
            }
        } else {
            changed = false;
        }
        // Elementals on their home plane do double damage.
        if !changed && self.hero.is_home_elemental(&self.topology, &t) {
            a.dice_count = a.dice_count.wrapping_mul(2);
            changed = true;
        }
        ChosenAttack {
            attack: a,
            table_index: (!changed && !substituted).then_some(index),
        }
    }

    /// Whether `creature` is in a pit, and cannot kick.
    /// C: mhitu.c:mtrapped_in_pit()
    pub(super) fn is_trapped_in_pit(&self, creature: Creature) -> bool {
        let trapped = match creature {
            Creature::Hero => {
                self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT
            }
            Creature::Monster(m) => self.monsters.get(m).trapped,
        };
        let (x, y) = self.monsters.creature_position(&self.hero, creature);
        trapped
            && self
                .level
                .trap_at(Coord { x, y })
                .is_some_and(|t| is_pit(i32::from(self.level.traps[t].kind)))
    }

    /// Monster `aggressor` makes all its attacks on `defender`; what came of
    /// them.
    /// C: mhitm.c:mattackm()
    pub(crate) fn monster_attacks_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
    ) -> AttackOutcome {
        let (a, d) = (self.monsters.get(aggressor), self.monsters.get(defender));
        if a.is_helpless() {
            return AttackOutcome::MISSED; // Mike@genat.
        }
        let a_type = self.monsters.monster_type_of(&self.catalog, aggressor);
        let d_type = self.monsters.monster_type_of(&self.catalog, defender);
        // Grid bugs cannot attack at an angle.
        if a_type.index == i32::from(PM_GRID_BUG.0)
            && a.position.x != d.position.x
            && a.position.y != d.position.y
        {
            return AttackOutcome::MISSED;
        }
        // Calculate the armor class differential.
        let mut to_hit = self.monster_armor_class(defender) + i32::from(a.level);
        let d = self.monsters.get_mut(defender);
        if d.confused || d.is_helpless() {
            to_hit += 4;
            d.sleeping = false;
        }
        // Undetect monsters become un-hidden if they are attacked.
        if d.undetected {
            d.undetected = false;
            let (x, y) = (d.position.x, d.position.y);
            self.update_location(x, y);
            if self.can_see_monster(defender) && !self.senses_monster(defender) {
                self.notice_hidden_monster(defender);
            }
        }
        // Elves hate orcs.
        if a_type.is_elf() && d_type.is_orc() {
            to_hit += 1;
        }
        // Set up the visibility of action.
        self.context.fight_state.visible = [aggressor, defender].into_iter().any(|m| {
            let monster = self.monsters.get(m);
            self.display
                .vision
                .can_see_location(monster.position.x, monster.position.y)
                && self.can_spot_monster(m)
        });
        // Set flag indicating monster has moved this turn. Necessary since a
        // monster might get an attack out of sequence (i.e. before its move)
        // in some cases, in which case this still counts as its move for the
        // round and it shouldn't move again.
        let moves = self.clock.moves;
        self.monsters.get_mut(aggressor).last_move = moves;
        self.context.fight_state.skip_brain_eating = false;

        // Now perform all attacks for the monster.
        let mut results = [AttackOutcome::MISSED; NATTK];
        let mut struck = false;
        for index in 0..NATTK {
            // Target might no longer be there.
            let at = self.context.projectile_position;
            if index > 0
                && (self.level.monster_at_position(at.x, at.y) != Some(defender)
                    || self.monsters.get(aggressor).is_dead()
                    || self.monsters.get(defender).is_dead())
            {
                continue;
            }
            let previous = if index > 0 {
                results[index - 1]
            } else {
                AttackOutcome::MISSED
            };
            let attack = self
                .choose_attack(
                    Creature::Monster(aggressor),
                    Creature::Monster(defender),
                    index,
                    previous,
                )
                .attack;
            if self.context.fight_state.skip_brain_eating
                && attack.kind == AT_TENT
                && attack.damage_type == AD_DRIN
            {
                continue;
            }
            let Some(outcome) = self.one_attack_on_monster(
                aggressor,
                defender,
                index,
                &attack,
                &mut to_hit,
                &results,
            ) else {
                continue; // C's `continue`: no passive response either.
            };
            let (mut result, strike, attacked, weapon) = match outcome {
                MonsterAttack::TookTurn => return AttackOutcome::MISSED,
                MonsterAttack::Made {
                    result,
                    strike,
                    attacked,
                    weapon,
                } => (result, strike, attacked, weapon),
            };
            if attacked
                && !result.contains(AttackOutcome::AGGRESSOR_DIED)
                && self.monsters.monsters_adjacent(aggressor, defender)
            {
                result = self.monster_passive_response(
                    aggressor,
                    defender,
                    strike,
                    result & AttackOutcome::DEFENDER_DIED,
                    weapon,
                );
            }
            results[index] = result;
            if result.intersects(
                AttackOutcome::DEFENDER_DIED
                    | AttackOutcome::AGGRESSOR_DIED
                    | AttackOutcome::AGGRESSOR_DONE,
            )
                // Return if aggressor can no longer attack.
                || self.monsters.get(aggressor).is_helpless()
                // Or if the defender was knocked off the level.
                || self.monsters.get(defender).is_off_map()
            {
                return result;
            }
            struck |= result.contains(AttackOutcome::HIT); // At least one hit.
        }
        if struck {
            AttackOutcome::HIT
        } else {
            AttackOutcome::MISSED
        }
    }

    /// The hero sees monster `monster` come out of hiding in a fight.
    /// C: mhitm.c:mattackm()
    fn notice_hidden_monster(&mut self, monster: MonsterId) {
        if self.hero.unaware(&self.context) {
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            let unique = t.generation_flags.intersects(G_UNIQ);
            let article = if unique { Article::The } else { Article::None };
            let name = self.monster_name_with(monster, article, None, SUPPRESS_NAME, false);
            let what = if unique {
                name
            } else {
                String::from_utf8_lossy(&crate::object::names::grammar::make_plural(
                    name.as_bytes(),
                ))
                .into_owned()
            };
            self.you(&format!("dream of {what}."));
            return;
        }
        let was_hider = self.monsters.get(monster).id == self.context.loop_state.last_hider_id;
        if was_hider && self.options.instance_flags.last_msg == PLNMSG_HIDE_UNDER {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} emerges from hiding."));
        } else if was_hider {
            let name = self.monster_name(monster);
            self.you(&format!("notice {name}."));
        } else {
            let name = self.a_monster_name(monster);
            self.print_message(&format!("Suddenly, you notice {name}."));
        }
    }

    /// Monster `aggressor` makes attack number `index`, if it can.
    /// C: mhitm.c:mattackm()
    fn one_attack_on_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        index: usize,
        attack: &Attack,
        to_hit: &mut i32,
        results: &[AttackOutcome; NATTK],
    ) -> Option<MonsterAttack> {
        let adjacent = self.monsters.monsters_adjacent(aggressor, defender);
        let target = Creature::Monster(defender);
        let made = |result, strike, attacked, weapon| {
            Some(MonsterAttack::Made {
                result,
                strike,
                attacked,
                weapon,
            })
        };
        let kind = attack.kind;
        match kind {
            AT_WEAP | AT_CLAW | AT_KICK | AT_BITE | AT_STNG | AT_TUCH | AT_BUTT | AT_TENT => {
                let mut weapon = None;
                let mut weapon_bonus = 0;
                if kind == AT_WEAP {
                    // "Ranged" attacks.
                    if !adjacent {
                        let hit = self.monster_throws_at_monster(aggressor, defender);
                        return made(
                            self.monsters.ranged_result(aggressor, defender, hit),
                            hit,
                            true,
                            None,
                        );
                    }
                    let a = self.monsters.get(aggressor);
                    if a.weapon_check == NEED_WEAPON || a.weapon.is_none() {
                        self.monsters.get_mut(aggressor).weapon_check = NEED_HTH_WEAPON;
                        if self.monster_wields_item(aggressor) {
                            return Some(MonsterAttack::TookTurn);
                        }
                    }
                    self.monster_may_unwield(aggressor, false);
                    weapon = self.monsters.get(aggressor).weapon;
                    if let Some(w) = weapon {
                        if self.context.fight_state.visible {
                            self.report_monster_swing(aggressor, defender, w);
                        }
                        weapon_bonus = self.weapon_to_hit(w, target);
                        *to_hit += weapon_bonus;
                    }
                }
                if kind == AT_KICK && self.is_trapped_in_pit(Creature::Monster(aggressor)) {
                    return None;
                }
                // Nymph that teleported away on first attack?
                if !adjacent {
                    // Might have more ranged attacks.
                    return None;
                }
                // Monsters won't attack cockatrices physically if they have a
                // weapon instead. This instinct doesn't work for players, or
                // under conflict or confusion. C's `mwep` is null here for
                // anything but a weapon attack, so it never holds back.
                // To-hit roll is d(20+i).
                let die_roll = self.rng.roll(20 + index as i32);
                let hits = *to_hit > die_roll;
                // KMH -- don't accumulate to-hit bonuses.
                if let Some(w) = weapon {
                    let _ = weapon_bonus;
                    *to_hit -= self.weapon_to_hit(w, target);
                }
                if !hits {
                    self.monster_misses_monster(aggressor, defender, attack);
                    return made(AttackOutcome::MISSED, false, true, weapon);
                }
                if self
                    .monsters
                    .monster_type_of(&self.catalog, defender)
                    .unsolid()
                    && self.grab_fails(Creature::Monster(aggressor), target, attack)
                {
                    return made(AttackOutcome::MISSED, false, true, weapon);
                }
                let mut result =
                    self.monster_hits_monster(aggressor, defender, attack, weapon, die_roll);
                if self.weapon_splits_pudding(aggressor, defender, weapon)
                    && self.monsters.get(aggressor).is_dead()
                {
                    result |= AttackOutcome::AGGRESSOR_DIED;
                }
                made(result, true, true, weapon)
            }
            AT_HUGS => {
                // Automatic if prev two attacks succeed.
                let strike = index >= 2
                    && results[index - 1] == AttackOutcome::HIT
                    && results[index - 2] == AttackOutcome::HIT
                    // Note: monsters with hug attacks don't wear cloaks.
                    && !self.grab_fails(Creature::Monster(aggressor), target, attack);
                let result = if strike {
                    self.monster_hits_monster(aggressor, defender, attack, None, 0)
                } else {
                    AttackOutcome::MISSED
                };
                made(result, strike, true, None)
            }
            AT_GAZE => {
                let result = self.monster_gazes_at_monster(aggressor, defender, attack);
                made(result, false, true, None) // Will not wake up a sleeping target.
            }
            AT_EXPL => {
                // D: Prevent explosions when attacking non-adjacent target.
                if !adjacent {
                    return None;
                }
                let result = self.monster_explodes_at_monster(aggressor, defender, attack);
                let exploded = result != AttackOutcome::MISSED; // Cancelled: no attack.
                made(result, exploded, exploded, None)
            }
            AT_ENGL => {
                if self.monsters.monster_type_of(&self.catalog, defender).index
                    == i32::from(PM_SHADE.0)
                {
                    // No silver teeth...
                    if self.context.fight_state.visible {
                        let (name, other) = self.in_call_order(
                            |g| g.monster_name_upper(aggressor),
                            |g| g.monster_name(defender),
                        );
                        let name = possessive(&name);
                        self.print_message(&format!("{name} attempt to engulf {other} is futile."));
                    }
                    return made(AttackOutcome::MISSED, false, true, None);
                }
                // Can't swallow a ridden steed.
                if self.hero.steed == Some(defender) {
                    return made(AttackOutcome::MISSED, false, true, None);
                }
                // D: Prevent engulf from a distance.
                if !adjacent {
                    return None;
                }
                // Engulfing attacks are directed at the hero if possible.
                if self.hero.is_engulfed_by(aggressor) {
                    return made(AttackOutcome::MISSED, false, true, None);
                }
                if *to_hit <= self.rng.roll(20 + index as i32) {
                    self.monster_misses_monster(aggressor, defender, attack);
                    return made(AttackOutcome::MISSED, false, true, None);
                }
                if self.grab_fails(Creature::Monster(aggressor), target, attack) {
                    return made(AttackOutcome::MISSED, false, true, None);
                }
                let result = self.monster_engulfs_monster(aggressor, defender, attack);
                made(result, true, true, None)
            }
            AT_BREA | AT_SPIT => {
                let d = self.monsters.get(defender);
                if self.monsters.is_near_monster(aggressor, d.position) {
                    return made(AttackOutcome::MISSED, false, false, None);
                }
                // 'range' is true, so this is a ranged attack.
                let hit = if kind == AT_BREA {
                    self.monster_breathes_at_monster(aggressor, attack, defender)
                } else {
                    self.monster_spits_at_monster(aggressor, attack, defender)
                };
                made(
                    self.monsters.ranged_result(aggressor, defender, hit),
                    hit,
                    true,
                    None,
                )
            }
            _ => made(AttackOutcome::MISSED, false, false, None), // No attack.
        }
    }

    /// Iron divides a pudding; true if it did.
    /// C: mhitm.c:mattackm()
    fn weapon_splits_pudding(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        weapon: Option<ObjectId>,
    ) -> bool {
        let d = self.monsters.get(defender);
        if !matches!(d.species, PM_BLACK_PUDDING | PM_BROWN_PUDDING)
            || !weapon
                .is_some_and(|w| matches!(self.objects.material(&self.catalog, w), IRON | METAL))
            || d.hit_points <= 1
            || d.cancelled
        {
            return false;
        }
        let Some(clone) = self.clone_monster(defender, 0, 0) else {
            return false;
        };
        if self.context.fight_state.visible && self.can_spot_monster(defender) {
            let name = self.monster_name_upper(defender);
            let other = self.monster_name(aggressor);
            self.print_message(&format!("{name} divides as {other} hits it!"));
        }
        self.trigger_monster_trap(clone, NO_TRAP_FLAGS);
        true
    }

    /// Whether `aggressor` cannot hold `defender`, for being insubstantial or
    /// a worm's tail.
    /// C: mhitm.c:failed_grab()
    pub(super) fn grab_fails(
        &mut self,
        aggressor: Creature,
        defender: Creature,
        attack: &Attack,
    ) -> bool {
        let tail = self.context.not_on_head;
        let damage_type = attack.damage_type;
        if !(self.creature_type(defender).unsolid() || tail)
            || !(attack.kind == AT_HUGS || matches!(damage_type, AD_WRAP | AD_STCK | AD_DGST))
        {
            return false;
        }
        let seen = self.context.fight_state.visible
            && defender.monster().is_some_and(|d| self.can_spot_monster(d));
        if seen || aggressor.is_hero() || defender.is_hero() {
            let verb = match damage_type {
                AD_DGST => "gulp",
                AD_STCK => "adhere",
                _ => "grab",
            };
            let who = match aggressor {
                Creature::Hero => "Your".to_owned(),
                Creature::Monster(m) => possessive(&self.monster_name_upper(m)),
            };
            // Attacking a long worm's tail.
            let whom = match defender {
                Creature::Monster(m) if tail => {
                    format!("{} tail", possessive(&self.monster_name_or_someone(m)))
                }
                Creature::Monster(m) => self.monster_name(m),
                Creature::Hero => "you".to_owned(),
            };
            let how = if tail {
                "fails to hold"
            } else {
                "passes right through"
            };
            self.print_message(&format!("{who} {verb} attempt {how} {whom}!"));
        }
        true
    }

    /// Monster `aggressor` hits `defender`.
    /// C: mhitm.c:hitmm()
    fn monster_hits_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
        weapon: Option<ObjectId>,
        die_roll: i32,
    ) -> AttackOutcome {
        let kind = attack.kind;
        // C also counts claw attacks with a weapon, but passes none for them.
        let with_weapon = kind == AT_WEAP || (kind == AT_CLAW && weapon.is_some());
        let silver =
            weapon.filter(|&w| with_weapon && self.objects.material(&self.catalog, w) == SILVER);
        self.reveal_fighters(aggressor, defender);
        let seduction = if self.monsters.get(aggressor).cancelled {
            0
        } else {
            self.could_seduce(
                Creature::Monster(aggressor),
                Creature::Monster(defender),
                Some(attack),
            )
        };
        let visible = self.context.fight_state.visible;
        if seduction == 0
            && self.misses_shade(
                Creature::Monster(aggressor),
                Creature::Monster(defender),
                weapon,
                false,
                visible,
            )
        {
            return AttackOutcome::MISSED; // Bypass mdamagem().
        }
        if !visible {
            self.hear_fight(aggressor, attack);
        } else if seduction != 0 {
            let name = self.monster_name_upper(aggressor);
            let how = if self.monsters.get(defender).can_see {
                "smiles at"
            } else {
                "talks to"
            };
            let other = self.monster_name(defender);
            let manner = if seduction == 2 {
                "engagingly"
            } else {
                "seductively"
            };
            self.print_message(&format!("{name} {how} {other} {manner}."));
        } else {
            let name = self.monster_name_upper(aggressor);
            let stuck = self.hero.stuck_to == Some(aggressor);
            let artifact = weapon.is_some_and(|w| self.objects.get(w).artifact != 0);
            let action = match kind {
                AT_BITE => Some(format!("{name} bites")),
                AT_STNG => Some(format!("{name} stings")),
                AT_BUTT => Some(format!("{name} butts")),
                AT_TUCH => Some(format!("{name} touches")),
                AT_TENT => Some(format!("{} tentacles suck", possessive(&name))),
                AT_HUGS if !stuck => Some(format!("{name} squeezes")),
                // Artifact hit function will print message.
                _ if with_weapon && artifact => None,
                _ => Some(format!("{name} hits")),
            };
            if let Some(action) = action {
                let other = self.monster_name_or_itself(defender, aggressor);
                self.print_message(&format!("{action} {other}."));
            }
            if let Some(weapon) = silver
                && self.monsters.get(defender).hates_silver()
            {
                self.report_searing(aggressor, defender, weapon, &name);
            }
        }
        self.monster_damages_monster(aggressor, defender, attack, weapon, die_roll)
    }

    /// The silver of `weapon` sears monster `defender`.
    /// C: mhitm.c:hitmm()
    fn report_searing(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        weapon: ObjectId,
        name: &str,
    ) {
        let mut other = self.monster_name_or_itself(defender, aggressor);
        let t = self.monsters.monster_type_of(&self.catalog, defender);
        if !t.noncorporeal() && !t.amorphous() {
            // Note: mon_nam_too returns a modifiable buffer; so does s_suffix.
            other = if defender != aggressor {
                possessive(&other)
            } else {
                other
                    .replacen("himself", "his own", 1)
                    .replacen("herself", "her own", 1)
                    .replacen("itself", "its own", 1)
            };
            other.push_str(" flesh");
        }
        let whose = possessive(name);
        let what = self.simple_object_names(weapon);
        self.print_message(&format!("{whose} {what} sears {other}!"));
    }

    /// Monster `aggressor` gazes at `defender`.
    /// C: mhitm.c:gazemm()
    fn monster_gazes_at_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        let a = self.monsters.get(aggressor).clone();
        // An Archon's gaze affects target even if Archon itself is blinded.
        let archon = a.species == PM_ARCHON && attack.damage_type == AD_BLND;
        let blind_archon = archon && !a.can_see;
        // Bring target out of hiding even if hero doesn't see it happen.
        let d = self.monsters.get(defender);
        if self
            .monsters
            .monster_type_of(&self.catalog, defender)
            .symbol
            == S_MIMIC
            && d.appearance_kind() != APPEARANCE_NOTHING
        {
            self.reveal_mimic(defender);
        }
        self.monsters.get_mut(defender).undetected = false;
        let visible = self.context.fight_state.visible;
        if visible {
            let (name, how) = if blind_archon {
                (
                    self.monster_name_with_adjective(aggressor, "blinded"),
                    "toward",
                )
            } else {
                (self.monster_name_upper(aggressor), "at")
            };
            let other = if self.can_spot_monster(defender) {
                self.monster_name(defender)
            } else {
                "something".to_owned()
            };
            self.print_message(&format!("{name} gazes {how} {other}..."));
        }
        let d = self.monsters.get(defender);
        let (d_sees, d_sleeping, d_invisible) = (d.can_see, d.sleeping, d.invisible);
        let blinded = if archon {
            self.resists_blinding(Creature::Monster(defender))
        } else {
            !a.can_see
        };
        if a.cancelled
            || !d_sees
            || blinded
            || (a.invisible
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, defender)
                    .perceives())
            || d_sleeping
        {
            if visible && self.can_spot_monster(defender) {
                self.print_message("but nothing happens.");
            }
            return AttackOutcome::MISSED;
        }
        // Call mon_reflects 2x, first test, then, if visible, print message.
        if a.species == PM_MEDUSA && self.monster_reflects(defender) {
            if self.can_see_monster(defender) {
                self.report_reflection(defender, "The gaze is reflected away by ", ".");
            }
            if self.monster_reflects(aggressor) {
                if self.can_see_monster(aggressor) {
                    self.report_reflection(aggressor, "The gaze is reflected away by ", ".");
                }
                return AttackOutcome::MISSED;
            }
            if d_invisible
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, aggressor)
                    .perceives()
            {
                if self.can_see_monster(aggressor) {
                    let name = self.monster_name_upper(aggressor);
                    let his = self.monster_his(aggressor);
                    self.print_message(&format!(
                        "{name} doesn't seem to notice that {his} gaze was reflected."
                    ));
                }
                return AttackOutcome::MISSED;
            }
            if self.can_see_monster(aggressor) {
                let name = self.monster_name_upper(aggressor);
                self.print_monster_message(Some(aggressor), &format!("{name} is turned to stone!"));
            }
            self.monster_turns_to_stone(aggressor);
            return if self.monsters.get(aggressor).is_dead() {
                AttackOutcome::AGGRESSOR_DIED
            } else {
                AttackOutcome::MISSED
            };
        } else if archon {
            self.monster_blinds_monster(aggressor, defender, attack);
            // An Archon's blinding radiance also stuns; this is different from
            // the way the hero gets stunned because a stunned monster recovers
            // randomly instead of via decrementing counter.
            if self.rng.below(2) != 0 {
                self.monsters.get_mut(defender).stunned = true;
            }
        }
        self.monster_damages_monster(aggressor, defender, attack, None, 0)
    }

    /// Says what monster `monster` reflects something with, between `before`
    /// and `after`.
    /// C: muse.c:mon_reflects()
    pub(crate) fn report_reflection(&mut self, monster: MonsterId, before: &str, after: &str) {
        let Some((what, known)) = self.monster_reflection(monster) else {
            return;
        };
        let whose = possessive(&self.monster_name(monster));
        self.print_message(&format!("{before}{whose} {what}{after}"));
        if let Some(kind) = known {
            self.make_known(kind);
        }
    }

    /// Whether `aggressor` can engulf `defender`, for size and surroundings.
    /// C: mhitm.c:engulf_target()
    pub(super) fn can_engulf(&self, aggressor: Creature, defender: Creature) -> bool {
        let (a_type, d_type) = (self.creature_type(aggressor), self.creature_type(defender));
        // Can't swallow something that's too big.
        if d_type.size >= MZ_HUGE || (a_type.size < d_type.size && !a_type.is_whirly()) {
            return false;
        }
        // Can't (move to) swallow if trapped. C's youmonst is never trapped.
        let trapped = |c: Creature| c.monster().is_some_and(|m| self.monsters.get(m).trapped);
        if trapped(aggressor) || trapped(defender) {
            return false;
        }
        let blocked = |creature: Creature, other_whirly: bool| {
            let passes = match creature {
                Creature::Hero => self.hero.has_property(PASSES_WALLS),
                Creature::Monster(_) => self.creature_type(creature).passes_walls(),
            };
            let (x, y) = self.monsters.creature_position(&self.hero, creature);
            let terrain = self.level.terrain_at(x, y);
            !passes
                && (terrain.is_obstructed()
                    || self.level.closed_door(x, y)
                    || terrain == Terrain::Tree
                    // Not if the swallower is whirly; C tests it for the
                    // defender's spot and the defender for the other.
                    || (terrain == Terrain::IronBars && !other_whirly))
        };
        // (hypothetical) engulfer who can pass through walls isn't limited by
        // rock|trees|bars.
        !blocked(defender, a_type.is_whirly()) && !blocked(aggressor, d_type.is_whirly())
    }

    /// Monster `aggressor` engulfs `defender`.
    /// C: mhitm.c:gulpmm()
    fn monster_engulfs_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        if !self.can_engulf(Creature::Monster(aggressor), Creature::Monster(defender)) {
            return AttackOutcome::MISSED;
        }
        let a_type = self.monsters.monster_type_of(&self.catalog, aggressor);
        let visible = self.context.fight_state.visible;
        if visible {
            let verb = if a_type.digests() {
                "swallows"
            } else if a_type.enfolds() {
                "encloses"
            } else {
                "engulfs"
            };
            let (name, other) = self.in_call_order(
                |g| g.monster_name_upper(aggressor),
                |g| g.monster_name(defender),
            );
            self.print_message(&format!("{name} {verb} {other}."));
        }
        if !a_type.flaming() {
            let inventory = self.monsters.get(defender).inventory;
            for object in self.objects.object_chain(inventory) {
                self.snuff_lit(object);
            }
        }
        let d = self.monsters.get(defender);
        let vampire_form = d.shapeshifter_species;
        if d.is_vampire_shapeshifter()
            && self.change_shape(defender, Some(vampire_form), false, false)
        {
            if visible {
                // 'it' -- previous form is no longer available and using that
                // would be excessively verbose.
                let name = self.monster_name_upper(aggressor);
                let spotted = self.can_spot_monster(defender);
                let what = if spotted { "it" } else { "something" };
                self.print_message(&format!("{name} expels {what}."));
                if spotted {
                    let what = self.monster_name_with(
                        defender,
                        Article::A,
                        None,
                        SUPPRESS_NAME | SUPPRESS_IT | SUPPRESS_INVISIBLE,
                        false,
                    );
                    self.print_message(&format!("It turns into {what}."));
                }
            }
            return AttackOutcome::HIT; // Bypass mdamagem().
        }
        // All of the following has been adjusted to move the engulfer and the
        // engulfed to the defender's spot.
        let (a, d) = (self.monsters.get(aggressor), self.monsters.get(defender));
        let (a_x, a_y, mut x, mut y) = (a.position.x, a.position.y, d.position.x, d.position.y);
        // Leave defender in its monster chain at current location but take it
        // off the map.
        self.level.take_monster_off_map(x, y);
        self.level.take_monster_off_map(a_x, a_y); // Pick up from orig position.
        self.monsters
            .place_monster(&mut self.level, aggressor, x, y); // Put down at target spot.
        self.update_location(a_x, a_y); // Erase old position.
        self.update_location(x, y); // Update new position.
        // Passed to xkilled and the like, for explosions inside.
        self.context.death_state.swallower = Some(Creature::Monster(aggressor));
        let mut status = self.monster_damages_monster(aggressor, defender, attack, None, 0);
        self.context.death_state.swallower = None;
        const BOTH: AttackOutcome =
            AttackOutcome::AGGRESSOR_DIED.union(AttackOutcome::DEFENDER_DIED);
        if status.contains(BOTH) {
            // Both died -- do nothing.
        } else if status.contains(AttackOutcome::DEFENDER_DIED) {
            // Defender died. Note: 'remove_monster()' was done in relmon.
            // Unlike normal monster movement, it might be in an unsuitable
            // place: the defender might have been in water.
            let engulfer = self.monsters.get(aggressor).clone();
            if !self.good_position(x, y, Some(&engulfer), MM_IGNOREWATER) {
                if self.level.monster_at_position(x, y) == Some(aggressor) {
                    self.level.take_monster_off_map(x, y);
                    self.update_location(x, y);
                }
                (x, y) = (a_x, a_y); // Put back at old position.
            }
            if self.level.monster_at_position(x, y) != Some(aggressor) {
                self.monsters
                    .place_monster(&mut self.level, aggressor, x, y);
                self.update_location(x, y);
            }
            // Aggressor moves to <dx,dy> and might encounter trouble there.
            if self.monster_in_liquid(aggressor)
                || (self.level.trap_at(Coord { x, y }).is_some()
                    && self.trigger_monster_trap(aggressor, NO_TRAP_FLAGS) == TrapResult::Killed)
            {
                status |= AttackOutcome::AGGRESSOR_DIED;
            }
        } else if status.contains(AttackOutcome::AGGRESSOR_DIED) {
            // Aggressor died.
            self.monsters.place_monster(&mut self.level, defender, x, y);
            self.update_location(x, y);
        } else {
            // Both alive, put them back.
            if self.display.vision.can_see_location(x, y) {
                let name = self.monster_name_upper(defender);
                let how = if a_type.digests() {
                    "regurgitated"
                } else if a_type.enfolds() {
                    "released"
                } else {
                    "expelled"
                };
                self.print_message(&format!("{name} is {how}!"));
            }
            self.level.take_monster_off_map(x, y);
            self.monsters
                .place_monster(&mut self.level, aggressor, a_x, a_y);
            self.monsters.place_monster(&mut self.level, defender, x, y);
            self.update_location(a_x, a_y);
            self.update_location(x, y);
        }
        status
    }

    /// Monster `aggressor` explodes next to `defender`.
    /// C: mhitm.c:explmm()
    fn monster_explodes_at_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        let a = self.monsters.get(aggressor);
        if a.cancelled {
            return AttackOutcome::MISSED;
        }
        if self
            .display
            .vision
            .can_see_location(a.position.x, a.position.y)
        {
            let name = self.monster_name_upper(aggressor);
            self.print_monster_message(Some(aggressor), &format!("{name} explodes!"));
        } else {
            self.hear_fight(aggressor, attack);
        }
        let mut result = if matches!(attack.damage_type, AD_FIRE | AD_COLD | AD_ELEC) {
            self.monster_explodes(aggressor, attack);
            // Unconditionally set AGR_DIED here; lifesaving is accounted for
            // below.
            let died = self.monsters.get(defender).is_dead();
            AttackOutcome::AGGRESSOR_DIED
                | if died {
                    AttackOutcome::DEFENDER_DIED
                } else {
                    AttackOutcome::empty()
                }
        } else {
            self.monster_damages_monster(aggressor, defender, attack, None, 0)
        };
        // Kill off aggressor if it didn't die.
        if !result.contains(AttackOutcome::AGGRESSOR_DIED) {
            let was_leashed = self.monsters.get(aggressor).leashed;
            self.kill_monster(aggressor);
            if !self.monsters.get(aggressor).is_dead() {
                return result; // Life saved.
            }
            result |= AttackOutcome::AGGRESSOR_DIED;
            // Mondead() -> m_detach() -> m_unleash() always suppresses the
            // m_unleash() slack message, so deliver it here instead.
            if was_leashed {
                self.your("leash falls slack.");
            }
        }
        if self.monsters.get(aggressor).tameness != 0 {
            // Give this one even if it was visible.
            self.have_feeling("melancholy");
        }
        result
    }

    /// Monster `aggressor`'s attack hurts `defender`.
    /// C: mhitm.c:mdamagem()
    fn monster_damages_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        attack: &Attack,
        weapon: Option<ObjectId>,
        die_roll: i32,
    ) -> AttackOutcome {
        let a_type = self.monsters.monster_type_of(&self.catalog, aggressor);
        let d_type = self.monsters.monster_type_of(&self.catalog, defender);
        let kind = attack.kind;
        let damage_type = attack.damage_type;
        let damage = self
            .rng
            .dice(i32::from(attack.dice_count), i32::from(attack.dice_sides));
        let mut result = AttackResult {
            damage,
            die_roll,
            ..AttackResult::default()
        };
        if (d_type.touch_petrifies()
            || (damage_type == AD_DGST && d_type.index == i32::from(PM_MEDUSA.0)))
            && !self.resists_stoning(Creature::Monster(aggressor))
        {
            let protector = attack_protection(kind);
            let mut worn = self.monsters.get(aggressor).worn_mask;
            // Wielded weapon gives same protection as gloves here.
            if weapon.is_some() {
                worn |= W_ARMG;
            }
            if protector.is_empty() || (protector != WornSlots::all() && !worn.contains(protector))
            {
                if self.monsters.golem_when_stoned(&self.catalog, aggressor) {
                    self.golem_turns_to_stone(aggressor);
                    return AttackOutcome::HIT; // No damage during the polymorph.
                }
                let visible = self.context.fight_state.visible;
                if visible && self.can_spot_monster(aggressor) {
                    let name = self.monster_name_upper(aggressor);
                    self.print_monster_message(Some(aggressor), &format!("{name} turns to stone!"));
                }
                return self.aggressor_petrified(aggressor, visible);
            }
        }
        self.attack_has_effect(aggressor, Creature::Monster(defender), attack, &mut result);
        let armed = self.monsters.get(aggressor).weapon.is_some();
        if self.attack_knocks_back(
            Creature::Monster(aggressor),
            Creature::Monster(defender),
            attack,
            &mut result.flags,
            armed,
        ) && (result
            .flags
            .intersects(AttackOutcome::DEFENDER_DIED | AttackOutcome::HIT)
            || self.monsters.get(defender).is_off_map())
        {
            return result.flags;
        }
        if result.done || result.damage == 0 {
            return result.flags;
        }
        let d = self.monsters.get_mut(defender);
        d.hit_points -= result.damage;
        if !d.is_dead() {
            return if result.flags == AttackOutcome::AGGRESSOR_DIED {
                AttackOutcome::AGGRESSOR_DIED
            } else {
                AttackOutcome::HIT
            };
        }
        let (d_x, d_y) = (d.position.x, d.position.y);
        if self.level.monster_at_position(d_x, d_y) == Some(aggressor) {
            // See gulpmm().
            self.level.take_monster_off_map(d_x, d_y);
            self.monsters.get_mut(defender).hit_points = 1; // Otherwise place_monster will complain.
            self.monsters
                .place_monster(&mut self.level, defender, d_x, d_y);
            self.monsters.get_mut(defender).hit_points = 0;
        }
        if matches!(kind, AT_WEAP | AT_CLAW) {
            // Corpse of a troll killed by Trollsbane will not revive.
            self.context.corpses_never_revive = d_type.symbol == S_TROLL
                && weapon.is_some_and(|w| {
                    ArtifactNumber(self.objects.get(w).artifact as i16) == ART_TROLLSBANE
                });
        }
        self.context.zombify = weapon.is_none()
            && self.makes_zombies(Creature::Monster(aggressor))
            && matches!(kind, AT_TUCH | AT_CLAW | AT_BITE)
            && crate::object::creation::zombie_form(&d_type) != i32::from(NON_PM.0);
        self.monster_killed(defender, Some(""), i32::from(damage_type.0));
        self.context.zombify = false; // Reset.
        self.context.corpses_never_revive = false; // Reset.
        if !self.monsters.get(defender).is_dead() {
            return result.flags; // Mdef lifesaved.
        } else if result.flags == AttackOutcome::AGGRESSOR_DIED {
            return AttackOutcome::DEFENDER_DIED | AttackOutcome::AGGRESSOR_DIED;
        }
        let alive = |g: &Game| {
            if g.monsters.get(aggressor).is_dead() {
                AttackOutcome::DEFENDER_DIED | AttackOutcome::AGGRESSOR_DIED
            } else {
                AttackOutcome::DEFENDER_DIED
            }
        };
        if damage_type == AD_DGST {
            // Various checks similar to dog_eat and meatobj, after monkilled()
            // to provide better message ordering.
            let species = Species(d_type.index as i16);
            if self.monsters.get(defender).shapeshifter_species >= LOW_PM {
                self.change_shape(aggressor, None, true, false);
            } else if species == PM_GREEN_SLIME && !a_type.slimeproof() {
                self.change_shape(aggressor, Some(PM_GREEN_SLIME), true, false);
            } else if species == PM_WRAITH {
                self.grow_up_monster(aggressor, None);
                // Don't grow up twice.
                return alive(self);
            } else if species == PM_NURSE {
                let maximum = self.monsters.get(aggressor).max_hit_points;
                self.monsters.heal_monster(aggressor, maximum, 0);
            }
            self.monster_gains_from_corpse(aggressor, species);
        }
        // Caveat: above digestion handling doesn't keep `pa' up to date.
        if self.grow_up_monster(aggressor, Some(defender)) {
            AttackOutcome::DEFENDER_DIED
        } else {
            AttackOutcome::DEFENDER_DIED | AttackOutcome::AGGRESSOR_DIED
        }
    }

    /// Monster `monster` is put to sleep for `amount` turns, or for long if 0;
    /// `class` is that of the magic it can resist, if any. True if it works.
    /// C: mhitm.c:sleep_monst()
    pub(crate) fn put_monster_to_sleep(
        &mut self,
        monster: MonsterId,
        amount: i32,
        class: Option<i8>,
    ) -> bool {
        let creature = Creature::Monster(monster);
        let m = self.monsters.get(monster);
        if class.is_some()
            && !m.sleeping
            && m.frozen_timeout == 0
            && self.monsters.monster_type_of(&self.catalog, monster).symbol == S_MIMIC
            && !matches!(m.appearance_kind(), APPEARANCE_NOTHING | APPEARANCE_MONSTER)
        {
            // Mimics show themselves.
            self.reveal_mimic(monster);
        }
        if self.resists_sleep(creature)
            || self.is_defended(creature, AD_SLEE)
            || class.is_some_and(|c| self.monster_resists(monster, c, 0, false))
        {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.shield_effect(x, y);
        } else if self.monsters.get(monster).can_move {
            self.finish_monster_meal(monster); // Terminate any meal-in-progress.
            let m = self.monsters.get_mut(monster);
            let amount = amount + i32::from(m.frozen_timeout);
            if amount > 0 {
                // Sleep for N turns.
                m.can_move = false;
                m.frozen_timeout = amount.min(127) as _;
                m.timed_sleep = true;
            } else {
                m.sleeping = true; // Sleep until awakened.
            }
            return true;
        }
        false
    }

    /// Sleeping grabber `monster` releases its grip; doesn't affect engulfers.
    /// C: mhitm.c:slept_monst()
    pub(crate) fn sleeper_lets_go(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).is_helpless()
            && self.hero.stuck_to == Some(monster)
            && !self.creature_type(Creature::Hero).sticks()
            && !self.hero.swallowed
        {
            let name = possessive(&self.monster_name_upper(monster));
            self.print_monster_message(Some(monster), &format!("{name} grip relaxes."));
            self.unstick_monster(monster);
        }
    }

    /// `object` has hit `defender`, which may rust, corrode or burn it.
    /// C: mhitm.c:rustm()
    pub(super) fn defender_damages_weapon(&mut self, defender: Creature, object: ObjectId) {
        let t = self.creature_type(defender);
        // AD_ACID and AD_ENCH are handled in passivemm() and passiveum().
        let (kind, chance) = if t.has_damage_type(AD_CORR) {
            (ErosionType::Corrode, 1)
        } else if t.has_damage_type(AD_RUST) {
            (ErosionType::Rust, 1)
        } else if t.has_damage_type(AD_FIRE) && t.index != i32::from(PM_STEAM_VORTEX.0) {
            (ErosionType::Burn, 6)
        } else {
            return;
        };
        if self.rng.below(chance) == 0 {
            self.erode_object(object, None, kind, EF_GREASE | EF_VERBOSE);
        }
    }

    /// Monster `aggressor` swings `weapon` at `defender`.
    /// C: mhitm.c:mswingsm()
    fn report_monster_swing(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        weapon: ObjectId,
    ) {
        if !self.flags.verbose
            || self.hero.blind()
            || !self.monsters.monster_visible(&self.hero, aggressor)
        {
            return;
        }
        let (a, d) = (self.monsters.get(aggressor), self.monsters.get(defender));
        let bash = self.objects.is_polearm(&self.catalog, weapon)
            && ArtifactNumber(self.objects.get(weapon).artifact as i16) != ART_SNICKERSNEE
            && nethack_data::support::util::distance_squared(a.position, d.position) <= 2;
        let ((name, verb), (his, other)) = self.in_call_order(
            |g| {
                g.in_call_order(
                    |g| g.monster_name_upper(aggressor),
                    |g| g.objects.swing_verb(&g.catalog, &mut g.rng, weapon, bash),
                )
            },
            |g| g.in_call_order(|g| g.monster_his(aggressor), |g| g.monster_name(defender)),
        );
        let one_of = if self.objects.get(weapon).quantity > 1 {
            "one of "
        } else {
            ""
        };
        let what = self.object_name(weapon);
        self.print_message(&format!("{name} {verb} {one_of}{his} {what} at {other}."));
    }

    /// Passive responses by monster `defender` to `aggressor`'s attack, which
    /// hit if `hit`; `died` is `AttackOutcome::DEFENDER_DIED` if it killed the
    /// defender.
    /// C: mhitm.c:passivemm()
    fn monster_passive_response(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        hit: bool,
        died: AttackOutcome,
        weapon: Option<ObjectId>,
    ) -> AttackOutcome {
        let creature = Creature::Monster(aggressor);
        let d_type = self.monsters.monster_type_of(&self.catalog, defender);
        let a_type = self.monsters.monster_type_of(&self.catalog, aggressor);
        let result = died
            | if hit {
                AttackOutcome::HIT
            } else {
                AttackOutcome::MISSED
            };
        let Some(passive) = d_type.attacks.iter().find(|a| a.kind == AT_NONE) else {
            return result; // No passive attacks.
        };
        let passive = *passive;
        let sides = i32::from(passive.dice_sides);
        let mut damage = if passive.dice_count != 0 {
            self.rng.dice(i32::from(passive.dice_count), sides)
        } else if sides != 0 {
            self.rng.dice(i32::from(d_type.level) + 1, sides)
        } else {
            0
        };
        let damage_type = passive.damage_type;
        // These affect the enemy even if defender killed.
        if damage_type == AD_ACID {
            if hit && self.rng.below(2) == 0 {
                let name = self.monster_name_upper(aggressor);
                if self.can_see_monster(aggressor) {
                    let (other, acid) = self.in_call_order(
                        |g| g.monster_name(defender),
                        |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "acid"),
                    );
                    let other = possessive(&other);
                    self.print_message(&format!("{name} is splashed by {other} {acid}!"));
                }
                if self.resists_acid(creature) {
                    if self.can_see_monster(aggressor) {
                        let name = self.monster_name_upper(aggressor);
                        self.print_message(&format!("{name} is not affected."));
                    }
                    damage = 0;
                }
            } else {
                damage = 0;
            }
            if self.rng.below(30) == 0 {
                self.erode_monster_armor(aggressor, ErosionType::Corrode);
            }
            if self.rng.below(6) == 0
                && let Some(w) = self.monsters.get(aggressor).weapon
            {
                self.acid_damages(w);
            }
            return self.passive_damage(aggressor, damage, damage_type, result);
        }
        if damage_type == AD_ENCH
            && hit
            && !self.monsters.get(defender).cancelled
            && let Some(w) = weapon
        {
            // No message.
            self.drain_item(w, false);
        }
        if !died.is_empty() || self.monsters.get(defender).cancelled {
            return result;
        }
        // These affect the enemy only if defender is still alive.
        if self.rng.below(3) == 0 {
            return self.passive_damage(aggressor, 0, damage_type, result);
        }
        let seen = self.can_see_monster(aggressor);
        match damage_type {
            // Floating eye, gelatinous cube.
            AD_PLYS => return self.passive_paralysis(aggressor, defender, damage, result),
            AD_COLD => {
                if self.resists_cold(creature) {
                    if seen {
                        self.report_aggressor(aggressor, "is mildly chilly.");
                        self.golem_absorbs(aggressor, AD_COLD, damage);
                    }
                    damage = 0;
                } else {
                    if seen {
                        self.report_aggressor(aggressor, "is suddenly very cold!");
                    }
                    self.monsters.heal_monster(defender, damage / 2, damage / 2);
                    let d = self.monsters.get(defender);
                    if d.max_hit_points > (i32::from(d.level) + 1) * 8 {
                        self.split_monster(Creature::Monster(defender), Some(creature));
                    }
                }
            }
            AD_STUN => {
                let m = self.monsters.get_mut(aggressor);
                if !m.stunned {
                    m.stunned = true;
                    if seen {
                        let verb = plural(a_type.stagger("stagger"));
                        self.report_aggressor(aggressor, &format!("{verb}..."));
                    }
                }
                damage = 0;
            }
            AD_FIRE => {
                if self.resists_fire(creature) {
                    if seen {
                        self.report_aggressor(aggressor, "is mildly warmed.");
                        self.golem_absorbs(aggressor, AD_FIRE, damage);
                    }
                    damage = 0;
                } else if seen {
                    self.report_aggressor(aggressor, "is suddenly very hot!");
                }
            }
            AD_ELEC => {
                if self.resists_shock(creature) {
                    if seen {
                        self.report_aggressor(aggressor, "is mildly tingled.");
                        self.golem_absorbs(aggressor, AD_ELEC, damage);
                    }
                    damage = 0;
                } else if seen {
                    self.report_aggressor(aggressor, "is jolted with electricity!");
                }
            }
            _ => damage = 0,
        }
        self.passive_damage(aggressor, damage, damage_type, result)
    }

    fn report_aggressor(&mut self, aggressor: MonsterId, what: &str) {
        let name = self.monster_name_upper(aggressor);
        self.print_monster_message(Some(aggressor), &format!("{name} {what}"));
    }

    /// C: mhitm.c:passivemm()
    fn passive_damage(
        &mut self,
        aggressor: MonsterId,
        damage: i32,
        damage_type: DamageType,
        result: AttackOutcome,
    ) -> AttackOutcome {
        let m = self.monsters.get_mut(aggressor);
        m.hit_points -= damage;
        if m.hit_points <= 0 {
            self.monster_killed(aggressor, Some(""), i32::from(damage_type.0));
            return result | AttackOutcome::AGGRESSOR_DIED;
        }
        result
    }

    /// C: mhitm.c:passivemm()
    fn passive_paralysis(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        damage: i32,
        result: AttackOutcome,
    ) -> AttackOutcome {
        let mut turns = damage.min(127);
        let a_type = self.monsters.monster_type_of(&self.catalog, aggressor);
        if self.monsters.get(defender).species == PM_FLOATING_EYE {
            if self.rng.below(4) == 0 {
                turns = 127;
            }
            let d = self.monsters.get(defender);
            if !(self.monsters.get(aggressor).can_see
                && a_type.has_eyes()
                && d.can_see
                && (a_type.perceives() || !d.invisible))
            {
                // C returns 1 here whatever `mdead` is.
                return AttackOutcome::HIT;
            }
            let whose = possessive(&self.monster_name_upper(defender));
            if self.monster_reflects(aggressor) {
                if self.can_see_monster(aggressor) {
                    self.report_reflection(
                        aggressor,
                        &format!("{whose} gaze is reflected by "),
                        ".",
                    );
                }
                return result;
            }
            let name = self.monster_name_upper(aggressor);
            if self.can_see_monster(aggressor) {
                let whose = possessive(&self.monster_name(defender));
                self.print_message(&format!("{name} is frozen by {whose} gaze!"));
            }
        } else {
            // Gelatinous cube.
            let name = self.monster_name_upper(aggressor);
            if self.can_see_monster(aggressor) {
                let other = self.monster_name(defender);
                self.print_message(&format!("{name} is frozen by {other}."));
            }
        }
        self.monsters.paralyze_monster(aggressor, turns);
        result
    }

    /// Whether `aggressor`'s charms work on `defender`: 1 if so, 2 for a
    /// nymph's on her own sex.
    /// C: mhitu.c:could_seduce()
    pub(crate) fn could_seduce(
        &self,
        aggressor: Creature,
        defender: Creature,
        attack: Option<&Attack>,
    ) -> i32 {
        let t = self.creature_type(aggressor);
        if t.is_animal() {
            return 0;
        }
        let (gender, invisible) = match aggressor {
            Creature::Hero => (self.hero_form_gender(), self.hero.invisible()),
            Creature::Monster(a) => {
                let a = self.monsters.get(a);
                (a.gender(&self.catalog.monster_types), a.invisible)
            }
        };
        let (perceives, other_gender) = match defender {
            Creature::Hero => (self.hero.has_property(SEE_INVIS), self.hero_form_gender()),
            Creature::Monster(d) => (
                self.monsters.monster_type_of(&self.catalog, d).perceives(),
                self.monsters.get(d).gender(&self.catalog.monster_types),
            ),
        };
        let damage_type = match attack {
            Some(attack) => attack.damage_type,
            None if t.has_damage_type(AD_SSEX) => AD_SSEX,
            None if t.has_damage_type(AD_SEDU) => AD_SEDU,
            None => AD_PHYS,
        };
        let damage_type = if damage_type == AD_SSEX && !self.options.system.seduce {
            AD_SEDU
        } else {
            damage_type
        };
        if invisible && !perceives && damage_type == AD_SEDU {
            return 0;
        }
        if (t.symbol != S_NYMPH && t.index != i32::from(PM_AMOROUS_DEMON.0))
            || !matches!(damage_type, AD_SEDU | AD_SSEX | AD_SITM)
        {
            return 0;
        }
        if gender == 1 - other_gender {
            1
        } else if t.symbol == S_NYMPH {
            2
        } else {
            0
        }
    }
}

/// The worn items that protect an attacker's body part that it attacks
/// with: none (0) or all (-1).
/// C: mhitm.c:attk_protection()
pub(crate) fn attack_protection(kind: AttackKind) -> WornSlots {
    match kind {
        // No defense needed.
        AT_NONE | AT_SPIT | AT_EXPL | AT_BOOM | AT_GAZE | AT_BREA | AT_MAGC => WornSlots::all(),
        AT_CLAW | AT_TUCH | AT_WEAP => W_ARMG,
        AT_KICK => W_ARMF,
        AT_BUTT => W_ARMH,
        AT_HUGS => W_ARMC | W_ARMG, // Attacker needs both to be protected.
        _ => WornSlots::empty(),    // No defense available.
    }
}

impl MonsterStore {
    /// Whether monster `monster` turns into a stone golem instead of a statue.
    /// C: mondata.c:poly_when_stoned()
    pub(super) fn golem_when_stoned(&self, catalog: &Catalog, monster: MonsterId) -> bool {
        let genocided = catalog.monster_vitals[PM_STONE_GOLEM.index()]
            .flags
            .intersects(G_GENOD);
        self.monster_type_of(catalog, monster)
            .polymorphs_when_stoned(genocided)
    }
}

impl ObjectStore {
    /// Whether a monster that wields `weapon` uses its effect, not its own.
    fn overrides_weapon_attack(&self, catalog: &Catalog, weapon: ObjectId) -> bool {
        let o = self.get(weapon);
        (o.kind == CORPSE && catalog.monster_types[o.corpse_species as usize].touch_petrifies())
            || matches!(
                ArtifactNumber(o.artifact as i16),
                ART_STORMBRINGER | ART_VORPAL_BLADE
            )
    }

    /// How a monster swings `weapon`.
    /// C: mhitu.c:mswings_verb()
    pub(super) fn swing_verb(
        &self,
        catalog: &Catalog,
        rng: &mut GameRng,
        weapon: ObjectId,
        bash: bool,
    ) -> &'static str {
        const PIERCE: u8 = 1;
        let o = self.get(weapon);
        let t = &catalog.object_types.types[o.kind.index()];
        let lash = t.subtype == P_WHIP.0 || (o.kind == TOWEL && o.special > 0);
        // Some weapons can have more than one strike type; for those, give a
        // mix of thrust and swing.
        let direction = t.direction;
        let thrust = direction & PIERCE != 0 && (direction & !PIERCE == 0 || rng.below(2) == 0);
        if bash {
            "bashes with" // Sword|polearm used as club.
        } else if lash {
            "lashes"
        } else if thrust {
            "thrusts"
        } else {
            "swings"
        }
    }
}

impl MonsterStore {
    fn monsters_adjacent(&self, one: MonsterId, other: MonsterId) -> bool {
        let (a, d) = (self.get(one), self.get(other));
        chebyshev_distance(a.position, d.position) <= 1
    }

    /// What came of a ranged attack that was made if `hit`.
    /// C: mhitm.c:mattackm()
    fn ranged_result(&self, aggressor: MonsterId, defender: MonsterId, hit: bool) -> AttackOutcome {
        // We don't really know if we hit or not; pretend we did.
        let mut result = if hit {
            AttackOutcome::HIT
        } else {
            AttackOutcome::MISSED
        };
        if self.get(defender).is_dead() {
            result = AttackOutcome::DEFENDER_DIED;
        }
        if self.get(aggressor).is_dead() {
            result |= AttackOutcome::AGGRESSOR_DIED;
        }
        result
    }
}

/// What came of one of a monster's attacks on another.
enum MonsterAttack {
    /// It wielded a weapon instead, which ends its turn.
    TookTurn,
    Made {
        result: AttackOutcome,
        /// The defender may respond to a hit.
        strike: bool,
        /// There was an attack to respond to.
        attacked: bool,
        weapon: Option<ObjectId>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's attk_protection() in mhitm.c: what an attacker must wear to
    /// touch a dangerous defender safely: nothing needed (~0) for attacks
    /// at range, gloves for claws, touches and weapons, boots for kicks,
    /// a helmet for butts, cloak and gloves for hugs, and nothing helps
    /// (0) for bites, stings, engulfing and tentacles.
    #[test]
    fn attacks_are_protected_by_the_armor_of_the_body_part() {
        for (kind, slots) in [
            (AT_NONE, WornSlots::all()),
            (AT_SPIT, WornSlots::all()),
            (AT_EXPL, WornSlots::all()),
            (AT_BOOM, WornSlots::all()),
            (AT_GAZE, WornSlots::all()),
            (AT_BREA, WornSlots::all()),
            (AT_MAGC, WornSlots::all()),
            (AT_CLAW, W_ARMG),
            (AT_TUCH, W_ARMG),
            (AT_WEAP, W_ARMG),
            (AT_KICK, W_ARMF),
            (AT_BUTT, W_ARMH),
            (AT_HUGS, W_ARMC | W_ARMG),
            (AT_BITE, WornSlots::empty()),
            (AT_STNG, WornSlots::empty()),
            (AT_ENGL, WornSlots::empty()),
            (AT_TENT, WornSlots::empty()),
        ] {
            assert_eq!(attack_protection(kind), slots, "{kind:?}");
        }
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from uhitm.c, hack.c and weapon.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The hero fighting monsters hand to hand (`uhitm.c`), with the bonuses of
//! strength and skill (`weapon.c`).
//!
//! C: uhitm.c

use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::combat::monster_attacks_monster::attack_protection;
use crate::combat::monster_missiles::exclamation;
use crate::game::Hero;
use crate::game::{Game, HeroExtras, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::HAND;
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::monster::death::XKILL_NOMSG;
use crate::monster::movement::{MonsterMove, NO_TRAP_FLAGS};
use crate::monster::traits::Creature;
use crate::object::erosion::ErosionType;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{an, capitalized, verb_tense};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::sign_of;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::AttackKind;
use nethack_data::tables::DamageType;
use nethack_data::tables::SkillKind;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;
use nethack_data::tables::{Attack, MonsterType};

/// C: A_LAWFUL
const LAWFUL: i8 = 1;

/// How the hero hits with something.
/// C: enum hmon_atkmode_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BlowKind {
    /// C: HMON_MELEE
    Melee,
    /// C: HMON_THROWN
    Thrown,
    /// C: HMON_KICKED
    Kicked,
    /// C: HMON_APPLIED
    Applied,
    /// C: HMON_DRAGGED
    Dragged,
}

/// What comes of hitting a monster with a lance while riding.
/// C: joust()'s result
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Joust {
    Hits,
    BreaksLance,
}

/// What C works out about a blow as it goes.
/// C: struct _hitmon_data
struct Blow {
    kind: BlowKind,
    damage: i32,
    die_roll: i32,
    /// 0 for one hit, else the first or second of two.
    /// C: twohits
    hand: u8,
    target: MonsterType,
    uses_skill: bool,
    trains_skill: bool,
    silver_rings: i32,
    silver: bool,
    silver_object: bool,
    light: bool,
    /// The hit was already told of.
    /// C: hittxt
    reported: bool,
    /// C: get_dmg_bonus
    has_bonus: bool,
    poisoned: bool,
    /// A wet towel dries.
    /// C: dryit
    dries: bool,
    name: String,
    /// How a riding hero hits with a lance, if with all its force.
    /// C: jousting
    joust: Option<Joust>,
    /// The attack is over, and the monster is alive or not.
    /// C: doreturn, retval
    outcome: Option<bool>,
}

impl Game {
    /// The hero attacks `monster`, or stops for it; false if they may move
    /// into its place after all.
    /// C: uhitm.c:do_attack()
    pub(crate) fn hero_attacks(&mut self, monster: MonsterId) -> bool {
        // This section of code provides protection against accidentally hitting
        // peaceful (like '@') and tame (like 'd') monsters.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if self.is_safe_monster(monster)
            && !self.context.action.force_fight
            && !self
                .hero_extras
                .wields_artifact(&self.objects, ART_STORMBRINGER)
        {
            // There are some additional considerations: this won't work if in a
            // shop or Punished or you miss a random roll or if you can walk
            // thru walls and your pet cannot (KAA) or if your pet is a long
            // worm with a tail.
            let hero = self.hero.position;
            let refuses = self.hero_extras.worn.ball.is_some()
                || self.rng.below(7) == 0
                || (t.index == i32::from(PM_LONG_WORM.0)
                    && self.monsters.get(monster).worm_number != 0)
                || (self.level.terrain_at(hero.x, hero.y).is_obstructed() && !t.passes_walls());
            // Only check for in-shop if don't already have reason to stop.
            let refuses = refuses
                || self
                    .level
                    .in_rooms(x, y, Some(crate::dungeon::level::RoomKind::Shop))
                    .into_iter()
                    .any(|room| {
                        self.shop_resident(room)
                            .is_some_and(|shopkeeper| self.in_own_shop(shopkeeper))
                    });
            let m = self.monsters.get(monster);
            if refuses {
                if m.is_shopkeeper
                    && !self.context.action.travel
                    && self.context.action.run_mode == 0
                    && self.can_spot_monster(monster)
                {
                    self.pay_command();
                    return true;
                }
                if m.tameness != 0 {
                    let turns = self.rng.roll(6);
                    self.monster_flees(monster, turns, false, false);
                }
                let name = capitalized(self.monster_name_your(monster));
                self.you(&format!("stop.  {name} is in the way!"));
                self.end_running(true);
                return true;
            }
            if m.frozen_timeout != 0 || m.is_helpless() || (t.speed == 0 && self.rng.below(6) != 0)
            {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} doesn't seem to move!"));
                self.end_running(true);
                return true;
            }
            return false;
        }

        // Possibly set in attack_checks; examined in known_hitum, called via
        // hitum or hmonas below.
        self.context.fight_state.bloodthirsty = false;
        let hero = self.hero.position;
        let (target_x, target_y) = (hero.x + self.hero.dx as i16, hero.y + self.hero.dy as i16);
        // Attack_checks() used to use <u.ux+u.dx,u.uy+u.dy> directly, now it
        // uses bhitpos instead.
        self.context.projectile_position = Coord {
            x: target_x,
            y: target_y,
        };
        self.context.not_on_head = (target_x, target_y) != (x, y);
        if self.attack_is_stopped(monster, self.hero_extras.worn.weapon) {
            return true;
        }
        let you = self.creature_type(Creature::Hero);
        if self.hero.is_polymorphed() && you.has_no_attacks() {
            // Certain "pacifist" monsters don't attack.
            self.you("have no way to attack monsters physically.");
            self.monsters.get_mut(monster).strategy &= !STRAT_WAITMASK;
        } else if !self.check_capacity(Some("You cannot fight while so heavily loaded."))
            // Consume extra nutrition during combat; maybe pass out.
            && !self.overexertion()
        {
            if self.hero.two_weapon && !self.can_two_weapon() {
                self.stop_two_weapon();
            }
            if self.hero_extras.wielding_non_weapon {
                self.hero_extras.wielding_non_weapon = false;
                if self.flags.verbose {
                    self.report_bashing();
                }
            }
            self.exercise(A_STR, true); // You're exercising muscles.
            // Andrew@orca: prevent unlimited pick-axe attacks.
            self.hero_wipe_engraving(3);
            let m = self.monsters.get(monster);
            // Is the 'it moved' a leprechaun dodging?
            if t.symbol == S_LEPRECHAUN
                && m.frozen_timeout == 0
                && !m.is_helpless()
                && !m.confused
                && m.can_see
                && self.rng.below(7) == 0
                && (self.move_monster(monster, false) == MonsterMove::Died
                    || (
                        self.monsters.get(monster).position.x,
                        self.monsters.get(monster).position.y,
                    ) != (target_x, target_y))
            {
                self.you("miss wildly and stumble forwards.");
                return false;
            }
            if self.hero.is_polymorphed() {
                self.hero_attacks_in_form(monster);
            } else {
                self.hero_strikes(monster, &you.attacks[0]);
            }
            self.monsters.get_mut(monster).strategy &= !STRAT_WAITMASK;
        }
        // See comment in attack_checks(). We only need to check for this if we
        // did an attack_checks() and it returned 0 (it's okay to attack), and
        // the monster didn't evade.
        // Upstream bug UB-071 (docs/upstream-bugs.md): bug-compatible with C,
        // which marks the spot next to where the hero is now, even if the
        // attack teleported the hero.
        let (x, y) = (
            self.hero.position.x + self.hero.dx as i16,
            self.hero.position.y + self.hero.dy as i16,
        );
        if self.context.action.force_fight
            && !self.monsters.get(monster).is_dead()
            && !self.can_spot_monster(monster)
            && crate::dungeon::level::is_on_map(x, y)
            && !crate::display::glyph_is_invisible(
                self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph,
            )
            && !self.hero.is_engulfed_by(monster)
        {
            self.map_invisible(x, y);
        }
        true
    }

    /// C: uhitm.c:do_attack()
    fn report_bashing(&mut self) {
        if let Some(weapon) = self.hero_extras.worn.weapon {
            let what = self.your_object_name(weapon);
            self.you(&format!("begin bashing monsters with {what}."));
        } else if !self.creature_type(Creature::Hero).cant_wield() {
            let verb = if self.hero_extras.role.species == PM_MONK {
                "striking"
            } else {
                "bashing"
            };
            let how = if self.hero_extras.worn.gloves.is_some() {
                "gloved"
            } else {
                "bare"
            };
            let hands = plural(self.hero.body_part(&self.catalog, HAND));
            self.you(&format!("begin {verb} monsters with your {how} {hands}."));
        }
    }

    /// Fighting makes the hero hungry, and may exhaust them; true if they
    /// faint.
    /// C: hack.c:overexertion()
    pub(crate) fn overexertion(&mut self) -> bool {
        /// C: HVY_ENCUMBER
        const HEAVILY_ENCUMBERED: i32 = 3;
        self.get_hungry();
        if self.clock.moves % 3 != 0 && self.near_capacity() >= HEAVILY_ENCUMBERED {
            self.overexert_hit_points();
        }
        self.context.multi_turn < 0
    }

    /// Whether something keeps the hero from attacking `monster`.
    /// C: uhitm.c:attack_checks()
    pub(crate) fn attack_is_stopped(
        &mut self,
        monster: MonsterId,
        weapon: Option<ObjectId>,
    ) -> bool {
        // If you're close enough to attack, alert any waiting monster.
        self.monsters.get_mut(monster).strategy &= !STRAT_WAITMASK;
        if self.hero.is_engulfed_by(monster) {
            return false;
        }
        if self.context.action.force_fight {
            // Do this in the caller, after we checked that the monster didn't
            // die from the blow.
            return false;
        }
        // Cache the shown glyph; cases which might change it (by placing or
        // removing 'remembered, unseen monster' glyph or revealing a mimic)
        // always return without further reference to this.
        let at = self.context.projectile_position;
        let glyph = self.glyph_at(at.x, at.y);
        let warned = crate::interface::pick_position::glyph_is_warning(glyph);
        let marked = crate::display::glyph_is_invisible(glyph);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let (undetected, fleeing) = (m.undetected, m.fleeing);
        let mimicking = m.appearance_kind() != APPEARANCE_NOTHING;
        let sticky = t.has_damage_type(AD_STCK);
        let protected = self.hero.protected_from_shape_changers();
        // Put up an invisible monster marker, and waste a turn.
        if !self.can_spot_monster(monster)
            && !warned
            && !marked
            && !(!self.hero.blind() && undetected && t.hides_under())
        {
            self.print_message("Wait!  There's something there you can't see!");
            self.map_invisible(at.x, at.y);
            // If it was an invisible mimic, treat it as if we stumbled onto a
            // visible mimic.
            if mimicking && !protected {
                // Applied pole-arm attack is too far to get stuck.
                if self.hero.stuck_to.is_none()
                    && !fleeing
                    && sticky
                    && self.monsters.monster_next_to_hero(&self.hero, monster)
                {
                    self.hero.set_stuck_to(&mut self.display, Some(monster));
                }
            }
            self.wake_up(monster, true); // Always necessary; also un-mimics mimics.
            return true;
        }
        if mimicking && !protected && !self.senses_monster(monster) && !warned {
            // If a hidden mimic was in a square where a player remembers some
            // (probably different) unseen monster, the player is in luck--he
            // attacks it even though it's hidden.
            if marked {
                self.reveal_mimic(monster);
                return false;
            }
            self.stumble_onto_mimic(monster);
            return true;
        }
        if undetected
            && !self.can_see_monster(monster)
            && !warned
            && (t.hides_under() || t.symbol == S_EEL)
        {
            let m = self.monsters.get_mut(monster);
            m.undetected = false;
            m.sleeping = false;
            self.update_location(x, y);
            if marked {
                self.reveal_mimic(monster);
                return false;
            }
            if !self.telepathy_senses_monster(monster) && !self.hero.detect_monsters() {
                self.report_hidden_monster(monster);
                return true;
            }
        }
        // Make sure to wake up a monster from the above cases if the hero can
        // sense that the monster is there.
        let m = self.monsters.get(monster);
        if (m.undetected || m.appearance_kind() != APPEARANCE_NOTHING)
            && self.senses_monster(monster)
        {
            self.monsters.get_mut(monster).undetected = false;
            self.wake_up(monster, true);
        }
        if self.flags.confirm
            && self.monsters.get(monster).peaceful
            && !self.hero.confusion()
            && !self.hero.hallucination()
            && !self.hero.stunned()
        {
            // Intelligent chaotic weapon-wielding centaurs etc.
            if weapon.is_some_and(|w| {
                ArtifactNumber(self.objects.get(w).artifact as i16) == ART_STORMBRINGER
            }) {
                self.context.fight_state.bloodthirsty = true;
                return false;
            }
            if self.can_spot_monster(monster) {
                let name = self.monster_name(monster);
                let question = format!("Really attack {name}?");
                if !self.ask_if(crate::flags::PARANOID_HIT, &question) {
                    self.context.action.hero_moved = false;
                    return true;
                }
            }
        }
        false
    }

    /// The hero finds hidden `monster` by bumping into it.
    /// C: uhitm.c:attack_checks()
    fn report_hidden_monster(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y, tame) = (m.position.x, m.position.y, m.tameness != 0);
        let name = self.monster_name_called(monster);
        let unseen = name == "it";
        let top = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        if !self.hero.blind() && self.hero.hallucination() {
            let kind = if tame { "tame" } else { "wild" };
            let (what, how) = if unseen {
                ("creature", "is present")
            } else {
                (name.as_str(), "appears")
            };
            self.print_message(&format!("A {kind} {what} {how}!"));
        } else if self.hero.blind() || (self.is_pool(x, y) && !self.underwater()) {
            self.print_message("Wait!  There's a hidden monster there!");
        } else if let Some(object) = top {
            let what = if unseen {
                "something".to_owned()
            } else {
                an(&name)
            };
            let place = self.full_object_name(object);
            self.print_message(&format!("Wait!  There's {what} hiding under {place}!"));
        }
    }

    /// The hero bumps into what turns out to be a mimic.
    /// C: uhitm.c:stumble_onto_mimic()
    pub(crate) fn stumble_onto_mimic(&mut self, monster: MonsterId) {
        self.report_mimic(monster, true);
        self.reveal_mimic(monster);
        let m = self.monsters.get(monster);
        let (x, y, fleeing) = (m.position.x, m.position.y, m.fleeing);
        if self.hero.stuck_to.is_none()
            && !fleeing
            && self.monsters.monster_type_of(&self.catalog, monster).has_damage_type(AD_STCK)
            // Must be adjacent; attack via polearm could be from farther away.
            && self.monsters.monster_next_to_hero(&self.hero, monster)
        {
            self.hero.set_stuck_to(&mut self.display, Some(monster));
        }
        self.wake_up(monster, false); // Clears mimicking.
        // If hero is blind, wakeup() won't display the monster even though
        // it's no longer concealed.
        if !self.can_spot_monster(monster)
            && !crate::display::glyph_is_invisible(
                self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph,
            )
        {
            self.map_invisible(x, y);
        }
    }

    /// Says what hidden mimic `monster` is, perhaps with "Wait!" if `waits`.
    /// C: uhitm.c:that_is_a_mimic()
    pub(crate) fn report_mimic(&mut self, monster: MonsterId, waits: bool) {
        let m = self.monsters.get(monster).clone();
        let shape = m.appearance_kind();
        if self.hero.blind() {
            let what = if !self.hero.has_property(TELEPAT) {
                "a monster".to_owned() // With default format.
            } else if shape == APPEARANCE_MONSTER {
                self.a_monster_name(monster) // Differs from what was sensed.
            } else {
                return;
            };
            let wait = if waits { "Wait!  " } else { "" };
            self.print_message(&format!("{wait}That's {what}!"));
            return;
        }
        let glyph = self.glyph_at(m.position.x, m.position.y);
        let start = if crate::display::glyph_is_map_symbol(glyph) {
            if shape == APPEARANCE_FURNITURE {
                let symbol = crate::display::glyph_map_symbol(glyph);
                let what = nethack_data::tables::DEFSYMS[symbol as usize]
                    .explanation
                    .unwrap_or_default();
                format!("That {what} actually is")
            } else {
                "Wait!  That's".to_owned()
            }
        } else if crate::interface::pick_position::glyph_is_object(glyph) {
            let (object, fake) = self.object_from_map(m.position, glyph);
            let name = if self.objects.get(object).kind == STRANGE_OBJECT {
                "strange object".to_owned()
            } else {
                self.simple_object_names(object)
            };
            let that = if self.objects.is_plural(&self.catalog, object) {
                "Those"
            } else {
                "That"
            };
            let are = self.objects.object_tense(&self.catalog, object, "are");
            if fake {
                self.delete_shown_object(object);
            }
            format!("{that} {name} {are}")
        } else if crate::display::glyph_is_monster(glyph) {
            let species =
                crate::display::glyph_species(glyph).expect("glyph_is_monster() checked the glyph");
            let shown = &self.catalog.monster_types[species.index()];
            let name = crate::monster::names::species_name(shown, m.female);
            format!("Wait!  That {name} is really")
        } else {
            "Wait!  That's".to_owned()
        };
        let what = if m.invisible && !self.hero.has_property(SEE_INVIS) {
            "a monster".to_owned()
        } else if shape == APPEARANCE_MONSTER {
            self.monster_name_with(
                monster,
                crate::monster::names::Article::A,
                None,
                crate::monster::names::EXACT_NAME,
                true,
            )
        } else if self.monsters.monster_type_of(&self.catalog, monster).symbol == S_MIMIC
            && matches!(shape, APPEARANCE_OBJECT | APPEARANCE_FURNITURE)
            && (m.sleeping || m.frozen_timeout != 0)
        {
            self.monster_name_with(
                monster,
                crate::monster::names::Article::A,
                Some("sleeping"),
                crate::monster::names::NameSuppression::empty(),
                false,
            )
        } else {
            self.a_monster_name(monster)
        };
        let start = match start.strip_prefix("Wait!  ") {
            Some(rest) if !waits => rest,
            _ => &start,
        };
        self.print_message(&format!("{start} {what}!"));
    }

    /// It is unchivalrous for knights to attack the defenseless or from
    /// behind, and for samurai to attack the peaceful.
    /// C: uhitm.c:check_caitiff()
    pub(crate) fn check_dishonor(&mut self, monster: MonsterId) {
        if self.hero.alignment.record <= -10 {
            return;
        }
        let m = self.monsters.get(monster);
        let (helpless, peaceful) = (m.is_helpless(), m.peaceful);
        let flees = m.fleeing && !m.deserves_retaliation;
        if self.hero_extras.role.species == PM_KNIGHT
            && self.hero.alignment.kind == LAWFUL
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_undead()
            && (helpless || flees)
        {
            self.you("caitiff!");
            self.adjust_alignment(-1);
        } else if self.hero_extras.role.species == PM_SAMURAI && peaceful {
            // Attacking peaceful creatures is bad for the samurai's giri.
            self.you("dishonorably attack the innocent!");
            self.adjust_alignment(-1);
        }
    }

    /// The hero's bonus to hit for strength, dexterity and inexperience.
    /// C: weapon.c:abon()
    /// C macro: attrib.h:STR18()
    pub(crate) fn attribute_to_hit_bonus(&self) -> i32 {
        if self.hero.is_polymorphed() {
            return self.adjusted_level(&self.creature_type(Creature::Hero)) - 3;
        }
        const fn strength18(x: i32) -> i32 {
            18 + x
        }
        let strength = i32::from(self.current_attribute(A_STR));
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let mut bonus = if strength < 6 {
            -2
        } else if strength < 8 {
            -1
        } else if strength < 17 {
            0
        } else if strength < strength18(50) {
            1 // Up to 18/49.
        } else if strength < strength18(100) {
            2
        } else {
            3
        };
        // Game tuning kludge: make it a bit easier for a low level character to
        // hit.
        if self.hero.experience_level < 3 {
            bonus += 1;
        }
        bonus
            + match dexterity {
                ..4 => -3,
                4..6 => -2,
                6..8 => -1,
                8..14 => 0,
                _ => dexterity - 14,
            }
    }

    /// The skill that counts for hitting with `weapon`, and the level of it.
    fn fighting_skill(&self, weapon: Option<ObjectId>) -> (SkillKind, i8) {
        let own = self.objects.weapon_type(&self.catalog, weapon);
        // Use two weapon skill only if attacking with one of the wielded
        // weapons.
        let both = self.hero.two_weapon
            && (weapon == self.hero_extras.worn.weapon
                || weapon == self.hero_extras.worn.swap_weapon);
        if both {
            let level = self
                .hero
                .skill_level(P_TWO_WEAPON_COMBAT)
                .min(self.hero.skill_level(own));
            (P_TWO_WEAPON_COMBAT, level)
        } else if own == P_NONE {
            (P_NONE, P_UNSKILLED)
        } else {
            (own, self.hero.skill_level(own))
        }
    }

    /// The hero's bonus to hit with `weapon`, for skill.
    /// C: weapon.c:weapon_hit_bonus()
    pub(super) fn skill_to_hit_bonus(&self, weapon: Option<ObjectId>) -> i32 {
        let (skill, level) = self.fighting_skill(weapon);
        let mut bonus = if skill == P_NONE {
            0
        } else if skill == P_TWO_WEAPON_COMBAT {
            match level {
                P_BASIC => -7,
                P_SKILLED => -5,
                P_EXPERT => -3,
                _ => -9,
            }
        } else if skill == P_BARE_HANDED_COMBAT {
            //        b.h. m.a.
            // unskl:  +1  n/a
            // basic:  +1   +3
            // skild:  +2   +4
            // exprt:  +2   +5
            // mastr:  +3   +6
            // grand:  +3   +7
            let level = i32::from(level.max(P_UNSKILLED)) - 1; // Unskilled => 0.
            (level + 2)
                * if self.hero_extras.knows_martial_arts() {
                    2
                } else {
                    1
                }
                / 2
        } else {
            match level {
                P_BASIC => 0,
                P_SKILLED => 2,
                P_EXPERT => 3,
                _ => -4,
            }
        };
        // KMH -- It's harder to hit while you are riding.
        if self.hero.steed.is_some() {
            bonus -= match self.hero.skill_level(P_RIDING) {
                P_BASIC => 1,
                P_SKILLED | P_EXPERT => 0,
                _ => 2,
            };
            if self.hero.two_weapon {
                bonus -= 2;
            }
        }
        bonus
    }

    /// The hero's bonus to damage with `weapon`, for skill.
    /// C: weapon.c:weapon_dam_bonus()
    fn skill_damage_bonus(&self, weapon: Option<ObjectId>) -> i32 {
        let (skill, level) = self.fighting_skill(weapon);
        let mut bonus = if skill == P_NONE {
            0
        } else if skill == P_TWO_WEAPON_COMBAT {
            match level {
                P_BASIC => -1,
                P_SKILLED => 0,
                P_EXPERT => 1,
                _ => -3,
            }
        } else if skill == P_BARE_HANDED_COMBAT {
            //        b.h. m.a.
            // unskl:   0  n/a
            // basic:  +1   +3
            // skild:  +1   +4
            // exprt:  +2   +6
            // mastr:  +2   +7
            // grand:  +3   +9
            let level = i32::from(level.max(P_UNSKILLED)) - 1; // Unskilled => 0.
            (level + 1)
                * if self.hero_extras.knows_martial_arts() {
                    3
                } else {
                    1
                }
                / 2
        } else {
            match level {
                P_BASIC => 0,
                P_SKILLED => 1,
                P_EXPERT => 2,
                _ => -2,
            }
        };
        // KMH -- Riding gives some thrusting damage.
        if self.hero.steed.is_some() && skill != P_TWO_WEAPON_COMBAT {
            bonus += match self.hero.skill_level(P_RIDING) {
                P_SKILLED => 1,
                P_EXPERT => 2,
                _ => 0,
            };
        }
        bonus
    }

    /// What the hero must roll less than on a d20 to hit `monster`, and the
    /// part of it that a monk loses for wearing a suit. `first` is for the
    /// first attack of the turn.
    /// C: uhitm.c:find_roll_to_hit()
    pub(crate) fn roll_to_hit(
        &mut self,
        monster: MonsterId,
        attack_kind: AttackKind,
        weapon: Option<ObjectId>,
        first: bool,
    ) -> (i32, i32) {
        let luck = self.luck();
        let mut bonus = 1
            + self.attribute_to_hit_bonus()
            + self.monster_armor_class(monster)
            + i32::from(self.hero.to_hit_bonus)
            + sign_of(luck) * ((luck.abs() + 2) / 3)
            + if self.hero.is_polymorphed() {
                i32::from(self.creature_type(Creature::Hero).level)
            } else {
                self.hero.experience_level
            };
        // Some actions should occur only once during multiple attacks.
        if first {
            self.check_dishonor(monster);
        }
        // Adjust vs. (and possibly modify) monster state.
        let m = self.monsters.get(monster);
        bonus += 2 * (i32::from(m.stunned) + i32::from(m.fleeing) + i32::from(m.sleeping));
        if !m.can_move {
            bonus += 4;
        }
        // Role/race adjustments.
        let mut penalty = 0;
        if self.hero_extras.role.species == PM_MONK && !self.hero.is_polymorphed() {
            if self.hero_extras.worn.body_armor.is_some() {
                penalty = self.hero_extras.role.spell_armor;
                bonus -= penalty;
            } else if self.hero_extras.worn.weapon.is_none()
                && self.hero_extras.worn.shield.is_none()
            {
                bonus += self.hero.experience_level / 3 + 2;
            }
        }
        let elven = self.hero_counts_as(PM_ELF, nethack_data::tables::MonsterType::is_elf);
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_orc()
            && elven
        {
            bonus += 1;
        }
        // Encumbrance: If a lot of luggage, your to hit is adjusted.
        let load = self.near_capacity();
        if load != 0 {
            bonus -= load * 2 - 1;
        }
        if self.hero.trap_turns != 0 {
            bonus -= 3;
        }
        // Weapon applicable for AT_WEAP and AT_CLAW; martial arts for kicks.
        if matches!(attack_kind, AT_WEAP | AT_CLAW) {
            if let Some(weapon) = weapon {
                bonus += self.weapon_to_hit(weapon, Creature::Monster(monster));
            }
            bonus += self.skill_to_hit_bonus(weapon);
        } else if attack_kind == AT_KICK && self.hero_extras.knows_martial_arts() {
            bonus += self.skill_to_hit_bonus(None);
        }
        (bonus, penalty)
    }

    /// The hero hits `monster` with one weapon or two; true if it lives.
    /// C: uhitm.c:hitum()
    fn hero_strikes(&mut self, monster: MonsterId, attack: &Attack) -> bool {
        // Cleaver attacks three spots, 'mon' and one on either side of 'mon';
        // it can't be part of dual-wielding but we guard against that anyway;
        // cleave return value reflects status of primary target ('mon').
        if self.hero_extras.wields_artifact(&self.objects, ART_CLEAVER)
            && !self.hero.two_weapon
            && !self.hero.swallowed
            && self.hero.stuck_to.is_none()
            && self.hero.current_species != PM_GRID_BUG
        {
            return self.hero_cleaves(monster, attack);
        }
        let weapon = self.hero_extras.worn.weapon;
        let second = if self.hero.two_weapon {
            self.hero_extras.worn.swap_weapon
        } else {
            None
        };
        let at = self.context.projectile_position;
        let deaths = self.hero.deaths;
        // 0: single hit, 1: first of two hits; affects strength bonus and
        // silver rings; known_hitum() -> hmon() -> hmon_hitmon() will copy
        // gt.twohits into struct _hitmon_data hmd.twohits.
        let twice = if weapon.is_some() {
            self.hero.two_weapon
        } else {
            self.hero.punches_twice(&self.hero_extras, &mut self.rng)
        };
        self.context.fight_state.hand = u8::from(twice);
        let kind = attack.kind;
        let (needed, penalty) = self.roll_to_hit(monster, kind, weapon, true);
        self.monsters
            .maybe_unparalyze_monster(&mut self.rng, monster);
        let roll = self.rng.roll(20);
        let mut hit = needed > roll || self.hero.swallowed;
        if needed > roll {
            self.exercise(A_DEX, true);
        }
        // Bhitpos is set up by caller.
        let mut alive =
            self.hero_lands_blow(monster, weapon, &mut hit, needed + penalty, attack, roll);
        let destroyed = weapon.is_some() && self.hero_extras.worn.weapon.is_none();
        self.monster_responds_to_hero(
            monster,
            self.hero_extras.worn.weapon,
            hit,
            alive,
            AT_WEAP,
            destroyed,
        );
        // Second attack for two-weapon combat; won't occur if Stormbringer
        // overrode confirmation (assumes Stormbringer is primary weapon) or if
        // hero became paralyzed by passive counter-attack or if monster was
        // killed or knocked to different location.
        if twice
            && !(self.context.fight_state.bloodthirsty
                || self.context.multi_turn < 0
                || self.hero.deaths > deaths // Killed and life-saved.
                || !alive
                || self.level.monster_at_position(at.x, at.y) != Some(monster))
        {
            self.context.fight_state.hand = 2; // Second of 2 hits.
            let other = self.hero_extras.worn.swap_weapon;
            let (needed, penalty) = self.roll_to_hit(monster, kind, other, false);
            self.monsters
                .maybe_unparalyze_monster(&mut self.rng, monster);
            let roll = self.rng.roll(20);
            let mut hit = needed > roll || self.hero.swallowed;
            alive = self.hero_lands_blow(monster, second, &mut hit, needed + penalty, attack, roll);
            // Second passive counter-attack only occurs if second attack hits.
            if hit {
                let destroyed = second.is_some() && self.hero_extras.worn.swap_weapon.is_none();
                self.monster_responds_to_hero(monster, second, hit, alive, AT_WEAP, destroyed);
            }
        }
        self.context.fight_state.hand = 0;
        alive
    }

    /// The hero swings Cleaver at `target` and whoever is on either side of it;
    /// true if it lives.
    /// C: uhitm.c:hitum_cleave()
    fn hero_cleaves(&mut self, target: MonsterId, attack: &Attack) -> bool {
        let (dx, dy) = (self.hero.dx, self.hero.dy);
        let Some(toward) = crate::command::direction_from_delta(dx, dy) else {
            self.impossible("hitum_cleave: unknown target direction");
            return true;
        };
        // Swings are delivered in alternate directions.
        let clockwise = self.context.fight_state.cleaves_clockwise;
        let step = if clockwise { 1 } else { 7 };
        // So that the first step points next to the primary target.
        let mut i = (toward + 2 * (8 - step)) % 8;
        let deaths = self.hero.deaths;
        let at = self.context.projectile_position;
        let not_on_head = self.context.not_on_head;
        let hero = self.hero.position;
        // The first attack might kill the primary target.
        for _ in 0..3 {
            i = (i + step) % 8;
            let (x, y) = (
                hero.x + i16::from(crate::command::XDIR[i]),
                hero.y + i16::from(crate::command::YDIR[i]),
            );
            if !crate::dungeon::level::is_on_map(x, y) {
                continue;
            }
            let Some(monster) = self.level.monster_at_position(x, y) else {
                self.unmap_invisible(x, y);
                continue;
            };
            let weapon = self.hero_extras.worn.weapon;
            let kind = attack.kind;
            let (needed, penalty) = self.roll_to_hit(monster, kind, weapon, true);
            self.monsters
                .maybe_unparalyze_monster(&mut self.rng, monster);
            let roll = self.rng.roll(20);
            let mut hit = needed > roll;
            self.context.projectile_position = nethack_data::support::coord::Coord { x, y };
            let m = self.monsters.get(monster);
            self.context.not_on_head = m.position != (Coord { x, y });
            self.hero_lands_blow(monster, weapon, &mut hit, needed + penalty, attack, roll);
            let alive = !self.monsters.get(monster).is_dead();
            let weapon = self.hero_extras.worn.weapon;
            self.monster_responds_to_hero(monster, weapon, hit, alive, AT_WEAP, weapon.is_none());
            // Stop attacking if weapon is gone or the hero got paralyzed or
            // killed (and then life-saved) by passive counter-attack.
            if weapon.is_none() || self.context.multi_turn < 0 || self.hero.deaths > deaths {
                break;
            }
        }
        self.context.fight_state.cleaves_clockwise = !clockwise; // Alternate.
        self.context.projectile_position = at;
        self.context.not_on_head = not_on_head;
        !self.monsters.get(target).is_dead()
    }

    /// The hero's blow at `monster` with `weapon` lands if `hit`; true if the
    /// monster lives. `needed` is what would have hit without a penalty.
    /// C: uhitm.c:known_hitum()
    pub(super) fn hero_lands_blow(
        &mut self,
        monster: MonsterId,
        weapon: Option<ObjectId>,
        hit: &mut bool,
        needed: i32,
        attack: &Attack,
        roll: i32,
    ) -> bool {
        if self.context.fight_state.bloodthirsty && self.flags.verbose {
            // This may need to be generalized if weapons become able to drive
            // user into attacking.
            self.your("bloodthirsty blade attacks!");
        }
        if !*hit {
            self.hero_misses(monster, attack, needed > roll);
            return true;
        }
        let cuts = weapon.is_some_and(|w| {
            self.objects.is_blade(&self.catalog, w) || self.objects.is_axe(&self.catalog, w)
        });
        let before = self.monsters.get(monster).hit_points;
        let weapon_hits = self.hero.conduct.weapon_hits;
        // KMH, conduct.
        if weapon.is_some_and(|w| {
            self.objects.get(w).class == WEAPON_CLASS
                || self.objects.is_weapon_or_tool(&self.catalog, w)
        }) {
            self.hero.conduct.weapon_hits += 1;
        }
        // We hit the monster; be careful: it might die or be knocked into a
        // different location.
        let at = self.context.projectile_position;
        let m = self.monsters.get(monster);
        self.context.not_on_head = m.position != (Coord { x: at.x, y: at.y });
        let alive = self.hero_hits_monster(monster, weapon, BlowKind::Melee, roll);
        if alive {
            // Monster still alive.
            let m = self.monsters.get(monster);
            if self.rng.below(25) == 0
                && m.hit_points < m.max_hit_points / 2
                && !self.hero.is_engulfed_by(monster)
            {
                // Maybe should regurgitate if swallowed?
                let turns = if self.rng.below(3) == 0 {
                    self.rng.roll(100)
                } else {
                    0
                };
                self.monster_flees(monster, turns, false, true);
                if self.hero.stuck_to == Some(monster)
                    && !self.hero.swallowed
                    && !self.creature_type(Creature::Hero).sticks()
                {
                    self.hero.set_stuck_to(&mut self.display, None);
                }
            }
            // Vorpal Blade hit converted to miss; could be headless monster or
            // worm tail.
            if self.monsters.get(monster).hit_points == before {
                *hit = false;
                // A miss does not break conduct.
                self.hero.conduct.weapon_hits = weapon_hits;
            }
            if self.monsters.get(monster).worm_number != 0 && *hit {
                self.cut_worm(monster, at, cuts);
            }
        }
        alive
    }

    /// The hero misses `monster`, for the armor if `would_have_hit`.
    /// C: uhitm.c:missum()
    pub(crate) fn hero_misses(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        would_have_hit: bool,
    ) {
        if would_have_hit {
            // Monk is missing due to penalty for wearing suit.
            self.your("armor is rather cumbersome...");
        }
        if self.could_seduce(Creature::Hero, Creature::Monster(monster), Some(attack)) != 0 {
            let name = self.monster_name(monster);
            self.you(&format!("pretend to be friendly to {name}."));
        } else if self.can_spot_monster(monster) && self.flags.verbose {
            let name = self.monster_name(monster);
            self.you(&format!("miss {name}."));
        } else {
            self.you("miss it.");
        }
        if !self.monsters.get(monster).is_helpless() {
            self.wake_up(monster, true);
        }
    }

    /// The hero hits `monster` with `object`, or bare hands; true if it lives.
    /// C: uhitm.c:hmon()
    pub(crate) fn hero_hits_monster(
        &mut self,
        monster: MonsterId,
        object: Option<ObjectId>,
        kind: BlowKind,
        die_roll: i32,
    ) -> bool {
        let m = self.monsters.get(monster);
        let is_priest = m.is_priest;
        let anger_guards = m.peaceful
            && (is_priest
                || m.is_shopkeeper
                || self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .is_watch());
        let alive = self.resolve_blow(monster, object, kind, die_roll);
        if is_priest && self.rng.below(2) == 0 {
            self.god_strikes_for_priest(monster);
        }
        if anger_guards {
            let silent = self.hero.deaf();
            self.anger_guards(silent);
        }
        alive
    }

    /// C: uhitm.c:hmon_hitmon()
    /// C: uhitm.c:hmon_hitmon_pet()
    fn resolve_blow(
        &mut self,
        monster: MonsterId,
        object: Option<ObjectId>,
        kind: BlowKind,
        die_roll: i32,
    ) -> bool {
        let melee = kind == BlowKind::Melee;
        let w = &self.hero_extras.worn;
        // Not strictly 'unarmed', since armor counts too.
        let unarmed = w.weapon.is_none() && w.body_armor.is_none() && w.shield.is_none();
        let hand_to_hand = melee
            || (kind == BlowKind::Applied
                && w.weapon
                    .is_some_and(|w| self.objects.is_polearm(&self.catalog, w)));
        let mut blow = Blow {
            kind,
            damage: 0,
            die_roll,
            hand: if melee {
                self.context.fight_state.hand
            } else {
                0
            },
            target: self.monsters.monster_type_of(&self.catalog, monster),
            uses_skill: false,
            trains_skill: false,
            silver_rings: 0,
            silver: false,
            silver_object: false,
            light: false,
            reported: false,
            has_bonus: true,
            poisoned: false,
            dries: false,
            name: String::new(),
            joust: None,
            outcome: None,
        };
        self.work_out_blow(monster, object, hand_to_hand, &mut blow);
        // It may have been used up.
        let mut object = object.filter(|&o| self.objects.contains(o));
        if let Some(alive) = blow.outcome {
            return alive;
        }
        // Put weapon vs. monster type damage bonuses in above; put weapon
        // vs. attacker bonuses here.
        if blow.damage > 0 {
            self.add_damage_bonuses(object, &mut blow);
        }
        let (mut wears_off, mut resisted, mut deadly) = (false, false, false);
        if blow.poisoned {
            let object = object.expect("only objects are poisoned");
            (wears_off, resisted, deadly) = self.poison_blow(monster, object, &mut blow);
        }
        if blow.damage < 1 {
            let shade = self.monsters.get(monster).species == PM_SHADE;
            // Make sure that negative damage adjustment can't result in
            // inadvertently boosting the victim's hit points.
            blow.damage = i32::from(blow.has_bonus && !shade);
            if shade && !blow.reported && !matches!(kind, BlowKind::Thrown | BlowKind::Kicked) {
                // This gives "harmlessly passes through" feedback even when hero
                // doesn't see it happen; presumably sensed by touch?
                blow.reported = self.misses_shade(
                    Creature::Hero,
                    Creature::Monster(monster),
                    object,
                    false,
                    true,
                );
            }
        }
        let mut may_knock_back = false;
        let mut already_killed = false;
        if let Some(joust) = blow.joust {
            let lance = object.expect("only a lance jousts");
            already_killed = self.joust_hits(monster, lance, joust, &mut blow);
            if joust == Joust::BreaksLance {
                object = None;
            }
        } else if unarmed
            && blow.damage > 1
            && melee
            && object.is_none()
            && !self.hero.is_polymorphed()
        {
            // VERY small chance of stunning opponent if unarmed.
            already_killed = self.maybe_stagger(monster, &mut blow);
        } else if !unarmed
            && blow.damage > 1
            && melee
            && !self.hero.is_polymorphed()
            && !self.hero.two_weapon
            && self.hero_extras.worn.weapon.is_some()
        {
            may_knock_back = true;
        }
        if !already_killed
            && blow.joust.is_none()
            && matches!(kind, BlowKind::Melee | BlowKind::Applied)
            && blow.damage > 0
            && self.hero.conduct.weapon_hits <= 1
            && let Some(object) = object
            && (Some(object) == self.hero_extras.worn.weapon
                || (Some(object) == self.hero_extras.worn.swap_weapon && self.hero.two_weapon))
            && (self.objects.get(object).class == WEAPON_CLASS
                || self.objects.is_weapon_or_tool(&self.catalog, object))
        {
            self.log_first_weapon_hit(object);
        }
        let m = self.monsters.get_mut(monster);
        if !already_killed {
            m.hit_points -= blow.damage;
        }
        // Adjustments might have made tmp become less than what a level
        // draining artifact has already done to max HP.
        m.hit_points = m.hit_points.min(m.max_hit_points);
        let mut destroyed = m.is_dead();
        if self.monsters.get(monster).tameness != 0 && blow.damage > 0 {
            // Do this even if the pet is being killed (affects revival).
            self.abuse_pet(monster); // Reduces tameness.
            // Flee if still alive and still tame; if already suffering from
            // untimed fleeing, no effect, otherwise increases timed fleeing.
            if self.monsters.get(monster).tameness != 0 && !destroyed {
                let turns = 10 * self.rng.roll(blow.damage);
                self.monster_flees(monster, turns, false, false);
            }
        }
        if hand_to_hand {
            self.maybe_split_pudding(monster, object, &mut blow);
        }
        self.report_blow(monster, object, destroyed, &blow);
        if blow.dries {
            // Damaging non-shade with a wet towel.
            self.dry_a_towel(object.expect("only a wet towel dries"), -1, true);
        }
        if blow.silver {
            self.report_silver(monster, &blow);
        }
        if blow.light {
            self.report_light(monster, &blow);
        }
        // If a "no longer poisoned" message is coming, it will be last;
        // obj->opoisoned was cleared above and any message referring to
        // "poisoned <obj>" has now been given.
        if wears_off {
            blow.name = self.object_name_with_corpse(
                object.expect("only a poisoned object's poison wears off"),
            );
        }
        if resisted {
            let name = self.monster_name(monster);
            self.print_message_the(&format!("poison doesn't seem to affect {name}."));
        }
        if deadly {
            self.print_message_the("poison was deadly...");
            if !already_killed {
                self.hero_kills_monster(monster, XKILL_NOMSG);
            }
            destroyed = true;
        } else if destroyed && already_killed {
            // Being sent staggering killed it.
        } else if destroyed {
            // Corpse of a troll killed by Trollsbane will not revive.
            self.context.corpses_never_revive = blow.target.symbol == S_TROLL
                && object.is_some_and(|o| {
                    ArtifactNumber(self.objects.get(o).artifact as i16) == ART_TROLLSBANE
                });
            self.hero_killed(monster); // Takes care of most messages.
            self.context.corpses_never_revive = false;
        } else if self.hero.confusing_touch != 0 && hand_to_hand {
            self.confusing_touch_fades(monster);
            if !self.monsters.get(monster).confused
                && !self.monster_resists(monster, SPBOOK_CLASS, 0, false)
            {
                self.monsters.get_mut(monster).confused = true;
                let m = self.monsters.get(monster);
                if !m.stunned && !m.is_helpless() && self.can_see_monster(monster) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} appears confused."));
                }
            }
        }
        if wears_off {
            let name = blow.name.clone();
            let are = verb_tense(Some(&name), "are");
            self.your(&format!("{name} {are} no longer poisoned."));
        }
        // Staggering can take it to another level.
        if !destroyed && !self.monsters.get(monster).is_off_map() {
            self.wake_up(monster, true);
            if may_knock_back {
                let attack = self.creature_type(Creature::Hero).attacks[0];
                let mut flags = AttackOutcome::HIT;
                let knocked_back = self.attack_knocks_back(
                    Creature::Hero,
                    Creature::Monster(monster),
                    &attack,
                    &mut flags,
                    true,
                );
                destroyed = knocked_back && flags.contains(AttackOutcome::DEFENDER_DIED);
            }
        }
        !destroyed
    }

    /// The damage of the blow itself.
    /// C: uhitm.c:hmon_hitmon_do_hit()
    fn work_out_blow(
        &mut self,
        monster: MonsterId,
        object: Option<ObjectId>,
        hand_to_hand: bool,
        blow: &mut Blow,
    ) {
        let Some(object) = object else {
            self.strike_bare_handed(monster, blow);
            return;
        };
        let o = self.objects.get(object);
        let (class, lit) = (o.class, o.lit);
        // Stone missile does not hurt xorn or earth elemental, but doesn't
        // pass all the way through and continue on to some further target.
        if matches!(blow.kind, BlowKind::Thrown | BlowKind::Kicked)
            && matches!(
                self.objects.material(&self.catalog, object),
                GEMSTONE | MINERAL
            )
            && class != RING_CLASS
            && blow.target.passes_rocks()
        {
            let name = self.missile_name(object);
            self.report_missile(&name, monster, "hit", " but does no harm.");
            self.wake_up(monster, true);
            blow.outcome = Some(true);
            return;
        }
        // Remember obj's name since it might end up being destroyed and we'll
        // want to use it after that.
        blow.name = if self.objects.artifact_light(object) && lit {
            self.bare_artifact_name(object)
        } else {
            self.object_name_with_corpse(object)
        };
        if matches!(class, WEAPON_CLASS | GEM_CLASS)
            || self.objects.is_weapon_or_tool(&self.catalog, object)
        {
            self.strike_with_weapon(monster, object, hand_to_hand, blow);
        } else if class == POTION_CLASS {
            self.strike_with_potion(monster, object, blow);
        } else if blow.target.index == i32::from(PM_SHADE.0)
            && !matches!(
                self.objects.get(object).kind,
                BOULDER | HEAVY_IRON_BALL | IRON_CHAIN | MIRROR | CLOVE_OF_GARLIC
            )
            && self.objects.material(&self.catalog, object) != SILVER
        {
            blow.damage = 0;
        } else {
            self.strike_with_other_object(monster, object, blow);
        }
    }

    /// C: uhitm.c:hmon_hitmon_barehands()
    fn strike_bare_handed(&mut self, monster: MonsterId, blow: &mut Blow) {
        if blow.target.index == i32::from(PM_SHADE.0) {
            blow.damage = 0;
        } else {
            // Note: 1..2 or 1..4 can be substantially increased by strength
            // bonus or skill bonus, usually both.
            let sides = if self.hero_extras.knows_martial_arts() {
                4
            } else {
                2
            };
            blow.damage = self.rng.roll(sides);
            blow.uses_skill = true;
            blow.trains_skill = blow.damage > 1;
        }
        // Blessed gloves give bonuses when fighting 'bare-handed'. So do silver
        // rings. Note: rings are worn under gloves, so you don't get both
        // bonuses, and two silver rings don't give double bonus. When making
        // only one hit, both rings are checked (backwards compatibility =>
        // playability), but when making two hits, only the ring on the hand
        // making the attack is checked.
        let right = matches!(blow.hand, 0 | 1);
        let left = matches!(blow.hand, 0 | 2);
        let (bonus, seared_left, seared_right) = self.glove_or_ring_damage(monster, left, right);
        blow.damage += bonus;
        // Copy silverhit info back into struct _hitmon_data *hmd. (C counts one
        // ring even when both hit.)
        blow.silver_rings = i32::from(match blow.hand {
            0 => seared_left || seared_right,
            1 => seared_right,
            _ => seared_left,
        });
        blow.silver = blow.silver_rings > 0;
    }

    /// The bonus of gloves, or else of silver rings on the given hands, and
    /// which of those hurt `monster`.
    /// C: weapon.c:special_dmgval(), for the hero's hands
    pub(super) fn glove_or_ring_damage(
        &mut self,
        monster: MonsterId,
        left: bool,
        right: bool,
    ) -> (i32, bool, bool) {
        let mut bonus = 0;
        let hates_silver = self.creature_hates_silver(Creature::Monster(monster));
        if let Some(gloves) = self.hero_extras.worn.gloves {
            if self.objects.get(gloves).blessed && self.monsters.get(monster).hates_blessings() {
                bonus += self.rng.roll(4);
            }
            if self.objects.material(&self.catalog, gloves) == SILVER && hates_silver {
                bonus += self.rng.roll(20);
            }
            return (bonus, false, false);
        }
        let silver = |g: &Self, ring: Option<ObjectId>| {
            hates_silver && ring.is_some_and(|r| g.objects.material(&g.catalog, r) == SILVER)
        };
        let seared_left = left && silver(self, self.hero_extras.worn.left_ring);
        let seared_right = right && silver(self, self.hero_extras.worn.right_ring);
        if seared_left || seared_right {
            // Two silver rings don't give double silver damage.
            bonus += self.rng.roll(20);
        }
        (bonus, seared_left, seared_right)
    }

    /// C: uhitm.c:hmon_hitmon_weapon()
    fn strike_with_weapon(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        hand_to_hand: bool,
        blow: &mut Blow,
    ) {
        let thrown = !matches!(blow.kind, BlowKind::Melee);
        let is_ammo = self.objects.is_ammo(&self.catalog, object);
        let snickersnee =
            ArtifactNumber(self.objects.get(object).artifact as i16) == ART_SNICKERSNEE;
        // Is it not a melee weapon?
        let improper = self.objects.is_launcher(&self.catalog, object) // If you strike with a bow...
            // Or strike with a missile in your hand...
            || (!thrown && (self.objects.is_missile(&self.catalog, object) || is_ammo))
            // Or use a pole at short range and not mounted...
            || (!thrown
                && self.hero.steed.is_none()
                && self.objects.is_polearm(&self.catalog, object)
                && !snickersnee)
            // Or throw a missile without the proper bow...
            || (is_ammo
                && (blow.kind != BlowKind::Thrown
                    || !self.objects.ammo_and_launcher(&self.catalog, object, self.hero_extras.worn.weapon)));
        if improper {
            self.strike_improperly(monster, object, blow);
        } else {
            self.strike_properly(monster, object, hand_to_hand, blow);
        }
    }

    /// Then do only 1-2 points of damage and don't use or train weapon's skill.
    /// C: uhitm.c:hmon_hitmon_weapon_ranged()
    fn strike_improperly(&mut self, monster: MonsterId, object: ObjectId, blow: &mut Blow) {
        let shade = blow.target.index == i32::from(PM_SHADE.0);
        blow.damage = if shade && !self.objects.hurts_shades(&self.catalog, object) {
            0
        } else {
            self.rng.roll(2)
        };
        if self.objects.material(&self.catalog, object) == SILVER
            && self.creature_hates_silver(Creature::Monster(monster))
        {
            blow.silver = true;
            blow.silver_object = true;
            // If it will already inflict dmg, make it worse.
            let sides = if blow.damage != 0 { 20 } else { 10 };
            blow.damage += self.rng.roll(sides);
        }
        let o = self.objects.get(object);
        let (kind, quantity) = (o.kind, o.quantity);
        if blow.kind == BlowKind::Melee
            && self.hero_extras.worn.weapon == Some(object)
            && kind == BOOMERANG
            && {
                let luck = self.luck();
                self.rng.luck_adjusted(4, luck) == 4 - 1
            }
        {
            let name = self.monster_name(monster);
            let one_of = if quantity > 1 { "one of " } else { "" };
            let what = self.your_object_name(object);
            self.print_message(&format!(
                "As you hit {name}, {one_of}{what} breaks into splinters."
            ));
            if quantity <= 1 {
                self.weapon_slot_gone(W_WEP); // Set gu.unweapon.
            }
            self.use_up(object);
            blow.reported = true;
            if !shade {
                blow.damage += 1;
            }
        }
    }

    /// Whether the hero can strike `monster` from behind.
    /// C: uhitm.c:backstabbable()
    fn can_backstab(&self, monster: MonsterId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        !t.amorphous()
            && !t.is_whirly()
            && !t.noncorporeal()
            && !matches!(t.symbol, S_BLOB | S_EYE | S_FUNGUS)
            && self.can_see_monster(monster)
            && (m.fleeing || m.is_helpless())
    }

    /// C: uhitm.c:hmon_hitmon_weapon_melee()
    fn strike_properly(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        hand_to_hand: bool,
        blow: &mut Blow,
    ) {
        let creature = Creature::Monster(monster);
        blow.uses_skill = true;
        blow.damage = self.weapon_damage(object, creature);
        // A minimal hit doesn't exercise proficiency.
        blow.trains_skill = blow.damage > 1;
        let o = self.objects.get(object);
        let (kind, class, is_artifact, artifact) = (
            o.kind,
            o.class,
            o.artifact != 0,
            ArtifactNumber(o.artifact as i16),
        );
        let role = self.hero_extras.role.species;
        // Special attack actions.
        if role == PM_HEALER
            && hand_to_hand
            && class == WEAPON_CLASS
            && self.objects.object_skill(&self.catalog, object) == P_KNIFE.0
        {
            // Healer who has killed enough of this type knows its anatomy.
            let killed = i32::from(
                self.catalog.monster_vitals[self.monsters.get(monster).species.index()].died,
            );
            blow.damage += (killed / 6).min(3);
        }
        if !blow.trains_skill
            || self.hero.stuck_to == Some(monster)
            || self.hero.two_weapon
            // Cleaver can hit up to three targets at once so don't let it also
            // hit from behind or shatter foes' weapons.
            || (hand_to_hand && artifact == ART_CLEAVER)
        {
            // No special bonuses.
        } else if role == PM_ROGUE
            // Multi-shot throwing is too powerful here.
            && hand_to_hand
            && self.can_backstab(monster)
            && !self.hero.is_polymorphed()
        {
            let name = self.monster_name(monster);
            self.you(&format!("strike {name} from behind!"));
            blow.damage += self.rng.roll(self.hero.experience_level);
            blow.reported = true;
        } else if blow.die_roll == 2
            && self.hero_extras.worn.weapon == Some(object)
            && class == WEAPON_CLASS
            && (self.objects.bimanual(&self.catalog, object)
                || (role == PM_SAMURAI && kind == KATANA && self.hero_extras.worn.shield.is_none()))
        {
            self.maybe_shatter_weapon(monster, object, blow);
        }
        if is_artifact
            && self.artifact_hits(
                Some(Creature::Hero),
                creature,
                object,
                &mut blow.damage,
                blow.die_roll,
            )
        {
            // It does no damage itself, but might cause carried items to be
            // destroyed and they might do so.
            if self.monsters.get(monster).is_dead() {
                blow.outcome = Some(false);
                return;
            }
            // Perhaps the artifact tried to behead a headless monster.
            if blow.damage == 0 {
                blow.outcome = Some(true);
                return;
            }
            blow.reported = true;
        }
        if self.objects.material(&self.catalog, object) == SILVER
            && self.creature_hates_silver(creature)
        {
            blow.silver = true;
            blow.silver_object = true;
        }
        if self.objects.artifact_light(object)
            && self.objects.get(object).lit
            && self.monsters.get(monster).hates_light()
        {
            blow.light = true;
        }
        if self.hero.steed.is_some()
            && blow.kind == BlowKind::Melee
            && blow.damage > 0
            && self.objects.weapon_type(&self.catalog, Some(object)) == P_LANCE
            && Some(monster) != self.hero.stuck_to
        {
            blow.joust = self.jousts(monster, object);
            // Exercise skill even for minimal damage hits.
            blow.trains_skill |= blow.joust.is_some();
        }
        if blow.kind == BlowKind::Thrown
            && (self.objects.is_ammo(&self.catalog, object)
                || self.objects.is_missile(&self.catalog, object))
        {
            let launcher = self.hero_extras.worn.weapon;
            if self
                .objects
                .ammo_and_launcher(&self.catalog, object, launcher)
            {
                // Elves and samurai do extra damage using their own bows with
                // their own arrows; they're highly trained.
                let with = launcher.map(|l| self.objects.get(l).kind);
                if (role == PM_SAMURAI && kind == YA && with == Some(YUMI))
                    || (self.hero_extras.race.species == PM_ELF
                        && kind == ELVEN_ARROW
                        && with == Some(ELVEN_BOW))
                {
                    blow.damage += 1;
                }
                blow.trains_skill = blow.damage > 0;
            }
            if self.objects.get(object).poisoned()
                && self.objects.is_poisonable(&self.catalog, object)
            {
                blow.poisoned = true;
            }
        }
        if self.objects.is_permanently_poisoned(object) && blow.die_roll <= 5 {
            blow.poisoned = true;
        }
    }

    /// A skilled blow may shatter `monster`'s weapon.
    /// C: uhitm.c:hmon_hitmon_weapon_melee()
    fn maybe_shatter_weapon(&mut self, monster: MonsterId, object: ObjectId, blow: &mut Blow) {
        let skill = self.wielded_weapon_skill_type();
        if skill == P_NONE || self.hero.skill_level(skill) < P_SKILLED {
            return;
        }
        let Some(weapon) = self.monsters.get(monster).weapon else {
            return;
        };
        if self.objects.is_flimsy(&self.catalog, weapon) {
            return;
        }
        let erosion = self.objects.greatest_erosion(object) - self.objects.greatest_erosion(weapon);
        if self
            .objects
            .object_resists(&self.catalog, &mut self.rng, weapon, 50 + 15 * erosion, 100)
        {
            return;
        }
        // 2.5% chance of shattering defender's weapon when using a two-handed
        // weapon; less if uwep is rusted.
        self.set_not_wielded(monster, Some(weapon));
        self.monsters.get_mut(monster).weapon_check = crate::monster::movement::NEED_WEAPON;
        let what = if self.can_see_monster(monster) {
            self.your_object_with_verb_capitalized(weapon, Some("shatter"))
        } else {
            let whose = possessive(&self.monster_name_upper(monster));
            let s = if self.objects.get(weapon).quantity == 1 {
                ""
            } else {
                "s"
            };
            let shatter = self.objects.object_tense(&self.catalog, weapon, "shatter");
            format!("{whose} weapon{s} {shatter}")
        };
        self.print_message(&format!("{what} from the force of your blow!"));
        self.extract_from_monster_inventory(monster, weapon, true);
        self.free_object_tree(weapon);
        // If someone just shattered MY weapon, I'd flee!
        if self.rng.below(4) != 0 {
            let turns = self.rng.dice(2, 3);
            self.monster_flees(monster, turns, true, true);
        }
        blow.reported = true;
    }

    /// C: uhitm.c:hmon_hitmon_misc_obj()
    fn strike_with_other_object(&mut self, monster: MonsterId, object: ObjectId, blow: &mut Blow) {
        let creature = Creature::Monster(monster);
        let o = self.objects.get(object);
        let (kind, class, species, special) =
            (o.kind, o.class, o.corpse_species, i32::from(o.special));
        let (blessed, weight) = (o.blessed, o.weight as i32);
        match kind {
            BOULDER | HEAVY_IRON_BALL | IRON_CHAIN => {
                blow.damage = self.weapon_damage(object, creature);
            }
            MIRROR => {
                if self
                    .objects
                    .break_test(&self.catalog, &mut self.rng, object)
                {
                    let what = self.your_simple_name(object);
                    self.you(&format!("break {what}.  That's bad luck!"));
                    self.hero.change_luck(-2);
                    self.use_up(object);
                    blow.has_bonus = false;
                    blow.reported = true;
                }
                blow.damage = 1;
            }
            EXPENSIVE_CAMERA => {
                let what = self.your_simple_name(object);
                self.you(&format!("succeed in destroying {what}.  Congratulations!"));
                let hero = self.hero.position;
                let cursed = self.objects.get(object).cursed;
                self.release_camera_demon(cursed, hero);
                self.use_up(object);
                blow.outcome = Some(true);
            }
            CORPSE => {
                if species >= 0 && self.catalog.monster_types[species as usize].touch_petrifies() {
                    blow.damage = 1;
                    blow.reported = true;
                    let name = self.monster_name(monster);
                    let how = if self.objects.get(object).description_known {
                        crate::object::names::formatting::CXN_PFX_THE
                    } else {
                        crate::object::names::formatting::CXN_ARTICLE
                    };
                    let corpse = self.objects.corpse_name(&self.catalog, object, None, how);
                    self.you(&format!("hit {name} with {corpse}."));
                    self.observe_object(object);
                    if self.blow_petrifies(monster, blow) {
                        return;
                    }
                }
                blow.damage = 1 + if species >= 0 {
                    i32::from(self.catalog.monster_types[species as usize].size)
                } else {
                    0
                };
            }
            EGG => self.strike_with_eggs(monster, object, blow),
            CREAM_PIE | BLINDING_VENOM => self.strike_with_pie(monster, object, blow),
            ACID_VENOM => {
                let name = self.monster_name(monster);
                if self.resists_acid(creature) {
                    self.your(&format!("venom hits {name} harmlessly."));
                    blow.damage = 0;
                } else {
                    self.your(&format!("venom burns {name}!"));
                    blow.damage = self.weapon_damage(object, creature);
                }
                self.use_up_missile(object, blow.kind);
                blow.reported = true;
                blow.has_bonus = false;
            }
            CLOVE_OF_GARLIC => {
                // No effect against demons.
                if blow.target.is_undead() || self.monsters.get(monster).is_vampire_shapeshifter() {
                    let turns = self.rng.dice(2, 4);
                    self.monster_flees(monster, turns, false, true);
                }
                blow.damage = 1;
            }
            _ => {
                // Non-weapons can damage because of their weight (but not too
                // much).
                if matches!(self.objects.material(&self.catalog, object), VEGGY | PAPER)
                    && class != SPBOOK_CLASS
                {
                    blow.damage = 0;
                    blow.has_bonus = false;
                    return;
                }
                let damage = (weight + 99) / 100;
                blow.damage = if damage <= 1 {
                    1
                } else {
                    self.rng.roll(damage).min(6)
                };
                if kind == TOWEL && special > 0 {
                    // Wet towel has modest damage bonus beyond its weight,
                    // based on its wetness.
                    let rusts = self.monsters.get(monster).species == PM_IRON_GOLEM;
                    blow.damage += special * if rusts { 2 } else { 1 };
                    blow.damage = self.rng.roll(blow.damage);
                    blow.dries = self.rng.below(special + 1) > 0;
                }
                // Things like silver wands can arrive here so we need another
                // silver check; blessed check too.
                if self.objects.material(&self.catalog, object) == SILVER
                    && self.creature_hates_silver(creature)
                {
                    blow.damage += self.rng.roll(20);
                    blow.silver = true;
                    blow.silver_object = true;
                }
                if blessed && self.monsters.get(monster).hates_blessings() {
                    blow.damage += self.rng.roll(4);
                }
            }
        }
    }

    /// Uses up one of `object`, which hit by `kind`: all of it if it was
    /// thrown.
    fn use_up_missile(&mut self, object: ObjectId, kind: BlowKind) {
        if kind == BlowKind::Melee {
            self.use_up(object);
        } else {
            self.free_object_tree(object);
        }
    }

    /// A blow with a cockatrice's corpse or egg turns `monster` to stone,
    /// unless it can do something about it; true if the blow is then over.
    /// C: uhitm.c:hmon_hitmon_misc_obj()
    fn blow_petrifies(&mut self, monster: MonsterId, blow: &mut Blow) -> bool {
        if !self.monster_cures_stoning(monster, true) {
            self.petrify_monster(monster, true);
        }
        if self.resists_stoning(Creature::Monster(monster)) {
            return false;
        }
        // Note: hit points may be <= 0 even if it cured itself.
        blow.outcome = Some(!self.monsters.get(monster).is_dead());
        true
    }

    /// The hero hits `monster` with the eggs `object`.
    /// C: uhitm.c:hmon_hitmon_misc_obj()
    fn strike_with_eggs(&mut self, monster: MonsterId, object: ObjectId, blow: &mut Blow) {
        let o = self.objects.get(object);
        let (count, species, known) = (o.quantity, Species(o.corpse_species as i16), o.known);
        let laid_by_hero = o.special != 0;
        let is_species = (LOW_PM.0..NUMMONS).contains(&species.0);
        let use_up = |g: &mut Self, kind: BlowKind| {
            if kind == BlowKind::Melee {
                g.use_up_all(object);
            } else {
                g.free_object_tree(object);
            }
        };
        blow.damage = 1; // Nominal physical damage.
        blow.has_bonus = false;
        blow.reported = true; // Message always given.
        // The egg is always either used up or transformed, so the next
        // hand-to-hand attack should yield a "bashing" message.
        if self.hero_extras.worn.weapon == Some(object) {
            self.hero_extras.wielding_non_weapon = true;
        }
        if laid_by_hero && is_species {
            self.hero.change_luck(-(count.min(5) as i8));
        }
        let s = if count == 1 { "" } else { "s" };
        let name = self.monster_name(monster);
        if is_species && self.catalog.monster_types[species.index()].touch_petrifies() {
            let some = if known {
                "the"
            } else if count > 1 {
                "some"
            } else {
                "a"
            };
            let kind = if known {
                self.catalog.monster_types[species.index()].names[2].unwrap_or_default()
            } else {
                "petrifying"
            };
            self.print_message(&format!(
                "Splat!  You hit {name} with {some} {kind} egg{s}!"
            ));
            self.objects.get_mut(object).known = true; // Not much point...
            use_up(self, blow.kind);
            self.blow_petrifies(monster, blow);
            return;
        }
        // Ordinary egg(s).
        let what = if is_species && known {
            let kind = self.catalog.monster_types[species.index()].names[2].unwrap_or_default();
            self.catalog.the(&mut self.program, kind)
        } else if count > 1 {
            "some".to_owned()
        } else {
            "an".to_owned()
        };
        self.you(&format!("hit {name} with {what} egg{s}."));
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if blow.target.touch_petrifies() && !self.objects.is_stale_egg(&self.clock, object) {
            let are = if count == 1 { "isn't" } else { "aren't" };
            self.print_message_the(&format!("egg{s} {are} alive any more..."));
            if self.objects.get(object).timer_count != 0 {
                self.object_stop_timers(object);
            }
            let o = self.objects.get_mut(object);
            o.kind = ROCK;
            o.class = GEM_CLASS;
            o.artifact = 0;
            o.special = 0;
            o.known = false;
            o.description_known = false;
            o.buc_known = false;
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
            if blow.kind != BlowKind::Melee {
                self.place_object(object, x, y);
            }
        } else if species == PM_PYROLISK {
            use_up(self, blow.kind);
            let damage = self.rng.dice(3, 6);
            self.explode(
                x,
                y,
                -11,
                damage,
                crate::combat::explosions::BlastSource::Magic,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
            blow.outcome = Some(!self.monsters.get(monster).is_dead());
        } else {
            self.print_message("Splat!");
            use_up(self, blow.kind);
            self.exercise(A_WIS, false);
        }
    }

    /// The hero hits `monster` with a cream pie or blinding venom.
    /// C: uhitm.c:hmon_hitmon_misc_obj()
    fn strike_with_pie(&mut self, monster: MonsterId, object: ObjectId, blow: &mut Blow) {
        let creature = Creature::Monster(monster);
        let o = self.objects.get(object);
        let (pie, several) = (o.kind == CREAM_PIE, o.quantity > 1);
        self.monsters.get_mut(monster).sleeping = false;
        let how = if pie { AT_WEAP } else { AT_SPIT };
        let sound = if pie { "Splat!" } else { "Splash!" };
        if self.can_blind(Some(Creature::Hero), creature, how, Some(object)) {
            if self.hero.blind() {
                self.print_message(sound);
            } else if !pie {
                let name = self.monster_name(monster);
                let further = if self.monsters.get(monster).can_see {
                    ""
                } else {
                    " further"
                };
                self.print_message_the(&format!("venom blinds {name}{further}!"));
            } else {
                let mut whom = self.monster_name(monster);
                let name = self.object_name(object);
                let mut what = self.catalog.the_upper(&mut self.program, &name);
                if blow.kind == BlowKind::Melee && several {
                    let one = self.singular(object, Game::object_name);
                    what = crate::object::names::grammar::capitalized(an(&one));
                }
                if blow.target.has_eyes() && Species(blow.target.index as i16) != PM_FLOATING_EYE {
                    let face = self.monsters.monster_body_part(
                        &self.catalog,
                        monster,
                        crate::monster::body_parts::FACE,
                    );
                    whom = format!("{} {face}", possessive(&whom));
                }
                let splashes = crate::object::names::grammar::verb_tense(Some(&what), "splash");
                self.print_message(&format!("{what} {splashes} over {whom}!"));
            }
            self.make_monster_angry(monster, true);
            self.monsters.get_mut(monster).can_see = false;
            let turns = self.rng.range(25, 21);
            let m = self.monsters.get_mut(monster);
            m.blinded_timeout = (i32::from(m.blinded_timeout) + turns).min(127) as _;
        } else {
            self.print_message(sound);
            self.make_monster_angry(monster, true);
        }
        self.use_up_missile(object, blow.kind);
        blow.reported = true;
        blow.has_bonus = false;
        blow.damage = 0;
    }

    /// C: uhitm.c:hmon_hitmon_dmg_recalc()
    fn add_damage_bonuses(&mut self, object: Option<ObjectId>, blow: &mut Blow) {
        let weapon = self.hero_extras.worn.weapon;
        let fired =
            object.is_some_and(|o| self.objects.ammo_and_launcher(&self.catalog, o, weapon));
        let mut bonus = 0;
        // Potential bonus (or penalty) from worn ring of increase damage
        // (or intrinsic bonus from eating same) or from strength.
        if blow.has_bonus {
            bonus = i32::from(self.hero.damage_bonus);
            // Throwing using a propellor gets an increase-damage bonus but not
            // a strength one; other attacks get both.
            if blow.kind != BlowKind::Thrown || !fired {
                let mut strength = self.strength_damage_bonus();
                let size = strength.abs();
                if blow.hand != 0 {
                    strength = (3 * size + 2) / 4 * sign_of(strength);
                } else if blow.kind == BlowKind::Melee
                    && weapon.is_some_and(|w| self.objects.bimanual(&self.catalog, w))
                {
                    strength = (3 * size + 1) / 2 * sign_of(strength);
                }
                bonus += strength;
            }
        }
        // Apply skill bonus even if 'obj' isn't a weapon.
        if blow.uses_skill {
            let skilled_with = if fired { weapon } else { object };
            bonus += self.skill_damage_bonus(skilled_with);
            // Hit for more than minimal damage (before being adjusted for
            // damage or skill bonus) trains the skill toward future
            // enhancement.
            if blow.trains_skill {
                let skill = if blow.kind == BlowKind::Melee {
                    self.wielded_weapon_skill_type()
                } else {
                    self.objects.weapon_type(&self.catalog, skilled_with)
                };
                self.use_skill(skill, 1);
            }
        }
        // Apply combined damage+strength and skill bonuses.
        blow.damage = (blow.damage + bonus).max(1);
    }

    /// The poison of `object` works: whether it wears off, is resisted, and is
    /// deadly.
    /// C: uhitm.c:hmon_hitmon_poison()
    fn poison_blow(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        blow: &mut Blow,
    ) -> (bool, bool, bool) {
        let weight = self.objects.get(object).weight as i32;
        let odds = (10 - weight / 10).max(2);
        let alignment = self.hero.alignment.kind;
        if self.hero_extras.role.species == PM_SAMURAI {
            self.you("dishonorably use a poisoned weapon!");
            self.adjust_alignment(-sign_of(i32::from(alignment)));
        } else if alignment == LAWFUL && self.hero.alignment.record > -10 {
            self.you_feel("like an evil coward for using a poisoned weapon.");
            self.adjust_alignment(-1);
        }
        let wears_off = !self.objects.is_permanently_poisoned(object) && self.rng.below(odds) == 0;
        if wears_off {
            // Defer "obj is no longer poisoned" until after hit message.
            self.objects.get_mut(object).set_poisoned(false);
        }
        if self.resists_poison(Creature::Monster(monster)) {
            (wears_off, true, false)
        } else if self.rng.below(10) != 0 {
            blow.damage += self.rng.roll(6);
            (wears_off, false, false)
        } else {
            (wears_off, false, true)
        }
    }

    /// The hero hits monster `monster` with potion `potion`, which breaks.
    /// C: uhitm.c:hmon_hitmon_potion()
    fn strike_with_potion(&mut self, monster: MonsterId, potion: ObjectId, blow: &mut Blow) {
        let potion = if self.objects.get(potion).quantity > 1 {
            self.split_object(potion, 1)
        } else {
            self.set_weapon(None);
            potion
        };
        self.remove_from_inventory(potion);
        self.potion_hits(
            Creature::Monster(monster),
            potion,
            crate::action::potion::thrown::PotionSource::Hero,
        );
        if self.monsters.get(monster).is_dead() {
            blow.outcome = Some(false);
            return;
        }
        blow.reported = true;
        // In case potion effect causes transformation.
        blow.target = self.monsters.monster_type_of(&self.catalog, monster);
        blow.damage = i32::from(blow.target.index != i32::from(PM_SHADE.0));
    }

    /// Whether the hero, riding, hits `monster` with the full force of lance
    /// `object`.
    /// C: uhitm.c:joust()
    fn jousts(&mut self, monster: MonsterId, object: ObjectId) -> Option<Joust> {
        let wielded = Some(object) == self.hero_extras.worn.weapon
            || (self.hero.two_weapon && Some(object) == self.hero_extras.worn.swap_weapon);
        if self.hero.fumbling() || self.hero.stunned() || !wielded || self.hero.trap_turns != 0 {
            return None;
        }
        // If using two weapons, use worse of lance and two-weapon skills.
        let mut skill = self
            .hero
            .skill_level(self.objects.weapon_type(&self.catalog, Some(object)));
        if self.hero.two_weapon {
            skill = skill.min(self.hero.skill_level(P_TWO_WEAPON_COMBAT));
        }
        let skill = i32::from(skill.max(P_UNSKILLED));
        // Odds to joust are expert: 80%, skilled: 60%, basic: 40%, unskilled:
        // 20%.
        let roll = self.rng.below(5);
        if roll >= skill {
            return None;
        }
        let luck = self.luck();
        let breaks = roll == 0
            && self.rng.luck_adjusted(50, luck) == 50 - 1
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .unsolid()
            && !self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 0, 100);
        Some(if breaks {
            Joust::BreaksLance
        } else {
            Joust::Hits
        })
    }

    /// The hero jousts `monster` with `lance`: whether that kills it.
    /// C: uhitm.c:hmon_hitmon_jousting()
    fn joust_hits(
        &mut self,
        monster: MonsterId,
        lance: ObjectId,
        joust: Joust,
        blow: &mut Blow,
    ) -> bool {
        let wielded = Some(lance) == self.hero_extras.worn.weapon;
        blow.damage += self.rng.dice(2, if wielded { 10 } else { 2 });
        let name = self.monster_name(monster);
        let end = if self.can_see_monster(monster) {
            crate::combat::monster_missiles::exclamation(blow.damage)
        } else {
            "."
        };
        self.you(&format!("joust {name}{end}"));
        if self.hero.conduct.weapon_hits <= 1 {
            self.log_first_weapon_hit(lance);
        }
        if joust == Joust::BreaksLance {
            // It must be either primary or secondary weapon to get here.
            self.set_two_weapon(false); // Untwoweapon() is too verbose here.
            if wielded {
                self.weapon_slot_gone(W_WEP);
            }
            let name = self.your_object_name_capitalized(lance);
            self.print_message(&format!("{name} shatters on impact!"));
            self.use_up(lance);
        }
        blow.reported = true;
        self.monster_hurtles_to_doom(monster, blow)
    }

    /// `monster` is sent flying, unless the blow will kill it anyway: whether
    /// that kills it.
    /// C: uhitm.c:mhurtle_to_doom()
    fn monster_hurtles_to_doom(&mut self, monster: MonsterId, blow: &mut Blow) -> bool {
        // Only hurtle if pending physical damage isn't going to kill it.
        if blow.damage >= self.monsters.get(monster).hit_points {
            return false;
        }
        let (dx, dy) = (self.hero.dx, self.hero.dy);
        self.monster_hurtles(monster, dx, dy, 1);
        // It might have been pushed into a polymorph trap.
        blow.target = self.monsters.monster_type_of(&self.catalog, monster);
        self.monsters.get(monster).is_dead()
    }

    /// An unarmed blow may send the monster staggering: whether that kills it.
    /// C: uhitm.c:hmon_hitmon_stagger()
    fn maybe_stagger(&mut self, monster: MonsterId, blow: &mut Blow) -> bool {
        if self.rng.roll(100) < i32::from(self.hero.skill_level(P_BARE_HANDED_COMBAT))
            && !blow.target.is_big()
            && !blow.target.thick_skinned()
        {
            if self.can_spot_monster(monster) {
                let name = self.monster_name_upper(monster);
                let staggers = plural(
                    self.monsters
                        .monster_type_of(&self.catalog, monster)
                        .stagger("stagger"),
                );
                self.print_message(&format!("{name} {staggers} from your powerful strike!"));
            }
            blow.reported = true;
            return self.monster_hurtles_to_doom(monster, blow);
        }
        false
    }

    /// Iron may divide a pudding.
    /// C: uhitm.c:hmon_hitmon_splitmon()
    fn maybe_split_pudding(
        &mut self,
        monster: MonsterId,
        object: Option<ObjectId>,
        blow: &mut Blow,
    ) {
        let m = self.monsters.get(monster);
        let Some(object) = object else { return };
        if !matches!(
            Species(blow.target.index as i16),
            PM_BLACK_PUDDING | PM_BROWN_PUDDING
        ) || m.hit_points <= 1
            || m.cancelled
            // Iron weapon using melee or polearm hit [3.6.1: metal weapon too;
            // also allow either or both weapons to cause split when twoweap].
            || !(self.hero_extras.worn.weapon == Some(object)
                || (self.hero.two_weapon && self.hero_extras.worn.swap_weapon == Some(object)))
            || !matches!(self.objects.material(&self.catalog, object), IRON | METAL)
            // But not bashing with darts, arrows or ya.
            || self.objects.is_ammo(&self.catalog, object)
            || self.objects.is_missile(&self.catalog, object)
        {
            return;
        }
        if let Some(clone) = self.clone_monster(monster, 0, 0) {
            let with = if self.hero.two_weapon && self.flags.verbose {
                format!(" with {}", self.your_object_name(object))
            } else {
                String::new()
            };
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} divides as you hit it{with}!"));
            blow.reported = true;
            self.trigger_monster_trap(clone, NO_TRAP_FLAGS);
        }
    }

    /// C: uhitm.c:hmon_hitmon_msg_hit()
    fn report_blow(
        &mut self,
        monster: MonsterId,
        object: Option<ObjectId>,
        destroyed: bool,
        blow: &Blow,
    ) {
        let volley = self.context.fight_state.volley;
        let thrown = blow.kind != BlowKind::Melee;
        if blow.reported // Hitting with special weapon effects said so.
            || (destroyed
                && !(thrown
                    && volley.count > 1
                    && object.is_some_and(|o| {
                        volley.kind == Some(self.objects.get(o).kind)
                    })))
        {
            return;
        }
        let mark = exclamation(blow.damage);
        if thrown {
            let name = self.missile_name(object.expect("only an object is thrown"));
            self.report_missile(&name, monster, "hit", mark);
        } else if !self.flags.verbose {
            self.you("hit it.");
        } else {
            let kind = object.map(|o| self.objects.get(o).kind);
            let shield = object.is_some_and(|o| {
                self.objects.get(o).class == ARMOR_CLASS
                    && self.objects.object_skill(&self.catalog, o) == ARM_SHIELD
            });
            let lash = object.is_some_and(|o| {
                let o2 = self.objects.get(o);
                self.objects.object_skill(&self.catalog, o) == P_WHIP.0
                    || (o2.kind == TOWEL && o2.special > 0)
            });
            let verb = if shield || kind == Some(HEAVY_IRON_BALL) {
                "bash"
            } else if lash {
                "lash"
            } else if self.hero_extras.role.species == PM_BARBARIAN {
                "smite"
            } else {
                "hit"
            };
            let name = self.monster_name(monster);
            let mark = if self.can_see_monster(monster) {
                mark
            } else {
                "."
            };
            self.you(&format!("{verb} {name}{mark}"));
        }
    }

    /// `whom` the silver or light sears, with a body to sear.
    fn seared(&mut self, monster: MonsterId, blow: &Blow) -> (String, bool) {
        let mut whom = self.monster_name(monster);
        let spotted = self.can_spot_monster(monster);
        if !spotted {
            whom = capitalized(whom); // "it" -> "It"
        }
        // Note: s_suffix returns a modifiable buffer.
        if !blow.target.noncorporeal() && !blow.target.amorphous() {
            whom = format!("{} flesh", possessive(&whom));
        }
        (whom, spotted)
    }

    /// C: uhitm.c:hmon_hitmon_msg_silver()
    fn report_silver(&mut self, monster: MonsterId, blow: &Blow) {
        let (whom, spotted) = self.seared(monster, blow);
        let line = if !spotted {
            format!("{whom} is seared!")
        } else if blow.silver_rings == 1 {
            format!("Your silver ring sears {whom}!")
        } else if blow.silver_object && !blow.name.is_empty() {
            // Guard constructed format string against '%' in saved_oname[]
            // from xname(via cxname()).
            let name = &blow.name;
            let silver = if name.to_ascii_lowercase().contains("silver") {
                ""
            } else {
                "silver "
            };
            let sear = verb_tense(Some(name), "sear");
            format!("Your {silver}{name} {sear} {whom}!")
        } else {
            format!("The silver sears {whom}!")
        };
        self.print_message(&line);
    }

    /// C: uhitm.c:hmon_hitmon_msg_lightobj()
    fn report_light(&mut self, monster: MonsterId, blow: &Blow) {
        let (whom, spotted) = self.seared(monster, blow);
        let line = if !spotted {
            format!("{whom} is seared!")
        } else if blow.name.is_empty() {
            format!("The light sears {whom}!")
        } else {
            let whose = possessive(&blow.name);
            format!("{whose} radiance penetrates deep into {whom}!")
        };
        self.print_message(&line);
    }

    /// The hero's confusing touch fades as it is used on `monster`.
    /// C: uhitm.c:nohandglow()
    fn confusing_touch_fades(&mut self, monster: MonsterId) {
        if self.hero.confusing_touch == 0 || self.monsters.get(monster).confused {
            return;
        }
        let hands = plural(self.hero.body_part(&self.catalog, HAND));
        let unseen =
            self.hero.blind() || (self.hero.invisible() && !self.hero.has_property(SEE_INVIS));
        let last = self.hero.confusing_touch == 1;
        match (last, unseen) {
            (true, true) => self.your(&format!("{hands} stop tingling.")),
            (true, false) => {
                let red = self.hero.hallucination_color(&mut self.rng, Some("red"));
                self.your(&format!("{hands} stop glowing {red}."));
            }
            (false, true) => {
                self.print_message_the(&format!("tingling in your {hands} lessens."));
            }
            (false, false) => {
                let red = self.hero.hallucination_color(&mut self.rng, Some("red"));
                self.your(&format!("{hands} no longer glow so brightly {red}."));
            }
        }
        self.hero.confusing_touch -= 1;
    }

    /// `monster`'s passive attack answers the hero's blow of `kind` with
    /// `weapon`, which `hit` or not and left it `alive` or not.
    /// C: uhitm.c:passive()
    pub(crate) fn monster_responds_to_hero(
        &mut self,
        monster: MonsterId,
        weapon: Option<ObjectId>,
        hit: bool,
        alive: bool,
        kind: AttackKind,
        weapon_destroyed: bool,
    ) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let Some(passive) = t.attacks.iter().find(|a| a.kind == AT_NONE) else {
            return; // No passive attacks.
        };
        let passive = *passive;
        let m = self.monsters.get(monster);
        let (level, cancelled) = (i32::from(m.level), m.cancelled);
        let sides = i32::from(passive.dice_sides);
        // Note: tmp not always used.
        let damage = if passive.dice_count != 0 {
            self.rng.dice(i32::from(passive.dice_count), sides)
        } else if sides != 0 {
            self.rng.dice(level + 1, sides)
        } else {
            0
        };
        let damage_type = passive.damage_type;
        let hand = matches!(kind, AT_WEAP | AT_CLAW | AT_MAGC | AT_TUCH);
        let creature = Creature::Monster(monster);
        // These affect you even if they just died.
        match damage_type {
            AD_FIRE | AD_RUST | AD_CORR => {
                if let Some(weapon) = weapon.filter(|_| hit && !cancelled) {
                    if hand {
                        self.defender_affects_object(creature, weapon, Some(&passive));
                    } else if kind == AT_KICK {
                        self.passive_hits_boots(damage_type);
                    }
                }
            }
            AD_ACID => {
                if hit && self.rng.below(2) != 0 {
                    if self.hero.blind() || !self.flags.verbose {
                        self.you("are splashed!");
                    } else {
                        let (name, acid) = self.in_call_order(
                            |g| g.monster_name(monster),
                            |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "acid"),
                        );
                        let whose = possessive(&name);
                        self.you(&format!("are splashed by {whose} {acid}!"));
                    }
                    if self.resists_acid(Creature::Hero) {
                        self.monsters_notice_resistance(M_SEEN_ACID);
                    } else {
                        self.monster_damages_hero(monster, damage);
                        self.monsters_forget_resistance(M_SEEN_ACID);
                    }
                    if self.rng.below(30) == 0 {
                        self.erode_hero_armor(ErosionType::Corrode);
                    }
                }
                if let Some(weapon) = weapon.filter(|_| hit) {
                    if hand {
                        self.defender_affects_object(creature, weapon, Some(&passive));
                    } else if kind == AT_KICK {
                        self.passive_hits_boots(damage_type);
                    }
                }
                self.exercise(A_STR, false);
            }
            AD_STON => {
                // Hero using monsters' magic attack is hitting hand to hand
                // rather than casting a spell.
                let protection = if kind == AT_MAGC {
                    W_ARMG
                } else {
                    attack_protection(kind)
                };
                let w = &self.hero_extras.worn;
                const CLOAK_AND_GLOVES: WornSlots = W_ARMC.union(W_ARMG);
                // Hero using a weapon or gloves is safe.
                let touches = match protection {
                    none if none.is_empty() => true,
                    W_ARMG => w.gloves.is_none() && w.weapon.is_none() && !weapon_destroyed,
                    W_ARMF => w.boots.is_none(),
                    W_ARMH => w.helmet.is_none(),
                    CLOAK_AND_GLOVES => w.cloak.is_none() || w.gloves.is_none(),
                    _ => false,
                };
                if hit
                    && touches
                    && !self.resists_stoning(Creature::Hero)
                    && !self.stone_makes_golem()
                {
                    self.hero_killed_by_monster(monster, crate::end_of_game::Death::Petrified);
                    return;
                }
            }
            AD_MAGM => {
                // Wrath of gods for attacking Oracle.
                if self.hero.has_property(ANTIMAGIC) {
                    let hero = self.hero.position;
                    self.shield_effect(hero.x, hero.y);
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                    self.print_message("A hail of magic missiles narrowly misses you!");
                } else {
                    self.you("are hit by magic missiles appearing from thin air!");
                    self.monster_damages_hero(monster, damage);
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                }
            }
            AD_ENCH => {
                // KMH -- remove enchantment (disenchanter).
                let no_object = match kind {
                    AT_KICK => weapon.is_none(),
                    AT_BITE | AT_BUTT => true,
                    _ => (AT_STNG..AT_WEAP).contains(&kind),
                };
                if hit && !no_object {
                    let object = weapon.or_else(|| {
                        let worn = self.hero_extras.worn;
                        worn.swap_weapon
                            .filter(|_| self.hero.two_weapon && self.rng.below(2) == 0)
                            .or(worn.weapon)
                            .or(worn.gloves) // No weapon? Then must be gloves.
                    });
                    if let Some(object) = object {
                        self.defender_affects_object(creature, object, Some(&passive));
                    }
                }
            }
            _ => {}
        }
        // These only affect you if they still live.
        if !alive || cancelled || self.rng.below(3) == 0 {
            return;
        }
        let hero = self.hero.position;
        let near = self.monsters.is_near_monster(monster, hero);
        match damage_type {
            AD_PLYS => self.monster_paralyzes_attacker(monster, damage),
            AD_COLD if near => {
                // Brown mold or blue jelly.
                if self.hero_shrugs_off(COLD_RES, M_SEEN_COLD, "a mild chill.") {
                    return;
                }
                self.you("are suddenly very cold!");
                self.monster_damages_hero(monster, damage);
                // Monster gets stronger with your heat!
                let heal = (damage + self.rng.below(2)) / 2;
                self.monsters.heal_monster(monster, heal, (damage + 1) / 2);
                // At a certain point, the monster will reproduce!
                let m = self.monsters.get(monster);
                if m.max_hit_points > (i32::from(m.level) + 1) * 8 {
                    self.split_monster(creature, Some(Creature::Hero));
                }
            }
            AD_STUN => {
                // Specifically yellow mold.
                if !self.hero.stunned() {
                    self.make_stunned(i64::from(damage), true);
                }
            }
            AD_FIRE if near => {
                if self.hero_shrugs_off(FIRE_RES, M_SEEN_FIRE, "mildly warm.") {
                    return;
                }
                self.you("are suddenly very hot!");
                self.monster_damages_hero(monster, damage); // Fire damage.
            }
            AD_ELEC => {
                if self.hero_shrugs_off(SHOCK_RES, M_SEEN_ELEC, "a mild tingle.") {
                    return;
                }
                self.you("are jolted with electricity!");
                self.monster_damages_hero(monster, damage);
            }
            _ => {}
        }
    }

    /// A passive attack of `damage_type` may harm the boots that the hero
    /// kicked with.
    /// C: uhitm.c:passive()
    fn passive_hits_boots(&mut self, damage_type: DamageType) {
        use crate::object::erosion::{EF_GREASE, EF_VERBOSE, ErosionType};
        let Some(boots) = self.hero_extras.worn.boots else {
            return;
        };
        let kind = match damage_type {
            AD_FIRE => ErosionType::Burn,
            AD_RUST => ErosionType::Rust,
            _ => ErosionType::Corrode,
        };
        if matches!(damage_type, AD_FIRE | AD_ACID) && self.rng.below(6) != 0 {
            return;
        }
        let name = self.object_name(boots);
        self.erode_object(boots, Some(&name), kind, EF_GREASE | EF_VERBOSE);
    }

    /// Whether the hero's resistance `property` protects them, who feel `what`;
    /// monsters notice either way.
    fn hero_shrugs_off(&mut self, property: u8, seen: u64, what: &str) -> bool {
        if !self.hero.has_property(property) {
            self.monsters_forget_resistance(seen);
            return false;
        }
        let hero = self.hero.position;
        self.shield_effect(hero.x, hero.y);
        self.you_feel(what);
        self.monsters_notice_resistance(seen);
        true
    }

    /// A floating eye or gelatinous cube paralyzes the hero who hits it.
    /// C: uhitm.c:passive()
    fn monster_paralyzes_attacker(&mut self, monster: MonsterId, damage: i32) {
        if self.monsters.get(monster).species != PM_FLOATING_EYE {
            if self.hero.has_property(FREE_ACTION) {
                self.you("momentarily stiffen.");
            } else {
                // Gelatinous cube.
                let name = self.monster_name(monster);
                self.you(&format!("are frozen by {name}!"));
                self.context.loop_state.can_move_message = Some("You can move again.".to_owned());
                self.set_multi_turn(-damage);
                self.set_helpless_reason(monster, "frozen", false);
                self.exercise(A_DEX, false);
            }
            return;
        }
        if !self.can_see_monster(monster) {
            return;
        }
        if !self.monsters.get(monster).can_see {
            let name = self.monster_name_with_adjective(monster, "blind");
            self.print_message(&format!("{name} cannot defend itself."));
            if self.rng.below(500) == 0 {
                self.hero.change_luck(-1);
            }
            return;
        }
        let whose = possessive(&self.monster_name_upper(monster));
        if self.hero_reflects(&format!("{whose} gaze is reflected by your"), ".") {
            // Reflected.
        } else if self.hero.hallucination() && self.rng.below(4) != 0 {
            let name = self.monster_name_upper(monster);
            // Both words are arguments of one call, so the order they draw in
            // is the C compiler's (UB-022): bug-compatible per lane.
            let (rather, numb) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                let numb = self.rng.below(2) == 0;
                (self.rng.below(2) != 0, numb)
            } else {
                let rather = self.rng.below(2) != 0;
                (rather, self.rng.below(2) == 0)
            };
            let rather = if rather { "rather " } else { "" };
            let how = if numb { "numb" } else { "stupefied" };
            self.print_message(&format!("{name} looks {rather}{how}."));
        } else {
            let whose = possessive(&self.monster_name(monster));
            if self.hero.has_property(FREE_ACTION) {
                self.you(&format!("momentarily stiffen under {whose} gaze!"));
                return;
            }
            self.you(&format!("are frozen by {whose} gaze!"));
            let wise = self.current_attribute(A_WIS) > 12 || self.rng.below(4) != 0;
            self.set_multi_turn(if wise { -damage } else { -127 });
            self.set_helpless_reason(monster, "frozen", true);
            self.context.loop_state.can_move_message = None;
        }
    }
}

impl Hero {
    /// Hit target with both fists if skilled enough.
    /// C: uhitm.c:double_punch()
    fn punches_twice(&self, hero_extras: &HeroExtras, rng: &mut GameRng) -> bool {
        // Note: P_BARE_HANDED_COMBAT and P_MARTIAL_ARTS are equivalent.
        let skill = self.skill_level(P_BARE_HANDED_COMBAT);
        hero_extras.worn.weapon.is_none()
            && hero_extras.worn.shield.is_none()
            && skill > P_BASIC
            && i32::from(skill - P_BASIC) > rng.below(5)
    }
}

impl MonsterStore {
    /// Adjust vs. monster state: an attack may free `monster` from paralysis.
    /// C: uhitm.c:mon_maybe_unparalyze()
    pub(crate) fn maybe_unparalyze_monster(&mut self, rng: &mut GameRng, monster: MonsterId) {
        if !self.get(monster).can_move && rng.below(10) == 0 {
            let m = self.get_mut(monster);
            m.can_move = true;
            m.frozen_timeout = 0;
        }
    }
}

impl HeroExtras {
    /// C macro: skills.h:martial_bonus()
    pub(crate) fn knows_martial_arts(&self) -> bool {
        matches!(self.role.species, PM_SAMURAI | PM_MONK)
    }
}

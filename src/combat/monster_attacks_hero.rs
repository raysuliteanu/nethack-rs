// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mhitu.c, hack.c, uhitm.c, trap.c and
// attrib.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// NetHack may be freely redistributed.  See license for details.

//! Monsters attacking the hero (`mhitu.c`).
//!
//! C: mhitu.c

use crate::combat::attack_effects::AttackResult;
use crate::combat::monster_attacks_monster::{AttackOutcome, ChosenAttack};
use crate::game::HeroExtras;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::death::XKILL_NOMSG;
use crate::monster::monster_type::NATTK;
use crate::monster::movement::{NEED_HTH_WEAPON, NEED_WEAPON};
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::{EF_GREASE, EF_VERBOSE, ErosionOutcome, ErosionType};
use crate::object::names::grammar::plural;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::Attack;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// Which leg is hurt, in the extrinsic bits of `WOUNDED_LEGS`.
/// C: LEFT_SIDE
pub(crate) const LEFT_SIDE: WornSlots = W_RINGL;
/// C: RIGHT_SIDE
pub(crate) const RIGHT_SIDE: WornSlots = W_RINGR;

/// How a monster stands to the hero while it attacks.
/// C: mhitu.c:calc_mattacku_vars()
struct AttackSituation {
    /// It is too far away from where it thinks the hero is.
    /// C: range2
    out_of_reach: bool,
    /// It knows where the hero is.
    /// C: foundyou
    found_hero: bool,
    /// C: youseeit
    seen: bool,
}

impl Game {
    /// Says that monster `monster` hits the hero with `attack`.
    /// C: mhitu.c:hitmsg()
    pub(super) fn report_hit(&mut self, monster: MonsterId, attack: &Attack) {
        let index = self.context.fight_state.attack_index;
        // Note: if opposite gender, "seductively"; if same gender,
        // "engagingly" for nymph, normal msg for others.
        let seduction = self.could_seduce(Creature::Monster(monster), Creature::Hero, Some(attack));
        let m = self.monsters.get(monster);
        let (id, species) = (m.id, m.species);
        let name = self.monster_name_upper(monster);
        let m = self.monsters.get(monster);
        if seduction != 0 && !m.cancelled && m.special_attack_timeout == 0 {
            let how = if !self.hero.blind() {
                "smiles at"
            } else if !self.hero.deaf() {
                "talks to"
            } else {
                "touches"
            };
            let manner = if seduction == 2 {
                "engagingly"
            } else {
                "seductively"
            };
            self.print_monster_message(Some(monster), &format!("{name} {how} you {manner}."));
        } else {
            let kind = attack.kind;
            let mut mark = "!";
            let mut name = name;
            let verb = match kind {
                AT_BITE => "bites",
                AT_KICK => {
                    if self.creature_type(Creature::Hero).thick_skinned() {
                        mark = ".";
                    }
                    "kicks"
                }
                AT_STNG => "stings",
                AT_BUTT => "butts",
                AT_TUCH => "touches you",
                AT_TENT => {
                    name = possessive(&name);
                    "tentacles suck your brain"
                }
                AT_EXPL | AT_BOOM => "explodes",
                _ => "hits",
            };
            // If hit by same monster with consecutive attacks of the same
            // kind, "again".
            let again = match (self.context.fight_state.last_hit, index) {
                (Some((last_id, last_species, Some(last), last_kind)), Some(index))
                    if last_id == id
                        && last_species == species
                        && index == last + 1
                        && last_kind == attack.kind =>
                {
                    " again"
                }
                _ => "",
            };
            self.print_monster_message(Some(monster), &format!("{name} {verb}{again}{mark}"));
        }
        self.context.fight_state.last_hit = Some((id, species, index, attack.kind));
    }

    /// Monster `monster` misses the hero.
    /// C: mhitu.c:missmu()
    fn report_miss(&mut self, monster: MonsterId, near_miss: bool, attack: &Attack) {
        self.context.fight_state.last_hit = None;
        self.mark_unseen_attacker(monster);
        let name = self.monster_name_upper(monster);
        let seduces = self.could_seduce(Creature::Monster(monster), Creature::Hero, Some(attack))
            != 0
            && !self.monsters.get(monster).cancelled;
        let line = if seduces {
            format!("{name} pretends to be friendly.")
        } else if near_miss && self.flags.verbose {
            format!("{name} just misses!")
        } else {
            format!("{name} misses!")
        };
        self.print_monster_message(Some(monster), &line);
        self.stop_occupation();
    }

    /// Remembers an attacker that the hero cannot see.
    fn mark_unseen_attacker(&mut self, monster: MonsterId) {
        if !self.can_spot_monster(monster) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.map_invisible(x, y);
        }
    }

    /// Monster `monster` swings `weapon` at the hero.
    /// C: mhitu.c:mswings()
    fn report_swing_at_hero(&mut self, monster: MonsterId, weapon: ObjectId, bash: bool) {
        if self.flags.verbose
            && !self.hero.blind()
            && self.monsters.monster_visible(&self.hero, monster)
        {
            let name = self.monster_name_upper(monster);
            let (verb, his) = self.in_call_order(
                |g| g.objects.swing_verb(&g.catalog, &mut g.rng, weapon, bash),
                |g| g.monster_his(monster),
            );
            let one_of = if self.objects.get(weapon).quantity > 1 {
                "one of "
            } else {
                ""
            };
            let what = self.object_name(weapon);
            self.print_monster_message(
                Some(monster),
                &format!("{name} {verb} {one_of}{his} {what}."),
            );
        }
    }

    /// Monster `monster` attacks where the hero is not.
    /// C: mhitu.c:wildmiss()
    fn report_wild_miss(&mut self, monster: MonsterId, attack: &Attack) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster).clone();
        let invisible = self.hero.invisible();
        let unseen = !m.can_see || (invisible && !t.perceives());
        let displaced = self.hero.displaced();
        let submerged = self.underwater();
        // Need to have some basis for attacking the wrong spot.
        if !unseen && !displaced && !submerged {
            let name = self.monster_name_or_someone_upper(monster);
            self.impossible(&format!(
                "{name} attacks you without knowing your location?"
            ));
            return;
        }
        // No map_invisible() -- no way to tell where _this_ is coming from.
        if !self.flags.verbose
            || !self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
        {
            return;
        }
        // Maybe it's attacking an image around the corner?
        let seduction = if matches!(attack.damage_type, AD_SEDU | AD_SSEX) {
            self.could_seduce(Creature::Monster(monster), Creature::Hero, Some(attack))
        } else {
            0
        };
        let name = self.monster_name_upper(monster);
        self.interface
            .set_message_location(m.position.x, m.position.y);
        let image = if invisible { "invisible " } else { "" };
        let line = if unseen {
            let swings = match attack.kind {
                AT_BITE => "snaps",
                AT_KICK => "kicks",
                AT_STNG | AT_BUTT => "lunges",
                _ if t.has_no_limbs() => "lunges",
                _ => "swings",
            };
            if seduction != 0 {
                format!("{name} tries to touch you and misses!")
            } else {
                match self.rng.below(3) {
                    0 => format!("{name} {swings} wildly and misses!"),
                    1 => format!("{name} attacks a spot beside you."),
                    _ => {
                        let what = if self
                            .level
                            .is_water_wall(m.believed_hero_position.x, m.believed_hero_position.y)
                        {
                            "empty water"
                        } else {
                            "thin air"
                        };
                        format!("{name} strikes at {what}!")
                    }
                }
            }
        } else if displaced {
            // Give 'displaced' message even if hero is Blind.
            if seduction != 0 {
                let manner = if seduction == 2 {
                    "engagingly"
                } else {
                    "seductively"
                };
                format!("{name} smiles {manner} at your {image}displaced image...")
            } else {
                format!("{name} strikes at your {image}displaced image and misses you!")
            }
        } else if seduction != 0 {
            // Monsters may miss especially on water level where bubbles shake
            // the player here and there.
            format!("{name} reaches towards your distorted image.")
        } else {
            format!("{name} is fooled by water reflections and misses!")
        };
        self.print_message(&line);
    }

    /// C: mhitu.c:calc_mattacku_vars()
    fn attack_situation(&mut self, monster: MonsterId) -> AttackSituation {
        let m = self.monsters.get(monster);
        let (believed_x, believed_y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        // Initialize/reset Mthrown location.
        self.context.projectile_position = self.hero.position;
        self.context.not_on_head = false;
        AttackSituation {
            out_of_reach: !self.monsters.is_near_monster(
                monster,
                Coord {
                    x: believed_x,
                    y: believed_y,
                },
            ),
            found_hero: self.hero.is_at(believed_x, believed_y),
            seen: self.can_see_monster(monster),
        }
    }

    /// Monster `monster` bumps into the hero, who was hiding or posing as
    /// something: whether the hero was. `seen` if the attacker is.
    /// C: mhitu.c:mattacku()
    fn hidden_hero_is_found(&mut self, monster: MonsterId, seen: bool) -> bool {
        let you = self.creature_type(Creature::Hero);
        let hero = self.hero.position;
        if self.hero.undetected {
            self.mark_unseen_attacker(monster);
            self.hero.undetected = false;
            if you.is_hider() && self.hero.current_species != PM_TRAPPER {
                self.hero_falls_on_attacker(monster);
                return true;
            }
            // Surface hider.
            if !seen {
                self.print_message("It tries to move where you are hiding.");
            } else {
                let object =
                    self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
                // The message is directed at the monster, which makes "laid by
                // you" wrong.
                let laid = object.filter(|&o| self.objects.get(o).kind == EGG);
                let special = laid.map(|o| std::mem::take(&mut self.objects.get_mut(o).special));
                // This overrides hallucination, for the monster's perspective.
                let who = self.monster_exact_name(monster);
                let form = self.hero_form_name();
                let name = self.hero_extras.player_name.clone();
                if you.symbol == S_EEL || self.hero.current_species == PM_TRAPPER {
                    self.print_message(&format!(
                        "Wait, {who}!  There's a hidden {form} named {name} there!"
                    ));
                } else if let Some(object) = object {
                    let what = self.full_object_name(object);
                    self.print_message(&format!(
                        "Wait, {who}!  There's a {form} named {name} hiding under {what}!"
                    ));
                }
                if let (Some(egg), Some(special)) = (laid, special) {
                    self.objects.get_mut(egg).special = special;
                }
            }
            self.update_location(hero.x, hero.y);
            return true;
        }
        let pose = self.hero.appearance_type;
        // Hero might be a mimic.
        if you.symbol == S_MIMIC && pose != crate::monster::creation::APPEARANCE_NOTHING {
            self.mark_unseen_attacker(monster);
            let sticky = you.sticks();
            if sticky && !seen {
                self.print_message("It gets stuck on you.");
            } else {
                let who = self.monster_exact_name(monster);
                let form = self.hero_form_name();
                let name = self.hero_extras.player_name.clone();
                self.print_message(&format!("Wait, {who}!  That's a {form} named {name}!"));
            }
            if sticky {
                self.hero.set_stuck_to(&mut self.display, Some(monster));
            }
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
            self.hero.appearance = 0;
            self.update_location(hero.x, hero.y);
            return true;
        }
        // Non-mimic hero might be mimicking an object after eating mimic
        // corpse.
        if pose != crate::monster::creation::APPEARANCE_OBJECT {
            return false;
        }
        self.mark_unseen_attacker(monster);
        let form = an(self.hero_form_name());
        if seen {
            let who = self.monster_exact_name(monster);
            let what =
                self.catalog
                    .posing_object_name(&self.hero_extras, pose, self.hero.appearance);
            let name = self.hero_extras.player_name.clone();
            self.print_message(&format!(
                "Wait, {who}!  That {what} is really {form} named {name}!"
            ));
        } else {
            let gold = self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .likes_gold()
                && self.hero.appearance == GOLD_PIECE.0 as u32;
            let what = if gold {
                "tries to pick you up"
            } else {
                "disturbs you"
            };
            self.print_message(&format!("Something {what}!"));
        }
        if self.context.multi_turn < 0 {
            let what = if self.hero.is_polymorphed() {
                an(self.hero_form_name_by_current_sex())
            } else {
                "yourself".to_owned()
            };
            // Immediately stop mimicking.
            self.end_multi_turn(Some(&format!("You appear to be {what} again.")));
        }
        true
    }

    /// The hero, who hid at the ceiling, falls where monster `monster` is, and
    /// a piercer onto it.
    /// C: mhitu.c:mattacku()
    fn hero_falls_on_attacker(&mut self, monster: MonsterId) {
        let hero = self.hero.position;
        let ceiling = self.ceiling(hero);
        self.you(&format!("fall from the {ceiling}!"));
        // Take monster off map now so that its location is eligible for placing
        // hero.
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.level.take_monster_off_map(x, y);
        let form = self.hero.current_species;
        let spot = self.nearby_position(hero, form).filter(|_| {
            // A fish won't voluntarily swap positions when it's in water and
            // hero is over land.
            !(self.monsters.monster_type_of(&self.catalog, monster).symbol == S_EEL
                && self.is_pool(x, y)
                && !self.is_pool(hero.x, hero.y))
        });
        let Some(mut spot) = spot else {
            self.monsters.place_monster(&mut self.level, monster, x, y); // Put back.
            self.update_location(hero.x, hero.y); // The hero is no longer hiding.
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} draws back as you drop!"));
            return;
        };
        // Put monster at hero's spot and move hero.
        self.update_location(x, y); // Finish removal.
        self.monsters
            .place_monster(&mut self.level, monster, hero.x, hero.y);
        if self.monsters.get(monster).worm_number != 0 {
            self.worm_moves(monster);
            // Tail hasn't grown, so if it is now there then one of its original
            // spots must be free.
            if self.level.monster_at_position(spot.x, spot.y).is_some()
                && let Some(other) = self.nearby_position(hero, form)
            {
                spot = other;
            }
        }
        self.teleport_hero_to(spot, crate::hero::teleport::MOVE_ALLOW_DRAG);
        self.set_believed_hero_position(monster);
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
        if self.creature_type(Creature::Hero).symbol != S_PIERCER {
            return; // Lurkers don't attack.
        }
        let helmet = self.monsters.which_armor(&self.objects, monster, W_ARMH);
        if self.objects.hard_helmet(&self.catalog, helmet) {
            let whose = possessive(&self.monster_name(monster));
            let name =
                self.armor_simple_name(helmet.expect("hard_helmet() is true only for a helmet"));
            self.your(&format!("blow glances off {whose} {name}."));
            return;
        }
        let name = self.monster_name_upper(monster);
        if 3 + self.monster_armor_class(monster) <= self.rng.roll(20) {
            self.print_message(&format!("{name} is hit by a falling piercer (you)!"));
            let damage = self.rng.dice(3, 6);
            self.monsters.get_mut(monster).hit_points -= damage;
            if self.monsters.get(monster).hit_points < 1 {
                self.hero_killed(monster);
            }
        } else {
            self.print_message(&format!("{name} is almost hit by a falling piercer (you)!"));
        }
    }

    /// Monster `monster` makes its attacks on the hero; true if it died.
    /// C: mhitu.c:mattacku()
    pub(crate) fn monster_attacks_hero(&mut self, monster: MonsterId) -> bool {
        // Is it near you?  Affects your actions.
        let ranged = self.monsters.monster_distance_to_hero(&self.hero, monster) > 3;
        let mut situation = self.attack_situation(monster);
        if !ranged {
            self.set_multi_turn(0);
        }
        if self.monsters.get(monster).is_dead() {
            return true;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // If swallowed, can only be affected by u.ustuck.
        if self.underwater() && !t.is_swimmer() {
            return false;
        }
        if self.hero.swallowed {
            if self.hero.stuck_to != Some(monster) {
                return false;
            }
            let hero = self.hero.position;
            let m = self.monsters.get_mut(monster);
            m.believed_hero_position = Coord {
                x: hero.x,
                y: hero.y,
            };
            if self.hero.invulnerable {
                return false; // Stomachs can't hurt you!
            }
            situation.out_of_reach = false;
            situation.found_hero = true;
        } else if let Some(steed) = self.hero.steed {
            if steed == monster {
                // Your steed won't attack you.
                return false;
            }
            // Orcs like to steal and eat horses and the like.
            let odds = if t.is_orc() { 2 } else { 4 };
            if self.rng.below(odds) == 0 && self.monsters.monster_next_to_hero(&self.hero, monster)
            {
                return self.monster_attacks_steed(monster, steed);
            }
        }
        if !situation.out_of_reach
            && situation.found_hero
            && !self.hero.swallowed
            && self.hidden_hero_is_found(monster, situation.seen)
        {
            return false;
        }

        // Work out the armor class differential.
        let armor_class = i32::from(self.hero.armor_class);
        let mut to_hit = 10
            + if armor_class >= 0 {
                armor_class
            } else {
                -self.rng.roll(-armor_class)
            };
        let m = self.monsters.get(monster).clone();
        to_hit += i32::from(m.level);
        if self.context.multi_turn < 0 {
            to_hit += 4;
        }
        if (self.hero.invisible() && !t.perceives()) || !m.can_see {
            to_hit -= 2;
        }
        if m.trapped {
            to_hit -= 2;
        }
        to_hit = to_hit.max(1);

        // Make eels visible the moment they try to attack.
        if t.symbol == S_EEL
            && m.invisible
            && self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
        {
            self.monsters.get_mut(monster).invisible = false;
            self.update_location(m.position.x, m.position.y);
        }

        // Special demon handling code, and special lycanthrope handling code.
        if m.shapeshifter_species == NON_PM
            && !m.cancelled
            && !situation.out_of_reach
            && (t.is_demon() || t.is_were())
        {
            self.monster_summons(monster, situation.seen);
            // Were_summon()/msummon() might have resulted in monster fleeing.
            if self.monsters.get(monster).fleeing && !m.fleeing {
                return false;
            }
        }
        if self.hero.invulnerable {
            // Monsters won't attack you.
            self.report_invulnerable(monster, &situation);
            return false;
        }
        // Unlike defensive stuff, don't let them use item _and_ attack.
        if let Some(item) = self.find_offensive_item(monster) {
            match self.use_offensive_item(monster, item) {
                0 => {}
                offended => return offended == 1,
            }
        }

        self.context.fight_state.skip_brain_eating = false;
        let first_found = situation.found_hero;
        let mut results = [AttackOutcome::MISSED; NATTK];
        let mut only_magic = false;
        self.context.fight_state.attack_roll = 0;
        for index in 0..NATTK {
            // Recalc in case attack moved hero, or killed the monster.
            if self.monsters.get(monster).is_dead() {
                return true;
            }
            if index > 0 {
                situation = self.attack_situation(monster);
                // If hero was found but isn't anymore, avoid wildmiss now.
                if first_found && !situation.found_hero {
                    continue;
                }
                // (Hero might have been displaced.)
                let at = self.context.projectile_position;
                if !self.hero.is_at(at.x, at.y) {
                    continue;
                }
            }
            self.context.fight_state.weapon = None;
            let previous = if index > 0 {
                results[index - 1]
            } else {
                AttackOutcome::MISSED
            };
            let chosen =
                self.choose_attack(Creature::Monster(monster), Creature::Hero, index, previous);
            let kind = chosen.attack.kind;
            if (self.hero.swallowed && kind != AT_ENGL)
                || (only_magic && kind != AT_MAGC)
                || (self.context.fight_state.skip_brain_eating
                    && kind == AT_TENT
                    && chosen.attack.damage_type == AD_DRIN)
            {
                continue;
            }
            let (result, wild_miss) =
                self.one_attack_on_hero(monster, index, &chosen, &situation, to_hit, &results);
            only_magic |= wild_miss;
            let Some(result) = result else {
                continue; // C's `continue` skips what follows too.
            };
            results[index] = result;
            if self.display.state.update_status {
                self.update_status_lines();
            }
            // Give player a chance of waking up before dying -kaa.
            if result == AttackOutcome::HIT
                && self.hero.fell_asleep_at != 0
                && self.hero.fell_asleep_at < self.clock.moves
                && self.rng.below(10) == 0
            {
                self.context.multi_turn = -1;
                self.context.loop_state.can_move_message =
                    Some("The combat suddenly awakens you.".to_owned());
            }
            if result.contains(AttackOutcome::AGGRESSOR_DIED) {
                return true; // Attacker dead.
            }
            if result.contains(AttackOutcome::AGGRESSOR_DONE) {
                break; // Attacker teleported, no more attacks.
            }
            // Sum[i] == 0: unsuccessful attack.
        }
        false
    }

    /// Monster `monster` attacks the hero's `steed` instead, which strikes
    /// back; true if `monster` died.
    /// C: mhitu.c:mattacku()
    fn monster_attacks_steed(&mut self, monster: MonsterId, steed: MonsterId) -> bool {
        // Attack your steed instead.
        let result = self.monster_attacks_monster(monster, steed);
        if result.contains(AttackOutcome::AGGRESSOR_DIED) {
            return true;
        }
        // Make sure steed is still alive and within range.
        if result.contains(AttackOutcome::DEFENDER_DIED)
            || self.hero.steed.is_none()
            || !self.monsters.monster_next_to_hero(&self.hero, monster)
        {
            return false;
        }
        // Let your steed retaliate.
        let m = self.monsters.get(monster);
        self.context.projectile_position = m.position;
        self.context.not_on_head = false;
        self.monster_attacks_monster(steed, monster)
            .contains(AttackOutcome::DEFENDER_DIED)
    }

    /// C: mhitu.c:mattacku()
    fn report_invulnerable(&mut self, monster: MonsterId, situation: &AttackSituation) {
        if self.hero.stuck_to == Some(monster) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} loosens its grip slightly."),
            );
        } else if !situation.out_of_reach {
            if situation.seen || self.senses_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} starts to attack you, but pulls back."));
            } else {
                self.you_feel("something move nearby.");
            }
        }
    }

    /// Monster `monster` makes attack number `index`, `chosen`, on the hero;
    /// `None` if it cannot. True with it if the monster missed wildly, so that
    /// only its spells follow.
    /// C: mhitu.c:mattacku()
    #[allow(clippy::too_many_arguments)] // the state of C's loop over attacks
    fn one_attack_on_hero(
        &mut self,
        monster: MonsterId,
        index: usize,
        chosen: &ChosenAttack,
        situation: &AttackSituation,
        to_hit: i32,
        results: &[AttackOutcome; NATTK],
    ) -> (Option<AttackOutcome>, bool) {
        let attack = &chosen.attack;
        let kind = attack.kind;
        let near = !situation.out_of_reach;
        let creature = Creature::Monster(monster);
        self.context.fight_state.attack_index = chosen.table_index;
        let result = match kind {
            // "Hands on" attacks.
            AT_CLAW | AT_KICK | AT_BITE | AT_STNG | AT_TUCH | AT_BUTT | AT_TENT => {
                if kind == AT_KICK && self.is_trapped_in_pit(creature) {
                    return (None, false);
                }
                let m = self.monsters.get(monster);
                let hero = self.creature_type(Creature::Hero);
                if !near
                    || !(m.weapon.is_none()
                        || m.confused
                        || self.hero.conflict()
                        || !hero.touch_petrifies())
                {
                    return (Some(AttackOutcome::MISSED), false);
                }
                if !situation.found_hero {
                    self.report_wild_miss(monster, attack);
                    // Skip any remaining non-spell attacks.
                    return (Some(AttackOutcome::MISSED), true);
                }
                let roll = self.rng.roll(20 + index as i32);
                self.context.fight_state.attack_roll = roll;
                if to_hit <= roll {
                    self.report_miss(monster, to_hit == roll, attack);
                    return (Some(AttackOutcome::MISSED), false);
                }
                if hero.unsolid() && self.grab_fails(creature, Creature::Hero, attack) {
                    return (None, false);
                }
                if kind == AT_KICK && hero.thick_skinned() {
                    return (Some(AttackOutcome::MISSED), false);
                }
                Some(self.monster_hits_hero(monster, attack))
            }
            AT_HUGS => {
                // Automatic if prev two attacks succeed. Note: if displaced,
                // prev attacks never succeeded.
                let held = self.hero.stuck_to == Some(monster);
                let squeezes = near
                    && index >= 2
                    && !results[index - 1].is_empty()
                    && !results[index - 2].is_empty();
                if (squeezes || held) && !self.grab_fails(creature, Creature::Hero, attack) {
                    return (Some(self.monster_hits_hero(monster, attack)), false);
                }
                Some(AttackOutcome::MISSED)
            }
            AT_GAZE => {
                // Can affect you either ranged or not. Medusa gaze already
                // operated through m_respond in dochug(); don't gaze more than
                // once per round.
                if self.monsters.get(monster).species == PM_MEDUSA {
                    return (Some(AttackOutcome::MISSED), false);
                }
                Some(self.monster_gazes_at_hero(monster, attack))
            }
            AT_EXPL if near => {
                // Automatic hit if next to, and aimed at you.
                Some(self.monster_explodes_at_hero(monster, attack, situation.found_hero))
            }
            AT_ENGL if near => {
                if !situation.found_hero {
                    self.report_engulf_miss(monster, situation.seen);
                    return (Some(AttackOutcome::MISSED), false);
                }
                let waiting = self.monsters.get(monster).special_attack_timeout != 0;
                let hits = self.hero.swallowed
                    || (!waiting && {
                        self.context.fight_state.attack_roll = self.rng.roll(20 + index as i32);
                        to_hit > self.context.fight_state.attack_roll
                    });
                if hits {
                    self.flush_screen(true); // Force swallowing monster to be displayed.
                    return (Some(self.monster_engulfs_hero(monster, attack)), false);
                }
                // Without a roll, C compares with the one for an earlier
                // attack.
                let roll = self.context.fight_state.attack_roll;
                self.report_miss(monster, to_hit == roll, attack);
                Some(AttackOutcome::MISSED)
            }
            AT_BREA if !near => Some(self.monster_breathes_at_hero(monster, attack)),
            AT_SPIT if !near => Some(self.monster_spits_at_hero(monster, attack)),
            AT_WEAP => {
                if !near {
                    if !self.topology.is_named(self.hero.level, "rogue") {
                        self.monster_throws_at_hero(monster);
                    }
                    return (Some(AttackOutcome::MISSED), false);
                }
                let (result, wild_miss) =
                    self.weapon_attack_on_hero(monster, index, attack, situation, to_hit);
                return (Some(result), wild_miss);
            }
            AT_MAGC => Some(if near {
                self.monster_casts_spell(monster, attack, true, situation.found_hero)
            } else {
                self.monster_casts_ray(monster, attack)
            }),
            _ => Some(AttackOutcome::MISSED), // No attack.
        };
        (result, false)
    }

    /// Monster `monster` attacks the hero with its weapon.
    /// C: mhitu.c:mattacku()
    fn weapon_attack_on_hero(
        &mut self,
        monster: MonsterId,
        index: usize,
        attack: &Attack,
        situation: &AttackSituation,
        to_hit: i32,
    ) -> (AttackOutcome, bool) {
        // Rare but happens: the monster may have stolen or lost its weapon.
        let m = self.monsters.get(monster);
        if m.weapon_check == NEED_WEAPON || m.weapon.is_none() {
            self.monsters.get_mut(monster).weapon_check = NEED_HTH_WEAPON;
            // Mon_wield_item resets weapon_check as appropriate.
            if self.monster_wields_item(monster) {
                return (AttackOutcome::MISSED, false);
            }
        }
        if !situation.found_hero {
            self.report_wild_miss(monster, attack);
            return (AttackOutcome::MISSED, true);
        }
        let weapon = self.monsters.get(monster).weapon;
        self.context.fight_state.weapon = weapon;
        let mut to_hit = to_hit;
        if let Some(w) = weapon {
            let bash = self.objects.is_polearm(&self.catalog, w)
                && ArtifactNumber(self.objects.get(w).artifact as i16) != ART_SNICKERSNEE
                && self.monsters.monster_next_to_hero(&self.hero, monster);
            to_hit += self.weapon_to_hit(w, Creature::Hero);
            self.report_swing_at_hero(monster, w, bash);
        }
        let roll = self.rng.roll(20 + index as i32);
        self.context.fight_state.attack_roll = roll;
        self.context.fight_state.die_roll = roll;
        // KMH -- Don't accumulate to-hit bonuses: the bonus stays in this copy.
        let result = if to_hit > roll {
            self.monster_hits_hero(monster, attack)
        } else {
            self.report_miss(monster, to_hit == roll, attack);
            AttackOutcome::MISSED
        };
        (result, false)
    }

    /// C: mhitu.c:mattacku()
    fn report_engulf_miss(&mut self, monster: MonsterId, seen: bool) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.digests() || seen {
            let name = self.monster_name_upper(monster);
            let how = if t.digests() {
                "gulps some air!"
            } else {
                "lunges forward and recoils!"
            };
            self.print_monster_message(Some(monster), &format!("{name} {how}"));
        } else {
            let what = if t.is_whirly() {
                "rushing noise"
            } else {
                "splat"
            };
            self.you_hear(&format!("a {what} nearby."));
        }
    }

    /// Demon or lycanthrope `monster` may call for help, or change form.
    /// C: mhitu.c:summonmu()
    fn monster_summons(&mut self, monster: MonsterId, seen: bool) {
        // Demons, except Balrogs and incubi, can summon others.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.is_demon() {
            if !matches!(Species(t.index as i16), PM_BALROG | PM_AMOROUS_DEMON) {
                let odds = if self.topology.in_hell(self.hero.level) {
                    10
                } else {
                    16
                };
                if self.rng.below(odds) == 0 {
                    self.summon_kin(Some(monster));
                }
            }
            return; // No such thing as a demon were creature, so we're done.
        }
        if !t.is_were() {
            return;
        }
        let protected = self.hero.protected_from_shape_changers();
        if t.is_human() {
            // Maybe switch to animal form.
            let night = i32::from(self.clock.night());
            if !protected && self.rng.below(5 - night * 2) == 0 {
                self.change_were(monster);
            }
        } else if protected || self.rng.below(30) == 0 {
            // Maybe switch back to human form.
            self.change_were(monster);
        }
        // The above might have changed its type.
        if self.rng.below(10) != 0 {
            return;
        }
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} summons help!"));
        }
        // Technically, human form shouldn't summon.
        let species = self.monsters.get(monster).species;
        let (helpers, visible, kind) = self.summon_for_were(species, false);
        if seen {
            if helpers > 0 {
                if visible == 0 {
                    self.you_feel("hemmed in.");
                }
            } else {
                self.print_message("But none comes.");
            }
            return;
        }
        let from_nowhere = if self.hero.deaf() {
            " from nowhere"
        } else {
            let verb = self.monsters.growl_verb(&self.catalog, monster);
            let growls = plural(verb);
            self.print_message(&format!("Something {growls}!"));
            ""
        };
        if helpers > 0 {
            if visible < 1 {
                self.you_feel("hemmed in.");
            } else {
                let what = if visible == 1 {
                    format!("{} appears", an(kind))
                } else {
                    format!("{} appear", plural(kind))
                };
                let what = capitalized(what);
                self.print_message(&format!("{what}{from_nowhere}!"));
            }
        } // Else no help came; but you didn't know it tried.
    }

    /// Monster `monster`'s attack hits the hero; what came of it.
    /// C: mhitu.c:hitmu()
    fn monster_hits_hero(&mut self, monster: MonsterId, attack: &Attack) -> AttackOutcome {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let old_form = self.creature_type(Creature::Hero);
        // If the monster is undetected & hits you, you should know where the
        // attack came from.
        self.mark_unseen_attacker(monster);
        if self.monsters.get(monster).undetected && (t.hides_under() || t.symbol == S_EEL) {
            self.attacker_leaves_hiding(monster);
        }
        // First determine the base damage done.
        let (count, sides) = (i32::from(attack.dice_count), i32::from(attack.dice_sides));
        let mut damage = self.rng.dice(count, sides);
        let m = self.monsters.get(monster);
        if (t.is_undead() || m.is_vampire_shapeshifter())
            && nethack_data::support::calendar::midnight(
                &nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now),
            )
        {
            damage += self.rng.dice(count, sides); // Extra damage.
        }
        let mut result = AttackResult {
            damage,
            ..AttackResult::default()
        };
        self.attack_has_effect(monster, Creature::Hero, attack, &mut result);
        let armed = self.monsters.get(monster).weapon.is_some();
        self.attack_knocks_back(
            Creature::Monster(monster),
            Creature::Hero,
            attack,
            &mut result.flags,
            armed,
        );
        if result.done {
            return result.flags;
        }
        if self.hero.current_hit_points() < 1 {
            // Already dead? Change back, or die, as appropriate.
            self.monster_damages_hero(monster, 1);
            result.damage = 0;
        }
        // Negative armor class reduces chance to be hit, but also reduces
        // damage done when hit.
        let armor_class = i32::from(self.hero.armor_class);
        if result.damage != 0 && armor_class < 0 {
            result.damage = (result.damage - self.rng.roll(-armor_class)).max(1);
        }
        if result.damage > 0 {
            // The Mitre of Holiness protects, even if not currently blessed.
            let mitre = self.hero_extras.role.species == nethack_data::tables::ids::PM_CLERIC
                && self
                    .hero_extras
                    .worn
                    .helmet
                    .is_some_and(|h| self.objects.is_quest_artifact(&self.hero_extras, h))
                && self.hates_blessings(Creature::Monster(monster));
            result.damage = if mitre {
                (result.damage + 1) / 2
            } else {
                self.hero.maybe_half_physical_damage(result.damage)
            };
            if result.permanent {
                // Death's life force drain.
                self.drain_life_force(result.damage);
            }
            self.monster_damages_hero(monster, result.damage);
        }
        let outcome = if result.damage != 0 {
            self.hero_form_responds(old_form, monster, attack)
        } else {
            AttackOutcome::HIT
        };
        self.stop_occupation();
        outcome
    }

    /// Hiding monster `monster` shows itself by attacking.
    /// C: mhitu.c:hitmu()
    fn attacker_leaves_hiding(&mut self, monster: MonsterId) {
        self.monsters.get_mut(monster).undetected = false;
        if self.telepathy_senses_monster(monster) || self.hero.detect_monsters() {
            return;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if let Some(object) = self.level.objects_at[crate::dungeon::level::cell_index(x, y)] {
            let what = if self.hero.blind() && !self.objects.get(object).description_known {
                "something".to_owned()
            } else if self.is_pool(x, y) && !self.underwater() {
                "the water".to_owned()
            } else {
                self.full_object_name(object)
            };
            let name = self.a_monster_name_upper(monster);
            // Mtmp might be invisible with hero unable to see same.
            let name = if name == "It" {
                "Something".to_owned()
            } else {
                name
            };
            self.print_message(&format!("{name} was hidden under {what}!"));
        }
        self.update_location(x, y);
    }

    /// Part of `damage` comes off the hero's maximum hit points.
    /// C: mhitu.c:hitmu()
    fn drain_life_force(&mut self, damage: i32) {
        let mut loss = self.rng.below(damage / 2 + 1);
        let level = self.hero.experience_level;
        let polymorphed = self.hero.is_polymorphed();
        let maximum = self.hero.max_hit_points;
        if polymorphed || maximum > 25 * level {
            loss = damage;
        } else if maximum > 10 * level {
            loss += damage / 2;
        } else if maximum > 5 * level {
            loss += damage / 4;
        }
        let (minimum, most) = if polymorphed {
            let form = i32::from(self.creature_type(Creature::Hero).level);
            (form.min(level), &mut self.hero.polymorph_max_hit_points)
        } else {
            (level.max(1), &mut self.hero.max_hit_points)
        };
        if *most - loss > minimum {
            *most -= loss;
        } else if *most > minimum {
            *most = minimum;
        }
        self.display.state.update_status = true;
    }

    /// The hero loses `damage` hit points to monster `monster`.
    /// C: mhitu.c:mdamageu()
    pub(crate) fn monster_damages_hero(&mut self, monster: MonsterId, damage: i32) {
        self.display.state.update_status = true;
        if self.hero.is_polymorphed() {
            self.hero.polymorph_hit_points -= damage;
            self.show_damage(damage);
            let hero = &mut self.hero;
            hero.polymorph_hit_points =
                hero.polymorph_hit_points.min(hero.polymorph_max_hit_points);
            if hero.polymorph_hit_points < 1 {
                self.return_to_own_form();
            }
            return;
        }
        self.hero.hit_points -= damage;
        self.show_damage(damage);
        self.hero.hit_points = self.hero.hit_points.min(self.hero.max_hit_points);
        if self.hero.hit_points < 1 {
            self.hero_killed_by_monster(monster, crate::end_of_game::Death::Died);
        }
    }

    /// Tells how many hit points the hero lost, if option `showdamage` is on.
    /// C: hack.c:showdamage()
    pub(crate) fn show_damage(&mut self, damage: i32) {
        if self.options.instance_flags.showdamage && damage != 0 {
            let left = self.hero.current_hit_points();
            self.print_message(&format!("[HP {}, {left} left]", -damage));
        }
    }

    /// Disease of monster `monster`; false if the hero resists it.
    /// C: mhitu.c:diseasemu()
    pub(super) fn monster_infects_hero(&mut self, monster: MonsterId) -> bool {
        const SICK_NONVOMITABLE: u32 = 2;
        if self.resists_sickness() {
            self.you_feel("a slight illness.");
            return false;
        }
        let already = self.hero.properties[SICK].intrinsic;
        let turns = if already != 0 {
            already / 3 + 1
        } else {
            let constitution = i32::from(self.current_attribute(A_CON));
            i64::from(self.rng.range(constitution, 20))
        };
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let cause = species_name(&t, false);
        self.make_sick(turns, Some(cause), true, SICK_NONVOMITABLE);
        true
    }

    /// Whether slippery clothing keeps monster `monster` from holding the
    /// hero.
    /// C: mhitu.c:u_slip_free()
    pub(super) fn hero_slips_free(&mut self, monster: MonsterId, attack: &Attack) -> bool {
        // Greased armor does not protect against AT_ENGL+AD_WRAP.
        if attack.kind == AT_ENGL {
            return false;
        }
        let damage_type = attack.damage_type;
        let w = &self.hero_extras.worn;
        let object = if damage_type == AD_DRIN {
            w.helmet
        } else {
            w.cloak.or(w.body_armor).or(w.shirt)
        };
        // If your cloak/armor is greased, monster slips off; this protection
        // might fail (33% chance) when the armor is cursed.
        let Some(object) = object else {
            return false;
        };
        let o = self.objects.get(object);
        let (greased, kind) = (o.greased, o.kind);
        if !(greased || kind == OILSKIN_CLOAK) || (o.cursed && self.rng.below(3) == 0) {
            return false;
        }
        let name = self.monster_name_upper(monster);
        let how = if damage_type == AD_WRAP {
            "slips off of"
        } else {
            "grabs you, but cannot hold onto"
        };
        let why = if greased { "greased" } else { "slippery" };
        // Avoid "slippery slippery cloak" for undiscovered oilskin cloak.
        let what = if greased || self.catalog.object_types.types[kind.index()].name_known {
            self.object_name(object)
        } else {
            "cloak".to_owned()
        };
        self.print_monster_message(Some(monster), &format!("{name} {how} your {why} {what}!"));
        if greased && self.rng.below(2) == 0 {
            self.print_message_the("grease wears off.");
            self.objects.get_mut(object).greased = false;
            self.update_inventory();
        }
        true
    }

    /// The hero loses intrinsic speed.
    /// C: mhitu.c:u_slow_down()
    pub(super) fn hero_slows_down(&mut self) {
        self.hero.properties[FAST].intrinsic = 0;
        if !self.hero.has_property(FAST) {
            self.you("slow down.");
        } else {
            // Speed boots.
            self.your("quickness feels less natural.");
        }
        self.exercise(A_DEX, false);
    }

    /// Erodes a random piece of the hero's armor.
    /// C: uhitm.c:erode_armor(), for the hero
    pub(super) fn erode_hero_armor(&mut self, kind: ErosionType) {
        loop {
            let place = self.rng.below(5);
            let w = &self.hero_extras.worn;
            if place == 1 {
                if let Some(target) = w.cloak.or(w.body_armor).or(w.shirt) {
                    let name = self.object_name(target);
                    self.erode_object(target, Some(&name), kind, EF_GREASE | EF_VERBOSE);
                }
                return;
            }
            let target = match place {
                0 => w.helmet,
                2 => w.shield,
                3 => w.gloves,
                _ => w.boots,
            };
            if let Some(target) = target {
                let name = self.object_name(target);
                if self.erode_object(target, Some(&name), kind, EF_GREASE)
                    != ErosionOutcome::Nothing
                {
                    return;
                }
            }
        }
    }

    /// The hero loses `amount` magical energy.
    /// C: trap.c:drain_en()
    pub(crate) fn drain_hero_energy(&mut self, amount: i32, maximum_already_drained: bool) {
        let mut mark = if maximum_already_drained { '!' } else { '.' };
        let what = if self.hero.max_energy < 1 {
            // Energy is completely gone.
            if self.hero.energy != 0 || self.hero.max_energy != 0 {
                self.hero.energy = 0;
                self.hero.max_energy = 0;
                self.display.state.update_status = true;
            }
            "momentarily lethargic"
        } else {
            // Throttle further loss a bit when there's not much left to lose.
            let mut amount = amount;
            if amount > (self.hero.energy + self.hero.max_energy) / 3 {
                amount = self.rng.roll(amount);
            }
            if amount > self.hero.energy {
                mark = '!';
            }
            self.hero.energy -= amount;
            if self.hero.energy < 0 {
                let loss = self.rng.roll(-self.hero.energy);
                self.hero.max_energy = (self.hero.max_energy - loss).max(0);
                self.hero.energy = 0;
            } else if self.hero.energy > self.hero.max_energy {
                self.hero.energy = self.hero.max_energy;
            }
            self.display.state.update_status = true;
            "your magical energy drain away"
        };
        self.you_feel(&format!("{what}{mark}"));
    }

    /// Monster `monster`'s `weapon` (or bite, or sting) poisons the hero;
    /// `fatal` is C's odds of the worst.
    pub(super) fn monster_poisons_hero(
        &mut self,
        monster: MonsterId,
        weapon: &str,
        attribute: usize,
        fatal: i32,
    ) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let killer = species_name(&t, self.monsters.get(monster).female).to_owned();
        let killer = if !t.generation_flags.intersects(G_UNIQ) {
            crate::end_of_game::Killer::An(&killer)
        } else {
            crate::end_of_game::Killer::By(&killer)
        };
        self.hero_is_poisoned(weapon, attribute, killer, fatal, false);
    }

    /// The hero is poisoned by `reason`, which may kill as `killer` with odds
    /// of one in `fatal`, or never if 0. Thrown weapons are less deadly.
    /// C: attrib.c:poisoned()
    pub(crate) fn hero_is_poisoned(
        &mut self,
        reason: &str,
        attribute: usize,
        killer: crate::end_of_game::Killer,
        fatal: i32,
        thrown: bool,
    ) {
        let blast = reason == "blast";
        // Inform player about being poisoned unless that's already been done.
        if !blast && !reason.contains("poison") {
            let verb = if reason.ends_with('s') { "were" } else { "was" };
            // Avoid "The" Orcus's sting was poisoned...
            let the = if reason.starts_with(|c: char| c.is_ascii_uppercase()) {
                ""
            } else {
                "The "
            };
            self.print_message(&format!("{the}{reason} {verb} poisoned!"));
        }
        if self.resists_poison(Creature::Hero) {
            if blast {
                let hero = self.hero.position;
                self.shield_effect(hero.x, hero.y);
            }
            self.print_message_the("poison doesn't seem to affect you.");
            return;
        }
        let roll = if fatal == 0 {
            1
        } else {
            self.rng.below(fatal + if thrown { 20 } else { 0 })
        };
        if roll == 0 && attribute != A_CHA {
            // Sometimes survivable instant kill.
            let loss = 6 + self.rng.dice(4, 6);
            if self.hero.hit_points <= loss {
                self.hero.hit_points = -1;
                self.display.state.update_status = true;
                self.print_message_the("poison was deadly...");
                let death = if killer.name().contains("poison") {
                    crate::end_of_game::Death::Died // "Poisoned by poison" is redundant.
                } else {
                    crate::end_of_game::Death::Poisoned
                };
                self.hero_dies(death, killer);
                self.encumbrance_message();
                return;
            }
            // Survived, but with severe reaction.
            let before = self.hero.hit_points;
            let minimum = self.hero.least_max_hit_points(3);
            self.hero.set_own_max_hit_points(
                &mut self.display,
                (self.hero.max_hit_points - loss / 2).max(minimum),
            );
            let loss = self.hero.loss_after_lower_maximum(loss, before);
            self.lose_hit_points(loss, killer);
            let constitution_loss = if attribute == A_CON { -3 } else { -1 };
            if self.adjust_attribute(A_CON, constitution_loss, 1) {
                self.poison_message(A_CON, true);
            }
            if attribute != A_CON && self.adjust_attribute(attribute, -3, 1) {
                self.poison_message(attribute, true);
            }
        } else if roll > 5 {
            // HP damage; more likely--but less severe--with missiles.
            let mut loss = if thrown {
                self.rng.roll(6)
            } else {
                self.rng.range(10, 6)
            };
            if (blast || reason == "gas cloud") && self.hero_extras.wears_wet_towel(&self.objects) {
                loss = (loss + 1) / 2; // Worn towel.
            }
            self.lose_hit_points(loss, killer);
        } else {
            // Attribute loss; if typ is A_STR, reduction in current and maximum
            // HP will occur once strength has dropped down to 3.
            let loss = if thrown || fatal == 0 {
                1
            } else {
                self.rng.dice(2, 2)
            };
            // Check that a stat change was made.
            if self.adjust_attribute(attribute, -loss, 1) {
                self.poison_message(attribute, true);
            }
        }
        self.encumbrance_message();
    }

    /// Kills monster `monster` after it has lost `damage` hit points to the
    /// hero's passive attack.
    /// C: mhitu.c:assess_dmg()
    pub(crate) fn attacker_takes_damage(
        &mut self,
        monster: MonsterId,
        damage: i32,
    ) -> AttackOutcome {
        let m = self.monsters.get_mut(monster);
        m.hit_points -= damage;
        if m.hit_points > 0 {
            return AttackOutcome::HIT;
        }
        let name = self.monster_name_upper(monster);
        self.print_monster_message(Some(monster), &format!("{name} dies!"));
        self.hero_kills_monster(monster, XKILL_NOMSG);
        if self.monsters.get(monster).is_dead() {
            AttackOutcome::AGGRESSOR_DIED
        } else {
            AttackOutcome::HIT
        }
    }
}

impl HeroExtras {
    /// C macro: youprop.h:Half_gas_damage()
    pub(crate) fn wears_wet_towel(&self, objects: &ObjectStore) -> bool {
        self.worn.blindfold.is_some_and(|b| {
            let b = objects.get(b);
            b.kind == TOWEL && b.special > 0
        })
    }
}

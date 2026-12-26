// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from priest.c and pray.c. The Git history
// records each change and its date.
//
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// Copyright (c) Benson I. Margulies, Mike Stephenson, Steve Linhart, 1989.
// NetHack may be freely redistributed.  See license for details.

//! Temples and their priests (`priest.c`): what priests are called, how they
//! keep to their shrine, the sanctuary they give and the wrath of their god.
//!
//! C: priest.c

use crate::dungeon::level::{Level, ROOM_OFFSET, RoomKind, Terrain};
use crate::game::Hero;
use crate::game::{Catalog, Game, MonsterId};
use crate::monster::Monster;
use crate::monster::movement::MonsterMove;
use crate::monster::names::Article;
use crate::monster::positions::{ALLOW_M, ALLOW_ROCK, NOTONL, StepPermissions};
use crate::monster::{MinionInfo, MonsterStore};
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// An alignment record of "sinned" or worse gets no sanctuary.
/// C: ALGN_SINNED
const ALIGNMENT_SINNED: i32 = -4;
/// C: ALGN_DEVOUT
const ALIGNMENT_DEVOUT: i32 = 14;

/// What a special monster's move came to.
/// C: the result of shk_move(), gd_move() and pri_move()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpecialMove {
    /// C: -2
    Died,
    /// It should move as any monster.
    /// C: -1
    Ordinary,
    /// C: 0
    Stayed,
    /// C: 1
    Moved,
}

impl Game {
    /// The name of priest or minion `monster`, with `article` and the god it
    /// serves. Only with `reveal_high_priest` does it give away whom a high
    /// priest on the Astral Plane serves. C's caller turns hallucination and
    /// invisibility off in the globals when the name should not show them.
    /// C: priest.c:priestname()
    pub(super) fn priest_name(
        &mut self,
        monster: MonsterId,
        article: Article,
        reveal_high_priest: bool,
        hallucinating: bool,
        show_invisible: bool,
    ) -> String {
        let m = self.monsters.get(monster);
        let aligned_priest = m.species == PM_ALIGNED_CLERIC;
        let high_priest = m.species == PM_HIGH_CLERIC;
        let (is_priest, is_minion, female) = (m.is_priest, m.is_minion, m.female);
        let tame = m.tameness != 0;
        let invisible = m.invisible && show_invisible;
        let renegade = is_minion
            && m.extensions
                .as_ref()
                .and_then(|x| x.minion.as_ref())
                .is_some_and(|x| x.renegade);
        let (mut what, code) = if hallucinating {
            self.program
                .random_monster_name_and_code(&self.catalog, &mut self.rng)
        } else {
            (
                self.monsters
                    .monster_species_name(&self.catalog, monster)
                    .to_owned(),
                None,
            )
        };
        if !is_priest && !is_minion {
            return what;
        }
        if is_priest || aligned_priest || high_priest {
            // A priest in another form is named for that form.
            what = if hallucinating {
                "poohbah"
            } else if !aligned_priest && !high_priest {
                self.monsters.monster_species_name(&self.catalog, monster)
            } else if female {
                "priestess"
            } else {
                "priest"
            }
            .to_owned();
        }
        let proper = matches!(code, Some(b'-' | b'+' | b'='));
        let mut name = String::new();
        if article != Article::None && (!hallucinating || !proper) {
            let the = matches!(article, Article::The | Article::Your)
                || (article == Article::A && high_priest);
            if the {
                name.push_str("the ");
            } else if what == "Angel" {
                name.push_str("an ");
            } else {
                name.push_str(an(&what).strip_suffix(what.as_str()).unwrap_or_default());
            }
        }
        if invisible {
            if name == "a " {
                name = "an ".to_owned();
            }
            name.push_str("invisible ");
        }
        if renegade {
            if name == "an " && !invisible {
                name = "a ".to_owned();
            }
            name.push_str("renegade ");
        }
        if is_priest || aligned_priest {
            if high_priest {
                name.push_str(if hallucinating { "grand " } else { "high " });
            }
        } else if tame && what.eq_ignore_ascii_case("Angel") {
            name.push_str("guardian ");
        }
        name.push_str(&what);
        // Keep the Astral Plane's high priests' alignments secret from afar.
        if hallucinating
            || !high_priest
            || reveal_high_priest
            || !self.topology.is_named(self.hero.level, "astral")
            || self.monsters.monster_next_to_hero(&self.hero, monster)
            || self.program.state.game_over
        {
            let alignment = self.monsters.monster_alignment_type(&self.catalog, monster);
            name.push_str(" of ");
            name.push_str(&self.hero_extras.god_name_perhaps_hallucinated(
                &mut self.rng,
                alignment,
                hallucinating,
            ));
        }
        name
    }

    /// Whether priest or minion `monster` serves the hero's alignment.
    /// C: priest.c:p_coaligned()
    pub(crate) fn is_coaligned(&self, monster: MonsterId) -> bool {
        self.hero.alignment.kind == self.monsters.monster_alignment_type(&self.catalog, monster)
    }

    /// Whether priest `priest` is in the temple it tends, shrine or not.
    /// C: priest.c:histemple_at()
    fn priest_at_temple(&self, priest: MonsterId) -> bool {
        let m = self.monsters.get(priest);
        if !m.is_priest {
            return false;
        }
        let info = self.monsters.priest_info(priest);
        let here = self
            .level
            .first_room_at(m.position.x, m.position.y, RoomKind::Temple);
        info.shrine_room as u8 == here && info.shrine_level == self.hero.level
    }

    /// The priest of the temple with room number `room_no`.
    /// C: priest.c:findpriest()
    pub(crate) fn find_priest(&self, room_no: u8) -> Option<MonsterId> {
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&id| {
                let m = self.monsters.get(id);
                !m.is_dead()
                    && m.is_priest
                    && self.monsters.priest_info(id).shrine_room as u8 == room_no
                    && self.priest_at_temple(id)
            })
    }

    /// Whether (`x`, `y`) is in a temple whose peaceful priest shelters the
    /// hero there.
    /// C: priest.c:in_your_sanctuary()
    pub(super) fn in_hero_sanctuary(&self, x: i16, y: i16) -> bool {
        if self.hero.alignment.record <= ALIGNMENT_SINNED {
            return false;
        }
        let room_no = self.level.temple_occupied(&self.hero.rooms);
        if room_no == 0 || room_no != self.level.first_room_at(x, y, RoomKind::Temple) {
            return false;
        }
        self.find_priest(room_no).is_some_and(|priest| {
            self.monsters.priest_has_shrine(&self.level, priest)
                && self.is_coaligned(priest)
                && self.monsters.get(priest).peaceful
        })
    }

    /// Whether the hero's sanctuary keeps monster `monster` away.
    /// C: priest.c:in_your_sanctuary(), given a monster
    pub(super) fn monster_in_hero_sanctuary(&self, monster: MonsterId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.is_minion() || t.is_rider() {
            return false;
        }
        let m = self.monsters.get(monster);
        self.in_hero_sanctuary(m.position.x, m.position.y)
    }

    /// Moves a shopkeeper, guard or priest from (`old_x`, `old_y`) towards
    /// `goal` if `approach`, staying out of the hero's line if
    /// `avoid`.
    /// C: priest.c:move_special()
    #[allow(clippy::too_many_arguments)] // C's own parameters
    pub(crate) fn move_special_monster(
        &mut self,
        monster: MonsterId,
        in_his_shop: bool,
        approach: bool,
        hero_on_door: bool,
        avoid: bool,
        goal: Coord,
    ) -> SpecialMove {
        let Coord {
            x: goal_x,
            y: goal_y,
        } = goal;
        let m = self.monsters.get(monster);
        let (old_x, old_y) = (m.position.x, m.position.y);
        let (is_shopkeeper, is_priest) = (m.is_shopkeeper, m.is_priest);
        let (mut approach, mut avoid) = (approach, avoid);
        if (old_x, old_y) == (goal_x, goal_y) {
            return SpecialMove::Stayed;
        }
        if m.confused {
            avoid = false;
            approach = false;
        }
        let flags = self.monster_allow_flags(monster);
        let positions = self.find_monster_positions(monster, flags);
        // Can a shopkeeper in the doorway stand anywhere out of line?
        if is_shopkeeper
            && avoid
            && hero_on_door
            && positions.iter().all(|p| p.info.contains(NOTONL))
        {
            avoid = false;
        }
        let following = is_shopkeeper && self.monsters.shop_of(monster).following;
        let distance = |x: i16, y: i16| {
            nethack_data::support::util::distance_squared(
                Coord { x, y },
                Coord {
                    x: goal_x,
                    y: goal_y,
                },
            )
        };
        let (mut x, mut y, mut info) = (old_x, old_y, StepPermissions::empty());
        loop {
            let mut choices = 0;
            for p in &positions {
                let room = self.level.terrain_at(p.at.x, p.at.y).is_room();
                if !room && !(is_shopkeeper && (!in_his_shop || following)) {
                    continue;
                }
                if avoid && p.info.contains(NOTONL) && !p.info.contains(ALLOW_M) {
                    continue;
                }
                let wander = !approach && {
                    choices += 1;
                    self.rng.below(choices) == 0
                };
                if wander
                    || (approach && distance(p.at.x, p.at.y) < distance(x, y))
                    || p.info.contains(ALLOW_M)
                {
                    (x, y, info) = (p.at.x, p.at.y, p.info);
                }
            }
            let hero = self.hero.position;
            let in_line = nethack_data::support::util::shares_line(old_x, old_y, hero.x, hero.y);
            if is_priest && avoid && (x, y) == (old_x, old_y) && in_line {
                // Might as well move closer, as long as it stays lined up.
                avoid = false;
                continue;
            }
            break;
        }
        if (x, y) == (old_x, old_y) {
            return SpecialMove::Stayed;
        }
        if info.contains(ALLOW_ROCK) {
            self.monster_breaks_boulder(monster, x, y);
            return SpecialMove::Moved;
        } else if info.contains(ALLOW_M) {
            // The monster is deciding it would like to attack this turn.
            match self.move_monster_aggressively(monster, x, y) {
                MonsterMove::Died => return SpecialMove::Died,
                MonsterMove::Done => return SpecialMove::Moved,
                _ => {}
            }
        }
        if self.level.monster_at_position(x, y).is_some() || self.hero.is_at(x, y) {
            return SpecialMove::Stayed;
        }
        self.level.take_monster_off_map(old_x, old_y);
        self.monsters.place_monster(&mut self.level, monster, x, y);
        self.update_location(x, y);
        if is_shopkeeper && !in_his_shop && self.in_own_shop(monster) {
            self.check_special_room(false);
        }
        SpecialMove::Moved
    }

    /// Moves priest `priest`: around its altar, or at the hero if angry.
    /// C: priest.c:pri_move()
    pub(super) fn move_priest(&mut self, priest: MonsterId) -> SpecialMove {
        if !self.priest_at_temple(priest) {
            return SpecialMove::Ordinary;
        }
        let info = *self.monsters.priest_info(priest);
        let mut avoid = true;
        let mut goal_x = info.shrine_position.x + self.rng.range(3, -1) as i16;
        let mut goal_y = info.shrine_position.y + self.rng.range(3, -1) as i16;
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if !self.monsters.get(priest).peaceful
            || (self.hero.conflict() && !self.resists_conflict(priest))
        {
            if self.monsters.is_near_monster(
                priest,
                Coord {
                    x: hero_x,
                    y: hero_y,
                },
            ) {
                if self.hero.displaced() {
                    let name = self.monster_name(priest);
                    self.your(&format!("displaced image doesn't fool {name}!"));
                }
                self.monster_attacks_hero(priest);
                return SpecialMove::Stayed;
            } else if crate::hero::movement::room_chars(&self.hero.rooms)
                .contains(&(info.shrine_room as u8))
            {
                // Chase the hero around the temple.
                if self.monsters.get(priest).can_see && self.monster_sees_hero(priest) {
                    (goal_x, goal_y) = (hero_x, hero_y);
                }
                avoid = false;
            }
        } else if self.hero.invisible() {
            avoid = false;
        }
        self.move_special_monster(
            priest,
            false,
            true,
            false,
            avoid,
            Coord {
                x: goal_x,
                y: goal_y,
            },
        )
    }

    /// The hero enters a temple, which its priest, or the lack of one, lets
    /// the hero feel.
    /// C: priest.c:intemple()
    pub(crate) fn enter_temple(&mut self, room_no: u8) {
        if self.level.temple_occupied(&self.hero.previous_rooms) != 0 {
            return;
        }
        let Some(priest) = self.find_priest(room_no) else {
            return self.enter_untended_temple();
        };
        /// C: ACH_TMPL
        const ACHIEVEMENT_TEMPLE: i8 = 18;
        self.record_achievement(ACHIEVEMENT_TEMPLE);
        let shrined = self.monsters.priest_has_shrine(&self.level, priest);
        let hero_level = self.hero.level;
        let at_sanctum = self.topology.is_named(hero_level, "sanctum");
        let sanctum = self.monsters.get(priest).species == PM_HIGH_CLERIC
            && (at_sanctum || self.topology.in_endgame(hero_level));
        let can_speak = !self.monsters.get(priest).is_helpless();
        if can_speak
            && !self.hero.deaf()
            && self.clock.moves >= self.monsters.priest_info(priest).intone_time
        {
            let was_priest = self.monsters.get(priest).is_priest;
            // Don't reveal the altar's owner upon entry.
            if sanctum && !self.hero.hallucination() {
                self.monsters.get_mut(priest).is_priest = false;
            }
            let who = if self.can_see_monster(priest) {
                self.monster_name_upper(priest)
            } else {
                "A nearby voice".to_owned()
            };
            self.print_message(&format!("{who} intones:"));
            self.monsters.get_mut(priest).is_priest = was_priest;
            let until = self.clock.moves + i64::from(self.rng.dice(10, 500));
            let info = self.monsters.priest_info_mut(priest);
            info.intone_time = until;
            // Make sure that the entry message is given too.
            info.enter_time = 0;
        }
        let (mut first, mut second) = (None, None);
        if sanctum && at_sanctum {
            if self.monsters.get(priest).peaceful {
                // The first time inside.
                first = Some("Infidel, you have entered Moloch's Sanctum!".to_owned());
                second = Some("Be gone!");
                self.monsters.get_mut(priest).peaceful = false;
                self.set_malign(priest);
            } else {
                first = Some("You desecrate this place by your presence!".to_owned());
            }
        } else if self.clock.moves >= self.monsters.priest_info(priest).enter_time {
            let place = if shrined { "sacred" } else { "desecrated" };
            first = Some(format!("Pilgrim, you enter a {place} place!"));
        }
        if let Some(first) = first.filter(|_| can_speak && !self.hero.deaf()) {
            self.verbalize(&first);
            if let Some(second) = second {
                self.verbalize(second);
            }
            let until = self.clock.moves + i64::from(self.rng.dice(10, 100));
            self.monsters.priest_info_mut(priest).enter_time = until;
        }
        if !sanctum {
            let coaligned = self.is_coaligned(priest);
            let record = self.hero.alignment.record;
            let hostile = !shrined || !coaligned || record <= ALIGNMENT_SINNED;
            let message = if hostile {
                let strange = if !shrined || !coaligned {
                    ""
                } else {
                    " strange"
                };
                format!("have a{strange} forbidding feeling...")
            } else {
                let an = if record >= ALIGNMENT_DEVOUT {
                    "a"
                } else {
                    "an unusual"
                };
                format!("experience {an} sense of peace.")
            };
            let info = self.monsters.priest_info(priest);
            let (this_time, other_time) = if hostile {
                (info.hostile_time, info.peaceful_time)
            } else {
                (info.peaceful_time, info.hostile_time)
            };
            // Give the message if it has not been given lately, or if the
            // hero's standing has changed.
            if self.clock.moves >= this_time || other_time >= this_time {
                self.you(&message);
                let this_time = self.clock.moves + i64::from(self.rng.dice(10, 20));
                // Avoid being tricked by the hero's leaving and returning.
                let other_time = other_time.min(this_time - 1);
                let info = self.monsters.priest_info_mut(priest);
                (info.hostile_time, info.peaceful_time) = if hostile {
                    (this_time, other_time)
                } else {
                    (other_time, this_time)
                };
            }
        }
        self.note_temple();
    }

    /// Entering a temple without a priest, where a ghost may appear.
    /// C: priest.c:intemple()
    fn enter_untended_temple(&mut self) {
        match self.rng.below(4) {
            0 => self.you("have an eerie feeling..."),
            1 => self.you_feel("like you are being watched."),
            2 => {
                const SPINE: usize = 12;
                let spine = self.hero.body_part(&self.catalog, SPINE);
                self.print_message(&format!("A shiver runs down your {spine}."));
            }
            _ => {}
        }
        if self.rng.below(5) != 0 {
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let Some(ghost) = self.make_monster(
            Some(PM_GHOST),
            Coord {
                x: hero_x,
                y: hero_y,
            },
            MM_NOMSG,
        ) else {
            return;
        };
        let born = self.catalog.monster_vitals[PM_GHOST.index()].born;
        if self.can_spot_monster(ghost) {
            let enormous = if born < 5 { "n enormous" } else { "" };
            let mark = if born < 10 { '!' } else { '.' };
            self.print_message(&format!("A{enormous} ghost appears next to you{mark}"));
        } else {
            self.you("sense a presence close by!");
        }
        self.monsters.get_mut(ghost).peaceful = false;
        self.set_malign(ghost);
        if self.flags.verbose {
            self.you("are frightened to death, and unable to move.");
        }
        self.set_multi_turn(-3);
        self.context.loop_state.multi_reason = Some("being terrified of a ghost".to_owned());
        self.context.loop_state.can_move_message = Some("You regain your composure.".to_owned());
    }

    /// The hero talks to priest `priest`.
    /// C: priest.c:priest_talk()
    pub(super) fn priest_talks(&mut self, priest: MonsterId) {
        const CRANKY: [&str; 3] = [
            "Thou wouldst have words, eh?  I'll give thee a word or two!",
            "Talk?  Here is what I have to say!",
            "Pilgrim, I would speak no longer with thee.",
        ];
        let coaligned = self.is_coaligned(priest);
        let strayed = self.hero.alignment.record < 0;
        if self.hero.first_breach(|c| &mut c.gnostic) {
            let name = self.monster_name(priest);
            let text = format!("rejected atheism by consulting with {name}");
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        let m = self.monsters.get(priest);
        if m.fleeing || (!m.is_priest && coaligned && strayed) {
            let name = self.monster_name_upper(priest);
            self.print_message(&format!("{name} doesn't want anything to do with you!"));
            self.monsters.get_mut(priest).peaceful = false;
            return;
        }
        // Priests don't chat unless peaceful and in their own temple.
        let (peaceful, helpless) = (m.peaceful, m.is_helpless());
        if !self.in_own_temple(priest) || !peaceful || helpless {
            if helpless {
                let name = self.monster_name_upper(priest);
                let his = self.monster_his(priest);
                self.print_message(&format!("{name} breaks out of {his} reverie!"));
                let m = self.monsters.get_mut(priest);
                m.frozen_timeout = 0;
                m.sleeping = false;
                m.can_move = true;
            }
            self.monsters.get_mut(priest).peaceful = false;
            let line = CRANKY[self.rng.below(3) as usize];
            self.verbalize(line);
            return;
        }
        // You desecrated the temple and now you want to chat?
        if !self.monsters.priest_has_shrine(&self.level, priest) {
            self.verbalize("Begone!  Thou desecratest this holy place with thy presence.");
            self.monsters.get_mut(priest).peaceful = false;
            return;
        }
        if self.hero_extras.money_count(&self.objects) != 0 {
            self.priest_asks_for_money(priest, coaligned, strayed);
            return;
        }
        let name = self.monster_name_upper(priest);
        if !coaligned || strayed {
            self.print_message(&format!("{name} is not interested."));
            return;
        }
        let money = self
            .objects
            .object_chain(self.monsters.get(priest).inventory)
            .into_iter()
            .map(|o| self.objects.get(o))
            .find(|o| o.class == COIN_CLASS)
            .map_or(0, |o| o.quantity);
        if money > 0 {
            let bits = if self.hero.hallucination() {
                self.hero.currency(&mut self.rng, money)
            } else if money == 1 {
                "bit".to_owned()
            } else {
                "bits".to_owned()
            };
            let count = if money == 1 { "one" } else { "two" };
            self.print_message(&format!("{name} gives you {count} {bits} for an ale."));
            self.paid_by_monster(priest, money.min(2));
        } else {
            self.print_message(&format!("{name} preaches the virtues of poverty."));
        }
        self.exercise(A_WIS, true);
    }

    /// C: priest.c:priest_talk()
    fn priest_asks_for_money(&mut self, priest: MonsterId, coaligned: bool, strayed: bool) {
        // There's some randomization in how much you need to donate, but you
        // are given suggested donation values that will guarantee clairvoyance
        // and protection respectively; with more gold visible you need to
        // donate more but get a greater effect; and if you cheapskate out to
        // rerandomize the donation amounts they will be higher next time.
        let cheapskate = self
            .monsters
            .get(priest)
            .extensions
            .as_ref()
            .and_then(|x| x.priest.as_ref())
            .map_or(0, |p| p.cheapskate_count as i32);
        let level = self.hero.peak_experience_level.max(1);
        let suggested = i64::from(level * self.rng.range(101, 150 + cheapskate * 40));
        let count = (self.hero_extras.money_count(&self.objects) / (suggested * 3)).max(1);
        let question = format!(
            "How much will you offer (suggested: {} or {})?",
            suggested * count,
            suggested * count * 2
        );
        let name = self.monster_name_upper(priest);
        let base = if self.options.wizard_mode {
            format!(" (base {suggested})")
        } else {
            String::new()
        };
        self.print_message(&format!(
            "{name} asks you for a contribution for the temple{base}."
        ));
        let offer = self.bribe_monster(priest, &question);
        if offer == 0 {
            self.verbalize("Thou shalt regret thine action!");
            if coaligned {
                self.adjust_alignment(-1);
            }
            self.monsters.priest_meets_cheapskate(priest);
        } else if offer < suggested * count {
            if self.hero_extras.money_count(&self.objects) > offer * 2 {
                self.verbalize("Cheapskate.");
                self.monsters.priest_meets_cheapskate(priest);
            } else {
                self.verbalize("I thank thee for thy contribution.");
                // Give player some token.
                self.exercise(A_WIS, true);
            }
        } else if offer < suggested * count * 2 {
            self.verbalize("Thou art indeed a pious individual.");
            // -4 and below is having sinned.
            if self.hero_extras.money_count(&self.objects) < offer * 2
                && coaligned
                && self.hero.alignment.record <= -4
            {
                self.adjust_alignment(1);
            }
            self.verbalize("I bestow upon thee a blessing.");
            let turns = (500 * offer / suggested) as i32;
            let turns = self.rng.range(turns, turns);
            self.hero
                .increment_intrinsic_timeout(CLAIRVOYANT, i64::from(turns));
        } else if offer < suggested * count * 3 {
            self.priest_grants_protection(offer, suggested);
        } else {
            self.verbalize("Thy selfless generosity is deeply appreciated.");
            if self.hero_extras.money_count(&self.objects) < offer * 2 && coaligned {
                if strayed && self.clock.moves - self.hero.cleansed_at > 5000 {
                    self.hero.alignment.record = 0; // Cleanse thee.
                    self.hero.cleansed_at = self.clock.moves;
                } else {
                    self.adjust_alignment(2);
                }
            }
        }
    }

    /// C: priest.c:priest_talk()
    fn priest_grants_protection(&mut self, offer: i64, suggested: i64) {
        /// C: INTRINSIC
        const INTRINSIC: i64 = 0x0700_0000;
        /// C: FROMOUTSIDE
        const FROM_OUTSIDE: i64 = 0x0400_0000;
        let mut before = self.hero.divine_protection;
        // Divine protection is only active when the property is enabled via
        // something other than worn gear (theft by gremlin clears the
        // intrinsic but not its former magnitude, making it recoverable).
        let protection = &mut self.hero.properties[PROTECTION].intrinsic;
        if *protection & INTRINSIC == 0 {
            *protection |= FROM_OUTSIDE;
            before = -1; // Force "rewarded" message.
        }
        for _ in 0..offer / (2 * suggested) {
            let now = self.hero.divine_protection;
            if now == 0 {
                self.hero.divine_protection = self.rng.range(3, 2);
            } else if now < 20 && (now < 9 || self.rng.below(now) == 0) {
                self.hero.divine_protection += 1;
            }
        }
        self.verbalize(if self.hero.divine_protection > before {
            "Thou hast been rewarded for thy devotion."
        } else {
            "Thy selfless generosity is deeply appreciated."
        });
    }

    /// The god of an attacked priest strikes at the hero with lightning.
    /// C: priest.c:ghod_hitsu()
    pub(crate) fn god_strikes_for_priest(&mut self, priest: MonsterId) {
        let room_no = self.level.temple_occupied(&self.hero.rooms);
        if room_no == 0 || !self.monsters.priest_has_shrine(&self.level, priest) {
            return;
        }
        let altar = self.monsters.priest_info(priest).shrine_position;
        let (mut x, mut y) = (altar.x, altar.y);
        let (low_x, high_x, low_y, high_y) = {
            let room = self
                .level
                .room_by_c_index(usize::from(room_no - ROOM_OFFSET))
                .expect("temple_occupied() found the room on this level");
            (room.low_x, room.high_x, room.low_y, room.high_y)
        };
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.hero.is_at(x, y) || self.line_to(hero_x, hero_y, x, y, 1).is_none() {
            if self.level.terrain_at(hero_x, hero_y) == Terrain::Door {
                if hero_x == low_x - 1 {
                    (x, y) = (high_x, hero_y);
                } else if hero_x == high_x + 1 {
                    (x, y) = (low_x, hero_y);
                } else if hero_y == low_y - 1 {
                    (x, y) = (hero_x, high_y);
                } else if hero_y == high_y + 1 {
                    (x, y) = (hero_x, low_y);
                }
            } else {
                (x, y) = match self.rng.below(4) {
                    0 => (hero_x, low_y),
                    1 => (hero_x, high_y),
                    2 => (low_x, hero_y),
                    _ => (high_x, hero_y),
                };
            }
        }
        // C's second linedup() also runs only if the first failed; a first
        // success leaves the same line.
        let Some(line) = self.line_to(hero_x, hero_y, x, y, 1) else {
            return;
        };
        let alignment = altar_alignment(
            self.level
                .cell(altar)
                .expect("priest_has_shrine() found the altar on the map")
                .door_flags
                & 0x07,
        );
        match self.rng.below(3) {
            0 => {
                let god = self.hero_extras.alignment_god_name(alignment);
                self.print_message(&format!("{god} roars in anger:  \"Thou shalt suffer!\""));
            }
            1 => {
                let god = self.hero_extras.alignment_god_name(alignment);
                let gods = nethack_data::support::util::s_suffix(god.as_bytes());
                let gods = String::from_utf8_lossy(&gods);
                self.print_message(&format!(
                    "{gods} voice booms:  \"How darest thou harm my servant!\""
                ));
            }
            _ => {
                let god = self.hero_extras.alignment_god_name(alignment);
                self.print_message(&format!("{god} roars:  \"Thou dost profane my shrine!\""));
            }
        }
        // A bolt of lightning cast by unspecified monster; leave the current
        // wand alone: the bolt might destroy the wand the hero is zapping,
        // and destroying it clears the current wand so the zap code knows
        // that it is gone.
        let (dx, dy) = (line.0.signum(), line.1.signum());
        self.ray_flies(crate::combat::rays::Ray {
            kind: -15, // A monster's lightning bolt.
            dice: 6,
            from: nethack_data::support::coord::Coord { x, y },
            direction: (dx.into(), dy.into()),
            report_hits: true,
            report_misses: false,
            misses: false,
            shooter: None,
            from_horn: false,
        });
        self.exercise(A_WIS, false);
    }

    /// The hero has desecrated the altar of the temple the hero is in.
    /// C: priest.c:angry_priest()
    pub(crate) fn anger_priest(&mut self) {
        let room_no = self.level.temple_occupied(&self.hero.rooms);
        let Some(priest) = self.find_priest(room_no) else {
            return;
        };
        self.wake_up(priest, false);
        self.make_monster_angry(priest, false);
        // If the altar is gone or converted, the priest is one no more.
        let info = *self.monsters.priest_info(priest);
        let still_his = self.level.cell(info.shrine_position).is_ok_and(|cell| {
            cell.terrain == Terrain::Altar
                && altar_alignment(cell.door_flags & 0x07) == info.shrine_alignment
        });
        if !still_his {
            let m = self.monsters.get_mut(priest);
            m.is_priest = false;
            m.is_minion = true;
            let id = m.id;
            let x = m
                .extensions
                .as_mut()
                .expect("priest_info() above found its record");
            x.priest = None;
            let minion = x.minion.get_or_insert(MinionInfo {
                owner_id: id,
                ..MinionInfo::default()
            });
            minion.alignment = info.shrine_alignment;
            minion.renegade = false;
        }
    }

    /// A hostile minion of the hero's own alignment turns on the hero, after
    /// the hero's alignment changes.
    /// C: priest.c:reset_hostility()
    pub(crate) fn reset_minion_hostility(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        if !m.is_minion || !matches!(m.species, PM_ALIGNED_CLERIC | PM_ANGEL) {
            return;
        }
        let alignment = m
            .extensions
            .as_ref()
            .and_then(|x| x.minion.as_ref())
            .expect("a minion has its extension")
            .alignment;
        let (x, y) = (m.position.x, m.position.y);
        if alignment != self.hero.alignment.kind {
            let m = self.monsters.get_mut(monster);
            m.peaceful = false;
            m.tameness = 0;
            self.set_malign(monster);
        }
        self.update_location(x, y);
    }
}

impl MonsterStore {
    /// Whether priest `priest`'s altar is still a shrine of its god.
    /// C: priest.c:has_shrine()
    fn priest_has_shrine(&self, level: &Level, priest: MonsterId) -> bool {
        use crate::display::AM_SHRINE;
        if !self.get(priest).is_priest {
            return false;
        }
        let info = self.priest_info(priest);
        let Ok(cell) = level.cell(info.shrine_position) else {
            return false;
        };
        cell.terrain == Terrain::Altar
            && cell.door_flags & AM_SHRINE != 0
            && info.shrine_alignment == altar_alignment(cell.door_flags & !AM_SHRINE)
    }

    fn priest_info(&self, priest: MonsterId) -> &crate::monster::PriestInfo {
        self.get(priest)
            .extensions
            .as_ref()
            .and_then(|x| x.priest.as_ref())
            .expect("a priest has its extension")
    }

    fn priest_info_mut(&mut self, priest: MonsterId) -> &mut crate::monster::PriestInfo {
        self.get_mut(priest)
            .extensions
            .as_mut()
            .and_then(|x| x.priest.as_mut())
            .expect("a priest has its extension")
    }

    /// Priest `priest` was paid too little.
    fn priest_meets_cheapskate(&mut self, priest: MonsterId) {
        if let Some(memory) = self
            .get_mut(priest)
            .extensions
            .as_mut()
            .and_then(|x| x.priest.as_mut())
        {
            memory.cheapskate_count += 1;
        }
    }

    /// Priest `priest` forgets when the hero was last in the temple.
    /// C: priest.c:forget_temple_entry()
    pub(crate) fn forget_temple_entry(&mut self, priest: MonsterId) {
        if let Some(memory) = self
            .get_mut(priest)
            .extensions
            .as_mut()
            .and_then(|x| x.priest.as_mut())
        {
            memory.intone_time = 0;
            memory.enter_time = 0;
            memory.peaceful_time = 0;
            memory.hostile_time = 0;
        }
    }
}

impl Level {
    /// The first room number in `rooms` that is a temple, or 0.
    /// C: priest.c:temple_occupied()
    pub(crate) fn temple_occupied(&self, rooms: &crate::hero::movement::RoomString) -> u8 {
        crate::hero::movement::room_chars(rooms)
            .iter()
            .copied()
            .find(|&c| {
                self.room_by_c_index(usize::from(c - ROOM_OFFSET))
                    .is_some_and(|r| r.kind == RoomKind::Temple)
            })
            .unwrap_or(0)
    }

    /// The first room of `kind` that covers (`x`, `y`), as a C `roomno`, or
    /// 0: C's `*in_rooms(x, y, kind)`.
    pub(super) fn first_room_at(&self, x: i16, y: i16, kind: RoomKind) -> u8 {
        self.in_rooms(x, y, Some(kind))
            .first()
            .copied()
            .unwrap_or(0)
    }
}

impl Catalog {
    /// The alignment of `monster`: lawful (1), neutral (0), chaotic (-1) or
    /// `A_NONE`.
    /// C: priest.c:mon_aligntyp()
    pub(crate) fn alignment_type_of(&self, monster: &crate::monster::Monster) -> i8 {
        let extensions = monster.extensions.as_ref();
        let alignment = if monster.is_priest {
            extensions
                .and_then(|x| x.priest.as_ref())
                .expect("a priest has its extension")
                .shrine_alignment
        } else if monster.is_minion {
            extensions
                .and_then(|x| x.minion.as_ref())
                .expect("a minion has its extension")
                .alignment
        } else {
            self.monster_types[monster.species.index()].alignment
        };
        if alignment == crate::game::A_NONE {
            alignment
        } else {
            alignment.signum()
        }
    }
}

/// The alignment an altar's mask gives.
/// C macro: align.h:Amask2align()
pub(crate) fn altar_alignment(mask: u8) -> i8 {
    match mask & 7 {
        0 => crate::game::A_NONE,
        4 => 1,
        mask => mask as i8 - 2,
    }
}

impl Game {
    /// C: priest.c:inhistemple()
    /// C: priest.c:histemple_at()
    /// C: priest.c:has_shrine()
    pub(crate) fn in_own_temple(&self, priest: MonsterId) -> bool {
        self.level
            .monster_in_own_temple(&self.hero, self.monsters.get(priest))
    }
}

impl MonsterStore {
    /// A monster's alignment, its minion alignment if it is one.
    /// C: priest.c:mon_aligntyp()
    pub(crate) fn monster_alignment_type(
        &self,
        catalog: &Catalog,
        monster: crate::game::MonsterId,
    ) -> i8 {
        let m = self.get(monster);
        let extra = m.extensions.as_ref();
        let alignment = if m.is_priest {
            extra
                .and_then(|x| x.priest)
                .expect("a priest has EPRI")
                .shrine_alignment
        } else if m.is_minion {
            extra
                .and_then(|x| x.minion)
                .expect("a minion has EMIN")
                .alignment
        } else {
            catalog.monster_types[m.species.index()].alignment
        };
        if alignment == crate::game::A_NONE {
            crate::game::A_NONE
        } else {
            alignment.signum()
        }
    }
}

impl Level {
    /// The mask of the altar at (`x`, `y`), which a mimic may be posing as.
    /// C: pray.c:altarmask_at()
    pub(crate) fn altar_mask_at(&self, monsters: &MonsterStore, x: i16, y: i16) -> u8 {
        use crate::monster::creation::APPEARANCE_FURNITURE;
        if let Some(monster) = self.monster_at_position(x, y) {
            let m = monsters.get(monster);
            if m.appearance_kind() == APPEARANCE_FURNITURE && m.appearance == S_altar {
                return m
                    .extensions
                    .as_ref()
                    .map_or(0, |e| e.corpse_species.max(0) as u8);
            }
        }
        match self.cell(nethack_data::support::coord::Coord { x, y }) {
            Ok(cell) if cell.terrain == Terrain::Altar => cell.door_flags,
            _ => 0,
        }
    }

    /// C: priest.c:inhistemple(), for a monster by value.
    /// C macro: align.h:Amask2align()
    pub(crate) fn monster_in_own_temple(&self, hero: &Hero, m: &Monster) -> bool {
        use crate::display::AM_SHRINE;
        if !m.is_priest {
            return false;
        }
        let Some(priest_info) = m.extensions.as_ref().and_then(|x| x.priest.as_ref()) else {
            return false;
        };
        let temple = self
            .in_rooms(
                m.position.x,
                m.position.y,
                Some(crate::dungeon::level::RoomKind::Temple),
            )
            .first()
            .copied()
            .unwrap_or(0);
        if priest_info.shrine_room as u8 != temple || priest_info.shrine_level != hero.level {
            return false;
        }
        let Ok(level) = self.cell(priest_info.shrine_position) else {
            return false;
        };
        if level.terrain != crate::dungeon::level::Terrain::Altar
            || level.door_flags & AM_SHRINE == 0
        {
            return false;
        }
        let align = match level.door_flags & !AM_SHRINE & 7 {
            0 => crate::game::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        priest_info.shrine_alignment == align
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn altar_masks_give_c_alignments() {
        assert_eq!(altar_alignment(0), crate::game::A_NONE);
        assert_eq!(altar_alignment(1), -1);
        assert_eq!(altar_alignment(2), 0);
        assert_eq!(altar_alignment(4), 1);
    }

    /// C's mon_aligntyp() in priest.c: a priest's shrine, a minion's own
    /// alignment, else its type's, reduced to its sign with A_NONE kept.
    #[test]
    fn monsters_are_aligned_by_shrine_minion_or_type() {
        use crate::monster::{MinionInfo, Monster, MonsterExtensions, PriestInfo};
        let catalog = crate::game::Catalog::default();
        let of_type = |species| Monster {
            species,
            ..Monster::default()
        };
        for (species, expected) in [
            (PM_HILL_ORC, -1),
            (PM_ALEAX, 1),
            (PM_NEWT, 0),
            (PM_WIZARD_OF_YENDOR, crate::game::A_NONE),
        ] {
            assert_eq!(
                catalog.alignment_type_of(&of_type(species)),
                expected,
                "{species:?}"
            );
        }
        let priest = Monster {
            is_priest: true,
            extensions: Some(Box::new(MonsterExtensions {
                priest: Some(PriestInfo {
                    shrine_alignment: -1,
                    ..PriestInfo::default()
                }),
                ..MonsterExtensions::default()
            })),
            ..of_type(PM_ALIGNED_CLERIC)
        };
        assert_eq!(catalog.alignment_type_of(&priest), -1);
        let minion = Monster {
            is_minion: true,
            extensions: Some(Box::new(MonsterExtensions {
                minion: Some(MinionInfo {
                    alignment: 5,
                    ..MinionInfo::default()
                }),
                ..MonsterExtensions::default()
            })),
            ..of_type(PM_HILL_ORC)
        };
        assert_eq!(catalog.alignment_type_of(&minion), 1);
        let renegade = Monster {
            is_minion: true,
            extensions: Some(Box::new(MonsterExtensions {
                minion: Some(MinionInfo {
                    alignment: crate::game::A_NONE,
                    ..MinionInfo::default()
                }),
                ..MonsterExtensions::default()
            })),
            ..of_type(PM_ALEAX)
        };
        assert_eq!(catalog.alignment_type_of(&renegade), crate::game::A_NONE);
    }

    #[test]
    fn no_temple_without_rooms() {
        let game = Game::new(1, 1);
        let rooms = game.hero.rooms;
        assert_eq!(game.level.temple_occupied(&rooms), 0);
        assert!(!game.in_hero_sanctuary(5, 5));
    }
}

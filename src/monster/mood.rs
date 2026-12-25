// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mon.c and makemon.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Monsters waking, getting angry and answering to what goes on around them
//! (`mon.c`).
//!
//! C: mon.c

use crate::dungeon::DungeonTopology;
use crate::dungeon::level::RoomKind;
use crate::game::Hero;
use crate::game::{Game, MonsterId};
use crate::monster::creation::{APPEARANCE_MONSTER, APPEARANCE_NOTHING};
use crate::object::names::grammar::plural;
use crate::object::names::grammar::verb_tense;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Game {
    /// Says that sleeping monster `monster` wakes, if the hero sees it.
    /// C: mon.c:wake_msg()
    pub(crate) fn wake_message(&mut self, monster: MonsterId, interesting: bool) {
        if !self.monsters.get(monster).sleeping || !self.can_see_monster(monster) {
            return;
        }
        let name = self.monster_name_upper(monster);
        let mark = if interesting { "!" } else { "." };
        let alive = if self.monsters.get(monster).species == PM_FLESH_GOLEM {
            " It's alive!"
        } else {
            ""
        };
        self.print_monster_message(Some(monster), &format!("{name} wakes up{mark}{alive}"));
    }

    /// Wakes monster `monster`, which shows itself, and is angry if the hero
    /// attacked it.
    /// C: mon.c:wakeup()
    pub(crate) fn wake_up(&mut self, monster: MonsterId, via_attack: bool) {
        let was_sleeping = self.monsters.get(monster).sleeping;
        self.wake_message(monster, via_attack);
        let m = self.monsters.get_mut(monster);
        m.sleeping = false;
        if m.appearance_kind() != APPEARANCE_NOTHING {
            // Mimics come out of hiding, but disguised Wizard doesn't have to.
            if m.appearance_kind() != APPEARANCE_MONSTER {
                self.reveal_mimic(monster);
            }
        } else if self.context.action.force_fight
            && !self.context.action.monster_moving
            && m.undetected
        {
            m.undetected = false;
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
        }
        self.finish_monster_meal(monster);
        if !via_attack {
            return;
        }
        let was_peaceful = self.monsters.get(monster).peaceful;
        if was_sleeping {
            self.monster_growls(monster);
        }
        self.make_monster_angry(monster, true);
        if was_peaceful {
            let m = self.monsters.get(monster);
            let (x, y, is_priest, is_shopkeeper) =
                (m.position.x, m.position.y, m.is_priest, m.is_shopkeeper);
            if is_priest && self.level.first_room_at(x, y, RoomKind::Temple) != 0 {
                self.god_strikes_for_priest(monster);
            }
            if is_shopkeeper && self.hero.shops[0] == 0 {
                self.shopkeeper_pursues(monster);
            }
        }
    }

    /// Wakes the monsters near the hero; with `pet_call`, pets come.
    /// C: mon.c:wake_nearby()
    pub(crate) fn wake_nearby_monsters(&mut self, pet_call: bool) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let distance = self.hero.experience_level * 20;
        self.wake_monsters_within(Coord { x, y }, distance, pet_call);
    }

    /// Wakes the monsters within squared `distance` of (`x`, `y`), or all of
    /// them for 0.
    /// C: mon.c:wake_nearto()
    pub(crate) fn wake_monsters_near(&mut self, x: i16, y: i16, distance: i32) {
        self.wake_monsters_within(Coord { x, y }, distance, false);
    }

    /// C: mon.c:wake_nearto_core()
    fn wake_monsters_within(&mut self, at: Coord, distance: i32, pet_call: bool) {
        let Coord { x, y } = at;
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if m.is_dead()
                || (distance != 0
                    && nethack_data::support::util::distance_squared(m.position, Coord { x, y })
                        >= distance)
            {
                continue;
            }
            // Sleep for N turns uses mtmp->mfrozen, but so does paralysis so
            // we leave mfrozen monsters alone.
            self.wake_message(id, false);
            let unique = self
                .monsters
                .monster_type_of(&self.catalog, id)
                .generation_flags
                .intersects(G_UNIQ);
            let m = self.monsters.get_mut(id);
            m.sleeping = false;
            // Wake indeterminate sleep.
            if !unique {
                m.strategy &= !STRAT_WAITMASK; // Wake "meditation".
            }
            if self.context.action.monster_moving || !pet_call {
                continue;
            }
            if self.monsters.get(id).tameness != 0 {
                let moves = self.clock.moves;
                if let Some(pet) = self.monsters.tame_pet_memory_mut(id) {
                    pet.whistle_time = moves;
                }
                // Clear its trail, or it may refuse to come back this way.
                self.monsters.clear_monster_track(id);
            }
        }
        self.disturb_buried_zombies(x, y);
    }

    /// Ends the disguise of mimic `monster`.
    /// C: mon.c:seemimic()
    /// C: makemon.c:freemcorpsenm()
    pub(crate) fn reveal_mimic(&mut self, monster: MonsterId) {
        let blocked_light = self.monsters.appearance_blocks_light(monster);
        let m = self.monsters.get_mut(monster);
        if let Some(x) = m.extensions.as_mut() {
            x.corpse_species = i32::from(NON_PM.0);
        }
        m.appearance_type = APPEARANCE_NOTHING;
        m.appearance = 0;
        let (x, y) = (m.position.x, m.position.y);
        // Discovered mimics don't block light.
        if blocked_light && self.does_block(x, y) == 0 {
            self.display.unblock_point(x, y);
        }
        self.update_location(x, y);
    }

    /// The hero has done something to anger monster `monster`, by attacking it
    /// if `via_attack`.
    /// C: mon.c:setmangry()
    pub(crate) fn make_monster_angry(&mut self, monster: MonsterId, via_attack: bool) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if via_attack
            && self.level.engraving_text_at_strict(&self.clock, hero_x, hero_y, "Elbereth")
            // Only hypocritical if monster is vulnerable to Elbereth (or is
            // peaceful but not vulnerable).
            && (self.is_scary_square(hero_x, hero_y, monster)
                || self.monsters.get(monster).peaceful)
        {
            self.you_feel("like a hypocrite.");
            // AIS: Yes, I know alignment penalty can be unbalanced.
            let loss = if self.hero.alignment.record > 5 {
                -5
            } else {
                -self.rng.roll(5)
            };
            self.adjust_alignment(loss);
            if !self.hero.blind() {
                self.print_message("The engraving beneath you fades.");
            }
            self.level.delete_engraving_at(hero_x, hero_y);
        }
        // Make sure it is no longer waiting.
        let m = self.monsters.get_mut(monster);
        m.strategy &= !STRAT_WAITMASK;
        if !m.peaceful || m.tameness != 0 {
            return;
        }
        m.peaceful = false;
        if m.is_priest {
            let change = if self.is_coaligned(monster) { -5 } else { 2 };
            self.adjust_alignment(change);
        } else {
            self.adjust_alignment(-1); // Attacking peaceful monsters is bad.
        }
        let m = self.monsters.get(monster);
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .humanoid()
            || m.is_shopkeeper
            || m.is_guard
        {
            if self.display.vision.could_see(m.position.x, m.position.y) {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} gets angry!"));
            }
        } else {
            self.monster_growls(monster);
        }
        // Attacking your own quest leader is not allowed, and the guardians
        // take his or her side.
        if self.monsters.get(monster).species == Species(self.hero_extras.quest_info(MS_LEADER)) {
            self.quest_guardians_respond();
        }
        // Make other peaceful monsters react.
        if !self.context.action.monster_moving {
            self.peacefuls_respond(monster);
        }
    }

    /// Makes the quest guardians angry about the death of their leader.
    /// C: mon.c:anger_quest_guardians()
    pub(super) fn anger_quest_guardians(&mut self) {
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if !m.is_dead() && !m.is_off_map() && m.species == self.hero_extras.role.guard_species {
                self.make_monster_angry(id, true);
            }
        }
    }

    /// C: mon.c:qst_guardians_respond()
    fn quest_guardians_respond(&mut self) {
        let guardian = Species(self.hero_extras.quest_info(MS_GUARDIAN));
        let mut got_mad = 0;
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if !m.is_dead() && m.species == guardian && m.peaceful {
                self.monsters.get_mut(id).peaceful = false;
                if self.can_see_monster(id) {
                    got_mad += 1;
                }
            }
        }
        if got_mad != 0 && !self.hero.hallucination() {
            let mut who = self.catalog.monster_types[guardian.index()].names[2]
                .unwrap_or_default()
                .to_owned();
            if got_mad > 1 {
                who = plural(&who);
            }
            let verb = verb_tense(Some(&who), "appear");
            self.print_message_the(&format!("{who} {verb} to be angry too..."));
        }
    }

    /// Peaceful monsters that see the hero attack monster `victim` react.
    /// C: mon.c:peacefuls_respond()
    fn peacefuls_respond(&mut self, victim: MonsterId) {
        let victim_species = self.monsters.get(victim).species;
        let mut next = self.level.monsters;
        while let Some(id) = next {
            let m = self.monsters.get(id).clone();
            next = m.next;
            if m.is_dead() || id == victim {
                continue;
            }
            let t = self.catalog.monster_types[m.species.index()];
            if t.mindless()
                || !m.peaceful
                || !self.display.vision.could_see(m.position.x, m.position.y)
                || m.sleeping
                || !m.can_see
                || !self.monster_sees_hero(id)
            {
                continue;
            }
            if t.humanoid() || m.is_shopkeeper || m.is_priest {
                if t.is_watch() {
                    self.verbalize("Halt!  You're under arrest!");
                    let deaf = self.hero.deaf();
                    self.anger_guards(deaf);
                } else {
                    self.humanoid_responds(id, victim_species);
                }
            } else if t.symbol == self.catalog.monster_types[victim_species.index()].symbol
                && crate::monster::monster_type::big_little_match(
                    i32::from(victim_species.0),
                    i32::from(m.species.0),
                )
                && self.rng.below(3) == 0
            {
                // The non-humanoid species of the victim may growl, and flee.
                let mut exclaimed = false;
                if self.rng.below(4) == 0 {
                    self.monster_growls(id);
                    // Waking others may have said something since.
                    exclaimed = self.options.instance_flags.last_msg
                        == crate::monster::sounds::PLNMSG_GROWL;
                }
                if self.rng.below(6) != 0 {
                    let already_fleeing = m.fleeing || m.flee_timeout != 0;
                    let time = self.rng.below(25) + 15;
                    self.monster_flees(id, time, true, !exclaimed);
                    if exclaimed && !already_fleeing {
                        self.print_message("And then starts to flee.");
                    }
                }
            }
        }
    }

    /// Peaceful humanoid `monster` sees the hero attack a monster of type
    /// `victim_species`.
    /// C: mon.c:peacefuls_respond()
    fn humanoid_responds(&mut self, monster: MonsterId, victim_species: Species) {
        let m = self.monsters.get(monster).clone();
        let guardian = self.hero_extras.role.guard_species;
        let (mut said, mut exclaimed, mut needs_stop) = (String::new(), false, false);
        if !self.hero.deaf()
            && self.rng.below(5) == 0
            && let Some(gasp) = self.maybe_gasp(monster)
        {
            let name = self.monster_name_upper(monster);
            if gasp
                .get(..4)
                .is_some_and(|g| g.eq_ignore_ascii_case("gasp"))
            {
                said = format!("{name} gasps");
                needs_stop = true;
            } else {
                said = format!("{name} exclaims \"{gasp}\"");
            }
            exclaimed = true;
        }
        // Shopkeepers and temple priests might gasp in surprise, but they
        // won't become angry here; nor will the leader, unless a guardian is
        // attacked.
        if m.is_shopkeeper
            || m.is_priest
            || (m.species == Species(self.hero_extras.quest_info(MS_LEADER))
                && victim_species != guardian)
        {
            if exclaimed {
                self.print_monster_message(Some(monster), &format!("{said} then shrugs."));
            }
            return;
        }
        let level = i32::from(self.catalog.monster_types[m.species.index()].level);
        if level < self.rng.below(10) && m.species != guardian {
            let already_fleeing = m.fleeing || m.flee_timeout != 0;
            let time = self.rng.below(50) + 25;
            self.monster_flees(monster, time, true, !exclaimed);
            if exclaimed {
                if self.flags.verbose && !already_fleeing {
                    said.push_str(" and then turns to flee.");
                    needs_stop = false;
                }
            } else {
                exclaimed = true; // Got the flee message.
            }
        }
        if !said.is_empty() {
            let stop = if needs_stop { "." } else { "" };
            self.print_monster_message(Some(monster), &format!("{said}{stop}"));
        }
        if self.monsters.get(monster).tameness == 0 {
            let m = self.monsters.get_mut(monster);
            m.peaceful = false;
            m.strategy &= !STRAT_WAITMASK;
            self.adjust_alignment(-1);
            if !exclaimed {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} gets angry!"));
            }
        }
    }

    /// The town watch turns on the hero, silently if `silent`; true if there
    /// was a peaceful watchman.
    /// C: mon.c:angry_guards()
    pub(crate) fn anger_guards(&mut self, silent: bool) -> bool {
        let (mut count, mut near, mut seen, mut slept) = (0, 0, 0, 0);
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if m.is_dead()
                || !self.monsters.monster_type_of(&self.catalog, id).is_watch()
                || !m.peaceful
            {
                continue;
            }
            count += 1;
            if self.can_spot_monster(id) && m.can_move {
                if self.monsters.monster_next_to_hero(&self.hero, id) {
                    near += 1;
                } else {
                    seen += 1;
                }
            }
            let m = self.monsters.get_mut(id);
            if m.sleeping || m.frozen_timeout != 0 {
                slept += 1;
                m.sleeping = false;
                m.frozen_timeout = 0;
            }
            m.peaceful = false;
        }
        if count == 0 {
            return false;
        }
        if !silent {
            // Do we want pline msgs?
            let guards = |n: i32| if n == 1 { "guard" } else { "guards" };
            if slept != 0 {
                let who = guards(slept);
                let verb = verb_tense(Some(who), "wake");
                self.print_message_the(&format!("{who} {verb} up."));
            }
            if near != 0 {
                let who = guards(near);
                let verb = verb_tense(Some(who), "get");
                self.print_message_the(&format!("{who} {verb} angry!"));
            } else if seen != 0 {
                let who = guards(seen);
                let angry = if seen == 1 { "An angry" } else { "Angry" };
                let verb = verb_tense(Some(who), "are");
                self.print_message(&format!("{angry} {who} {verb} approaching!"));
            } else {
                let (who, s) = if count == 1 {
                    ("a guard's", "")
                } else {
                    ("guards'", "s")
                };
                self.you_hear(&format!("the shrill sound of {who} whistle{s}."));
            }
        }
        true
    }

    /// The town watch makes peace with the hero.
    /// C: mon.c:pacify_guards()
    /// C: mon.c:pacify_guard()
    pub(crate) fn pacify_guards(&mut self) {
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if !m.is_dead()
                && !m.is_off_map()
                && self.monsters.monster_type_of(&self.catalog, id).is_watch()
            {
                self.monsters.get_mut(id).peaceful = true;
            }
        }
    }

    /// The abilities of shriekers, Medusa and erinyes that work every turn.
    /// C: mon.c:m_respond()
    /// C: mon.c:m_respond_shrieker()
    /// C: mon.c:m_respond_medusa()
    pub(crate) fn monster_responds(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        let hero = self.hero.position;
        let adjacent = (x - hero.x).abs() <= 1 && (y - hero.y).abs() <= 1;
        if self.monsters.monster_type_of(&self.catalog, monster).sound == MS_SHRIEK && adjacent {
            if !self.hero.deaf() {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} shrieks."));
                self.stop_occupation();
            }
            if self.rng.below(10) == 0 {
                let species = if self.rng.below(13) != 0 {
                    None
                } else {
                    let limit = self.hero.hero_difficulty_limit(&self.topology);
                    let worm = &self.catalog.monster_types[PM_PURPLE_WORM.index()];
                    Some(if worm.too_strong(limit) {
                        PM_BABY_PURPLE_WORM
                    } else {
                        PM_PURPLE_WORM
                    })
                };
                self.make_monster(species, Coord { x: 0, y: 0 }, NO_MM_FLAGS);
            }
            self.aggravate();
        }
        if species == PM_MEDUSA && self.display.vision.could_see(x, y) {
            let gaze = self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .attacks
                .into_iter()
                .find(|a| a.kind == AT_GAZE);
            if let Some(gaze) = gaze {
                self.monster_gazes_at_hero(monster, &gaze);
            }
        }
        let m = self.monsters.get(monster);
        if species == PM_ERINYS && !m.peaceful && self.monster_sees_hero(monster) {
            self.aggravate();
        }
    }
}

impl Hero {
    /// How difficult random monsters may be for the hero here.
    /// C macro: monst.h:monmax_difficulty_lev()
    fn hero_difficulty_limit(&self, topology: &DungeonTopology) -> i32 {
        let difficulty = self.level_difficulty(topology);
        (difficulty + self.experience_level) / 2
    }
}

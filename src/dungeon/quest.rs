// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from quest.c and questpgr.c. The Git history
// records each change and its date.
//
// Copyright 1991, M. Stephenson
// NetHack may be freely redistributed.  See license for details.

//! The quest: its leader, guardians and nemesis speak, and let the hero in or
//! not.
//!
//! C: quest.c

use crate::action::stairs::{UTOTYPE_NONE, UTOTYPE_PORTAL};
use crate::dungeon::DungeonTopology;
use crate::game::HeroExtras;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use nethack_data::tables::ids::*;

/// The least alignment that starts the quest.
/// C: MIN_QUEST_ALIGN
const LEAST_ALIGNMENT: i32 = 20;
/// The least experience level that starts the quest.
/// C: MIN_QUEST_LEVEL
const LEAST_LEVEL: i32 = 14;

impl Game {
    /// The quest's leader, nemesis or prisoner speaks; others say nothing.
    /// C: quest.c:quest_talk()
    pub(crate) fn quest_monster_talks(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).id == self.hero_extras.quest_status.leader_id {
            return self.quest_leader_speaks(monster);
        }
        match self.monsters.monster_type_of(&self.catalog, monster).sound {
            MS_NEMESIS => self.nemesis_speaks(),
            MS_DJINNI => self.prisoner_speaks(monster),
            _ => {}
        }
    }

    /// The hero talks to quest figure `monster`.
    /// C: quest.c:quest_chat()
    /// C: quest.c:chat_with_nemesis()
    /// C: quest.c:chat_with_guardian()
    pub(crate) fn chat_with_quest_monster(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).id == self.hero_extras.quest_status.leader_id {
            self.chat_with_leader(monster);
            // Leader might have become angry during the chat.
            if self.hero_extras.quest_status.leader_angry {
                self.make_monster_angry(monster, false);
            }
            return;
        }
        match self.monsters.monster_type_of(&self.catalog, monster).sound {
            MS_NEMESIS => {
                // The nemesis will do most of the talking, but...
                self.show_role_text("discourage");
                self.hero_extras.quest_status.met_nemesis = true;
            }
            MS_GUARDIAN => {
                // These really don't have much to say...
                let done = self.hero.special_items.quest_artifact
                    && self.hero_extras.quest_status.killed_nemesis;
                self.show_role_text(if done {
                    "guardtalk_after"
                } else {
                    "guardtalk_before"
                });
            }
            _ => {
                let name = self.monster_name(monster);
                self.impossible(&format!("quest_chat: Unknown quest character {name}."));
            }
        }
    }

    /// C: quest.c:leader_speaks()
    fn quest_leader_speaks(&mut self, leader: MonsterId) {
        // Maybe you attacked leader?
        if !self.monsters.get(leader).peaceful {
            if !self.hero_extras.quest_status.leader_angry {
                // Only show this once.
                self.show_role_text("leader_last");
            }
            self.hero_extras.quest_status.leader_angry = true;
            self.monsters.get_mut(leader).strategy &= !STRAT_WAITMASK; // End the inaction.
        }
        // The quest leader might have passed through the portal into the
        // regular dungeon; if so, mustn't perform "backwards expulsion".
        if self.hero.is_quest_start(&self.topology) && !self.hero_extras.quest_status.leader_angry {
            self.chat_with_leader(leader);
        }
    }

    /// C: quest.c:chat_with_leader()
    fn chat_with_leader(&mut self, leader: MonsterId) {
        if !self.monsters.get(leader).peaceful || self.hero_extras.quest_status.leader_angry {
            return;
        }
        let items = &self.hero.special_items;
        let (amulet, artifact) = (items.amulet, items.quest_artifact);
        if artifact && !self.hero_extras.quest_status.met_nemesis {
            self.hero_extras.quest_status.cheater = true;
        }
        // It is possible for you to get the amulet without completing the
        // quest. If so, try to induce the player to quest.
        if self.hero_extras.quest_status.got_thanks {
            // You've gone back with the amulet, or before going for it.
            if amulet {
                self.finish_quest(None);
            } else {
                self.show_role_text("posthanks");
            }
        } else if artifact {
            // You've got the artifact and are back to return it.
            let object = self
                .objects
                .object_chain(self.hero_extras.inventory)
                .into_iter()
                .find(|&o| self.objects.is_quest_artifact(&self.hero_extras, o));
            self.finish_quest(object);
        } else if self.hero_extras.quest_status.got_quest {
            self.show_role_text("encourage");
        } else {
            self.leader_judges_hero(leader);
        }
    }

    /// The hero isn't yet acceptable for the quest, or are they?
    /// C: quest.c:chat_with_leader()
    /// C: quest.c:not_capable()
    fn leader_judges_hero(&mut self, leader: MonsterId) {
        if self.hero_extras.quest_status.met_leader {
            self.show_role_text("leader_next");
        } else {
            self.show_role_text("leader_first");
            self.hero_extras.quest_status.met_leader = true;
            self.hero_extras.quest_status.not_ready = 0;
        }
        // None of the remaining make sense in the regular dungeon.
        if !self.hero.is_quest_start(&self.topology) {
            return;
        }
        if self.hero.experience_level < LEAST_LEVEL {
            self.show_role_text("badlevel");
            self.exercise(A_WIS, true);
            self.expel_from_quest();
            return;
        }
        if self.options.wizard_mode {
            self.explain_quest_purity();
        }
        match self.hero.quest_purity() {
            ..0 => {
                if !self.hero_extras.quest_status.leader_angry {
                    self.show_common_text("banished");
                    self.hero_extras.quest_status.leader_angry = true;
                    self.expel_from_quest();
                    let name = self.monster_name_never_it(leader);
                    let text = format!("{name} has expelled you from the quest");
                    self.live_log(crate::command::chronicle::LOG_ACHIEVEMENT, &text);
                }
            }
            0 => {
                self.show_role_text("badalign");
                self.hero_extras.quest_status.not_ready = 1;
                self.exercise(A_WIS, true);
                self.expel_from_quest();
            }
            _ => {
                // You are worthy!
                self.show_role_text("assignquest");
                self.exercise(A_WIS, true);
                self.hero_extras.quest_status.got_quest = true;
                let name = self.monster_name_never_it(leader);
                let text = format!("{name} has granted access to proceed deeper into the quest");
                self.live_log(crate::command::chronicle::LOG_ACHIEVEMENT, &text);
            }
        }
    }

    /// 1 if the hero has the right alignment for the quest, 0 if not enough
    /// of it, and -1 if they converted.
    /// Tells a wizard-mode player what stands in the hero's way, and lets them
    /// mend the alignment record.
    /// C: quest.c:is_pure()
    fn explain_quest_purity(&mut self) {
        let original = self.hero.base_alignments[1];
        let (kind, record) = (self.hero.alignment.kind, self.hero.alignment.record);
        if kind != original {
            let (now, then) = (
                crate::hero::role::alignment_text(kind),
                crate::hero::role::alignment_text(original),
            );
            self.you(&format!("are currently {now} instead of {then}."));
        } else if self.hero.base_alignments[0] != original {
            self.you("have converted.");
        } else if record < LEAST_ALIGNMENT {
            self.you(&format!(
                "are currently {record} and require {LEAST_ALIGNMENT}."
            ));
            if self.ask_yes_no("adjust?", "", b'y', true) == b'y' {
                self.hero.alignment.record = LEAST_ALIGNMENT;
            }
        }
    }

    /// The leader sends the hero back through the portal. C could also seal it,
    /// but never does.
    /// C: quest.c:expulsion()
    fn expel_from_quest(&mut self) {
        let branch = &self.topology.connections[self.topology.dungeon_branch("The Quest")];
        let destination = if branch.end1.dungeon == self.hero.level.dungeon {
            branch.end2
        } else {
            branch.end1
        };
        let how = if self.hero.events.quest_expelled {
            UTOTYPE_NONE
        } else {
            UTOTYPE_PORTAL
        };
        self.set_multi_turn(0); // Stop running.
        self.hero
            .schedule_level_change(&mut self.context, destination, how, None, None);
    }

    /// The leader gets quest artifact `object` or another special thing that the
    /// hero threw, or sees the hero's Amulet.
    /// C: quest.c:finish_quest()
    pub(crate) fn finish_quest(&mut self, object: Option<ObjectId>) {
        if let Some(object) =
            object.filter(|&o| !self.objects.is_quest_artifact(&self.hero_extras, o))
        {
            if self.hero.deaf() {
                return; // Optional, unlike quest completion.
            }
            // Identify it first so that the message refers to it by name.
            self.fully_identify_object(object);
            match self.objects.get(object).kind {
                AMULET_OF_YENDOR => self.show_role_text("hasamulet"),
                FAKE_AMULET_OF_YENDOR => self.verbalize(
                    "Sorry to say, this is a mere imitation of the true Amulet of Yendor.",
                ),
                _ => {
                    let name = self.the_object_name(object);
                    self.verbalize(&format!("Ah, I see you've found {name}."));
                }
            }
            return;
        }
        if self.hero.special_items.amulet {
            // Most likely the player has already completed the quest and
            // stopped in on the way back up.
            self.show_role_text("hasamulet");
            // Leader identifies the real amulet but ignores any fakes.
            if let Some(amulet) = self.hero_extras.carrying(&self.objects, AMULET_OF_YENDOR) {
                self.fully_identify_object(amulet);
                self.update_inventory();
            }
        } else {
            // Normal quest completion.
            self.show_role_text(if self.hero_extras.quest_status.got_thanks {
                "offeredit2"
            } else {
                "offeredit"
            });
            // Should have obtained bell during quest; if not, suggest
            // returning for it now.
            if self
                .hero_extras
                .carrying(&self.objects, BELL_OF_OPENING)
                .is_none()
            {
                self.show_common_text("quest_complete_no_bell");
            }
        }
        self.hero_extras.quest_status.got_thanks = true;
        if let Some(object) = object {
            self.hero.events.quest_completed = true; // You did it!
            // Behave as if leader imparts sufficient info about the quest
            // artifact.
            self.fully_identify_object(object);
            self.update_inventory();
        }
    }

    /// C: quest.c:nemesis_speaks()
    fn nemesis_speaks(&mut self) {
        let status = self.hero_extras.quest_status;
        if status.in_battle {
            // It will spit out random maledictions.
            if self.rng.below(5) == 0 {
                self.show_role_text("discourage");
            }
            return;
        }
        if self.hero.special_items.quest_artifact {
            self.show_role_text("nemesis_wantsit");
        } else if status.goal_visits == 1 || !status.met_nemesis {
            self.show_role_text("nemesis_first");
        } else if status.goal_visits < 4 {
            self.show_role_text("nemesis_next");
        } else if status.goal_visits < 7 {
            self.show_role_text("nemesis_other");
        } else if self.rng.below(5) == 0 {
            self.show_role_text("discourage");
        }
        if self.hero_extras.quest_status.goal_visits < 7 {
            self.hero_extras.quest_status.goal_visits += 1;
        }
        self.hero_extras.quest_status.met_nemesis = true;
    }

    /// C: quest.c:prisoner_speaks()
    fn prisoner_speaks(&mut self, prisoner: MonsterId) {
        let m = self.monsters.get(prisoner);
        if m.species != PM_PRISONER || !m.strategy.intersects(STRAT_WAITMASK) {
            return;
        }
        // Awaken the prisoner.
        if self.can_see_monster(prisoner) {
            let name = self.monster_name_upper(prisoner);
            self.print_message(&format!("{name} speaks:"));
        }
        self.verbalize("I'm finally free!");
        let m = self.monsters.get_mut(prisoner);
        m.strategy &= !STRAT_WAITMASK;
        m.peaceful = true;
        // Your god is happy...
        self.adjust_alignment(3);
        // ...but the guards are not.
        self.anger_guards(false);
    }

    /// The hero has got quest artifact `object`.
    /// C: quest.c:artitouch()
    pub(crate) fn quest_artifact_is_touched(&mut self, object: ObjectId) {
        if !self.hero_extras.quest_status.touched_artifact {
            // In case we haven't seen the item yet, this quest message
            // describes it by name so mark it as seen.
            self.observe_object(object);
            self.hero_extras.quest_status.touched_artifact = true;
            self.show_role_text("gotit");
            self.exercise(A_WIS, true);
        }
    }

    /// The hero arrives on a quest level.
    /// C: quest.c:onquest()
    /// C: quest.c:on_start()
    /// C: quest.c:on_locate()
    /// C: quest.c:on_goal()
    pub(crate) fn hero_arrives_on_quest(&mut self) {
        let (before, here) = (self.hero.previous_level, self.hero.level);
        if self.hero.events.quest_completed || before == here {
            return;
        }
        let from_above = before.level < here.level;
        if self.hero.is_quest_start(&self.topology) {
            if !self.hero_extras.quest_status.first_start {
                self.show_role_text("firsttime");
                self.hero_extras.quest_status.first_start = true;
            } else if before.dungeon != here.dungeon || from_above {
                self.show_role_text(if self.hero_extras.quest_status.not_ready <= 2 {
                    "nexttime"
                } else {
                    "othertime"
                });
            }
        } else if self.hero_extras.quest_status.killed_nemesis {
            // Nothing is left to tell.
        } else if self.topology.is_named(here, "x-loca") {
            // These messages only make sense when arriving from above.
            let first = !std::mem::replace(&mut self.hero_extras.quest_status.first_locate, true);
            if from_above {
                self.show_role_text(if first { "locate_first" } else { "locate_next" });
            }
        } else if self.topology.is_named(here, "x-goal") {
            if self.hero_extras.quest_status.goal_visits == 0 {
                self.show_role_text("goal_first");
                self.hero_extras.quest_status.goal_visits = 1;
                return;
            }
            // Some texts mention the quest artifact.
            let text = if self.quest_artifact_is_here() {
                "goal_next"
            } else {
                "goal_alt"
            };
            self.show_role_text(text);
            if self.hero_extras.quest_status.goal_visits < 7 {
                self.hero_extras.quest_status.goal_visits += 1;
            }
        }
    }

    /// Whether the quest artifact is on this level, but not with the hero.
    /// C: questpgr.c:find_quest_artifact()
    /// C: questpgr.c:find_qarti()
    fn quest_artifact_is_here(&self) -> bool {
        fn among(g: &Game, first: Option<ObjectId>) -> bool {
            g.objects.object_chain(first).into_iter().any(|o| {
                g.objects.is_quest_artifact(&g.hero_extras, o)
                    || among(g, g.objects.get(o).contents)
            })
        }
        among(self, self.level.floor_objects)
            || among(self, self.level.buried_objects)
            || self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .any(|m| {
                    let m = self.monsters.get(m);
                    !m.is_dead() && among(self, m.inventory)
                })
    }
}

impl Hero {
    /// Whether the hero may go past the first quest level.
    /// C: quest.c:ok_to_quest()
    pub(crate) fn may_go_on_quest(&self, hero_extras: &HeroExtras) -> bool {
        let status = &hero_extras.quest_status;
        ((status.got_quest || status.got_thanks) && self.quest_purity() > 0) || status.killed_leader
    }

    fn is_quest_start(&self, topology: &DungeonTopology) -> bool {
        topology.is_named(self.level, "x-strt")
    }

    /// C: quest.c:is_pure()
    fn quest_purity(&self) -> i32 {
        const CURRENT: usize = 0;
        const ORIGINAL: usize = 1;
        let original = self.base_alignments[ORIGINAL];
        let converted = self.base_alignments[CURRENT] != original;
        if converted {
            -1
        } else {
            i32::from(self.alignment.record >= LEAST_ALIGNMENT && self.alignment.kind == original)
        }
    }
}

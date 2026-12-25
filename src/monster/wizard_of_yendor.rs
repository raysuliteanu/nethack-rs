// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wizard.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2016.
// NetHack may be freely redistributed.  See license for details.

//! The Wizard of Yendor and the other monsters that covet the hero's prizes:
//! how they go after them, the Wizard's double, his returns, and insults.
//!
//! C: wizard.c

use crate::dungeon::level::Level;
use crate::dungeon::level::is_on_map;
use crate::dungeon::teleport::RLOC_MSG;
use crate::game::Context;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::creation::APPEARANCE_MONSTER;
use crate::monster::items::MIGR_WITH_HERO;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::MonsterFlags3;
use nethack_data::tables::MonsterStrategy;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What the Wizard's double poses as.
/// C: wizapp
const DISGUISES: [Species; 12] = [
    PM_HUMAN,
    PM_WATER_DEMON,
    PM_VAMPIRE,
    PM_RED_DRAGON,
    PM_TROLL,
    PM_UMBER_HULK,
    PM_XORN,
    PM_XAN,
    PM_COCKATRICE,
    PM_FLOATING_EYE,
    PM_GUARDIAN_NAGA,
    PM_TRAPPER,
];

/// C: random_insult
const INSULTS: [&str; 28] = [
    "antic",
    "blackguard",
    "caitiff",
    "chucklehead",
    "coistrel",
    "craven",
    "cretin",
    "cur",
    "dastard",
    "demon fodder",
    "dimwit",
    "dolt",
    "fool",
    "footpad",
    "imbecile",
    "knave",
    "maledict",
    "miscreant",
    "niddering",
    "poltroon",
    "rattlepate",
    "reprobate",
    "scapegrace",
    "varlet",
    "villein",
    "wittol",
    "worm",
    "wretch",
];

/// C: random_malediction
const MALEDICTIONS: [&str; 11] = [
    "Hell shall soon claim thy remains,",
    "I chortle at thee, thou pathetic",
    "Prepare to die, thou",
    "Resistance is useless,",
    "Surrender or die, thou",
    "There shall be no mercy, thou",
    "Thou shalt repent of thy cunning,",
    "Thou art as a flea to me,",
    "Thou art doomed,",
    "Thy fate is sealed,",
    "Verily, thou shalt be one dead",
];

/// What a covetous monster is after.
/// C macro: monflag.h:M3_WANTSAMUL
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Prize {
    Amulet,
    Bell,
    Candelabrum,
    Book,
    QuestArtifact,
}

impl Prize {
    /// The flag of the monster types that want it.
    fn flag(self) -> MonsterFlags3 {
        match self {
            Self::Amulet => M3_WANTSAMUL,
            Self::Bell => M3_WANTSBELL,
            Self::Candelabrum => M3_WANTSCAND,
            Self::Book => M3_WANTSBOOK,
            Self::QuestArtifact => M3_WANTSARTI,
        }
    }

    /// The object type, but for quest artifacts.
    /// C: wizard.c:which_arti()
    fn object_type(self) -> Option<ObjectTypeId> {
        match self {
            Self::Amulet => Some(AMULET_OF_YENDOR),
            Self::Bell => Some(BELL_OF_OPENING),
            Self::Candelabrum => Some(CANDELABRUM_OF_INVOCATION),
            Self::Book => Some(SPE_BOOK_OF_THE_DEAD),
            Self::QuestArtifact => None,
        }
    }
}

/// What a covetous monster will do.
/// C macro: monst.h:STRAT_HEAL
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Strategy {
    None,
    Heal,
    /// The hero has the prize.
    Hero(Prize),
    /// It lies on the floor.
    Floor(Prize),
    /// Another monster has it.
    Monster(Prize),
}

impl Strategy {
    /// As the monster's C strategy field has it.
    fn bits(self) -> MonsterStrategy {
        match self {
            Self::None => STRAT_NONE,
            Self::Heal => STRAT_HEAL,
            Self::Hero(prize) => {
                STRAT_PLAYER | MonsterStrategy::from_bits_retain(u64::from(prize.flag().bits()))
            }
            Self::Floor(prize) => {
                STRAT_GROUND | MonsterStrategy::from_bits_retain(u64::from(prize.flag().bits()))
            }
            Self::Monster(prize) => {
                STRAT_MONSTR | MonsterStrategy::from_bits_retain(u64::from(prize.flag().bits()))
            }
        }
    }
}

impl Game {
    /// Each turn that the hero has the Amulet: it hints at portals when worn or
    /// wielded, and the Wizard might wake.
    /// C: wizard.c:amulet()
    pub(crate) fn amulet_turn(&mut self) {
        let amulet = [self.hero_extras.worn.amulet, self.hero_extras.worn.weapon]
            .into_iter()
            .flatten()
            .find(|&o| self.objects.get(o).kind == AMULET_OF_YENDOR);
        if let Some(amulet) = amulet
            && self.rng.below(15) == 0
            && let Some(portal) = self
                .level
                .traps
                .iter()
                .find(|t| i32::from(t.kind) == MAGIC_PORTAL)
                .map(|t| t.position)
        {
            let how = match self.hero.distance_to_hero(portal.x, portal.y) {
                ..=9 => Some("hot!"),
                10..=64 => Some("very warm."),
                65..=144 => Some("warm."),
                _ => None, // The amulet feels normal.
            };
            if let Some(how) = how {
                let feels = self.the_object_with_verb(amulet, Some("feel"));
                self.print_message(&format!("{feels} {how}"));
            }
        }
        if self.context.action.wizard_count == 0 {
            return;
        }
        // Find the Wizard, and wake him if necessary.
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if !m.is_dead() && m.is_wizard && m.sleeping && self.rng.below(40) == 0 {
                let m = self.monsters.get_mut(monster);
                m.sleeping = false;
                let (x, y) = (m.position.x, m.position.y);
                if self.hero.distance_to_hero(x, y) > 2 {
                    self.you(
                        "get the creepy feeling that somebody noticed your taking the Amulet.",
                    );
                }
                return;
            }
        }
    }

    /// How `monster` can get `prize`, if it wants it and someone else has it;
    /// its goal is then where that is.
    /// C: wizard.c:target_on()
    /// C: wizard.c:other_mon_has_arti()
    fn go_after_prize(&mut self, monster: MonsterId, prize: Prize) -> Option<Strategy> {
        if !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .flags3
            .intersects(prize.flag())
        {
            return None;
        }
        let mut found = None;
        if !self
            .monsters
            .monster_has_prize(&self.objects, monster, prize)
        {
            if self.hero.hero_has_prize(prize) {
                found = Some((self.hero.position, Strategy::Hero(prize)));
            } else if let Some(object) = self.level.prize_on_floor(&self.objects, prize) {
                let o = self.objects.get(object);
                found = Some((o.position, Strategy::Floor(prize)));
            } else if let Some(other) = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&m| m != monster && self.monsters.monster_has_prize(&self.objects, m, prize))
                // When seeking the Amulet, avoid targeting the Wizard or temple
                // priests (to protect Moloch's high priest).
                .filter(|&m| {
                    prize != Prize::Amulet
                        || (!self.monsters.get(m).is_wizard && !self.in_own_temple(m))
                })
            {
                let m = self.monsters.get(other);
                found = Some((m.position, Strategy::Monster(prize)));
            }
        }
        let (goal, strategy) = found.map_or((Coord { x: 0, y: 0 }, None), |(goal, strategy)| {
            (goal, Some(strategy))
        });
        self.monsters.get_mut(monster).goal = goal;
        strategy
    }

    /// What covetous `monster` will attempt.
    /// C: wizard.c:strategy()
    fn choose_strategy(&mut self, monster: MonsterId) -> Strategy {
        let m = self.monsters.get(monster);
        // A shopkeeper or priest polymorphed into a master lich should not
        // teleport to the stairs to heal.
        if !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_covetous()
            || (m.is_shopkeeper && self.in_own_shop(monster))
            || (m.is_priest && self.in_own_temple(monster))
        {
            return Strategy::None;
        }
        let otherwise = match (m.hit_points * 3) / m.max_hit_points {
            // The Wizard is less cautious.
            1 if m.species == PM_WIZARD_OF_YENDOR => Strategy::Heal,
            2 => Strategy::Heal,
            3 => Strategy::None,
            _ => return Strategy::Heal, // Panic time: almost snuffed.
        };
        if self.context.action.made_amulet
            && let Some(strategy) = self.go_after_prize(monster, Prize::Amulet)
        {
            return strategy;
        }
        // Priorities change once the gate is opened.
        let order = if self.hero.events.invoked {
            [
                Prize::QuestArtifact,
                Prize::Book,
                Prize::Bell,
                Prize::Candelabrum,
            ]
        } else {
            [
                Prize::Book,
                Prize::Bell,
                Prize::Candelabrum,
                Prize::QuestArtifact,
            ]
        };
        for prize in order {
            if let Some(strategy) = self.go_after_prize(monster, prize) {
                return strategy;
            }
        }
        otherwise
    }

    /// Puts `monster` back at `at` if it can't get near `to`.
    fn go_near_or_stay(&mut self, monster: MonsterId, to: Coord) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if self.no_teleport_level(monster) || !self.move_monster_near(monster, to, RLOC_MSG) {
            self.relocate_monster_to(monster, Coord { x, y }); // No room? Stay put.
        }
    }

    /// Covetous `monster` teleports to heal, to its prize, or to the hero.
    /// C: wizard.c:tactics()
    pub(super) fn covetous_tactics(&mut self, monster: MonsterId) {
        let strategy = self.choose_strategy(monster);
        let m = self.monsters.get_mut(monster);
        m.strategy = (m.strategy & (STRAT_WAITMASK | STRAT_APPEARMSG)) | strategy.bits();
        let goal = m.goal;
        match strategy {
            Strategy::Heal => {
                if !self.covetous_hides(monster) {
                    self.covetous_harasses(monster);
                }
            }
            Strategy::None => self.covetous_harasses(monster),
            Strategy::Hero(prize) | Strategy::Floor(prize) | Strategy::Monster(prize) => {
                let no_teleport = self.no_teleport_level(monster);
                if !is_on_map(goal.x, goal.y)
                    || (no_teleport && !self.monsters.is_near_monster(monster, goal))
                {
                    return;
                }
                if self.hero.hero_at(goal.x, goal.y) || matches!(strategy, Strategy::Hero(_)) {
                    // The player is standing on it (or has it).
                    self.go_near_or_stay(monster, goal);
                } else if matches!(strategy, Strategy::Floor(_)) {
                    self.covetous_takes(monster, prize, goal);
                } else if no_teleport || !self.move_monster_near(monster, goal, RLOC_MSG) {
                    // A monster has it: no room to 'port beside it.
                    if !no_teleport {
                        let m = self.monsters.get(monster);
                        let (x, y) = (m.position.x, m.position.y);
                        self.relocate_monster_to(monster, Coord { x, y });
                    }
                }
            }
        }
    }

    /// Wounded covetous `monster` holes up on or near the stairs, and heals;
    /// true if that was its move.
    /// C: wizard.c:tactics()
    fn covetous_hides(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (x, y, id) = (m.position.x, m.position.y, m.id);
        let (is_wizard, hit_points) = (m.is_wizard, m.hit_points);
        if self.hero.swallowed && self.hero.stuck_to == Some(monster) {
            self.expel_hero(monster, true);
        }
        let stairs = self.choose_stairs(id % 2 != 0);
        // Covetous monsters attack while fleeing.
        self.monsters.get_mut(monster).deserves_retaliation = true;
        if self.in_wizards_tower(Coord { x, y })
            || (is_wizard
                && stairs.is_none()
                && !self.monsters.monster_has_amulet(&self.objects, monster))
        {
            if !self.no_teleport_level(monster) && self.rng.below(3 + hit_points / 10) == 0 {
                self.relocate_monster_with(monster, RLOC_MSG);
            }
        } else if let Some(stairs) = stairs.filter(|&s| s != Coord { x, y })
            && !self.no_teleport_level(monster)
            && !self.move_monster_to(monster, stairs, RLOC_MSG)
        {
            // Couldn't move to the target spot for some reason, so stay.
            self.relocate_monster_to(monster, Coord { x, y });
            return true;
        }
        // C looks at the new place only if it moved to the stairs, so one that
        // teleported from the Tower heals by its old distance.
        let m = self.monsters.get(monster);
        let (x, y) = if self.in_wizards_tower(Coord { x, y }) || stairs.is_none() {
            (x, y)
        } else {
            (m.position.x, m.position.y)
        };
        // If the hero is not around, cast healing spells.
        if self.hero.distance_to_hero(x, y) > BOLT_LIM * BOLT_LIM
            && m.hit_points <= m.max_hit_points - 8
        {
            let amount = self.rng.roll(8);
            self.monsters.heal_monster(monster, amount, 0);
            return true;
        }
        false
    }

    /// C: wizard.c:tactics()
    fn covetous_harasses(&mut self, monster: MonsterId) {
        let odds = if self.monsters.get(monster).fleeing {
            33
        } else {
            5
        };
        if !self.no_teleport_level(monster) && self.rng.below(odds) == 0 {
            self.move_monster_next_to_with(monster, RLOC_MSG);
        }
    }

    /// Covetous `monster` goes to `prize` on the floor at `at` and takes it.
    /// C: wizard.c:tactics()
    fn covetous_takes(&mut self, monster: MonsterId, prize: Prize, at: Coord) {
        if self
            .level
            .monster_at_position(at.x, at.y)
            .is_some_and(|m| m != monster)
        {
            // A monster is standing on it: cause some trouble.
            if self.rng.below(5) == 0 && !self.no_teleport_level(monster) {
                self.move_monster_next_to_with(monster, RLOC_MSG);
            }
            return;
        }
        // Teleport to it and pick it up.
        self.relocate_monster_to(monster, at);
        if let Some(object) = self.level.prize_on_floor(&self.objects, prize) {
            let m = self.monsters.get(monster);
            if self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
            {
                let name = self.monster_name_upper(monster);
                let what = self.distant_name(object, Game::full_object_name);
                self.print_message(&format!("{name} picks up {what}."));
            }
            self.extract_object(object);
            self.monster_pick_up(monster, object);
        }
    }

    /// The Wizard makes a double of himself.
    /// C: wizard.c:clonewiz()
    pub(super) fn clone_wizard(&mut self) {
        let hero = self.hero.position;
        let Some(double) = self.make_monster(Some(PM_WIZARD_OF_YENDOR), hero, MM_NOWAIT) else {
            return;
        };
        let m = self.monsters.get_mut(double);
        m.sleeping = false;
        m.tameness = 0;
        m.peaceful = false;
        if !self.hero.special_items.amulet && self.rng.below(2) != 0 {
            let fake = self.make_object(FAKE_AMULET_OF_YENDOR, true, false);
            self.add_to_monster_inventory(double, fake);
        }
        if !self.hero.protected_from_shape_changers() {
            let disguise = DISGUISES[self.rng.below(DISGUISES.len() as i32) as usize];
            let m = self.monsters.get_mut(double);
            m.appearance_type = APPEARANCE_MONSTER;
            m.appearance = disguise.0 as u32;
        }
        let m = self.monsters.get(double);
        let (x, y) = (m.position.x, m.position.y);
        self.update_location(x, y);
    }

    /// The Wizard returns, for some unexpected fun.
    /// C: wizard.c:resurrect()
    pub(crate) fn resurrect_wizard(&mut self) {
        let (verb, wizard) = if self.context.action.wizard_count == 0 {
            // Make a new Wizard.
            let hero = self.hero.position;
            let wizard = self.make_monster(Some(PM_WIZARD_OF_YENDOR), hero, MM_NOWAIT);
            if let Some(wizard) = wizard {
                // He is subject to repeated killing like a revived corpse.
                self.monsters.get_mut(wizard).revived = true;
            }
            ("kill", wizard)
        } else {
            ("elude", self.fetch_migrating_wizard())
        };
        let Some(wizard) = wizard else { return };
        let m = self.monsters.get_mut(wizard);
        m.strategy &= !STRAT_WAITMASK;
        m.tameness = 0;
        m.peaceful = false;
        self.set_malign(wizard);
        if !self.hero.deaf() {
            self.print_message("A voice booms out...");
            self.verbalize(&format!("So thou thought thou couldst {verb} me, fool."));
        }
    }

    /// A Wizard on his way between levels comes to the hero, if he is able to
    /// and does not have the Amulet.
    /// C: wizard.c:resurrect()
    fn fetch_migrating_wizard(&mut self) -> Option<MonsterId> {
        let mut previous: Option<MonsterId> = None;
        for monster in self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters)
        {
            let m = self.monsters.get(monster);
            let elapsed = self.clock.moves - m.last_move;
            if m.is_wizard
                && !self.monsters.monster_has_amulet(&self.objects, monster)
                && elapsed > 0
            {
                self.monster_catches_up(monster, elapsed);
                let odds = (elapsed.min(i64::from(i16::MAX) - 1) / 50) as i32 + 1;
                if self.monsters.get(monster).sleeping && self.rng.below(odds) != 0 {
                    self.monsters.get_mut(monster).sleeping = false;
                }
                let m = self.monsters.get_mut(monster);
                if m.frozen_timeout == 1 {
                    // Would unfreeze on next move.
                    m.frozen_timeout = 0;
                    m.can_move = true;
                }
                if !m.is_helpless() {
                    let next = m.next;
                    m.track[0].x = MIGR_WITH_HERO;
                    match previous {
                        None => self.off_level_lists.migrating_monsters = next,
                        Some(previous) => self.monsters.get_mut(previous).next = next,
                    }
                    // If there is a second Wizard, he'll have to wait until
                    // the next resurrection.
                    return self.monster_joins_hero(monster).then_some(monster);
                }
            }
            previous = Some(monster);
        }
        None
    }

    /// Makes trouble for the hero who managed to kill the Wizard.
    /// C: wizard.c:intervene()
    pub(crate) fn wizard_intervenes(&mut self) {
        let here = self.hero.level;
        // Cases 0 and 5 don't apply on the Astral level.
        let which = if self.topology.is_named(here, "astral") {
            self.rng.roll(4)
        } else {
            self.rng.below(6)
        };
        match which {
            0 | 1 => self.you_feel("vaguely nervous."),
            2 => {
                if !self.hero.blind() {
                    let color = self.hero.hallucination_color(&mut self.rng, Some("black"));
                    self.you(&format!("notice a {color} glow surrounding you."));
                }
                self.random_curse();
            }
            3 => self.aggravate(),
            4 => {
                self.summon_nasties(None);
            }
            _ => self.resurrect_wizard(),
        }
    }

    /// `monster` insults or intimidates the hero.
    /// C: wizard.c:cuss()
    pub(super) fn monster_cusses(&mut self, monster: MonsterId) {
        if self.hero.deaf() {
            return;
        }
        let m = self.monsters.get(monster);
        let (x, y, hit_points) = (m.position.x, m.position.y, m.hit_points);
        let renegade = m.is_minion
            && m.extensions
                .as_ref()
                .and_then(|x| x.minion.as_ref())
                .is_some_and(|e| e.renegade);
        if m.is_wizard {
            if self.rng.below(5) == 0 {
                // Typical bad guy action.
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} laughs fiendishly."));
            } else if self.hero.special_items.amulet && self.rng.below(INSULTS.len() as i32) == 0 {
                let insult = random_insult(&mut self.rng);
                self.verbalize(&format!("Relinquish the amulet, {insult}!"));
            } else if self.hero.hit_points < 5 && self.rng.below(2) == 0 {
                // Both arguments draw, in the C compiler's order (UB-022):
                // bug-compatible per lane.
                let (ebbs, insult) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    let insult = random_insult(&mut self.rng);
                    (self.rng.below(2) != 0, insult)
                } else {
                    let ebbs = self.rng.below(2) != 0;
                    (ebbs, random_insult(&mut self.rng))
                };
                self.verbalize(&if ebbs {
                    format!("Even now thy life force ebbs, {insult}!")
                } else {
                    format!("Savor thy breath, {insult}, it be thy last!")
                });
            } else if hit_points < 5 && self.rng.below(2) == 0 {
                // Parthian shot.
                let line = if self.rng.below(2) != 0 {
                    "I shall return."
                } else {
                    "I'll be back."
                };
                self.verbalize(line);
            } else {
                // As above (UB-022): bug-compatible per lane.
                let count = MALEDICTIONS.len() as i32;
                let (malediction, insult) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    let insult = random_insult(&mut self.rng);
                    (self.rng.below(count), insult)
                } else {
                    let malediction = self.rng.below(count);
                    (malediction, random_insult(&mut self.rng))
                };
                let malediction = MALEDICTIONS[malediction as usize];
                self.verbalize(&format!("{malediction} {insult}!"));
            }
        } else if self.monsters.is_lawful_minion(&self.catalog, monster) && !renegade {
            self.show_common_text("angel_cuss");
        } else {
            let odds = if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_minion()
            {
                100
            } else {
                5
            };
            if self.rng.below(odds) == 0 {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} casts aspersions on your ancestry."));
            } else {
                self.show_common_text("demon_cuss");
            }
        }
        self.wake_monsters_near(x, y, 5 * 5);
    }
}

impl Hero {
    /// The Wizard of Yendor is removed from play, dead or escaped from the
    /// dungeon.
    /// C: wizard.c:wizdeadorgone()
    pub(super) fn wizard_dead_or_gone(&mut self, context: &mut Context, rng: &mut GameRng) {
        context.action.wizard_count -= 1;
        if !self.events.demigod {
            self.events.demigod = true;
            self.intervention_countdown = rng.range(250, 50) as u32;
        }
    }
}

impl Level {
    /// C: wizard.c:on_ground()
    fn prize_on_floor(&self, objects: &ObjectStore, prize: Prize) -> Option<ObjectId> {
        objects
            .object_chain(self.floor_objects)
            .into_iter()
            .find(|&o| objects.is_prize(o, prize))
    }
}

impl MonsterStore {
    /// C: wizard.c:mon_has_arti()
    fn monster_has_prize(&self, objects: &ObjectStore, monster: MonsterId, prize: Prize) -> bool {
        objects
            .object_chain(self.get(monster).inventory)
            .into_iter()
            .any(|o| objects.is_prize(o, prize))
    }
}

fn random_insult(rng: &mut GameRng) -> &'static str {
    INSULTS[rng.below(INSULTS.len() as i32) as usize]
}

impl ObjectStore {
    /// Whether `object` is `prize`.
    fn is_prize(&self, object: ObjectId, prize: Prize) -> bool {
        let o = self.get(object);
        match prize.object_type() {
            Some(kind) => o.kind == kind,
            // Any role's quest artifact.
            None => ArtifactNumber(i16::from(o.artifact)) >= ART_ORB_OF_DETECTION,
        }
    }
}

impl Hero {
    /// C: wizard.c:you_have()
    fn hero_has_prize(&self, prize: Prize) -> bool {
        let has = &self.special_items;
        match prize {
            Prize::Amulet => has.amulet,
            Prize::Bell => has.bell,
            Prize::Candelabrum => has.menorah,
            Prize::Book => has.book,
            Prize::QuestArtifact => has.quest_artifact,
        }
    }
}

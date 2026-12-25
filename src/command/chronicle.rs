// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from insight.c, uhitm.c, polyself.c and
// mon.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2024.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! The chronicle: the major events of the game, which `#chronicle` lists.
//!
//! C: insight.c

use crate::command::CommandResult;
use crate::flags::Flags;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::interface::window::{TextAttribute, WindowKind};
use crate::monster::names::{Article, EXACT_NAME};
use crate::monster::pet::Conduct;
use nethack_data::tables::Species;

bitflags::bitflags! {
    /// The kinds of an event in the chronicle and the live log. Saved, and a
    /// save can hold bits that the port does not name (C's `LL_DUMP_*`).
    /// C: LL_*
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(crate) struct ChronicleEvents: i64 {
        const _ = !0;
    }
}

/// What the hero wished for.
/// C: LL_WISH
pub(crate) const LOG_WISH: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0001);
/// Achievements.
/// C: LL_ACHIEVE
pub(crate) const LOG_ACHIEVEMENT: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0002);
/// Dealings with unique monsters.
/// C: LL_UMONST
pub(crate) const LOG_UNIQUE_MONSTER: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0004);
/// Gifts from a god.
/// C: LL_DIVINEGIFT
pub(crate) const LOG_DIVINE_GIFT: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0008);
/// C: LL_LIFESAVE
pub(crate) const LOG_LIFE_SAVING: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0010);
/// Conducts broken.
/// C: LL_CONDUCT
pub(crate) const LOG_CONDUCT: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0020);
/// C: LL_ARTIFACT
pub(crate) const LOG_ARTIFACT: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0040);
/// C: LL_GENOCIDE
pub(crate) const LOG_GENOCIDE: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0080);
/// C: LL_KILLEDPET
pub(crate) const LOG_KILLED_PET: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0100);
/// C: LL_ALIGNMENT
pub(crate) const LOG_ALIGNMENT: ChronicleEvents = ChronicleEvents::from_bits_retain(0x0200);
/// C: LL_MINORAC
pub(crate) const LOG_MINOR_ACHIEVEMENT: ChronicleEvents = ChronicleEvents::from_bits_retain(0x1000);
/// Tells what the hero does not know yet.
/// C: LL_SPOILER
pub(crate) const LOG_SPOILER: ChronicleEvents = ChronicleEvents::from_bits_retain(0x2000);
/// For the record of a finished game.
/// C: LL_DUMP
pub(crate) const LOG_DUMP: ChronicleEvents = ChronicleEvents::from_bits_retain(0x4000);
/// C: LL_DEBUG
pub(crate) const LOG_DEBUG: ChronicleEvents = ChronicleEvents::from_bits_retain(0x8000);

/// What the record of a finished game tells.
/// C macro: insight.c:majorevent()
const MAJOR_EVENTS: ChronicleEvents = LOG_WISH
    .union(LOG_ACHIEVEMENT)
    .union(LOG_UNIQUE_MONSTER)
    .union(LOG_DIVINE_GIFT)
    .union(LOG_LIFE_SAVING)
    .union(LOG_ARTIFACT)
    .union(LOG_GENOCIDE)
    .union(LOG_DUMP);

const MINOR_DUMPED: ChronicleEvents = LOG_MINOR_ACHIEVEMENT.union(LOG_DUMP);

/// How each achievement, from 1, is logged; none for those the log leaves out.
/// The ranks, whose titles depend on the role, have no text here.
/// C: achieve_msg
const ACHIEVEMENT_EVENTS: [Option<(ChronicleEvents, &str)>; 32] = [
    None,
    Some((LOG_ACHIEVEMENT, "acquired the Bell of Opening")),
    Some((LOG_ACHIEVEMENT, "entered Gehennom")),
    Some((LOG_ACHIEVEMENT, "acquired the Candelabrum of Invocation")),
    Some((LOG_ACHIEVEMENT, "acquired the Book of the Dead")),
    Some((LOG_ACHIEVEMENT, "performed the invocation")),
    Some((LOG_ACHIEVEMENT, "acquired The Amulet of Yendor")),
    Some((LOG_ACHIEVEMENT, "entered the Elemental Planes")),
    Some((LOG_ACHIEVEMENT, "entered the Astral Plane")),
    Some((LOG_ACHIEVEMENT, "ascended")),
    Some((
        LOG_ACHIEVEMENT.union(LOG_SPOILER),
        "acquired the Mines' End",
    )),
    Some((LOG_ACHIEVEMENT.union(LOG_SPOILER), "acquired the Sokoban")),
    Some((LOG_ACHIEVEMENT.union(LOG_UNIQUE_MONSTER), "killed Medusa")),
    Some((ChronicleEvents::empty(), "hero was always blond, no, blind")),
    Some((ChronicleEvents::empty(), "hero never wore armor")),
    Some((MINOR_DUMPED, "entered the Gnomish Mines")),
    Some((LOG_ACHIEVEMENT, "reached Mine Town")),
    Some((LOG_MINOR_ACHIEVEMENT, "entered a shop")),
    Some((LOG_MINOR_ACHIEVEMENT, "entered a temple")),
    Some((LOG_ACHIEVEMENT, "consulted the Oracle")),
    Some((MINOR_DUMPED, "read a Discworld novel")),
    Some((LOG_ACHIEVEMENT, "entered Sokoban")),
    Some((LOG_ACHIEVEMENT, "entered the Bigroom")),
    Some((MINOR_DUMPED, "")),
    Some((MINOR_DUMPED, "")),
    Some((MINOR_DUMPED, "")),
    Some((LOG_ACHIEVEMENT, "")),
    Some((LOG_ACHIEVEMENT, "")),
    Some((LOG_ACHIEVEMENT, "")),
    Some((LOG_ACHIEVEMENT, "")),
    Some((LOG_ACHIEVEMENT, "")),
    Some((LOG_MINOR_ACHIEVEMENT, "learned castle drawbridge's tune")),
];

/// C: ACH_MINE_PRIZE
pub(crate) const MINES_PRIZE: i8 = 10;
/// C: ACH_SOKO_PRIZE
pub(crate) const SOKOBAN_PRIZE: i8 = 11;
/// The achievement of reaching the first rank after the starting one.
/// C: ACH_RNK1
pub(crate) const FIRST_RANK: i8 = 23;
/// C: ACH_RNK8
const LAST_RANK: i8 = 30;

impl Game {
    /// The `#chronicle` command.
    /// C: insight.c:do_gamelog()
    pub(super) fn chronicle_command(&mut self) -> CommandResult {
        if self.interface.message_state.game_log.is_empty() {
            self.print_message("No chronicled events.");
        } else {
            self.show_game_log(false);
        }
        CommandResult::OK
    }

    /// Lists the events so far, or just the major ones if the game is over.
    /// C: insight.c:show_gamelog()
    pub(crate) fn show_game_log(&mut self, game_over: bool) {
        let events: Vec<String> = self
            .interface
            .message_state
            .game_log
            .iter()
            .filter(|(flags, _, _)| {
                if game_over {
                    flags.intersects(MAJOR_EVENTS)
                } else {
                    self.options.wizard_mode || !flags.contains(LOG_SPOILER)
                }
            })
            .map(|(_, turn, text)| format!("{turn:5}: {text}"))
            .collect();
        let window = self.window.create_window(WindowKind::Text);
        let title = if game_over {
            "Major events:"
        } else {
            "Logged events:"
        };
        let heading = if events.is_empty() { " none" } else { " Turn" };
        for line in [title, heading]
            .into_iter()
            .chain(events.iter().map(String::as_str))
        {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
        self.window.display_window(window, true);
        self.destroy_window(window);
    }

    /// Logs `achievement`, which the hero has just attained.
    /// C: insight.c:record_achievement()
    pub(crate) fn log_achievement(&mut self, achievement: i8) {
        let number = achievement.abs();
        let Some((flags, text)) = ACHIEVEMENT_EVENTS[number as usize] else {
            return;
        };
        let text = if (FIRST_RANK..=LAST_RANK).contains(&number) {
            let level =
                crate::interface::status_line::rank_to_level(i32::from(number - (FIRST_RANK - 1)));
            let rank = self.hero_extras.rank_of(level, achievement < 0);
            let level = self.hero.experience_level;
            format!("attained the rank of {rank} (level {level})")
        } else if matches!(achievement, MINES_PRIZE | SOKOBAN_PRIZE) {
            let prizes = &self.context.action.achievements;
            let kind = if achievement == MINES_PRIZE {
                prizes.mines_prize_type
            } else {
                prizes.sokoban_prize_type
            };
            let prize = self.catalog.object_types.types[kind.index()].name;
            format!("{text} {}", prize.unwrap_or_default())
        } else {
            text.to_owned()
        };
        self.live_log(flags, &text);
    }

    /// The hero may have become literate, as `how` tells.
    pub(crate) fn becomes_literate(&mut self, how: &str) {
        if self.hero.first_breach(|c| &mut c.literate) {
            self.live_log(LOG_CONDUCT, &format!("became literate by {how}"));
        }
    }

    /// The hero may have given up atheism, as `how` tells.
    pub(crate) fn turns_to_gods(&mut self, how: &str) {
        if self.hero.first_breach(|c| &mut c.gnostic) {
            self.live_log(LOG_CONDUCT, how);
        }
    }

    /// Logs the hero's first hit with a wielded `weapon`.
    /// C: uhitm.c:first_weapon_hit()
    pub(crate) fn log_first_weapon_hit(&mut self, weapon: ObjectId) {
        let o = self.objects.get(weapon);
        let (cursed, artifact) = (o.cursed && o.buc_known, o.artifact != 0);
        let mut what = if cursed { "cursed " } else { "" }.to_owned();
        if self.object_is_proper_name(weapon) {
            // A fully identified artifact.
            let o = self.objects.get(weapon);
            what.push_str(o.given_name().unwrap_or_default());
        } else {
            what.push_str(&self.simple_object_names(weapon));
            if artifact && self.objects.get(weapon).description_known {
                what.push_str(&format!(" named {}", self.bare_artifact_name(weapon)));
            }
        }
        self.live_log(
            LOG_CONDUCT,
            &format!("hit with a wielded weapon ({what}) for the first time"),
        );
    }

    /// Logs a change of the hero's sex, if it was not into another form.
    /// `before` and `after` are indexes in `GENDERS`.
    /// C: polyself.c:livelog_newform()
    pub(crate) fn log_new_form(&mut self, polymorphed: bool, before: i32, after: i32) {
        if self.hero.is_polymorphed() || before == after {
            return;
        }
        let (was_female, female) = (before != 0, after != 0);
        let name = self.hero_extras.role.name;
        let role = |female: bool| name.female.filter(|_| female).or(name.male);
        let level = self.hero.experience_level;
        let rank = self.hero_extras.rank_of(level, female);
        let what = if role(was_female) != role(female) {
            role(female).unwrap_or_default().to_owned()
        } else if self.hero_extras.rank_of(level, was_female) != rank {
            rank.to_owned()
        } else {
            let sex = if self.flags.female { "female" } else { "male" };
            format!("{sex} {rank}")
        };
        let how = if polymorphed {
            "polymorphed"
        } else {
            "transformed"
        };
        let what = crate::object::names::grammar::an(&what);
        self.live_log(LOG_MINOR_ACHIEVEMENT, &format!("{how} into {what}"));
    }

    /// Logs the death of `monster`, of `species`, if it matters.
    /// C: mon.c:logdeadmon()
    pub(crate) fn log_monster_death(&mut self, monster: MonsterId, species: Species) {
        use nethack_data::tables::ids::{PM_HIGH_CLERIC, PM_MEDUSA};
        const KILLED_MEDUSA: i8 = 12;
        let mut count = i32::from(self.catalog.monster_vitals[species.index()].died);
        if species == PM_MEDUSA && count == 1 {
            self.record_achievement(KILLED_MEDUSA);
            return;
        }
        let m = self.monsters.get(monster);
        let (shopkeeper, revived) = (m.is_shopkeeper, m.revived);
        let (wizard, female) = (m.is_wizard, m.female);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !(t.unique_corpse_statue() && (species != PM_HIGH_CLERIC || !revived)
            || shopkeeper && !revived)
        {
            return;
        }
        let by_hero = !self.context.action.monster_moving;
        let mut trade = String::new();
        if shopkeeper {
            count = 1;
            let who = if female { "proprietrix" } else { "proprietor" };
            let end = if by_hero { "" } else { "," };
            trade = format!(", the {} {who}{end}", self.monsters.shop_kind_name(monster));
        } else if species == PM_HIGH_CLERIC {
            // There are several, and this one's first death.
            count = 1;
        }
        // Killing a unique monster more than once isn't logged every time.
        if !(count <= 3 || matches!(count, 5 | 10 | 25) || count % 50 == 0) {
            return;
        }
        let mut flags = LOG_UNIQUE_MONSTER;
        if count == 1 || wizard || t.is_rider() {
            flags |= LOG_ACHIEVEMENT;
        }
        let times = if count > 1 {
            format!(
                " ({count}{} time)",
                nethack_data::support::util::ordinal_suffix(count)
            )
        } else {
            String::new()
        };
        let killed = if t.nonliving() { "destroyed" } else { "killed" };
        let name = self.monster_name_with(monster, Article::The, None, EXACT_NAME, false);
        let text = if by_hero {
            format!("{killed} {name}{trade}{times}")
        } else {
            format!("{name}{trade} has been {killed}{times}")
        };
        self.live_log(flags, &text);
    }

    /// Records achievement `achievement` (C `ACH_*`), once.
    /// C: insight.c:record_achievement()
    pub(crate) fn record_achievement(&mut self, achievement: i8) {
        let mut i = 0;
        while self.hero.achievements[i] != 0 {
            if self.hero.achievements[i].abs() == achievement.abs() {
                // Already recorded.
                return;
            }
            i += 1;
        }
        self.hero.achievements[i] = achievement;
        // What is recorded during the final disclosure is not logged.
        if !self.program.state.game_over {
            self.log_achievement(achievement);
        }
    }
}

impl Flags {
    /// "his" or "her", for the hero.
    /// C macro: you.h:uhis()
    pub(crate) fn hero_his(&self) -> &'static str {
        if self.female { "her" } else { "his" }
    }
}

impl Hero {
    /// Counts one more breach of the conduct that `count` picks: whether it is
    /// the first.
    pub(crate) fn first_breach(&mut self, count: fn(&mut Conduct) -> &mut i64) -> bool {
        let count = count(&mut self.conduct);
        *count += 1;
        *count == 1
    }

    /// Takes achievement `achievement` back, if the hero has it.
    /// C: insight.c:remove_achievement()
    pub(crate) fn remove_achievement(&mut self, achievement: i8) -> bool {
        let achievements = &mut self.achievements;
        let Some(at) = achievements
            .iter()
            .position(|a| a.abs() == achievement.abs())
        else {
            return false;
        };
        achievements.copy_within(at + 1.., at);
        true
    }
}

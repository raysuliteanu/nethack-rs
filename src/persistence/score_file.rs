// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from topten.c, files.c and allmain.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! The files that tell of ended games: `record`, the list of high scores, and
//! `logfile` and `xlogfile`, which have a line for every game. C versions of
//! the game write them too, also at the same time.
//! C: topten.c

use crate::command::chronicle::ChronicleEvents;
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::COLNO;
use crate::end_of_game::{Death, Killer};
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Game, MonsterId, ObjectId, Options};
use crate::hero::role::{race_from_name, role_from_name};
use crate::program::playground::{Playground, user_id};
use nethack_data::support::calendar::{LocalTime, yyyymmdd};
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;
use nethack_data::tables::{ALIGNS, GENDERS, ROLES};

/// The lengths of the fields.
/// C: NAMSZ, DTHSZ, ROLESZ
const NAME_LENGTH: usize = 10;
const DEATH_LENGTH: usize = 100;
const ROLE_LENGTH: usize = 3;
/// This game's version.
const VERSION: [i32; 3] = [5, 0, 1];

/// One game in the list.
/// C: struct toptenentry
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Score {
    /// C: ver_major, ver_minor, patchlevel
    pub(crate) version: [i32; 3],
    /// 0 marks the end of the list.
    pub(crate) points: i64,
    /// C: deathdnum
    pub(crate) death_dungeon: i32,
    /// C: deathlev
    pub(crate) death_depth: i32,
    /// C: maxlvl
    pub(crate) deepest: i32,
    /// C: hp
    pub(crate) hit_points: i32,
    /// C: maxhp
    pub(crate) max_hit_points: i32,
    pub(crate) deaths: i32,
    /// As yyyymmdd.
    /// C: deathdate
    pub(crate) death_date: i64,
    /// C: birthdate
    pub(crate) birth_date: i64,
    /// C: uid
    pub(crate) user: i32,
    /// The role's code, and those of the race, gender and alignment.
    /// C: plrole, plrace, plgend, plalign
    pub(crate) role: String,
    pub(crate) race: String,
    pub(crate) gender: String,
    pub(crate) alignment: String,
    pub(crate) name: String,
    pub(crate) death: String,
}

/// The first `length` characters of `text`.
fn cut(text: &str, length: usize) -> String {
    text.chars().take(length).collect()
}

/// The next word of `rest`, after any spaces.
fn word<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let text = rest.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let (word, after) = text.split_at(end);
    *rest = after;
    (!word.is_empty()).then_some(word)
}

impl Score {
    /// Reads a line of `record`; one that makes no sense ends the list.
    /// C: topten.c:readentry()
    /// C: topten.c:discardexcess()
    fn from_line(line: &str) -> Option<Self> {
        let mut rest = line;
        let mut version = word(&mut rest)?.split('.').map(|n| n.parse().ok());
        let version = [version.next()??, version.next()??, version.next()??];
        let mut number = || word(&mut rest)?.parse::<i64>().ok();
        let points = number()?;
        let mut int = || number().map(|n| n as i32);
        let mut score = Self {
            version,
            points,
            death_dungeon: int()?,
            death_depth: int()?,
            deepest: int()?,
            hit_points: int()?,
            max_hit_points: int()?,
            deaths: int()?,
            death_date: number()?,
            birth_date: number()?,
            user: number()? as i32,
            ..Self::default()
        };
        if version[0] < 3 || (version[0] == 3 && version[1] < 3) {
            // Old entries have a letter each for role and gender.
            let mut codes = word(&mut rest)?.chars();
            let (role, gender) = (codes.next()?.to_string(), codes.next()?);
            let known = crate::hero::role::role_from_name(&role);
            score.role = match usize::try_from(known) {
                Ok(index) => ROLES[index].file_code.unwrap_or_default().to_owned(),
                Err(_) => role,
            };
            score.race = "?".to_owned();
            score.gender = if gender == 'M' { "Mal" } else { "Fem" }.to_owned();
            score.alignment = "?".to_owned();
        } else {
            for code in [
                &mut score.role,
                &mut score.race,
                &mut score.gender,
                &mut score.alignment,
            ] {
                *code = cut(word(&mut rest)?, ROLE_LENGTH);
            }
        }
        let (name, death) = rest.trim_start().split_once(',')?;
        if name.is_empty() || death.is_empty() {
            return None;
        }
        score.name = cut(name, NAME_LENGTH);
        score.death = cut(death, DEATH_LENGTH);
        if score.points > 0 {
            // Very old entries have years of two digits.
            for date in [&mut score.birth_date, &mut score.death_date] {
                if *date < 19_000_000 {
                    *date += 19_000_000;
                }
            }
        }
        Some(score)
    }

    /// The line for `record` and `logfile`.
    /// C: topten.c:writeentry()
    fn to_line(&self) -> String {
        let [major, minor, patch] = self.version;
        let codes = if major < 3 || (major == 3 && minor < 3) {
            format!("{}{}", cut(&self.role, 1), cut(&self.gender, 1))
        } else {
            format!(
                "{} {} {} {}",
                self.role, self.race, self.gender, self.alignment
            )
        };
        let only_spaces = self.name.chars().all(|c| matches!(c, ' ' | '\t'));
        format!(
            "{major}.{minor}.{patch} {} {} {} {} {} {} {} {} {} {} {codes} {},{}\n",
            self.points,
            self.death_dungeon,
            self.death_depth,
            self.deepest,
            self.hit_points,
            self.max_hit_points,
            self.deaths,
            self.death_date,
            self.birth_date,
            self.user,
            if only_spaces { "_" } else { &self.name },
            self.death,
        )
    }
}

/// The scores of `record` up to the one that ends the list, which has fewer
/// points than `least_points`.
fn read_scores(contents: &[u8], least_points: i64) -> Vec<Score> {
    String::from_utf8_lossy(contents)
        .lines()
        .map_while(Score::from_line)
        .take_while(|score| score.points >= least_points.max(1))
        .collect()
}

/// `text` with every space before column `column`.
fn pad(text: &str, column: usize) -> String {
    format!("{text:column$}")
}

impl Game {
    /// Adds the game that ended to the score files, and shows how it ranks;
    /// `quiet` if the player wants no more output. A locked file is waited for.
    /// C: topten.c:topten()
    /// C: topten.c:topten_print()
    /// C: topten.c:free_ttlist()
    /// C: topten.c:observable_depth()
    /// C: files.c:fopen_datafile()
    pub(crate) fn record_score(&mut self, how: Death, killer: Killer, quiet: bool) {
        let code = |code: Option<&str>| cut(code.unwrap_or_default(), ROLE_LENGTH);
        let date = |time| yyyymmdd(&LocalTime::from_epoch(time));
        let gender = &GENDERS[usize::from(self.flags.female)];
        let alignment = &ALIGNS[(1 - self.hero.alignment.kind) as usize];
        let here = self.hero.level;
        let mut score = Score {
            version: VERSION,
            points: self.hero.score_experience,
            death_dungeon: here.dungeon.into(),
            death_depth: self.topology.depth(here),
            deepest: self.topology.deepest_level_reached(true),
            hit_points: self.hero.hit_points,
            max_hit_points: self.hero.max_hit_points,
            deaths: self.hero.deaths,
            death_date: date(self.clock.now),
            birth_date: date(self.clock.birthday),
            user: user_id() as i32,
            role: code(self.hero_extras.role.file_code),
            race: code(self.hero_extras.race.file_code),
            gender: code(gender.file_code),
            alignment: code(alignment.file_code),
            name: cut(&self.hero_extras.player_name, NAME_LENGTH),
            death: self.context.story_of_death(how, killer, true, DEATH_LENGTH),
        };
        if let Some(lock) = self.lock_file("logfile", 10) {
            let _ = self
                .program
                .playground
                .append("logfile", score.to_line().as_bytes(), false);
            drop(lock);
        }
        if let Some(lock) = self.lock_file("xlogfile", 10) {
            let line = self.extended_log_line(&score, how, killer);
            let _ = self
                .program
                .playground
                .append("xlogfile", line.as_bytes(), false);
            drop(lock);
        }
        if self.options.wizard_mode || self.flags.explore {
            let mode = if self.options.wizard_mode {
                "wizard"
            } else {
                "discover"
            };
            self.window.raw_print("");
            self.window.raw_print(&format!(
                "Since you were in {mode} mode, the score list will not be checked."
            ));
            return;
        }
        let Some(lock) = self.lock_file("record", 60) else {
            return;
        };
        let Ok(contents) = self.program.playground.read("record") else {
            self.window.raw_print("Cannot open record file!");
            return;
        };
        self.window.raw_print("");
        let least_points = i64::from(self.options.system.least_points);
        if score.points < least_points {
            score.points = 0;
        }
        let ranking = self.rank_score(&score, read_scores(&contents, least_points));
        if ranking.changed {
            let lines: String = ranking.scores.iter().map(Score::to_line).collect();
            if self
                .program
                .playground
                .write("record", lines.as_bytes())
                .is_err()
            {
                self.window.raw_print("Cannot write record file");
                return;
            }
            if !quiet && let Some(rank) = ranking.reached {
                let place = if rank <= 10 {
                    "You made the top ten list!".to_owned()
                } else {
                    format!(
                        "You reached the {rank}{} place on the top {} list.",
                        nethack_data::support::util::ordinal_suffix(rank as i32),
                        self.options.system.most_entries
                    )
                };
                self.window.raw_print(&place);
                self.window.raw_print("");
            }
        }
        drop(lock);
        self.show_scores(&score, &ranking, quiet);
    }

    /// Puts `score` in its place among `old` ones, where each player keeps only
    /// the best few for a role.
    /// C: topten.c:topten()
    fn rank_score(&mut self, score: &Score, old: Vec<Score>) -> Ranking {
        let most_entries = self.options.system.most_entries as usize;
        let mut left = self.options.system.entries_per_player;
        let mut ranking = Ranking {
            scores: Vec::new(),
            reached: None,
            beaten_by: None,
            changed: false,
        };
        let mut old = old.into_iter();
        let mut known = false;
        loop {
            let next = old.next();
            let points = next.as_ref().map_or(0, |s| s.points);
            if !known && points < score.points {
                known = true;
                ranking.scores.push(score.clone());
                ranking.reached = Some(ranking.scores.len());
                left -= 1;
                ranking.changed = true;
            }
            let Some(next) = next else { break };
            if self.options.is_same_player(&next, score) && next.role == score.role {
                left -= 1;
                if left <= 0 && !known {
                    known = true;
                    ranking.beaten_by = Some(ranking.scores.len() + 1);
                    self.window.raw_print(&format!(
                        "You didn't beat your previous score of {} points.",
                        next.points
                    ));
                    self.window.raw_print("");
                }
                if left < 0 {
                    ranking.changed = true;
                    continue;
                }
            }
            // The list is full once it has an entry after the last rank.
            if ranking.scores.len() >= most_entries {
                break;
            }
            ranking.scores.push(next);
        }
        ranking.scores.truncate(most_entries);
        ranking.scores.retain(|s| s.points > 0);
        ranking
    }

    /// Shows the part of the list that the player wants to see.
    /// C: topten.c:topten()
    /// C: topten.c:outheader()
    fn show_scores(&mut self, score: &Score, ranking: &Ranking, quiet: bool) {
        let (top, around) = (self.flags.end_top, self.flags.end_around);
        let own = self.flags.end_own;
        if quiet || (top == 0 && around == 0 && !own) {
            return;
        }
        let count = ranking.scores.len() as i32;
        let reached = ranking.reached.or(ranking.beaten_by);
        let reached = reached.map_or(count + 1, |rank| rank as i32);
        self.show_score_header();
        for (index, entry) in ranking.scores.iter().enumerate() {
            let rank = index as i32 + 1;
            let near = (reached - around..=reached + around).contains(&rank);
            if rank <= top || near || (own && self.options.is_same_player(entry, score)) {
                if rank == reached - around && reached > top + around + 1 && !own {
                    self.window.raw_print("");
                }
                self.show_score(rank, entry, rank == reached);
                if rank == reached && ranking.beaten_by.is_some() {
                    self.show_score(0, score, true);
                }
            }
        }
        if reached > count {
            self.show_score(0, score, true);
        }
    }

    /// C: topten.c:outheader()
    fn show_score_header(&mut self) {
        let header = pad(" No  Points     Name", COLNO - 9) + "Hp [max]";
        self.window.raw_print(&header);
    }

    /// Lists the scores that `arguments` of option `-s` ask for; `program` is the
    /// name that the game was started by.
    /// C: topten.c:prscore()
    pub(crate) fn list_scores(&mut self, program: &str, arguments: &[String]) {
        let Ok(contents) = self.program.playground.read("record") else {
            self.window.raw_print("Cannot open record file!");
            return;
        };
        let mut arguments = arguments;
        // Without "-v", only entries of this version.
        let only_current = arguments.first().is_none_or(|first| first != "-v");
        if !only_current {
            arguments = &arguments[1..];
        }
        let mut wanted = arguments.to_vec();
        if wanted.is_empty() && !self.options.system.player_is_user {
            wanted.push(if self.hero_extras.player_name.is_empty() {
                "all".to_owned()
            } else {
                self.hero_extras.player_name.clone()
            });
        }
        self.window.raw_print("");
        let scores = read_scores(&contents, 1);
        let entries: Vec<(i32, Score)> = (1..).zip(scores).collect();
        let is_wanted = |entry: &&(i32, Score)| {
            (!only_current || entry.1.version == VERSION)
                && self.options.score_is_wanted(entry.0, &entry.1, &wanted)
        };
        let shown: Vec<&(i32, Score)> = entries.iter().filter(is_wanted).collect();
        if !shown.is_empty() {
            self.show_score_header();
            for (rank, score) in shown {
                self.show_score(*rank, score, false);
            }
            return;
        }
        let version = if only_current { "current " } else { "" };
        let mut text = format!("Cannot find any {version}entries for ");
        if wanted.is_empty() {
            text.push_str("you");
        } else if wanted.len() > 1 {
            text.push_str("any of ");
        }
        for (index, argument) in wanted.iter().enumerate() {
            let name = argument.strip_prefix("-u").unwrap_or(argument);
            if name.is_empty() {
                continue;
            }
            if text.len() + name.len() + 2 >= crate::interface::message::BUFSZ {
                text.truncate(crate::interface::message::BUFSZ - 5);
                text.push_str("...");
                break;
            }
            text.push_str(name);
            if index + 1 < wanted.len() {
                text.push(if matches!(name, "-p" | "-r") {
                    ' '
                } else {
                    ':'
                });
            }
        }
        if text.len() < crate::interface::message::BUFSZ - 1 {
            text.push('.');
        }
        self.window.raw_print(&text);
        self.window.raw_print(&format!(
            "Usage: {program} -s [-v] <playertypes> [maxrank] [playernames]"
        ));
        self.window
            .raw_print("Player types are: [-p role] [-r race]");
    }

    /// Shows one score, in bold if it is this game's.
    /// C: topten.c:outentry()
    /// C: topten.c:topten_print_bold()
    fn show_score(&mut self, rank: i32, score: &Score, bold: bool) {
        for line in self.hero.score_lines(&self.topology, rank, score) {
            if bold {
                let line = pad(&line, COLNO - 1);
                self.window.raw_print_bold(&line);
            } else {
                self.window.raw_print(&line);
            }
        }
    }

    /// The line for `xlogfile`, which tells the most.
    /// C: topten.c:writexlentry()
    /// C: topten.c:encodexlogflags()
    /// C: topten.c:encodeachieve()
    /// C: allmain.c:timet_to_seconds()
    fn extended_log_line(&self, score: &Score, how: Death, killer: Killer) -> String {
        let [major, minor, patch] = score.version;
        let hero = &self.hero;
        let mut fields = vec![
            ("version", format!("{major}.{minor}.{patch}")),
            ("points", score.points.to_string()),
            ("deathdnum", score.death_dungeon.to_string()),
            ("deathlev", score.death_depth.to_string()),
            ("maxlvl", score.deepest.to_string()),
            ("hp", score.hit_points.to_string()),
            ("maxhp", score.max_hit_points.to_string()),
            ("deaths", score.deaths.to_string()),
            ("deathdate", score.death_date.to_string()),
            ("birthdate", score.birth_date.to_string()),
            ("uid", score.user.to_string()),
            ("role", score.role.clone()),
            ("race", score.race.clone()),
            ("gender", score.gender.clone()),
            ("align", score.alignment.clone()),
            ("name", self.hero_extras.player_name.clone()),
            (
                "death",
                self.context
                    .story_of_death(how, killer, false, DEATH_LENGTH),
            ),
        ];
        if self.context.multi_turn < 0 {
            let reason = self.context.loop_state.multi_reason.as_deref();
            fields.push(("while", reason.unwrap_or("helpless").to_owned()));
        }
        let mut achieved = 0u32;
        for &achievement in hero.achievements.iter().take_while(|&&a| a != 0) {
            // Those of 32 and above, and ranks of a woman, have no bit.
            if (1..32).contains(&achievement) {
                achieved |= 1 << (achievement - 1);
            }
        }
        let flags = u8::from(self.options.wizard_mode)
            | u8::from(self.flags.explore) << 1
            | u8::from(hero.roleplay.bones_count == 0) << 2
            | u8::from(hero.roleplay.reroll) << 3;
        let (conducts, conduct_names) = self.kept_conducts();
        let first_gender = &GENDERS[self.flags.initial_gender as usize];
        let first_alignment = &ALIGNS[(1 - hero.base_alignments[1]) as usize];
        fields.extend([
            ("conduct", format!("{conducts:#x}")),
            ("turns", self.clock.moves.to_string()),
            ("achieve", format!("{achieved:#x}")),
            ("achieveX", self.hero.achievement_names(&self.hero_extras)),
            ("conductX", conduct_names),
            ("realtime", self.clock.play_time.total.to_string()),
            ("starttime", self.clock.birthday.to_string()),
            ("endtime", self.clock.now.to_string()),
            (
                "gender0",
                first_gender.file_code.unwrap_or_default().to_owned(),
            ),
            (
                "align0",
                first_alignment.file_code.unwrap_or_default().to_owned(),
            ),
            ("flags", format!("{flags:#x}")),
            (
                "gold",
                (self.hero_extras.money_count(&self.objects)
                    + self.hero_extras.hidden_gold(&self.objects, true))
                .to_string(),
            ),
            ("wish_cnt", hero.conduct.wishes.to_string()),
            ("arti_wish_cnt", hero.conduct.artifact_wishes.to_string()),
            ("bones", hero.roleplay.bones_count.to_string()),
            ("rerolls", hero.roleplay.reroll_count.to_string()),
        ]);
        let fields: Vec<String> = fields
            .into_iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        fields.join("\t") + "\n"
    }

    /// The conducts that the hero kept, as bits and as names.
    /// C: topten.c:encodeconduct()
    /// C: topten.c:encode_extended_conducts()
    /// C: topten.c:add_achieveX()
    fn kept_conducts(&self) -> (u32, String) {
        use crate::action::stairs::ACHIEVEMENT_SOKOBAN;
        let c = &self.hero.conduct;
        let options = &self.hero.roleplay;
        let sokoban = self.hero.achievements.contains(&ACHIEVEMENT_SOKOBAN);
        // Those that have a bit, then the others.
        let conducts = [
            ("foodless", Some(0), c.food == 0),
            ("vegan", Some(1), c.unvegan == 0),
            ("vegetarian", Some(2), c.unvegetarian == 0),
            ("atheist", Some(3), c.gnostic == 0),
            ("weaponless", Some(4), c.weapon_hits == 0),
            ("pacifist", Some(5), c.kills == 0),
            ("illiterate", Some(6), c.literate == 0),
            ("polyless", Some(7), c.polymorphed_objects == 0),
            ("polyselfless", Some(8), c.polymorphed_self == 0),
            ("wishless", Some(9), c.wishes == 0),
            ("artiwishless", Some(10), c.artifact_wishes == 0),
            (
                "genocideless",
                Some(11),
                self.catalog.count_wiped_out(G_GENOD) == 0,
            ),
            ("sokoban", Some(12), sokoban && c.sokoban_cheats == 0),
            ("blind", None, options.blind),
            ("deaf", None, options.deaf),
            ("nudist", None, options.nudist),
            ("pauper", None, options.pauper),
            ("bonesless", None, !self.flags.bones),
            ("petless", Some(13), c.pets == 0),
            ("unrerolled", None, !options.reroll),
        ];
        let kept = conducts.into_iter().filter(|&(_, _, kept)| kept);
        let bits = kept
            .clone()
            .filter_map(|(_, bit, _)| bit)
            .fold(0, |bits, bit| bits | 1 << bit);
        let names: Vec<&str> = kept.map(|(name, _, _)| name).collect();
        (bits, names.join(","))
    }

    /// A random one of the best scores, or none if there are no scores.
    /// C: topten.c:get_rnd_toptenentry()
    fn random_score(&mut self) -> Option<Score> {
        let Ok(contents) = self.program.playground.read("record") else {
            self.impossible("Cannot open record file!");
            return None;
        };
        let rank = self.rng.roll(self.options.system.ranks_for_names) as usize;
        // Here, C does not care how few points an entry has.
        let mut scores = read_scores(&contents, 1);
        if scores.is_empty() {
            return None;
        }
        // The first, if there are not as many.
        let index = if rank <= scores.len() { rank - 1 } else { 0 };
        Some(scores.swap_remove(index))
    }

    /// The monster type of a role in the list.
    /// C: topten.c:classmon()
    fn species_of_role(&mut self, role: &str) -> Species {
        let known = ROLES[..crate::hero::role::NUM_ROLES]
            .iter()
            .find(|r| r.file_code.is_some_and(|code| code == role));
        match known {
            Some(role) if role.species != NON_PM => role.species,
            Some(_) => PM_HUMAN,
            None if role == "E" => PM_RANGER, // An elf of version 3.2.
            None => {
                self.impossible(&format!("What weird role is this? ({role})"));
                PM_HUMAN_MUMMY
            }
        }
    }

    /// Makes corpse or statue `object` that of a hero on the list; false if
    /// there is none.
    /// C: topten.c:tt_oname()
    pub(crate) fn name_after_score(&mut self, object: ObjectId) -> bool {
        let Some(score) = self.random_score() else {
            return false;
        };
        let species = self.species_of_role(&score.role);
        self.set_corpse_species(object, species.0.into());
        let special = match score.gender.chars().next() {
            Some('F') => Some(CORPSTAT_FEMALE),
            Some('M') => Some(CORPSTAT_MALE),
            _ => None,
        };
        if let Some(special) = special {
            self.objects.get_mut(object).special = special;
        }
        self.name_object(object, &score.name, 0);
        true
    }

    /// The role that doppelganger `monster` takes the form of: of a hero on the
    /// list, or any.
    /// C: topten.c:tt_doppel()
    pub(crate) fn doppelganger_form(&mut self, monster: MonsterId) -> Species {
        let score = if self.rng.below(13) != 0 {
            self.random_score()
        } else {
            None
        };
        let Some(score) = score else {
            return Species(self.rng.range(
                i32::from(PM_WIZARD.0 - PM_ARCHEOLOGIST.0) + 1,
                i32::from(PM_ARCHEOLOGIST.0),
            ) as i16);
        };
        match score.gender.chars().next() {
            Some('F') => self.monsters.get_mut(monster).female = true,
            Some('M') => self.monsters.get_mut(monster).female = false,
            _ => {}
        }
        let species = self.species_of_role(&score.role);
        // Only take on a name if the player can see the doppelganger.
        if self.can_see_monster(monster) {
            self.monsters.name_monster(monster, &score.name);
        }
        species
    }

    /// Locks file `name` against other games, waiting for up to `tries`
    /// seconds; says so if that fails.
    /// C: files.c:lock_file()
    /// C: files.c:unlock_file()
    pub(crate) fn lock_file(&mut self, name: &str, tries: u32) -> Option<FileLock> {
        let directory = match &self.program.playground {
            Playground::Memory(files) => {
                if files.contains_key(name) {
                    return Some(FileLock { _file: None });
                }
                None
            }
            Playground::Directory { .. } => self.program.playground.path(name),
        };
        let shown = self.program.playground.qualified_name(name);
        let file = directory.and_then(|path| {
            let mut options = std::fs::OpenOptions::new();
            options.read(true).write(true).open(path).ok()
        });
        let Some(file) = file else {
            self.window.raw_print(&format!(
                "Cannot open file {shown}.  Is NetHack installed correctly?"
            ));
            return None;
        };
        for left in (0..tries).rev() {
            if try_lock(&file) {
                return Some(FileLock { _file: Some(file) });
            }
            self.window.raw_print(&format!(
                "Waiting for release of fcntl lock on {shown}.  ({left} retries left.)"
            ));
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        if try_lock(&file) {
            return Some(FileLock { _file: Some(file) });
        }
        self.window.raw_print("I give up.  Sorry.");
        self.window.raw_print(&format!(
            "Some other process has an unnatural grip on {shown}."
        ));
        None
    }

    /// Adds event `text` to the live log, if the system's administrator wants
    /// to know of events of type `kind`.
    /// C: files.c:livelog_add()
    pub(crate) fn write_live_log(&mut self, kind: ChronicleEvents, text: &str) {
        let kind = kind.bits() & self.options.live_log_kinds;
        if kind == 0 {
            return;
        }
        let Some(_lock) = self.lock_file("livelog", 10) else {
            return;
        };
        let alignment = &ALIGNS[(1 - self.hero.alignment.kind) as usize];
        let gender = &GENDERS[usize::from(self.flags.female)];
        let line = format!(
            "lltype={kind}\tname={}\trole={}\trace={}\tgender={}\talign={}\tturns={}\t\
             starttime={}\tcurtime={}\tmessage={text}\n",
            self.hero_extras.player_name,
            self.hero_extras.role.file_code.unwrap_or_default(),
            self.hero_extras.race.file_code.unwrap_or_default(),
            gender.file_code.unwrap_or_default(),
            alignment.file_code.unwrap_or_default(),
            self.clock.moves,
            self.clock.birthday,
            self.clock.now,
        );
        if self
            .program
            .playground
            .append("livelog", line.as_bytes(), false)
            .is_err()
        {
            self.print_message("Cannot open live log file!");
        }
    }
}

impl Hero {
    /// C: topten.c:encode_extended_achievements()
    fn achievement_names(&self, hero_extras: &HeroExtras) -> String {
        const FIRST_RANK: u8 = 23;
        let achieved = self.achievements.iter().take_while(|&&a| a != 0);
        let names: Vec<String> = achieved
            .filter_map(|&achievement| {
                let name = match achievement.unsigned_abs() {
                    1 => "obtained_the_bell_of_opening",
                    2 => "entered_gehennom",
                    3 => "obtained_the_candelabrum_of_invocation",
                    4 => "obtained_the_book_of_the_dead",
                    5 => "performed_the_invocation_ritual",
                    6 => "obtained_the_amulet_of_yendor",
                    7 => "entered_elemental_planes",
                    8 => "entered_astral_plane",
                    9 => "ascended",
                    10 => "obtained_the_luckstone_from_the_mines",
                    11 => "obtained_the_sokoban_prize",
                    12 => "defeated_medusa",
                    15 => "entered_the_gnomish_mines",
                    16 => "entered_mine_town",
                    17 => "entered_a_shop",
                    18 => "entered_a_temple",
                    19 => "consulted_the_oracle",
                    20 => "read_a_discworld_novel",
                    21 => "entered_sokoban",
                    22 => "entered_bigroom",
                    31 => "learned_castle_drawbridge_tune",
                    rank @ FIRST_RANK..31 => {
                        let rank = i32::from(rank - FIRST_RANK) + 1;
                        let level = crate::interface::status_line::rank_to_level(rank);
                        let title = hero_extras.rank_of(level, achievement < 0);
                        let title = title.to_lowercase().replace(' ', "_");
                        return Some(format!("attained_the_rank_of_{title}"));
                    }
                    _ => return None, // Blind and nudist are conducts too.
                };
                Some(name.to_owned())
            })
            .collect();
        names.join(",")
    }

    /// The lines that tell of `score`, with the hit points at the end of the
    /// last.
    /// C: topten.c:outentry()
    fn score_lines(&self, topology: &DungeonTopology, rank: i32, score: &Score) -> Vec<String> {
        let points = if score.points != 0 {
            score.points
        } else {
            self.score_experience
        };
        let rank = if rank != 0 {
            format!("{rank:3}")
        } else {
            "   ".to_owned()
        };
        let mut text = format!("{rank} {points:10}  {}-{}", score.name, score.role);
        for (code, always) in [
            (&score.race, false),
            (&score.gender, true),
            (&score.alignment, false),
        ] {
            if always || !code.starts_with('?') {
                text.push_str(&format!("-{code}"));
            }
        }
        text.push(' ');
        let astral = topology.named_levels.get("astral");
        let in_endgame = astral.is_some_and(|l| i32::from(l.dungeon) == score.death_dungeon);
        let female = score.gender.starts_with('F');
        let death = score.death.as_str();
        let mut tells_more = true;
        if let Some(rest) = death.strip_prefix("escaped") {
            let with = rest.strip_prefix(" (").unwrap_or_default();
            text.push_str(&format!(
                "escaped the dungeon {with}[max level {}]",
                score.deepest
            ));
            // Fix up the closing parenthesis.
            if let Some(at) = text.find(')') {
                if in_endgame {
                    text.truncate(at);
                } else {
                    text.replace_range(at..=at, " ");
                }
            }
            tells_more = false;
        } else if death.starts_with("ascended") {
            let dess = if female { "dess" } else { "" };
            text.push_str(&format!("ascended to demigod{dess}-hood"));
            tells_more = false;
        } else {
            if death.starts_with("quit") {
                text.push_str("quit");
                tells_more = false;
            } else if death.starts_with("died of st") {
                text.push_str("starved to death");
                tells_more = false;
            } else if death.starts_with("choked") {
                let whose = if female { "her" } else { "his" };
                text.push_str(&format!("choked on {whose} food"));
            } else if death.starts_with("poisoned") {
                text.push_str("was poisoned");
            } else if death.starts_with("crushed") {
                text.push_str("was crushed to death");
            } else if death.starts_with("petrified by ") {
                text.push_str("turned to stone");
            } else {
                text.push_str("died");
            }
            if in_endgame {
                text.push_str(match score.death_depth {
                    -5 => " on the Astral Plane",
                    -4 => " on the Plane of Water",
                    -3 => " on the Plane of Fire",
                    -2 => " on the Plane of Air",
                    -1 => " on the Plane of Earth",
                    _ => " on the Plane of Void",
                });
            } else {
                let dungeon = usize::try_from(score.death_dungeon).ok();
                let dungeon = dungeon.and_then(|d| topology.dungeons.get(d));
                let name = dungeon.map_or("", |d| d.definition.name.as_str());
                text.push_str(&format!(" in {name}"));
                let fort = topology.named_levels.get("knox");
                if fort.is_none_or(|l| i32::from(l.dungeon) != score.death_dungeon) {
                    text.push_str(&format!(" on level {}", score.death_depth));
                }
                if score.death_depth != score.deepest {
                    text.push_str(&format!(" [max {}]", score.deepest));
                }
            }
            // "quit while already on Charon's boat"
            if death.starts_with("quit ") {
                text.push_str(&death[4..]);
            }
        }
        text.push('.');
        if tells_more {
            let mut letters = death.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            let first = first.map(String::from).unwrap_or_default();
            let more = format!("  {first}{}.", letters.as_str());
            // "Killed by Mr. Asidonhopo; the shopkeeper" had a comma, which
            // `record` can't have.
            text.push_str(&more.replacen("; the ", ", the ", 1));
        }

        let hit_points = if score.hit_points <= 0 {
            "-".to_owned()
        } else {
            score.hit_points.to_string()
        };
        // Where the column of hit points begins.
        let column = COLNO - "  Hp [max]".len();
        let mut lines = Vec::new();
        let mut line: Vec<char> = text.chars().collect();
        while line.len() >= column {
            let mut end = (0..column)
                .rev()
                .find(|&i| line[i] == ' ')
                .filter(|&i| i > 15)
                .unwrap_or(column - 1);
            // Rather than in the middle of " [max 5]", break before it.
            if end > 5 && line[end - 5..].starts_with(&[' ', '[', 'm', 'a', 'x']) {
                end -= 5;
            }
            let skip = usize::from(line[end] == ' ');
            let rest: String = line[end + skip..].iter().collect();
            lines.push(line[..end].iter().collect());
            line = format!("{:15} {rest}", "").chars().collect();
        }
        let mut last: String = line.iter().collect();
        let column = COLNO - 7 - hit_points.len();
        if line.len() <= column {
            let space = match score.max_hit_points {
                ..10 => "  ",
                10..100 => " ",
                _ => "",
            };
            last = pad(&last, column) + &format!("{hit_points} {space}[{}]", score.max_hit_points);
        }
        lines.push(last);
        lines
    }
}

impl Options {
    /// Whether two scores are of one player, told by user id or else by name.
    fn is_same_player(&self, one: &Score, other: &Score) -> bool {
        if self.system.player_is_user {
            one.user == other.user
        } else {
            one.name == other.name
        }
    }

    /// Whether one of the `wanted` names, roles, races or highest ranks fits a
    /// score; without any, whether it is the user's.
    /// C: topten.c:score_wanted()
    fn score_is_wanted(&self, rank: i32, score: &Score, wanted: &[String]) -> bool {
        if wanted.is_empty() {
            return self.system.player_is_user && score.user == user_id() as i32;
        }
        let is_name = |name: &str| name == "all" || cut(name, NAME_LENGTH) == score.name;
        let mut wanted = wanted.iter().map(String::as_str).peekable();
        while let Some(argument) = wanted.next() {
            let argument = match argument.strip_prefix("-u") {
                Some(name) if !name.is_empty() => name,
                _ => argument,
            };
            let fits = if matches!(argument, "-p" | "-r" | "-u") && wanted.peek().is_some() {
                let value = wanted.next().unwrap_or_default();
                match argument {
                    "-p" => role_from_name(value) == role_from_name(&score.role),
                    "-r" => race_from_name(value) == race_from_name(&score.race),
                    _ => is_name(value),
                }
            } else {
                let leading_digits = argument.chars().take_while(char::is_ascii_digit);
                let highest = leading_digits.collect::<String>().parse::<i32>();
                let letter = argument.strip_prefix('-').filter(|rest| rest.len() == 1);
                is_name(argument)
                    || letter.is_some_and(|letter| score.role.starts_with(letter))
                    || highest.is_ok_and(|highest| rank <= highest)
            };
            if fits {
                return true;
            }
        }
        false
    }
}

/// How a score ranks among the others.
struct Ranking {
    /// The new list.
    scores: Vec<Score>,
    /// The rank of the new score, from 1, if it is in the list.
    reached: Option<usize>,
    /// Else the rank of the player's score that it did not beat.
    beaten_by: Option<usize>,
    /// The list must be written.
    changed: bool,
}

/// A file that other games must leave alone, until this is dropped.
pub(crate) struct FileLock {
    _file: Option<std::fs::File>,
}

/// Locks `file` in the way that C does, unless another process has it. POSIX
/// defines `lockf()` by the `fcntl()` locks that C uses.
fn try_lock(file: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    const F_TLOCK: std::ffi::c_int = 2;
    unsafe extern "C" {
        fn lockf(file: std::ffi::c_int, how: std::ffi::c_int, length: i64) -> std::ffi::c_int;
    }
    // SAFETY: the descriptor is open for as long as `file` is borrowed.
    unsafe { lockf(file.as_raw_fd(), F_TLOCK, 0) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "5.0.0 1234 0 3 4 -1 27 1 20240301 20240229 501 Val Hum Fem Neu \
                        Oracle,killed by a jackal, while sleeping\n";

    #[test]
    fn a_score_line_reads_back_as_written() {
        // C splits at the first comma, so the rest may hold others.
        let score = Score::from_line(LINE.trim_end()).expect("a valid line");
        assert_eq!(score.points, 1234);
        assert_eq!(score.name, "Oracle");
        assert_eq!(score.death, "killed by a jackal, while sleeping");
        assert_eq!(score.to_line(), LINE);
    }

    #[test]
    fn a_line_that_makes_no_sense_ends_the_list() {
        let text = format!("{LINE}nonsense\n{LINE}");
        assert_eq!(read_scores(text.as_bytes(), 1).len(), 1);
        assert!(read_scores(b"", 1).is_empty());
    }

    #[test]
    fn old_entries_get_the_new_codes() {
        let line = "3.2.3 50 0 1 1 0 12 1 990101 981231 7 VF Someone,died";
        let score = Score::from_line(line).expect("a valid line");
        assert_eq!((score.role.as_str(), score.gender.as_str()), ("Val", "Fem"));
        assert_eq!(score.death_date, 19_990_101);
    }

    const NUMBERS: &str = "3.6.0 100 0 5 6 0 20 1 20200101 20191231 1000";

    /// C's readentry() in topten.c: thirteen numbers, then the four codes
    /// cut to ROLESZ, the name up to the first comma cut to NAMSZ and the
    /// death to DTHSZ.
    #[test]
    fn a_score_line_is_cut_to_the_field_sizes() {
        let line = format!(
            "{NUMBERS} Valk Huma Fema Neut John Smith Jr.,{}",
            "d".repeat(120)
        );
        let score = Score::from_line(&line).expect("a valid line");
        assert_eq!(
            (
                score.version,
                score.points,
                score.death_depth,
                score.deepest
            ),
            ([3, 6, 0], 100, 5, 6)
        );
        assert_eq!(
            (score.max_hit_points, score.deaths, score.user),
            (20, 1, 1000)
        );
        assert_eq!(
            (score.death_date, score.birth_date),
            (20_200_101, 20_191_231)
        );
        assert_eq!(
            [&score.role, &score.race, &score.gender, &score.alignment],
            ["Val", "Hum", "Fem", "Neu"]
        );
        assert_eq!(score.name, "John Smith");
        assert_eq!(score.death, "d".repeat(100));
    }

    /// C's readentry() in topten.c: a line that does not scan sets the
    /// points to 0, which ends the list.
    #[test]
    fn a_score_line_that_does_not_scan_is_refused() {
        for line in [
            format!("{NUMBERS} Val Hum Fem Neu Someone died"),
            format!("{NUMBERS} Val Hum Fem Neu ,died"),
            format!("{NUMBERS} Val Hum Fem Neu Someone,"),
            format!("{NUMBERS} Val Hum Fem"),
            "3.6.0 100 0 5 6 0 20 1 20200101 20191231".to_owned(),
            "3.6 100 0 5 6 0 20 1 20200101 20191231 1000 Val Hum Fem Neu A,b".to_owned(),
            "3.6.0 many 0 5 6 0 20 1 20200101 20191231 1000 Val Hum Fem Neu A,b".to_owned(),
            String::new(),
        ] {
            assert_eq!(Score::from_line(&line), None, "{line:?}");
        }
    }

    /// C's readentry() in topten.c: dates of two-digit years are mended only
    /// in entries with points.
    #[test]
    fn only_scored_entries_get_four_digit_years() {
        let line = "3.4.3 0 0 1 1 0 12 1 990101 981231 7 Val Hum Fem Neu A,b";
        let score = Score::from_line(line).expect("a valid line");
        assert_eq!((score.death_date, score.birth_date), (990_101, 981_231));
    }

    /// C's readentry() in topten.c, for entries before 3.3: the role letter
    /// is matched by str2role() and replaced by the role's code when it
    /// names one; the race and alignment are unknown.
    #[test]
    fn old_role_letters_become_role_codes() {
        for (codes, role, gender) in [
            ("RM", "Rog", "Mal"),
            ("PF", "Pri", "Fem"),
            ("CM", "Cav", "Mal"),
            ("SX", "Sam", "Fem"),
            ("ZM", "Z", "Mal"),
            ("*F", "*", "Fem"),
        ] {
            let line = format!("3.2.3 50 0 1 1 0 12 1 19990101 19981231 7 {codes} Someone,died");
            let score = Score::from_line(&line).expect("a valid line");
            assert_eq!(
                [&score.role, &score.gender, &score.race, &score.alignment],
                [role, gender, "?", "?"],
                "{codes}"
            );
        }
    }

    /// C's writeentry() in topten.c: an entry before 3.3 has the first
    /// letters of role and gender; a name of only spaces is written "_".
    #[test]
    fn score_lines_are_written_as_c_writes_them() {
        let score = Score {
            version: [3, 2, 3],
            points: 50,
            role: "Rog".to_owned(),
            gender: "Mal".to_owned(),
            name: " \t ".to_owned(),
            death: "died".to_owned(),
            ..Score::default()
        };
        assert_eq!(score.to_line(), "3.2.3 50 0 0 0 0 0 0 0 0 0 RM _,died\n");
        let score = Score {
            version: [3, 6, 0],
            role: "Val".to_owned(),
            race: "Hum".to_owned(),
            gender: "Fem".to_owned(),
            alignment: "Neu".to_owned(),
            name: String::new(),
            death: "quit".to_owned(),
            ..Score::default()
        };
        assert_eq!(
            score.to_line(),
            "3.6.0 0 0 0 0 0 0 0 0 0 0 Val Hum Fem Neu _,quit\n"
        );
    }

    /// C's score_wanted() in topten.c: any one argument that fits picks the
    /// entry: a name (the first NAMSZ characters, case counting) or "all",
    /// "-u name", "-p role", "-r race", "-" and the role's first letter, or
    /// a number at least the rank.
    #[test]
    fn listed_scores_are_picked_by_any_argument() {
        let mut options = Options::default();
        options.system.player_is_user = false;
        let score = Score {
            role: "Cav".to_owned(),
            race: "Hum".to_owned(),
            name: "Igor".to_owned(),
            ..Score::default()
        };
        for (arguments, rank, wanted) in [
            (&["Igor"][..], 1, true),
            (&["igor"], 1, false),
            (&["all"], 1, true),
            (&["-u", "Igor"], 1, true),
            (&["-uIgor"], 1, true),
            (&["-u", "all"], 1, true),
            (&["-u", "Bob"], 1, false),
            (&["-u", "Bob", "Igor"], 1, true),
            (&["-p", "Caveman"], 1, true),
            (&["-p", "cav"], 1, true),
            (&["-p", "Wizard"], 1, false),
            (&["-p"], 1, false),
            (&["-r", "human"], 1, true),
            (&["-r", "elf"], 1, false),
            (&["-C"], 1, true),
            (&["-c"], 1, false),
            (&["5"], 3, true),
            (&["5"], 6, false),
            (&["10x"], 10, true),
            (&["Bob", "Igor"], 1, true),
            (&[], 1, false),
        ] {
            let arguments: Vec<String> = arguments.iter().map(|&a| a.to_owned()).collect();
            assert_eq!(
                options.score_is_wanted(rank, &score, &arguments),
                wanted,
                "{arguments:?} at rank {rank}"
            );
        }
        let long_name = Score {
            name: "Abcdefghij".to_owned(),
            ..Score::default()
        };
        let argument = ["Abcdefghijk".to_owned()];
        assert!(options.score_is_wanted(1, &long_name, &argument));
    }
}

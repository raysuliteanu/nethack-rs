// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from role.c, wintty.c and restore.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985-1999.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) David Cohrs, 1991
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2009.
// NetHack may be freely redistributed.  See license for details.

//! Who plays: the hero's name, the saved games to choose from, and the menus for
//! role, race, gender and alignment.
//! C: role.c
//! C: wintty.c
//! C: restore.c

use crate::flags::Flags;
use crate::game::{Game, HeroExtras};
use crate::hero::role::*;
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::{MenuChoice, PICK_ANY, PICK_ONE};
use nethack_data::tables::{ALIGNS, GENDERS, RACES, ROLES};

const ASPECTS: [usize; 4] = [ASPECT_ROLE, ASPECT_RACE, ASPECT_GENDER, ASPECT_ALIGNMENT];
/// The gender of heroes whose role has its own name.
const FEMALE: i32 = 1;

/// What the player picked in a menu about the hero.
/// C macro: winprocs.h:RS_menu_arg()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Choice {
    /// One of the roles, races, genders or alignments.
    Value(i32),
    Random,
    /// Pick this one first.
    Aspect(usize),
    /// Change which ones are acceptable.
    Filter,
    Quit,
}

/// A line of a menu about the hero.
struct Line {
    /// What it picks; nothing for a line that only says something.
    choice: Option<Choice>,
    key: u8,
    group: u8,
    text: String,
    selected: bool,
}

impl Line {
    fn new(key: u8, choice: Choice, text: &str) -> Self {
        Self {
            choice: Some(choice),
            key,
            group: 0,
            text: text.to_owned(),
            selected: false,
        }
    }

    fn text(text: &str) -> Self {
        Self {
            choice: None,
            ..Self::new(0, Choice::Quit, text)
        }
    }
}

/// How many of `aspect` there are.
fn count_of(aspect: usize) -> i32 {
    match aspect {
        ASPECT_ROLE => NUM_ROLES as i32,
        ASPECT_RACE => RACES.len() as i32 - 1,
        ASPECT_GENDER => ROLE_GENDERS,
        _ => ROLE_ALIGNS,
    }
}

/// What a role is called. Without a gender, both names of the few that have two.
fn role_name(role: i32, gender: i32) -> String {
    let name = &ROLES[role as usize].name;
    let male = name.male.unwrap_or_default();
    match name.female {
        Some(female) if gender == FEMALE => female.to_owned(),
        Some(female) if gender < 0 => format!("{male}/{female}"),
        _ => male.to_owned(),
    }
}

/// The adjective, or for races the noun, for choice `at` of `aspect`.
fn aspect_name(aspect: usize, at: i32) -> &'static str {
    let at = at as usize;
    match aspect {
        ASPECT_ROLE => ROLES[at].name.male,
        ASPECT_RACE => RACES[at].noun,
        ASPECT_GENDER => GENDERS[at].adjective,
        _ => ALIGNS[at].adjective,
    }
    .unwrap_or_default()
}

/// The only one of `aspect` that `allow` leaves, if there is just one.
fn only_choice(aspect: usize, allow: i16) -> Option<i32> {
    let mask = match aspect {
        ASPECT_RACE => ROLE_RACEMASK,
        ASPECT_GENDER => ROLE_GENDMASK,
        _ => ROLE_ALIGNMASK,
    };
    let own = |at: i32| match aspect {
        ASPECT_RACE => RACES[at as usize].self_mask,
        ASPECT_GENDER => GENDERS[at as usize].allow,
        _ => ALIGNS[at as usize].allow,
    };
    (0..count_of(aspect)).find(|&at| allow & mask == own(at) & mask)
}

impl Game {
    /// Shows `lines` with `prompt`: the choices picked, or `None` if the player
    /// gives up.
    fn pick_lines(&mut self, lines: &[Line], prompt: &str, how: i32) -> Option<Vec<Choice>> {
        let choices: Vec<MenuChoice<'_>> = lines
            .iter()
            .map(|line| MenuChoice {
                group: line.group,
                selected: line.selected,
                selectable: line.choice.is_some(),
                ..MenuChoice::new(line.key, &line.text)
            })
            .collect();
        let picks = self.choose_from_menu(&choices, prompt, how)?;
        Some(picks.iter().filter_map(|&at| lines[at].choice).collect())
    }

    /// How many lines the menu of roles has more than the screen, if just a few.
    /// C: role.c:maybe_skip_seps()
    fn excess_role_lines(&self) -> i32 {
        let rows = self.window.rows();
        let roles = self
            .hero_extras
            .aspect_lines(&self.flags, ASPECT_ROLE, false)
            .len() as i32;
        // The title and what is known of the hero, with blank lines; "Random" and
        // a blank line; five other choices; the end.
        let lines = 4 + roles + 2 + 5 + 1;
        if rows > 0 { (lines - rows).max(0) } else { 0 }
    }

    /// The first lines of a menu: what is known of the hero.
    /// C: role.c:plsel_startmenu()
    fn hero_summary_lines(&mut self, aspect: Option<usize>) -> Vec<Line> {
        // What was just chosen may force the rest.
        self.flags
            .rigid_role_checks(&self.hero_extras, &mut self.rng);
        let choices = self.flags.hero_choices();
        let [role, race, gender, alignment] = choices;
        let role_text = match role {
            ..0 => "<role>".to_owned(),
            _ if gender < 0 => aspect_name(ASPECT_ROLE, role).to_owned(),
            _ => role_name(role, gender),
        };
        let word = |aspect: usize, unknown: &'static str| match choices[aspect] {
            ..0 => unknown,
            at => aspect_name(aspect, at),
        };
        let gender = word(ASPECT_GENDER, "<gender>");
        let alignment_text = word(ASPECT_ALIGNMENT, "<alignment>");
        let text = if self.hero_extras.player_name.is_empty() || choices.iter().any(|&at| at < 0) {
            let race = word(ASPECT_RACE, "<race>");
            format!("{role_text:.20} {race:.20} {gender:.20} {alignment_text:.20}")
        } else {
            let race = RACES[race as usize].adjective.unwrap_or_default();
            let name = &self.hero_extras.player_name;
            format!("{name:.20} the {alignment_text:.20} {gender:.20} {race:.20} {role_text:.20}")
        };
        let _ = alignment;
        let mut lines = vec![Line::text(&text)];
        if aspect != Some(ASPECT_ROLE) || self.excess_role_lines() != 2 {
            lines.push(Line::text(""));
        }
        lines
    }

    /// Asks for `aspect` of the hero.
    /// C: role.c:genl_player_setup()
    fn ask_hero_aspect(&mut self, aspect: usize) -> Choice {
        const PROMPTS: [&str; 4] = [
            "Pick a role or profession",
            "Pick a race or species",
            "Pick a gender or sex",
            "Pick an alignment or creed",
        ];
        let excess = if aspect == ASPECT_ROLE {
            self.excess_role_lines()
        } else {
            0
        };
        let mut lines = self.hero_summary_lines(Some(aspect));
        lines.extend(self.hero_extras.aspect_lines(&self.flags, aspect, false));
        let random = Line::new(b'*', Choice::Random, "Random");
        lines.push(Line {
            selected: true,
            ..random
        });
        if !(1..=2).contains(&excess) {
            lines.push(Line::text(""));
        }
        let others = ASPECTS.into_iter().filter(|&other| other != aspect);
        lines.extend(others.map(|other| self.hero_extras.other_aspect_line(&self.flags, other)));
        let set = if self.hero_extras.role_filter.is_set() {
            "Reset"
        } else {
            "Set"
        };
        let text = format!("{set} role/race/&c filtering");
        lines.push(Line::new(b'~', Choice::Filter, &text));
        lines.push(Line::new(b'q', Choice::Quit, "Quit"));
        match self.pick_lines(&lines, PROMPTS[aspect], PICK_ONE) {
            None => Choice::Quit,
            // "Random" was picked already, and another choice comes along with it.
            Some(picks) => picks
                .into_iter()
                .find(|&choice| choice != Choice::Random)
                .unwrap_or(Choice::Random),
        }
    }

    /// Asks which roles, races, genders and alignments the player does not want;
    /// true if there are any.
    /// C: role.c:reset_role_filtering()
    fn reset_role_filter(&mut self) -> bool {
        const TITLES: [&str; 4] = [
            "Unacceptable roles",
            "Unacceptable races",
            "Unacceptable genders",
            "Unacceptable alignments",
        ];
        let mut lines = Vec::new();
        let mut names = Vec::new();
        for (aspect, title) in ASPECTS.into_iter().zip(TITLES) {
            if aspect != ASPECT_ROLE {
                lines.push(Line::text(""));
            }
            lines.push(Line::text(title));
            for mut line in self.hero_extras.aspect_lines(&self.flags, aspect, true) {
                if let Some(Choice::Value(at)) = line.choice {
                    line.choice = Some(Choice::Value(names.len() as i32));
                    names.push(aspect_name(aspect, at));
                }
                lines.push(line);
            }
        }
        let unpick = if self.hero_extras.role_filter.is_set() {
            " and/or unpick any that no longer apply"
        } else {
            ""
        };
        let prompt = format!("Pick all that apply{unpick}");
        let Some(picks) = self.pick_lines(&lines, &prompt, PICK_ANY) else {
            return false;
        };
        self.hero_extras.role_filter.clear(usize::MAX);
        for pick in &picks {
            if let Choice::Value(at) = *pick {
                self.hero_extras.role_filter.exclude(names[at as usize]);
            }
        }
        for aspect in ASPECTS {
            self.flags.set_hero_choice(aspect, ROLE_NONE);
        }
        !picks.is_empty()
    }

    /// Picks `aspect` at random, to go with the rest if possible.
    /// C: role.c:genl_player_setup()
    fn random_hero_aspect(&mut self, aspect: usize, complains: bool) -> i32 {
        const NAMES: [&str; 4] = ["role", "race", "gender", "alignment"];
        let [role, race, gender, alignment] = self.flags.hero_choices();
        let (filter, how) = (self.hero_extras.role_filter, Pick::Random);
        let rng = &mut self.rng;
        let pick = match aspect {
            ASPECT_ROLE => pick_role(&filter, race, gender, alignment, how, rng),
            ASPECT_RACE => pick_race(&filter, role, gender, alignment, how, rng),
            ASPECT_GENDER => pick_gender(&filter, role, race, how, rng),
            _ => pick_align(&filter, role, race, how, rng),
        };
        if pick >= 0 {
            return pick;
        }
        if complains {
            self.print_message(&format!("Incompatible {}!", NAMES[aspect]));
        }
        let rng = &mut self.rng;
        match aspect {
            ASPECT_ROLE => random_role(rng, false),
            ASPECT_RACE => random_race(role, rng),
            ASPECT_GENDER => random_gender(role, race, rng),
            _ => random_alignment(role, race, rng),
        }
    }

    /// Settles `aspect`. Returns which one is next, or `None` if the player
    /// quits.
    /// C: role.c:genl_player_setup()
    fn settle_hero_aspect(&mut self, aspect: usize, picks_for_player: bool) -> Option<usize> {
        let unsettled = |game: &Self| {
            let choices = game.flags.hero_choices();
            (0..aspect).find(|&earlier| choices[earlier] < 0)
        };
        let usual = if aspect == ASPECT_ALIGNMENT {
            ASPECT_GENDER
        } else {
            aspect + 1
        };
        let mut next = unsettled(self).unwrap_or(usual);
        if self.flags.is_aspect_valid(aspect) {
            return Some(next);
        }
        let chosen = self.flags.hero_choices()[aspect];
        let value = if picks_for_player || chosen == ROLE_RANDOM {
            self.random_hero_aspect(aspect, true)
        } else {
            let choices = if aspect == ASPECT_ROLE {
                Vec::new()
            } else {
                self.hero_extras.aspect_choices(&self.flags, aspect)
            };
            if aspect != ASPECT_ROLE && choices.len() <= 1 {
                choices.first().copied().unwrap_or(0)
            } else {
                match self.ask_hero_aspect(aspect) {
                    Choice::Quit => return None,
                    Choice::Value(at) => at,
                    Choice::Random => self.random_hero_aspect(aspect, false),
                    Choice::Aspect(other) => {
                        self.flags.set_hero_choice(other, ROLE_NONE);
                        next = other;
                        // The choice of this one stays open.
                        ROLE_NONE
                    }
                    Choice::Filter => {
                        let is_set = self.reset_role_filter();
                        next = if is_set { ASPECT_ROLE } else { aspect };
                        ROLE_NONE
                    }
                }
            }
        };
        self.flags.set_hero_choice(aspect, value);
        Some(next)
    }

    /// Has the player choose role, race, gender and alignment, as far as the
    /// options leave them open. False if the player quits.
    /// C: role.c:genl_player_setup()
    /// C: wintty.c:tty_player_selection()
    pub(crate) fn choose_hero(&mut self) -> bool {
        self.program.state.in_role_selection = true;
        let is_done = self.choose_hero_aspects();
        self.program.state.in_role_selection = false;
        self.tell_port_settings();
        is_done
    }

    /// C: role.c:genl_player_setup()
    fn choose_hero_aspects(&mut self) -> bool {
        let is_open = |game: &Self| game.flags.hero_choices().contains(&ROLE_NONE);
        let mut asks = is_open(self);
        if self.flags.random_all != 0 && asks {
            for aspect in ASPECTS {
                if self.flags.hero_choices()[aspect] == ROLE_NONE {
                    self.flags.set_hero_choice(aspect, ROLE_RANDOM);
                }
            }
        }
        // Do not ask for what a role or race forces, nor confirm it.
        self.flags
            .rigid_role_checks(&self.hero_extras, &mut self.rng);
        asks = is_open(self);
        let mut answer = b'n';
        if is_open(self) {
            let prompt = self.hero_extras.selection_prompt(&self.flags);
            answer = loop {
                let key = self.ask_yes_no(&prompt, "", 0, false).to_ascii_lowercase();
                match key {
                    0x1b | b'q' => return false,
                    b' ' | b'\n' | b'\r' => break b'y',
                    b'@' | b'*' => break b'a',
                    b'y' | b'n' | b'a' => break key,
                    _ => {}
                }
            };
        }
        let confirms = asks && answer != b'a' && self.flags.random_all == 0;
        loop {
            let mut aspect = ASPECT_ROLE;
            loop {
                let Some(next) = self.settle_hero_aspect(aspect, answer != b'n') else {
                    return false;
                };
                if next <= aspect && self.flags.hero_choices().iter().all(|&at| at >= 0) {
                    break;
                }
                aspect = next;
            }
            if !confirms {
                return true;
            }
            match self.confirm_hero() {
                None => return false,
                Some(true) => return true,
                Some(false) => {
                    // Start afresh, with menus.
                    answer = b'n';
                    for aspect in ASPECTS {
                        self.flags.set_hero_choice(aspect, ROLE_NONE);
                    }
                }
            }
        }
    }

    /// Asks whether the hero is as wanted: false to choose again, and `None` to
    /// quit.
    /// C: role.c:genl_player_setup()
    fn confirm_hero(&mut self) -> Option<bool> {
        loop {
            let renames = self.options.instance_flags.rename_allowed;
            let mut lines = self.hero_summary_lines(None);
            let yes = Line::new(b'y', Choice::Value(1), "Yes; start game");
            lines.push(Line {
                selected: true,
                ..yes
            });
            let no = "No; choose role again";
            lines.push(Line::new(b'n', Choice::Value(2), no));
            if renames {
                let text = "Not yet; choose another name";
                lines.push(Line::new(b'a', Choice::Value(3), text));
            }
            lines.push(Line::new(b'q', Choice::Quit, "Quit"));
            let a = if renames { "a" } else { "" };
            let prompt = format!("Is this ok? [yn{a}q]");
            let picks = self.pick_lines(&lines, &prompt, PICK_ONE)?;
            match picks.last().copied().unwrap_or(Choice::Value(1)) {
                Choice::Value(1) => return Some(true),
                Choice::Value(2) => return Some(false),
                Choice::Value(_) => {
                    self.options.instance_flags.rename_in_progress = true;
                    // Only the name counts, not what comes after it.
                    let choices = self.flags.hero_choices();
                    self.hero_extras.player_name.clear();
                    self.player_name_suffix();
                    for (aspect, value) in ASPECTS.into_iter().zip(choices) {
                        self.flags.set_hero_choice(aspect, value);
                    }
                }
                _ => return None,
            }
        }
    }

    /// Lets the player choose one of their saved games: 1 with its name set, 0 for
    /// a new game, or -1 to quit.
    /// C: restore.c:restore_menu()
    fn choose_saved_game(&mut self, banner: WindowId) -> i32 {
        self.hero_extras.player_name.clear();
        let saved = self.saved_games();
        if saved.is_empty() {
            return 0;
        }
        self.clear_window(banner);
        let mut lines: Vec<Line> = crate::program::version::copyright_lines()
            .iter()
            .map(|line| Line::text(line))
            .collect();
        lines.push(Line::text(""));
        lines.push(Line::text("Select one of your saved games"));
        let all_normal = saved.iter().all(|&(_, mode)| mode == '-');
        for (at, (name, mode)) in saved.iter().enumerate() {
            let text = if all_normal {
                name.clone()
            } else {
                format!("{mode} {name}")
            };
            lines.push(Line::new(0, Choice::Value(at as i32), &text));
        }
        // "n" and "q" unless the games take these letters.
        let count = saved.len();
        let new_key = match count {
            0..=13 => b'n',
            14..=39 => b'N',
            _ => 0,
        };
        let quit_key = match count + 1 {
            0..=16 if new_key == b'n' => b'q',
            0..=42 if new_key == b'N' => b'Q',
            _ => 0,
        };
        let new_game = Line::new(new_key, Choice::Random, "Start a new character");
        lines.push(Line {
            group: b'N',
            ..new_game
        });
        let quit = Line::new(quit_key, Choice::Quit, "Never mind (quit)");
        lines.push(Line {
            group: b'Q',
            selected: true,
            ..quit
        });
        let choices: Vec<MenuChoice<'_>> = lines
            .iter()
            .map(|line| MenuChoice {
                group: line.group,
                selected: line.selected,
                selectable: line.choice.is_some(),
                ..MenuChoice::new(line.key, &line.text)
            })
            .collect();
        let window = self.window.create_window(WindowKind::Menu);
        self.fill_choice_menu(window, &choices, None);
        let picks = self.select_menu(window, PICK_ONE).unwrap_or_default();
        self.destroy_window(window);
        // Like C, the first pick counts; quitting is last in the menu.
        let pick = picks.first().and_then(|pick| lines[pick.line].choice);
        self.clear_window(banner);
        match pick {
            Some(Choice::Value(at)) => {
                // The name only, without the role and the rest.
                let shown = saved[at as usize].0.as_bytes();
                let name = shown.split(|&c| c == b'-').next().unwrap_or_default();
                let name = &name[..name.len().min(31)];
                self.hero_extras.player_name = String::from_utf8_lossy(name).into_owned();
                1
            }
            Some(Choice::Random) => {
                let line = &crate::program::version::copyright_lines()[0];
                self.window.put_string(banner, TextAttribute::NONE, line);
                0
            }
            _ => -1,
        }
    }

    /// Asks for the hero's name, after offering the saved games; false if
    /// the port has no screen and so nobody to ask.
    /// C: wintty.c:tty_askname()
    pub(super) fn ask_hero_name(&mut self) -> bool {
        let Some(banner) = self.window.base_window() else {
            return false;
        };
        self.tell_port_settings();
        if self.options.instance_flags.wc2_selectsaved
            && !self.options.instance_flags.rename_in_progress
        {
            match self.choose_saved_game(banner) {
                -1 => self.quit_before_game("Until next time then..."),
                1 => return true,
                _ => {}
            }
        }
        let name = self.window.ask_name();
        let Some(name) = name else {
            self.quit_before_game("Giving up after 10 tries.\n");
        };
        self.hero_extras.player_name = name;
        // Another name can be chosen together with the role.
        self.options.instance_flags.rename_allowed = true;
        true
    }

    /// Ends the program before there is a game, saying `why` if it says
    /// anything.
    /// C: wintty.c:bail()
    pub(crate) fn quit_before_game(&mut self, why: &str) -> ! {
        self.delete_level_files();
        self.window.exit_windows((!why.is_empty()).then_some(why));
        self.end_program();
    }
}

impl HeroExtras {
    /// The lines of a menu for every acceptable choice of `aspect`; or, if it is
    /// to say which are `unacceptable`, for all of them.
    /// C: role.c:setup_rolemenu()
    /// C: role.c:setup_racemenu()
    /// C: role.c:setup_gendmenu()
    /// C: role.c:setup_algnmenu()
    fn aspect_lines(&self, flags: &Flags, aspect: usize, unacceptable: bool) -> Vec<Line> {
        let choices = if unacceptable {
            [ROLE_NONE; 4]
        } else {
            flags.hero_choices()
        };
        let mut last_key = 0;
        let mut lines = Vec::new();
        for at in 0..count_of(aspect) {
            let is_acceptable = self.is_acceptable(aspect, at, choices);
            if !unacceptable && !is_acceptable {
                continue;
            }
            let name = aspect_name(aspect, at);
            let first = name.as_bytes()[0];
            let mut line = Line::new(first, Choice::Value(at), name);
            if aspect == ASPECT_ROLE {
                line.key = first.to_ascii_lowercase();
                if line.key == last_key {
                    line.key = first.to_ascii_uppercase();
                }
                last_key = line.key;
                let gender = choices[ASPECT_GENDER];
                line.text = crate::object::names::grammar::an(&role_name(at, gender));
            } else if unacceptable {
                // The small letters are for roles.
                line.key = first.to_ascii_uppercase();
            } else {
                line.group = first.to_ascii_uppercase();
            }
            line.selected = unacceptable && !is_acceptable;
            lines.push(line);
        }
        lines
    }

    /// The line to pick `aspect` first, or why there is no choice.
    /// C: role.c:role_menu_extra()
    fn other_aspect_line(&self, flags: &Flags, aspect: usize) -> Line {
        const KEYS: [u8; 4] = *b"?/\"[";
        const NAMES: [&str; 4] = ["role", "race", "gender", "alignment"];
        let choices = flags.hero_choices();
        let chosen = choices[aspect];
        let filter = self.role_filter;
        let role = usize::try_from(choices[ASPECT_ROLE]).ok();
        let race = usize::try_from(choices[ASPECT_RACE]).ok();
        let mut forced = None;
        if aspect == ASPECT_ROLE {
            if (0..NUM_ROLES).all(|at| at as i32 == chosen || filter.roles[at]) {
                forced = Some(("filter", NAMES[aspect]));
            }
        } else {
            if let Some(role) = role {
                let allow = ROLES[role].allow;
                // For races, only humans are looked for.
                let only = only_choice(aspect, allow);
                let only = only.filter(|&only| aspect != ASPECT_RACE || only == 0);
                forced = only.map(|only| ("role", aspect_name(aspect, only)));
            }
            if aspect == ASPECT_ALIGNMENT
                && forced.is_none()
                && let Some(race) = race
            {
                let only = only_choice(aspect, RACES[race].allow);
                forced = only.map(|only| ("race", aspect_name(aspect, only)));
            }
            let left = match (aspect, role) {
                (ASPECT_RACE, Some(role)) => Some(ROLES[role].allow & ROLE_RACEMASK),
                (ASPECT_GENDER, Some(role)) => Some(ROLES[role].allow & ROLE_GENDMASK),
                (ASPECT_ALIGNMENT, _) => Some(ROLE_ALIGNMASK),
                _ => None,
            };
            if forced.is_none()
                && chosen >= 0
                && let Some(left) = left
            {
                let own = match aspect {
                    ASPECT_RACE => RACES[chosen as usize].self_mask,
                    ASPECT_GENDER => GENDERS[chosen as usize].allow,
                    _ => ALIGNS[chosen as usize].allow,
                };
                if left & !filter.mask == own {
                    forced = Some(("filter", NAMES[aspect]));
                }
            }
        }
        match forced {
            // The blanks make it look like a choice that can't be picked.
            Some((by, value)) => Line::text(&format!("    {by} forces {value}")),
            None => {
                let another = if chosen >= 0 { " another" } else { "" };
                let text = format!("Pick{another} {} first", NAMES[aspect]);
                Line::new(KEYS[aspect], Choice::Aspect(aspect), &text)
            }
        }
    }

    /// The choices that there are for `aspect`: those that go with the rest, or
    /// if there are none, those that go with what is chosen before it.
    fn aspect_choices(&self, flags: &Flags, aspect: usize) -> Vec<i32> {
        let [role, race, gender, alignment] = flags.hero_choices();
        let filter = &self.role_filter;
        let all = || 0..count_of(aspect);
        let ok: Vec<i32> = all()
            .filter(|&at| match aspect {
                ASPECT_RACE => ok_race(filter, role, at, gender, alignment),
                ASPECT_GENDER => ok_gender(filter, role, race, at),
                _ => ok_align(filter, role, race, at),
            })
            .collect();
        if !ok.is_empty() {
            return ok;
        }
        all()
            .filter(|&at| match aspect {
                ASPECT_RACE => valid_race(role, at),
                ASPECT_GENDER => valid_gender(role, race, at),
                _ => valid_alignment(role, race, at),
            })
            .collect()
    }

    /// "Shall I pick a character's role and gender for you? [ynaq]", with what is
    /// open.
    /// C: role.c:build_plselection_prompt()
    /// C: role.c:root_plselection_prompt()
    /// C: role.c:promptsep()
    /// C: role.c:race_alignmentcount()
    /// C: role.c:role_gendercount()
    fn selection_prompt(&self, flags: &Flags) -> String {
        let [role, race, gender, alignment] = flags.hero_choices();
        let filter = &self.role_filter;
        let is_role = valid_role(role);
        let is_race = race >= 0;
        let mut words: Vec<String> = Vec::new();
        let mut open = [false; 4];
        let mut alignment = alignment;
        if alignment >= 0 && ok_align(filter, role, race, alignment) {
            words.push(aspect_name(ASPECT_ALIGNMENT, alignment).to_owned());
        } else {
            if alignment != ROLE_RANDOM {
                alignment = ROLE_NONE;
            }
            open[ASPECT_ALIGNMENT] = !is_race
                || (ok_race(filter, role, race, gender, alignment)
                    && (RACES[race as usize].allow & ROLE_ALIGNMASK).count_ones() > 1);
        }
        // Neuter counts here, although heroes can't be.
        let genders = if is_role {
            (ROLES[role as usize].allow & ROLE_GENDMASK).count_ones()
        } else {
            0
        };
        if gender >= 0 {
            let role_tells = is_role && ROLES[role as usize].name.female.is_some();
            if !is_role || (genders > 1 && !role_tells) {
                words.push(aspect_name(ASPECT_GENDER, gender).to_owned());
            }
        } else {
            open[ASPECT_GENDER] = !is_role || genders > 1;
        }
        if is_race && !is_role {
            words.push(aspect_name(ASPECT_RACE, race).to_owned());
        } else if is_race && ok_race(filter, role, race, gender, alignment) {
            words.push(
                RACES[race as usize]
                    .adjective
                    .unwrap_or_default()
                    .to_owned(),
            );
        } else {
            open[ASPECT_RACE] = true;
        }
        if is_role {
            // Any known gender but female has the male name.
            let gender = if gender == ROLE_RANDOM { 0 } else { gender };
            words.push(role_name(role, gender));
        } else {
            open[ASPECT_ROLE] = role == ROLE_NONE;
            if !is_race {
                words.push("character".to_owned());
            }
        }
        let whose = if race != ROLE_NONE || is_role {
            "your"
        } else {
            "a"
        };
        let text = format!("Shall I pick {whose} {}", words.join(" "));
        let text = text.replacen("pick a character", "pick character", 1);
        let mut text = crate::object::names::grammar::possessive(&text);
        if text.to_ascii_lowercase().ends_with("priest/priestess'") {
            text.push('s');
        }
        if !open.contains(&true) {
            // What excludes each other has to be asked after all.
            for (aspect, open) in open.iter_mut().enumerate() {
                *open = flags.hero_choices()[aspect] == ROLE_NONE;
            }
        }
        let names: Vec<&str> = [
            (ASPECT_RACE, "race"),
            (ASPECT_ROLE, "role"),
            (ASPECT_GENDER, "gender"),
            (ASPECT_ALIGNMENT, "alignment"),
        ]
        .into_iter()
        .filter(|&(aspect, _)| open[aspect])
        .map(|(_, name)| name)
        .collect();
        let count = names.len();
        for (i, name) in names.iter().enumerate() {
            // C's commas come before all but the first and the last.
            if i > 0 && i + 1 < count {
                text.push(',');
            }
            text.push(' ');
            if i + 1 == count && count > 1 {
                text.push_str("and ");
            }
            text.push_str(name);
        }
        text + " for you? [ynaq]"
    }
}

impl Flags {
    /// Whether `aspect` is settled and goes with what was chosen before it.
    fn is_aspect_valid(&self, aspect: usize) -> bool {
        let choices = self.hero_choices();
        let [role, race, gender, alignment] = choices;
        choices[aspect] >= 0
            && match aspect {
                ASPECT_ROLE => true,
                ASPECT_RACE => valid_race(role, race),
                ASPECT_GENDER => valid_gender(role, race, gender),
                _ => valid_alignment(role, race, alignment),
            }
    }
}

impl HeroExtras {
    /// Whether `at` of `aspect` goes with the other `choices`, and the player has
    /// not ruled it out.
    /// C: role.c:setup_rolemenu()
    /// C: role.c:setup_racemenu()
    /// C: role.c:setup_gendmenu()
    /// C: role.c:setup_algnmenu()
    fn is_acceptable(&self, aspect: usize, at: i32, choices: [i32; 4]) -> bool {
        let mut choices = choices;
        choices[aspect] = at;
        let [role, race, gender, alignment] = choices;
        let filter = &self.role_filter;
        ok_role(filter, role, race, gender, alignment)
            && ok_race(filter, role, race, gender, alignment)
            && (matches!(aspect, ASPECT_RACE | ASPECT_ALIGNMENT)
                || ok_gender(filter, role, race, gender))
            && (aspect == ASPECT_GENDER || ok_align(filter, role, race, alignment))
    }
}

impl Flags {
    fn hero_choices(&self) -> [i32; 4] {
        [
            self.initial_role,
            self.initial_race,
            self.initial_gender,
            self.initial_alignment,
        ]
    }

    fn set_hero_choice(&mut self, aspect: usize, value: i32) {
        *match aspect {
            ASPECT_ROLE => &mut self.initial_role,
            ASPECT_RACE => &mut self.initial_race,
            ASPECT_GENDER => &mut self.initial_gender,
            _ => &mut self.initial_alignment,
        } = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(choices: [i32; 4]) -> String {
        let mut game = Game::new(1, 1);
        for (aspect, value) in ASPECTS.into_iter().zip(choices) {
            game.flags.set_hero_choice(aspect, value);
        }
        game.hero_extras.selection_prompt(&game.flags)
    }

    #[test]
    fn the_prompt_names_what_is_open() {
        assert_eq!(
            prompt([ROLE_NONE; 4]),
            "Shall I pick character's race, role, gender and alignment for you? [ynaq]"
        );
        let priest = role_from_name("Priest");
        assert_eq!(
            prompt([priest, ROLE_NONE, ROLE_NONE, ROLE_NONE]),
            "Shall I pick your Priest/Priestess's race, gender and alignment for you? [ynaq]"
        );
        let orc = race_from_name("orc");
        assert_eq!(
            prompt([ROLE_NONE, orc, 1, ROLE_NONE]),
            "Shall I pick your female orc's role for you? [ynaq]"
        );
        let wizard = role_from_name("Wizard");
        assert_eq!(
            prompt([wizard, race_from_name("elf"), ROLE_NONE, ROLE_NONE]),
            "Shall I pick your elven Wizard's gender for you? [ynaq]"
        );
    }
}

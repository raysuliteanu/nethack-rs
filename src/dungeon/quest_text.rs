// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from questpgr.c and quest.c. The Git history
// records each change and its date.
//
// Copyright 1991, M. Stephenson
// NetHack may be freely redistributed.  See license for details.

//! Quest and common texts (`questpgr.c`): fetching a message from
//! `quest.lua`, expanding its `%` escapes, and showing it as messages or
//! in a window.
//!
//! C: questpgr.c

use std::path::Path;

use crate::end_of_game::game_panic;
use crate::game::{Catalog, Game, HeroExtras};
use crate::hero::role::alignment_text;
use crate::interface::message::BUFSZ;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::lua::{LuaEngine, LuaError};
use nethack_data::tables::GENDERS;
use nethack_data::tables::Species;

/// C: QTEXT_FILE
const QTEXT_FILE: &str = "quest.lua";

impl Game {
    /// Shows the common text `message_id` from `quest.lua`.
    /// C: questpgr.c:com_pager()
    pub(crate) fn show_quest_text(
        &mut self,
        data_dir: &Path,
        message_id: &str,
    ) -> Result<bool, LuaError> {
        self.show_quest_text_core(data_dir, "common", message_id)
    }

    /// Shows the common text `message_id`, from the game's own data.
    pub(crate) fn show_common_text(&mut self, message_id: &str) {
        let data_dir = self.program.data_dir.clone();
        self.show_quest_text(&data_dir, message_id)
            .expect("the quest's texts load");
    }

    /// Shows the text `message_id` of the hero's role, or else the common one.
    /// C: questpgr.c:qt_pager()
    pub(crate) fn show_role_text(&mut self, message_id: &str) {
        let data_dir = self.program.data_dir.clone();
        let role = self
            .hero_extras
            .role
            .file_code
            .expect("role_init() picks a real role, and each has a file code");
        let shown = self
            .show_quest_text_core(&data_dir, role, message_id)
            .expect("the quest's texts load");
        if !shown {
            self.show_common_text(message_id);
        }
    }

    /// Whether the text of the nemesis's death tells of a noxious gas.
    /// C: questpgr.c:stinky_nemesis()
    /// C: quest.c:nemesis_stinks()
    pub(crate) fn nemesis_stinks(&mut self) -> bool {
        let data_dir = self.program.data_dir.clone();
        let role = self
            .hero_extras
            .role
            .file_code
            .expect("role_init() picks a real role, and each has a file code");
        let found = self
            .find_quest_text(&data_dir, role, "killed_nemesis")
            .expect("the quest's texts load");
        let Some(found) = found else { return false };
        let text = found.text.replace('\n', " ").to_ascii_lowercase();
        ["noxious", "poisonous", "toxic"]
            .iter()
            .find_map(|word| text.find(word))
            .is_some_and(|at| text[at..].contains(" gas") || text[at..].contains(" fumes"))
    }

    /// `questtext[section][message_id]` from `quest.lua`, in the Lua state
    /// kept for it. The first text of a game makes that state, whose
    /// `nhlib.lua` draws from the RNG, and parses `quest.lua` in it.
    /// C: questpgr.c:com_pager_core()
    fn find_quest_text(
        &mut self,
        data_dir: &Path,
        section: &str,
        message_id: &str,
    ) -> Result<Option<crate::lua::quest::QuestText>, LuaError> {
        let mut engine = match self.core_script.quest_texts.take() {
            Some(state) => LuaEngine::resume_quest_texts(state, self),
            None => {
                let mut engine = LuaEngine::new(self)?;
                engine.load_nethack_library(data_dir)?;
                engine.load_file(&data_dir.join(QTEXT_FILE))?;
                engine
            }
        };
        let found = engine.quest_text(section, message_id);
        let state = engine.into_quest_texts();
        self.core_script.quest_texts = Some(state);
        found
    }

    /// Finds `questtext[section][message_id]` and shows it, keeping its
    /// synopsis in the message history. C reports an error and shows
    /// nothing when the text is missing; false here.
    /// C: questpgr.c:com_pager_core()
    /// C: questpgr.c:skip_pager()
    fn show_quest_text_core(
        &mut self,
        data_dir: &Path,
        section: &str,
        message_id: &str,
    ) -> Result<bool, LuaError> {
        let found = self.find_quest_text(data_dir, section, message_id)?;
        let Some(found) = found else {
            return Ok(false);
        };
        let text = found.text;
        let mut output = found.output;
        let mut synopsis = found.synopsis;
        if output == 0 && (text.contains('\n') || text.len() >= BUFSZ - 1) {
            output = 2;
            if synopsis.is_none() {
                let mut line = format!("[{}]", truncate(&text, BUFSZ - 1 - 2));
                line = line.replace('\n', " ");
                synopsis = Some(line);
            }
        }
        if output == 0 || output == 1 {
            self.deliver_by_message(&text);
        } else {
            let kind = if output == 3 {
                WindowKind::Menu
            } else {
                WindowKind::Text
            };
            self.deliver_by_window(&text, kind);
        }
        if let Some(synopsis) = synopsis {
            let out = self.convert_line(&synopsis);
            self.window.put_message_history(Some(&out), false);
        }
        Ok(true)
    }

    /// Shows each line of `msg` as a message.
    /// C: questpgr.c:deliver_by_pline()
    pub(crate) fn deliver_by_message(&mut self, msg: &str) {
        for line in text_lines(msg) {
            let out = self.convert_line(line);
            self.print_message(&out);
        }
    }

    /// Shows `msg` in a new window of kind `how`, then closes it.
    /// C: questpgr.c:deliver_by_window()
    fn deliver_by_window(&mut self, msg: &str, how: WindowKind) {
        let text_window = self.window.create_window(how);
        for line in text_lines(msg) {
            let out = self.convert_line(line);
            self.window
                .put_string(text_window, TextAttribute::NONE, &out);
        }
        self.window.display_window(text_window, true);
        self.destroy_window(text_window);
    }

    /// Expands the `%` escapes of one line of quest text.
    /// C: questpgr.c:convert_line()
    fn convert_line(&mut self, in_line: &str) -> String {
        let c = in_line.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < c.len() {
            match c[i] {
                b'\r' | b'\n' => break,
                b'%' if i + 1 < c.len() => {
                    let arg = c[i + 1];
                    let mut buf = self.convert_argument(arg).into_bytes();
                    i += 2;
                    let modifier = c.get(i).copied();
                    match modifier {
                        Some(m @ (b'A' | b'a')) => {
                            let what = String::from_utf8_lossy(&buf).into_owned();
                            let what = if m == b'A' {
                                crate::object::names::grammar::an_upper(&what)
                            } else {
                                crate::object::names::grammar::an(&what)
                            };
                            buf = what.into_bytes();
                            i += 1;
                        }
                        Some(b'C') => {
                            if let Some(first) = buf.first_mut() {
                                *first = nethack_data::support::util::upper_char(*first);
                            }
                            i += 1;
                        }
                        Some(m @ (b'h' | b'H' | b'i' | b'I' | b'j' | b'J'))
                            if b"dlno".contains(&arg.to_ascii_lowercase()) =>
                        {
                            let what = String::from_utf8_lossy(&buf).into_owned();
                            buf = self
                                .hero_extras
                                .quest_text_pronoun(arg, &what, m)
                                .into_bytes();
                            i += 1;
                        }
                        Some(m @ (b'P' | b'p')) => {
                            if m == b'P'
                                && let Some(first) = buf.first_mut()
                            {
                                *first = nethack_data::support::util::upper_char(*first);
                            }
                            buf = crate::object::names::grammar::make_plural(&buf);
                            i += 1;
                        }
                        Some(m @ (b'S' | b's')) => {
                            if m == b'S'
                                && let Some(first) = buf.first_mut()
                            {
                                *first = nethack_data::support::util::upper_char(*first);
                            }
                            buf = nethack_data::support::util::s_suffix(&buf);
                            i += 1;
                        }
                        Some(b't') => {
                            if nethack_data::support::util::compare_ignore_case_n(&buf, b"the ", 4)
                                == 0
                            {
                                buf.drain(..4);
                            }
                            i += 1;
                        }
                        _ => {}
                    }
                    out.extend_from_slice(&buf);
                    continue;
                }
                other => out.push(other),
            }
            i += 1;
            if out.len() >= BUFSZ {
                game_panic("convert_line: overflow");
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// The text escape `%c` stands for.
    /// C: questpgr.c:convert_arg()
    /// C: questpgr.c:guardname()
    /// C: questpgr.c:homebase()
    /// C: questpgr.c:intermed()
    fn convert_argument(&mut self, c: u8) -> String {
        let female = self.flags.female;
        let original = self.hero.base_alignments[1];
        match c {
            b'p' => self.hero_extras.player_name.clone(),
            b'c' => match (female, self.hero_extras.role.name.female) {
                (true, Some(f)) => f.to_owned(),
                _ => self
                    .hero_extras
                    .role
                    .name
                    .male
                    .unwrap_or_default()
                    .to_owned(),
            },
            b'r' => self
                .hero_extras
                .rank_of(self.hero.experience_level, female)
                .to_owned(),
            b'R' => self.hero_extras.rank_of(14, female).to_owned(), // C MIN_QUEST_LEVEL
            b's' => if female { "sister" } else { "brother" }.to_owned(),
            b'S' => if female { "daughter" } else { "son" }.to_owned(),
            b'G' => {
                crate::hero::role::alignment_god_title(&self.hero_extras.role, original).to_owned()
            }
            b'a' => alignment_text(original).to_owned(),
            b'A' => alignment_text(self.hero.alignment.kind).to_owned(),
            b'd' => self.hero_extras.alignment_god_name(original).to_owned(),
            b'D' => self.hero_extras.alignment_god_name(1).to_owned(),
            b'C' => "chaotic".to_owned(),
            b'N' => "neutral".to_owned(),
            b'L' => "lawful".to_owned(),
            b'x' => if self.hero.blind() { "sense" } else { "see" }.to_owned(),
            b'Z' => self.topology.dungeons[0].definition.name.clone(),
            b'%' => "%".to_owned(),
            b'l' => self
                .catalog
                .quest_figure_name(self.hero_extras.role.leader_species),
            b'n' => self
                .catalog
                .quest_figure_name(self.hero_extras.role.nemesis_species),
            b'g' => {
                let guard =
                    &self.catalog.monster_types[self.hero_extras.role.guard_species.index()];
                guard.names[2].unwrap_or_default().to_owned()
            }
            b'i' => self
                .hero_extras
                .role
                .intermediate_goal
                .unwrap_or_default()
                .to_owned(),
            b'H' => self
                .hero_extras
                .role
                .home_base
                .unwrap_or_default()
                .to_owned(),
            b'O' | b'o' => {
                let name = crate::object::artifact::artifact_name(
                    &self.catalog.artifacts.list,
                    i32::from(self.hero_extras.role.quest_artifact.0),
                );
                let name = self.catalog.the(&mut self.program, name);
                match name.split_once(" of ") {
                    Some((short, _)) if c == b'O' => short.to_owned(),
                    _ => name,
                }
            }
            _ => String::new(),
        }
    }
}

impl Catalog {
    /// What the quest's texts call its leader or nemesis, a `species`.
    /// C: questpgr.c:ldrname()
    /// C: questpgr.c:neminame()
    pub(super) fn quest_figure_name(&self, species: Species) -> String {
        let t = &self.monster_types[species.index()];
        let article = if t.type_is_proper_name() { "" } else { "the " };
        format!("{article}{}", t.names[2].unwrap_or_default())
    }
}

impl HeroExtras {
    /// The pronoun for `who`, the deity or another quest figure, or the
    /// artifact called `name`, in the case that `which` asks for.
    /// C: questpgr.c:qtext_pronoun()
    fn quest_text_pronoun(&self, who: u8, name: &str, which: u8) -> String {
        let status = &self.quest_status;
        let gender = match who {
            b'd' => status.god_gender,
            b'l' => status.leader_gender,
            b'n' => status.nemesis_gender,
            _ => 2, // Default to neuter.
        };
        let gender = &GENDERS[usize::from(gender)];
        let lower_which = which.to_ascii_lowercase();
        // Eyes of the Overworld is the only plural artifact.
        let plural = who == b'o'
            && (name.to_ascii_lowercase().contains("eyes ")
                || !crate::object::names::grammar::make_singular(name.as_bytes())
                    .eq_ignore_ascii_case(name.as_bytes()));
        let pronoun = match lower_which {
            b'h' if plural => "they",
            b'i' if plural => "them",
            b'j' if plural => "their",
            b'h' => gender.he.unwrap_or_default(),
            b'i' => gender.him.unwrap_or_default(),
            b'j' => gender.his.unwrap_or_default(),
            _ => "?",
        };
        let mut buf = pronoun.as_bytes().to_vec();
        if lower_which != which
            && let Some(first) = buf.first_mut()
        {
            *first = nethack_data::support::util::upper_char(*first);
        }
        String::from_utf8_lossy(&buf).into_owned()
    }
}

/// The lines of `msg` as C's `copynchars()` loop splits it: up to each
/// newline, without a final empty line.
fn text_lines(msg: &str) -> impl Iterator<Item = &str> {
    let mut rest = msg;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (line, tail) = match rest.find('\n') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, ""),
        };
        rest = tail;
        Some(truncate(line, BUFSZ - 1))
    })
}

/// At most `n` bytes of `s`.
fn truncate(s: &str, n: usize) -> &str {
    if s.len() <= n { s } else { &s[..n] }
}

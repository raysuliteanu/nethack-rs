// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from files.c, spell.c and hacklib.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) M. Stephenson 1988
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! Passages of the books of Terry Pratchett, from the `tribute` file: read from
//! novels, and quoted by Death.
//!
//! C: files.c

use crate::game::Context;
use crate::game::{Game, ObjectId};
use crate::interface::window::{TextAttribute, WindowKind};
use crate::object::ObjectStore;
use crate::object::creation::novel_title;
use crate::program::Program;
use nethack_data::rng::GameRng;
use nethack_data::tables::ids::*;

/// How many passages of one book are kept track of.
/// C: MAXPASSAGES
const MAX_PASSAGES: i32 = 30;

/// What part of the tribute file a line belongs to.
/// C: SECTIONSCOPE, TITLESCOPE, PASSAGESCOPE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FilePart {
    File,
    Section,
    Title,
    Passage,
}

impl Game {
    /// Shows a passage of the book `title`, whose id is `book_id`: whether the
    /// hero made sense of it.
    /// C: files.c:read_tribute(), into a window
    fn read_book_passage(&mut self, title: &str, book_id: u32) -> bool {
        if self.program.data_file("tribute").is_none() {
            // This is actually an error: cannot open tribute file!
            self.you_feel("too overwhelmed to continue!");
            return false;
        }
        let passage =
            self.program
                .tribute_passage(&mut self.context, &mut self.rng, "books", title, book_id);
        if let Some((lines, number)) = passage {
            let window = self.window.create_window(WindowKind::Menu);
            for line in &lines {
                self.window.put_string(window, TextAttribute::NONE, line);
            }
            let source = lines.iter().rev().find(|line| !line.is_empty()).cloned();
            if let Some(source) = &source {
                self.window.display_window(window, false);
                // The final line is the source of the passage; construct one if
                // necessary.
                let mut source = if source.contains('[') {
                    collapse_whitespace(source)
                } else {
                    format!("[{title}, by Terry Pratchett]")
                };
                if let Some(end) = source.rfind(']') {
                    source.truncate(end);
                    source.push_str(&format!("; passage #{number}]"));
                }
                self.window.put_message_history(Some(&source), false);
            }
            self.destroy_window(window);
            if source.is_some() {
                return true;
            }
        }
        // Problem in the file.
        self.print_message(&format!(
            "It seems to be an incomprehensible foreign translation of \"{title}\"!"
        ));
        false
    }

    /// The hero reads novel `book`.
    /// C: spell.c:study_book(), for a novel
    pub(crate) fn read_novel(&mut self, book: ObjectId) {
        /// C: ACH_NOVL
        const ACHIEVEMENT_NOVEL: i8 = 20;
        let title = self.objects.title_of_novel(&mut self.rng, book);
        let book_id = self.objects.get(book).id;
        if !self.read_book_passage(title, book_id) {
            return;
        }
        self.becomes_literate(&format!("reading {title}"));
        self.charge_for_use(book, false);
        self.make_known(SPE_NOVEL);
        if !self.hero.events.read_tribute {
            self.record_achievement(ACHIEVEMENT_NOVEL);
            // Give bonus of 20 experience points and 4 * 20 + 0 for the score.
            self.more_experienced(20, 0);
            self.check_new_experience_level();
            self.hero.events.read_tribute = true; // Only once.
        }
    }
}

impl Program {
    /// A random passage of `title` in `section` of the tribute file, and its
    /// number.
    /// C: files.c:read_tribute()
    fn tribute_passage(
        &mut self,
        context: &mut Context,
        rng: &mut GameRng,
        section: &str,
        title: &str,
        book_id: u32,
    ) -> Option<(Vec<String>, i32)> {
        let file = self.data_file("tribute")?;
        let text = String::from_utf8_lossy(&file);
        let (mut in_section, mut in_title) = (false, false);
        let mut part = FilePart::File;
        let (mut count, mut target) = (0, 0);
        let mut passage: Option<Vec<String>> = None;
        for line in text.lines() {
            let Some(command) = line.strip_prefix('%') else {
                if !line.starts_with('#')
                    && let Some(passage) = &mut passage
                {
                    passage.push(line.to_owned());
                }
                continue;
            };
            if let Some(name) = command.strip_prefix("section ") {
                part = FilePart::Section;
                in_section = name.eq_ignore_ascii_case(section);
            } else if let Some(rest) = command.strip_prefix("title ") {
                // The number of passages follows in parentheses.
                let Some((name, number)) = rest
                    .split_once('(')
                    .and_then(|(name, rest)| Some((name, rest.split_once(')')?.0)))
                else {
                    continue;
                };
                count = leading_number(number);
                part = FilePart::Title;
                in_title = in_section && collapse_whitespace(name).eq_ignore_ascii_case(title);
                if in_title {
                    target = context.choose_passage(rng, count, book_id);
                }
            } else if let Some(number) = command.strip_prefix("passage ") {
                let number = leading_number(number);
                if (1..=count).contains(&number) {
                    part = FilePart::Passage;
                    if in_title && number == target {
                        passage = Some(Vec::new());
                    }
                }
            } else if command.starts_with("e ") {
                if passage.is_some() {
                    break;
                }
                part = match part {
                    FilePart::Passage => FilePart::Title,
                    FilePart::Title => {
                        in_title = false;
                        FilePart::Section
                    }
                    FilePart::Section | FilePart::File => {
                        in_section = false;
                        FilePart::File
                    }
                };
            }
        }
        passage.map(|lines| (lines, target))
    }

    /// A quote of Death.
    /// C: files.c:Death_quote()
    pub(crate) fn death_quote(
        &mut self,
        context: &mut Context,
        rng: &mut GameRng,
    ) -> Option<String> {
        // Chance of oid #1 being a novel is negligible.
        const DEATH_ID: u32 = 1;
        let (lines, _) = self.tribute_passage(context, rng, "Death", "Death Quotes", DEATH_ID)?;
        lines.into_iter().next().filter(|line| !line.is_empty())
    }
}

impl ObjectStore {
    /// The title of novel `book`, which is now settled.
    pub(crate) fn title_of_novel(&mut self, rng: &mut GameRng, book: ObjectId) -> &'static str {
        // C `novelidx` is `corpse_species`.
        let mut index = self.get(book).corpse_species;
        let title = novel_title(rng, &mut index);
        self.get_mut(book).corpse_species = index;
        title
    }
}

impl Context {
    /// The number of a passage of book `book_id`, of `count`, not repeating one
    /// until all were read; 0 if there is none.
    /// C: files.c:choose_passage()
    fn choose_passage(&mut self, rng: &mut GameRng, count: i32, book_id: u32) -> i32 {
        if count < 1 {
            return 0;
        }
        // If a different book or we've used up all the passages already, reset
        // in order to have all available.
        if book_id != self.action.novel.id || self.action.novel.count == 0 {
            let passages = if count <= MAX_PASSAGES {
                (1..=count).collect()
            } else {
                sample_passages(rng, count)
            };
            let novel = &mut self.action.novel;
            novel.id = book_id;
            novel.count = count.min(MAX_PASSAGES);
            if count <= MAX_PASSAGES {
                novel.passages.fill(0);
            }
            for (slot, passage) in novel.passages.iter_mut().zip::<Vec<i32>>(passages) {
                *slot = passage as i8;
            }
        }
        let left = self.action.novel.count;
        let index = rng.below(left) as usize;
        let novel = &mut self.action.novel;
        let chosen = novel.passages[index];
        // Move the last slot's passage into the hole, so that it can be used next
        // time.
        novel.count -= 1;
        novel.passages[index] = novel.passages[novel.count as usize];
        chosen.into()
    }
}

/// `MAX_PASSAGES` of the numbers 1 to `count`.
/// C: files.c:choose_passage()
fn sample_passages(rng: &mut GameRng, count: i32) -> Vec<i32> {
    let mut limit = MAX_PASSAGES;
    let mut chosen = Vec::new();
    for i in 0..count {
        if rng.below(count - i) < limit {
            chosen.push(i + 1);
            limit -= 1;
        }
    }
    chosen
}

/// The number that `text` starts with, or 0, as C's atoi() reads it.
fn leading_number(text: &str) -> i32 {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().unwrap_or(0)
}

/// C: hacklib.c:mungspaces()
fn collapse_whitespace(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

// This test reads a data file, which Miri's isolation forbids.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;

    #[test]
    fn every_novel_has_a_passage() {
        let mut game = Game::new(1, 1);
        game.program.data_dir = crate::REFERENCE_DAT_DIR.into();
        for index in 0..41 {
            let title = novel_title(&mut game.rng, &mut { index });
            let (lines, number) = game
                .program
                .tribute_passage(
                    &mut game.context,
                    &mut game.rng,
                    "books",
                    title,
                    100 + index as u32,
                )
                .unwrap_or_else(|| panic!("no passage of {title}"));
            assert!(!lines.is_empty() && number > 0, "{title}");
        }
        assert!(
            game.program
                .death_quote(&mut game.context, &mut game.rng)
                .is_some()
        );
    }

    /// C's read_tribute() in files.c: without the tribute file, a novel
    /// overwhelms the hero and Death has no quote, with no draws.
    #[test]
    fn without_a_tribute_file_novels_and_death_say_nothing() {
        use crate::interface::window::{HeadlessWindowPort, WindowEvent};
        let directory =
            std::env::temp_dir().join(format!("nethack-no-tribute-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a directory");
        let mut game = Game::new(1, 1);
        let port = HeadlessWindowPort::new();
        let log = port.event_log();
        game.window = Box::new(port);
        game.init_windows();
        log.borrow_mut().clear();
        game.program.data_dir = directory.clone();
        game.rng
            .set_observer(Box::<nethack_data::rng::tests::EventLog>::default());
        assert!(!game.read_book_passage("Guards! Guards!", 100));
        assert!(
            game.program
                .death_quote(&mut game.context, &mut game.rng)
                .is_none()
        );
        let texts: Vec<String> = log
            .borrow()
            .iter()
            .filter_map(|event| match event {
                WindowEvent::PutString { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["You feel too overwhelmed to continue!"]);
        assert!(nethack_data::rng::tests::take_logged_draws(&mut game.rng).is_empty());
        std::fs::remove_dir_all(&directory).expect("it can be removed");
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from spell.c and sit.c. The Git history
// records each change and its date.
//
// Copyright (c) M. Stephenson 1988
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Spells (`spell.c`): studying spellbooks, and casting.
//! C: spell.c

use crate::command::{CommandResult, QueuedCommand};
use crate::dungeon::level::Terrain;
use crate::game::Hero;
use crate::game::{Catalog, Context, Game, HeroExtras, ObjectId};
use crate::game_loop::OccupationAction;
use crate::hero::new_hero::{KEEN, KnownSpell, MAXSPELL, NO_SPELL};
use crate::interface::window::WindowKind;
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SELECTED, PICK_NONE, PICK_ONE,
};
use crate::monster::body_parts::{FACE, HEAD};
use crate::object::erosion::{EF_GREASE, EF_VERBOSE, ErosionType};
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::ids::*;

/// How often a book can be reread.
/// C: MAX_SPELL_STUDY
const MAX_SPELL_STUDY: i32 = 3;

/// What the spell menu is for; C `SPELLMENU_*`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SpellMenu {
    Cast,
    View,
    /// Picking a spell to swap with this one.
    Swap(usize),
    /// Listing them in the dumplog.
    Dump,
}

/// What was picked from the spell menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SpellPick {
    Spell(usize),
    Sort,
}

/// The orders spells are listed in; C `enum spl_sort_types`.
const SORT_CHOICES: [&str; 9] = [
    "by casting letter",
    "alphabetically",
    "by level, low to high",
    "by level, high to low",
    "by skill group, alphabetized within each group",
    "by skill group, low to high level within group",
    "by skill group, high to low level within group",
    "maintain current ordering",
    "reassign casting letters to retain current order",
];
const SORTBY_LETTER: usize = 0;
const SORTBY_ALPHA: usize = 1;
const SORTBY_LVL_LO: usize = 2;
const SORTBY_LVL_HI: usize = 3;
const SORTBY_SKL_AL: usize = 4;
const SORTBY_SKL_LO: usize = 5;
const SORTBY_SKL_HI: usize = 6;
const SORTBY_CURRENT: usize = 7;
const SORTRETAINORDER: usize = 8;

/// The letter spell `i` is cast with.
fn spell_letter(i: usize) -> u8 {
    if i < 26 {
        b'a' + i as u8
    } else {
        b'A' + (i - 26) as u8
    }
}

/// The spell cast with letter `letter`.
/// C: spell.c:spell_let_to_idx()
fn spell_letter_to_index(letter: u8) -> Option<usize> {
    match letter {
        b'a'..=b'z' => Some(usize::from(letter - b'a')),
        b'A'..=b'Z' => Some(usize::from(letter - b'A') + 26),
        _ => None,
    }
}

// Studying.
impl Game {
    /// The effect of reading a cursed or too difficult book: whether the
    /// book is destroyed.
    /// C: spell.c:cursed_book()
    fn cursed_book(&mut self, book: ObjectId) -> bool {
        let object_type = self.objects.get(book).kind;
        let level = self.catalog.object_types.types[object_type.index()].spell_level();
        match self.rng.below(level.into()) {
            0 => {
                self.you_feel("a wrenching sensation.");
                self.teleport_hero(None);
            }
            1 => {
                self.you_feel("threatened.");
                self.aggravate();
            }
            2 => {
                let n =
                    self.hero.intrinsic_timeout_of(BLINDED) + i64::from(self.rng.range(100, 250));
                self.make_blinded(n, true);
            }
            3 => self.lose_all_gold(),
            4 => {
                self.print_message("These runes were just too much to comprehend.");
                let n =
                    self.hero.properties[CONFUSION].intrinsic + i64::from(self.rng.range(7, 16));
                self.make_confused(n, false);
            }
            5 => {
                self.print_message_the("book was coated with contact poison!");
                if let Some(gloves) = self.hero_extras.worn.gloves {
                    self.erode_object(
                        gloves,
                        Some("gloves"),
                        ErosionType::Corrode,
                        EF_GREASE | EF_VERBOSE,
                    );
                    return false;
                }
                let was_in_use = self.objects.get(book).in_use;
                self.objects.get_mut(book).in_use = false;
                let resists = self.hero.has_property(POISON_RES);
                // C evaluates these arguments in either order.
                let (n, x) = if resists { (2, 1) } else { (4, 3) };
                let sides = if resists { 6 } else { 10 };
                let (loss, damage) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    let damage = self.rng.roll(sides);
                    (self.rng.range(n, x), damage)
                } else {
                    let loss = self.rng.range(n, x);
                    (loss, self.rng.roll(sides))
                };
                self.poison_strength_damage(loss, damage, "contact-poisoned spellbook");
                self.objects.get_mut(book).in_use = was_in_use;
            }
            6 => {
                if self.hero.has_property(ANTIMAGIC) {
                    self.shield_effect(self.hero.position.x, self.hero.position.y);
                    self.print_message_the("book radiates explosive energy, but you are unharmed!");
                } else {
                    let face = self.hero.body_part(&self.catalog, FACE);
                    self.print_message(&format!(
                        "As you read the book, it radiates explosive energy in your {face}!"
                    ));
                    let damage = 2 * self.rng.roll(10) + 5;
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, "exploding rune");
                }
                return true;
            }
            _ => self.random_curse(),
        }
        false
    }

    /// Curses some of the hero's things.
    /// C: sit.c:rndcurse()
    pub(crate) fn random_curse(&mut self) {
        if self
            .hero_extras
            .wields_artifact(&self.objects, ART_MAGICBANE)
            && self.rng.below(20) != 0
        {
            self.you("feel a malignant aura surround the magic-absorbing blade.");
            return;
        }
        let antimagic = self.hero.has_property(ANTIMAGIC);
        if antimagic {
            self.shield_effect(self.hero.position.x, self.hero.position.y);
        }
        self.you("feel a malignant aura surround you.");
        let things = |g: &Game| -> Vec<ObjectId> {
            g.objects
                .object_chain(g.hero_extras.inventory)
                .into_iter()
                .filter(|&o| g.objects.get(o).class != COIN_CLASS)
                .collect()
        };
        let object_count = things(self).len() as i32;
        let divisor = i32::from(antimagic) + i32::from(self.hero.has_property(HALF_SPDAM)) + 1;
        let count = self.rng.roll(6 / divisor);
        if object_count != 0 {
            for _ in 0..count {
                let object_type = self.rng.roll(object_count) as usize;
                // Cursing a second weapon may drop it.
                let Some(&object) = things(self).get(object_type - 1) else {
                    continue;
                };
                let o = self.objects.get(object);
                if o.cursed {
                    continue;
                }
                let (blessed, artifact) = (o.blessed, o.artifact != 0);
                if artifact
                    && self
                        .objects
                        .has_special_ability(&self.catalog, object, SPFX_INTEL)
                    && self.rng.below(10) < 8
                {
                    let resists = self.the_object_with_verb(object, Some("resist"));
                    self.print_message(&format!("{resists}!"));
                } else if blessed {
                    self.unbless(object);
                } else {
                    self.curse(object);
                }
            }
            self.update_inventory();
        }
        // Treat steed's saddle as extended part of hero's inventory.
        if let Some(steed) = self.hero.steed
            && self.rng.below(4) == 0
            && let Some(saddle) = self.monsters.which_armor(&self.objects, steed, W_SADDLE)
            && !self.objects.get(saddle).cursed
        {
            if self.objects.get(saddle).blessed {
                self.unbless(saddle);
            } else {
                self.curse(saddle);
            }
            if self.hero.blind() {
                self.objects.get_mut(saddle).buc_known = false;
            } else {
                let glows = self.your_object_with_verb_capitalized(saddle, Some("glow"));
                let color = if self.objects.get(saddle).cursed {
                    "black"
                } else {
                    "brown"
                };
                let color = self.hero.hallucination_color(&mut self.rng, Some(color));
                self.print_message(&format!("{glows} {color}."));
                let known = !self.hero.hallucination();
                self.objects.get_mut(saddle).buc_known = known;
            }
        }
    }

    /// The hero studies `book` while confused: whether it is destroyed.
    /// C: spell.c:confused_book()
    fn confused_book(&mut self, book: ObjectId) -> bool {
        if self.rng.below(3) == 0 && self.objects.get(book).kind != SPE_BOOK_OF_THE_DEAD {
            self.objects.get_mut(book).in_use = true;
            self.print_message("Being confused you have difficulties in controlling your actions.");
            let message_window = self.interface.windows.message;
            self.window.display_window(message_window, false);
            self.you("accidentally tear the spellbook to pieces.");
            self.try_call(book);
            self.use_up(book);
            return true;
        }
        let which = if self.context.action.spellbook.book == Some(book) {
            "next"
        } else {
            "first"
        };
        self.you(&format!(
            "find yourself reading the {which} line over and over again."
        ));
        false
    }

    /// `book` has become cursed, which stops the hero reading it.
    /// C: spell.c:book_cursed()
    pub(crate) fn book_cursed(&mut self, book: ObjectId) {
        let reading = matches!(&self.context.loop_state.occupation, Some(o) if o.action == OccupationAction::Learn);
        if self.objects.get(book).cursed
            && self.context.multi_turn >= 0
            && reading
            && self.context.action.spellbook.book == Some(book)
        {
            let name = self.the_object_with_verb(book, Some("slam"));
            self.print_message(&format!("{name} shut!"));
            self.set_buc_known(book, true);
            self.stop_occupation();
        }
    }

    /// Book `book` is gone, so the hero is no longer reading it.
    /// C: spell.c:book_disappears()
    pub(crate) fn book_disappears(&mut self, book: ObjectId) {
        if self.context.action.spellbook.book == Some(book) {
            let reading = matches!(&self.context.loop_state.occupation, Some(o) if o.action == OccupationAction::Learn);
            if reading {
                self.stop_occupation();
            }
            self.context.forget_book();
        }
    }

    /// The hero cannot move for the rest of the time the book would take.
    fn lose_study_time(&mut self) {
        self.set_multi_turn(self.context.action.spellbook.delay.into());
        self.context.loop_state.multi_reason = Some("reading a book".to_owned());
        self.context.loop_state.can_move_message = None;
        self.context.action.spellbook.delay = 0;
    }

    /// Goes on studying, as an occupation: 1 if there is more.
    /// C: spell.c:learn()
    pub(crate) fn learn(&mut self) -> i32 {
        let book = self.context.action.spellbook.book;
        // The book can be destroyed mid-study without interrupting the hero
        // (burned by a fire explosion, for one); book_disappears() has
        // forgotten it, so just stop.
        if book.is_none_or(|b| self.objects.get(b).kind == SPE_BLANK_PAPER) {
            self.context.action.spellbook.delay = 0;
            self.context.action.spellbook.book_id = 0;
            return 0;
        }
        let lenses = self
            .hero_extras
            .worn
            .blindfold
            .is_some_and(|b| self.objects.get(b).kind == LENSES);
        if self.context.action.spellbook.delay != 0 && lenses && self.rng.below(2) != 0 {
            self.context.action.spellbook.delay += 1;
        }
        if self.hero.confusion() {
            self.confused_book(book.expect("study_book() sets the book before it starts learning"));
            self.context.forget_book();
            self.lose_study_time();
            return 0;
        }
        if self.context.action.spellbook.delay != 0 {
            self.context.action.spellbook.delay += 1;
            return 1;
        }
        self.exercise(A_WIS, true);
        let book = book.expect("study_book() sets the book before it starts learning");
        let mut book_type = self.objects.get(book).kind;
        if book_type == SPE_BOOK_OF_THE_DEAD {
            self.read_book_of_the_dead(book);
            return 0;
        }
        let name = self.catalog.spell_name(book_type);
        let spell_name = if self.catalog.object_types.types[book_type.index()].name_known {
            format!("\"{name}\"")
        } else {
            format!("the \"{name}\" spell")
        };
        let Some(i) = (0..MAXSPELL)
            .find(|&i| matches!(self.hero_extras.spellbook[i].id, id if id == book_type || id == NO_SPELL))
        else {
            // Only a save that repeats spells fills the spellbook.
            self.impossible("Too many spells memorized!");
            if self.objects.get(book).cursed && self.cursed_book(book) {
                self.use_up(book);
            } else {
                self.charge_for_use(book, false);
            }
            self.context.forget_book();
            return 0;
        };
        let known = self.hero_extras.spellbook[i].id == book_type;
        // C `spestudied`
        let studied = self.objects.get(book).use_count;
        let faded = if known {
            studied > MAX_SPELL_STUDY
        } else {
            studied >= MAX_SPELL_STUDY
        };
        if faded {
            self.print_message(if known {
                "This spellbook is too faint to be read any more."
            } else {
                "This spellbook is too faint to read even once."
            });
            book_type = SPE_BLANK_PAPER;
            self.objects.get_mut(book).kind = book_type;
            let n = self.rng.below(studied);
            self.objects.get_mut(book).use_count = n;
        } else if known {
            let how = if self.hero_extras.spellbook[i].retention != 0 {
                "keener"
            } else {
                "restored"
            };
            self.your(&format!("knowledge of {spell_name} is {how}."));
            self.hero_extras.spellbook[i].retention = KEEN + 1;
            self.objects.get_mut(book).use_count += 1;
            self.exercise(A_WIS, true);
        } else {
            self.hero_extras.spellbook[i] = KnownSpell {
                id: book_type,
                level: self.catalog.object_types.types[book_type.index()]
                    .spell_level()
                    .into(),
                retention: KEEN + 1,
            };
            self.objects.get_mut(book).use_count += 1;
            if i == 0 {
                self.you(&format!("learn {spell_name}."));
            } else {
                let letter = char::from(spell_letter(i));
                self.you(&format!(
                    "add {spell_name} to your repertoire, as '{letter}'."
                ));
            }
        }
        self.make_known(book_type);
        if faded {
            self.update_inventory();
        }
        if self.objects.get(book).cursed && self.cursed_book(book) {
            self.use_up(book);
        } else {
            self.charge_for_use(book, false);
        }
        self.context.forget_book();
        0
    }

    /// Reads spellbook `book`: whether that takes time.
    /// C: spell.c:study_book()
    pub(crate) fn study_book(&mut self, book: ObjectId) -> bool {
        let book_type = self.objects.get(book).kind;
        let object_class = self.catalog.object_types.types[book_type.index()];
        let level = i32::from(object_class.spell_level());
        let confused = self.hero.confusion();
        let continuing = self.context.action.spellbook.delay != 0
            && self.context.action.spellbook.book == Some(book);
        let dull = self.catalog.object_types.description(book_type.index()) == Some("dull");
        if !confused && !self.hero.has_property(SLEEP_RES) && dull {
            let mut dullness = self.rng.roll(25) - i32::from(self.current_attribute(A_WIS));
            if continuing {
                dullness -= self.rng.roll(level);
            }
            if dullness > 0 {
                let eyes = crate::object::names::grammar::plural(
                    self.hero
                        .body_part(&self.catalog, crate::monster::body_parts::EYE),
                );
                self.print_message(&format!(
                    "This book is so dull that you can't keep your {eyes} open."
                ));
                dullness += self.rng.roll(2 * level);
                self.fall_asleep(-dullness, true);
                return true;
            }
        }
        if continuing && !confused && book_type != SPE_BLANK_PAPER {
            let what = if book_type == SPE_NOVEL {
                "read the novel"
            } else {
                "memorize the spell"
            };
            self.you(&format!("continue your efforts to {what}."));
        } else {
            if book_type == SPE_BLANK_PAPER {
                self.print_message("This spellbook is all blank.");
                self.make_known(book_type);
                return true;
            }
            if book_type == SPE_NOVEL {
                self.read_novel(book);
                return true;
            }
            let delay = i32::from(object_class.delay);
            self.context.action.spellbook.delay = match level {
                1 | 2 => -delay,
                3 | 4 => -(level - 1) * delay,
                5 | 6 => -level * delay,
                7 => -8 * delay,
                // Only a damaged file gives a spellbook another level.
                _ => {
                    self.impossible(&format!(
                        "Unknown spellbook level {level}, book {};",
                        book_type.0
                    ));
                    return false;
                }
            } as i8;
            let known = self.hero_extras.spell_index(book_type);
            if known.is_some_and(|i| self.hero_extras.spellbook[i].retention > KEEN / 10) {
                let name = self.catalog.spell_name(book_type);
                self.you(&format!("know \"{name}\" quite well already."));
                self.make_known(book_type);
                if self.ask_yes_or_no("Refresh your memory anyway?") == b'n' {
                    return false;
                }
            }
            self.objects.get_mut(book).in_use = true;
            let mut too_hard = false;
            let o = self.objects.get(book);
            if !o.blessed && book_type != SPE_BOOK_OF_THE_DEAD {
                if o.cursed {
                    too_hard = true;
                } else {
                    let lenses = self
                        .hero_extras
                        .worn
                        .blindfold
                        .is_some_and(|b| self.objects.get(b).kind == LENSES);
                    let read_ability = i32::from(self.current_attribute(A_INT))
                        + 4
                        + self.hero.experience_level / 2
                        - 2 * level
                        + if lenses { 2 } else { 0 };
                    if self.hero_extras.role.species == PM_WIZARD && read_ability < 20 && !confused
                    {
                        let very = if read_ability < 12 { "very " } else { "" };
                        let query =
                            format!("This spellbook is {very}difficult to comprehend.  Continue?");
                        if self.ask_yes_or_no(&query) != b'y' {
                            self.objects.get_mut(book).in_use = false;
                            return true;
                        }
                    }
                    too_hard = self.rng.roll(20) > read_ability;
                }
            }
            if too_hard {
                let gone = self.cursed_book(book);
                self.lose_study_time();
                if gone || self.rng.below(3) == 0 {
                    if !gone {
                        self.print_message_the("spellbook crumbles to dust!");
                    }
                    self.try_call(book);
                    self.use_up(book);
                } else {
                    self.objects.get_mut(book).in_use = false;
                }
                return true;
            }
            if confused {
                if !self.confused_book(book) {
                    self.objects.get_mut(book).in_use = false;
                }
                self.lose_study_time();
                return true;
            }
            self.objects.get_mut(book).in_use = false;
            let verb = if book_type == SPE_BOOK_OF_THE_DEAD {
                "recite"
            } else {
                "memorize"
            };
            self.you(&format!("begin to {verb} the runes."));
        }
        self.context.action.spellbook.book = Some(book);
        self.context.action.spellbook.book_id = self.objects.get(book).id;
        self.context
            .set_occupation(OccupationAction::Learn, "studying", 0);
        true
    }

    /// The hero forgets some spells.
    /// C: spell.c:losespells()
    pub(crate) fn lose_spells(&mut self) {
        self.context.forget_book();
        let n = self.hero_extras.spell_count() as i32;
        let mut bolt_index = self.rng.below(n + 1);
        if self.hero.confusion() {
            bolt_index = bolt_index.max(self.rng.below(n + 1));
        }
        let luck = self.luck();
        if bolt_index > 1 && self.rng.luck_adjusted(7, luck) == 0 {
            bolt_index = self.rng.roll(bolt_index);
        }
        let mut i = 0;
        while bolt_index > 0 {
            if self.rng.below(n - i) < bolt_index {
                self.hero_extras.spellbook[i as usize].retention = 0;
                self.exercise(A_WIS, false);
                bolt_index -= 1;
            }
            i += 1;
        }
    }
}

impl Catalog {
    /// What spell type `object_type` is called.
    fn spell_name(&self, object_type: ObjectTypeId) -> &'static str {
        self.object_types.types[object_type.index()]
            .name
            .unwrap_or_default()
    }
}

impl Context {
    /// The hero is no longer reading a book.
    fn forget_book(&mut self) {
        self.action.spellbook.book = None;
        self.action.spellbook.book_id = 0;
    }
}

/// How well the hero knows a spell.
/// C: spe_Unknown, spe_Fresh, spe_GoingStale, spe_Forgotten
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SpellKnowledge {
    Unknown,
    Fresh,
    GoingStale,
    Forgotten,
}

// Casting.
impl Game {
    /// The hero learns the spell of book type `object_type` without a book, or
    /// relearns it: its letter, if that does anything.
    /// C: spell.c:force_learn_spell()
    pub(super) fn learn_spell_at_once(&mut self, object_type: ObjectTypeId) -> Option<u8> {
        if matches!(object_type, SPE_BLANK_PAPER | SPE_BOOK_OF_THE_DEAD)
            || self.hero_extras.spell_knowledge(object_type) == SpellKnowledge::Fresh
        {
            return None;
        }
        let i = self
            .hero_extras
            .spell_index(object_type)
            .unwrap_or_else(|| self.hero_extras.spell_count());
        if i >= self.hero_extras.spellbook.len() {
            self.impossible("Too many spells memorized");
            return None;
        }
        self.hero_extras.spellbook[i] = KnownSpell {
            id: object_type,
            level: self.catalog.object_types.types[object_type.index()]
                .spell_level()
                .into(),
            retention: KEEN, // Set spl_book[i].sp_know to KEEN.
        };
        Some(spell_letter(i))
    }

    /// Whether the hero cannot cast anything now.
    /// C: spell.c:rejectcasting()
    fn reject_casting(&mut self) -> bool {
        if self.hero.stunned() {
            self.you("are too impaired to cast a spell.");
            true
        } else if !self.can_chant(crate::monster::traits::Creature::Hero) {
            self.you("are unable to chant the incantation.");
            true
        } else if !self.freehand()
            && !self
                .hero_extras
                .worn
                .weapon
                .is_some_and(|w| self.objects.get(w).kind == QUARTERSTAFF)
        {
            self.your("arms are not free to cast!");
            true
        } else {
            false
        }
    }

    /// The spell the player picks to cast.
    /// C: spell.c:getspell()
    fn get_spell(&mut self) -> Option<usize> {
        let spell_count = self.hero_extras.spell_count();
        if spell_count == 0 {
            self.you("don't know any spells right now.");
            return None;
        }
        if self.reject_casting() {
            return None;
        }
        match self.context.pop_queued_command() {
            Some(QueuedCommand::Key(key)) => {
                return spell_letter_to_index(key).filter(|&i| i < spell_count);
            }
            Some(_) => return None,
            None => {}
        }
        if self.flags.menu_style == crate::flags::MENU_TRADITIONAL
            && let Some(chosen) = self.ask_spell_letter(spell_count)
        {
            return chosen;
        }
        let order: Vec<usize> = (0..MAXSPELL).collect();
        match self.spell_menu("Choose which spell to cast", SpellMenu::Cast, &order) {
            Some(SpellPick::Spell(i)) => Some(i),
            _ => None,
        }
    }

    /// Asks which spell to cast by its letter: `Some(None)` if the player
    /// gives up, `None` if they want a menu.
    /// C: spell.c:getspell()
    fn ask_spell_letter(&mut self, count: usize) -> Option<Option<usize>> {
        let last = char::from(spell_letter(count - 1));
        let letters = match count {
            1 => "a".to_owned(),
            2..=26 => format!("a-{last}"),
            27 => "a-zA".to_owned(),
            _ => format!("a-zA-{last}"),
        };
        let query = format!("Cast which spell? [{letters} *?]");
        for _ in 0..10 {
            match self.ask_yes_no(&query, "", 0, true) {
                b'*' | b'?' => return None,
                b' ' | b'\r' | b'\n' | 0x1b | 0 => {
                    self.print_message("Never mind.");
                    return Some(None);
                }
                letter => {
                    if let Some(at) = spell_letter_to_index(letter).filter(|&at| at < count) {
                        return Some(Some(at));
                    }
                    self.you("don't know that spell.");
                }
            }
        }
        self.print_message("That's enough tries.");
        Some(None)
    }

    /// The `Z` command.
    /// C: spell.c:docast()
    pub(crate) fn cast_command(&mut self) -> CommandResult {
        let Some(spell) = self.get_spell() else {
            return CommandResult::FAIL;
        };
        self.context
            .loop_state
            .repeat_queue
            .push_back(QueuedCommand::Key(spell_letter(spell)));
        let object_type = self.hero_extras.spellbook[spell].id;
        self.spell_effects(object_type, false)
    }

    /// C: spell.c:spelltypemnemonic()
    fn spell_type_mnemonic(&mut self, skill: SkillKind) -> &'static str {
        match skill {
            P_ATTACK_SPELL => "attack",
            P_HEALING_SPELL => "healing",
            P_DIVINATION_SPELL => "divination",
            P_ENCHANTMENT_SPELL => "enchantment",
            P_CLERIC_SPELL => "clerical",
            P_ESCAPE_SPELL => "escape",
            P_MATTER_SPELL => "matter",
            _ => {
                self.impossible(&format!("Unknown spell skill, {};", skill.0));
                ""
            }
        }
    }

    /// The hero protects themselves.
    /// C: spell.c:cast_protection()
    fn cast_protection(&mut self) {
        let spell_protection = i32::from(self.hero.spell_protection);
        // The level's bits.
        let log_level = (u32::BITS - (self.hero.experience_level as u32).leading_zeros()) as i32;
        let natural_armor = (10 - (i32::from(self.hero.armor_class) + spell_protection)) / 10;
        let gain = log_level - spell_protection / (4 - natural_armor.min(3));
        if gain <= 0 {
            self.your("skin feels warm for a moment.");
            return;
        }
        if !self.hero.blind() {
            let golden = self.hero.hallucination_color(&mut self.rng, Some("golden"));
            if spell_protection != 0 {
                self.print_message_the(&format!("{golden} haze around you becomes more dense."));
            } else {
                use crate::dungeon::level::Terrain;
                let terrain = self
                    .level
                    .terrain_at(self.hero.position.x, self.hero.position.y);
                let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
                let atmosphere = if let Some(engulfer) = engulfer {
                    let t = self.monsters.monster_type_of(&self.catalog, engulfer);
                    if t.index == i32::from(PM_FOG_CLOUD.0) {
                        "mist"
                    } else if t.is_whirly() {
                        "maelstrom"
                    } else if t.enfolds() {
                        "folds"
                    } else if t.is_animal() {
                        "maw"
                    } else {
                        "ooze"
                    }
                } else if self.hero.underwater {
                    self.hero
                        .hallucination_liquid(&self.program, &mut self.rng, "water")
                } else if terrain == Terrain::Cloud {
                    "cloud"
                } else if self.level.is_tree(terrain) {
                    "vegetation"
                } else if terrain <= Terrain::DrawbridgeWall {
                    "stone"
                } else {
                    "air"
                };
                let golden = an(golden);
                self.print_message_the(&format!(
                    "{atmosphere} around you begins to shimmer with {golden} haze."
                ));
            }
        }
        self.hero.spell_protection = (spell_protection + gain) as _;
        let expert = self.hero.spell_skill(&self.catalog, SPE_PROTECTION) == i32::from(P_EXPERT);
        self.hero.spell_protection_period = if expert { 20 } else { 10 };
        if self.hero.spell_protection_timeout == 0 {
            self.hero.spell_protection_timeout = self.hero.spell_protection_period;
        }
        self.find_armor_class();
    }

    /// Casting a forgotten spell goes wrong.
    /// C: spell.c:spell_backfire()
    fn spell_backfire(&mut self, spell: usize) {
        let duration = i64::from((self.hero_extras.spellbook[spell].level + 1) * 3);
        let (stun, confusion) = match self.rng.below(10) {
            0..=3 => (0, duration),
            4..=6 => (duration / 3, 2 * duration / 3),
            7 | 8 => (2 * duration / 3, duration / 3),
            _ => (duration, 0),
        };
        // C does the greater first.
        let confuse = |g: &mut Game| {
            if confusion != 0 {
                let n = g.hero.intrinsic_timeout_of(CONFUSION) + confusion;
                g.make_confused(n, false);
            }
        };
        if confusion >= stun {
            confuse(self);
        }
        if stun != 0 {
            let n = self.hero.intrinsic_timeout_of(STUNNED) + stun;
            self.make_stunned(n, false);
        }
        if confusion < stun {
            confuse(self);
        }
    }

    /// Whether spell `spell` can be cast: the energy it takes, or what
    /// the failed attempt comes to (C `ECMD_*`).
    /// C: spell.c:spelleffects_check()
    /// C macro: spell.h:SPELL_LEV_PW()
    fn spell_effects_check(&mut self, spell: usize) -> Result<i32, CommandResult> {
        let confused = self.hero.confusion();
        if self.reject_casting() {
            return Err(CommandResult::OK);
        }
        let KnownSpell {
            id: sp_id,
            level: spell_level,
            retention: sp_know,
        } = self.hero_extras.spellbook[spell];
        let energy = i32::from(spell_level) * 5;
        if sp_know <= 0 {
            self.your("knowledge of this spell is twisted.");
            self.print_message("It invokes nightmarish images in your mind...");
            self.spell_backfire(spell);
            let n = self.rng.roll(energy);
            self.hero.energy = (self.hero.energy - n).max(0);
            self.display.state.update_status = true;
            return Err(CommandResult::TIME);
        } else if sp_know <= KEEN / 200 {
            self.you("strain to recall the spell.");
        } else if sp_know <= KEEN / 40 {
            self.you("have difficulty remembering the spell.");
        } else if sp_know <= KEEN / 20 {
            self.your("knowledge of this spell is growing faint.");
        } else if sp_know <= KEEN / 10 {
            self.your("recall of this spell is gradually fading.");
        }
        if self.hero.nutrition <= 10 && sp_id != SPE_DETECT_FOOD {
            self.you("are too hungry to cast that spell.");
            return Err(CommandResult::OK);
        }
        if self.current_attribute(A_STR) < 4 && sp_id != SPE_RESTORE_ABILITY {
            self.you("lack the strength to cast spells.");
            return Err(CommandResult::OK);
        }
        if self.check_capacity(Some(
            "Your concentration falters while carrying so much stuff.",
        )) {
            return Err(CommandResult::TIME);
        }
        // With the Amulet, time is used even if the spell isn't cast.
        let mut result = CommandResult::OK;
        if self.hero.special_items.amulet && self.hero.energy >= energy {
            self.you_feel("the amulet draining your energy away.");
            let drained = self.rng.roll(2 * energy);
            self.hero.energy = (self.hero.energy - drained).max(0);
            self.display.state.update_status = true;
            result = CommandResult::TIME;
        }
        if energy > self.hero.energy {
            let when = if self.hero.energy < self.hero.max_energy {
                ""
            } else if energy > self.hero.peak_energy {
                " yet"
            } else {
                " anymore"
            };
            self.you(&format!(
                "don't have enough energy to cast that spell{when}."
            ));
            return Err(result);
        }
        if sp_id != SPE_DETECT_FOOD {
            let intelligence = if self.hero_extras.role.species == PM_WIZARD {
                self.current_attribute(A_INT)
            } else {
                10
            };
            let hunger = match intelligence {
                17..=25 => 0,
                16 => energy * 2 / 4,
                15 => energy * 2 / 2,
                _ => energy * 2,
            };
            // Not quite into fainting.
            self.more_hungry(hunger.min(self.hero.nutrition - 3));
        }
        let chance = self.percent_success(spell);
        if confused || self.rng.roll(100) > chance {
            self.you("fail to cast the spell correctly.");
            self.hero.energy -= energy / 2;
            self.display.state.update_status = true;
            return Err(CommandResult::TIME);
        }
        Ok(energy)
    }

    /// Whether a spell can be centered on (`x`, `y`).
    /// C: spell.c:can_center_spell_location()
    fn can_center_spell(&self, x: i16, y: i16) -> bool {
        let hero = self.hero.position;
        nethack_data::support::util::chebyshev_distance(hero, Coord { x, y }) <= 10
            && crate::dungeon::level::is_on_map(x, y)
            && self.display.vision.can_see_location(x, y)
            && self.level.terrain_at(x, y) > crate::dungeon::level::Terrain::DrawbridgeWall
    }

    /// Marks where a spell can be centered, or stops marking it.
    /// C: spell.c:display_spell_target_positions()
    fn display_spell_target_positions(&mut self, on: bool) {
        if !on {
            self.temporary_glyph_at(crate::display::DISP_END, 0);
            return;
        }
        let glyph = self.topology.map_symbol_glyph(&self.hero, S_goodpos);
        self.temporary_glyph_at(crate::display::DISP_BEAM, glyph as i16);
        let hero = self.hero.position;
        for x in hero.x - 10..=hero.x + 10 {
            for y in hero.y - 10..=hero.y + 10 {
                if !self.hero.is_at(x, y) && self.can_center_spell(x, y) {
                    self.temporary_glyph_at(x, y);
                }
            }
        }
    }

    /// The player picks where a spell explodes, which is left in the hero's
    /// direction: whether it gets there.
    /// C: spell.c:throwspell()
    /// C: spell.c:spell_aim_step()
    fn aim_spell(&mut self) -> bool {
        use crate::dungeon::level::Terrain;
        if self.hero.underwater {
            self.print_message("You're joking!  In this weather?");
            return false;
        }
        if self.topology.is_water_plane(self.hero.level) {
            self.you("had better wait for the sun to come out.");
            return false;
        }
        self.print_message("Where do you want to cast the spell?");
        let hero = self.hero.position;
        let mut center = hero;
        self.set_position_highlight(
            Some(Game::display_spell_target_positions),
            Some(Game::can_center_spell),
        );
        if self.get_position(&mut center, true, Some("the desired position")) < 0 {
            return false; // User pressed ESC.
        }
        // Discard any autodescribe feedback.
        let messages = self.interface.windows.message;
        self.clear_window(messages);
        // The number of moves from hero to where the spell drops.
        let (x, y) = (center.x, center.y);
        if nethack_data::support::util::chebyshev_distance(hero, Coord { x, y }) > 10 {
            self.print_message_the("spell dissipates over the distance!");
            return false;
        }
        if self.hero.swallowed {
            self.print_message_the("spell is cut short!");
            self.exercise(A_WIS, false); // What were you THINKING!
            (self.hero.dx, self.hero.dy) = (0, 0);
            return true;
        }
        let unseen = center != hero
            && !self.display.vision.can_see_location(x, y)
            && !self
                .level
                .monster_at_position(x, y)
                .is_some_and(|m| self.can_spot_monster(m));
        if unseen || self.level.terrain_at(x, y) <= Terrain::DrawbridgeWall {
            self.your("mind fails to lock onto that location!");
            return false;
        }
        // Stop at what blocks it on the way.
        use crate::dungeon::level::D_ISOPEN;
        let reached = crate::hero::hurtling::walk_path(hero, center, |x, y| {
            crate::dungeon::level::is_on_map(x, y)
                && (crate::action::zap::zap_position(self.level.terrain_at(x, y))
                    || (self.level.terrain_at(x, y) == Terrain::Door
                        && self.level.door_flags_at(x, y) & D_ISOPEN != 0))
        });
        let center = reached.unwrap_or(center);
        (self.hero.dx, self.hero.dy) = (center.x.into(), center.y.into());
        true
    }

    /// Spell `pseudo`, a fireball or cone of cold by a skilled caster, explodes
    /// a few times around the place in the hero's direction.
    /// C: spell.c:spelleffects(), for SPE_FIREBALL and SPE_CONE_OF_COLD
    fn spell_explodes_around(&mut self, pseudo: ObjectId) {
        use crate::combat::explosions::{BlastLook, BlastSource};
        let kind = self.objects.get(pseudo).kind;
        let (center_x, center_y) = (self.hero.dx, self.hero.dy);
        let look = if kind == SPE_CONE_OF_COLD {
            BlastLook::Frosty
        } else {
            BlastLook::Fiery
        };
        for _ in 0..self.rng.roll(8) + 1 {
            if (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
                let damage = self.zap_yourself(pseudo, true);
                if damage != 0 {
                    let him = if self.flags.female { "her" } else { "him" };
                    let story = format!("zapped {him}self with a spell");
                    self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
                }
            } else {
                let damage = self.spell_damage_with_bonus(self.hero.experience_level / 2 + 1);
                let (x, y) = (self.hero.dx as i16, self.hero.dy as i16);
                let ray = i32::from(kind.0 - SPE_MAGIC_MISSILE.0) + 10;

                self.explode(x, y, ray, damage, BlastSource::Magic, look, false);
            }
            self.hero.dx = center_x + self.rng.roll(3) - 2;
            self.hero.dy = center_y + self.rng.roll(3) - 2;
            let (x, y) = (self.hero.dx as i16, self.hero.dy as i16);
            if !crate::dungeon::level::is_on_map(x, y)
                || !self.display.vision.can_see_location(x, y)
                || self.level.terrain_at(x, y) <= crate::dungeon::level::Terrain::DrawbridgeWall
                || self.hero.swallowed
            {
                // Spell is reflected back to center.
                (self.hero.dx, self.hero.dy) = (center_x, center_y);
            }
        }
    }

    /// Casts spell type `object_type`, which the hero knows, at themselves if
    /// `at_hero`.
    /// C: spell.c:spelleffects()
    pub(crate) fn spell_effects(
        &mut self,
        object_type: ObjectTypeId,
        at_hero: bool,
    ) -> CommandResult {
        let Some(spell) = self.hero_extras.spell_index(object_type) else {
            return CommandResult::OK;
        };
        let energy = match self.spell_effects_check(spell) {
            Ok(energy) => energy,
            Err(result) => return result,
        };
        let result = self.perform_spell(object_type, at_hero, energy);
        // Gain skill for successful cast.
        let skill = self.catalog.spell_skill_type(object_type);
        let level = self.hero_extras.spellbook[spell].level;
        self.use_skill(skill, level.into());
        result
    }

    /// Casts spell type `object_type`, for so much `energy`, whether or not
    /// the hero knows it.
    /// C: spell.c:spelleffects()
    pub(crate) fn perform_spell(
        &mut self,
        object_type: ObjectTypeId,
        at_hero: bool,
        energy: i32,
    ) -> CommandResult {
        self.hero.energy -= energy;
        self.display.state.update_status = true;
        self.exercise(A_WIS, true);
        // An object for the spell to act through.
        let pseudo = self.make_object(object_type, false, false);
        let o = self.objects.get_mut(pseudo);
        o.blessed = false;
        o.cursed = false;
        o.quantity = 20;
        let role_skill = self.hero.spell_skill(&self.catalog, object_type);
        let skilled = role_skill >= i32::from(P_SKILLED);
        match object_type {
            SPE_FIREBALL | SPE_CONE_OF_COLD if skilled => {
                if self.aim_spell() {
                    self.spell_explodes_around(pseudo);
                }
            }
            SPE_FIREBALL | SPE_CONE_OF_COLD | SPE_FORCE_BOLT | SPE_SLEEP | SPE_MAGIC_MISSILE
            | SPE_KNOCK | SPE_SLOW_MONSTER | SPE_WIZARD_LOCK | SPE_DIG | SPE_TURN_UNDEAD
            | SPE_POLYMORPH | SPE_TELEPORT_AWAY | SPE_CANCELLATION | SPE_FINGER_OF_DEATH
            | SPE_LIGHT | SPE_DETECT_UNSEEN | SPE_HEALING | SPE_EXTRA_HEALING | SPE_DRAIN_LIFE
            | SPE_STONE_TO_FLESH => {
                if skilled && matches!(object_type, SPE_HEALING | SPE_EXTRA_HEALING) {
                    self.objects.get_mut(pseudo).blessed = true;
                }
                self.zap_spell(pseudo, at_hero);
                self.update_inventory();
            }
            SPE_REMOVE_CURSE | SPE_CONFUSE_MONSTER | SPE_DETECT_FOOD | SPE_CAUSE_FEAR
            | SPE_IDENTIFY | SPE_CHARM_MONSTER | SPE_MAGIC_MAPPING | SPE_CREATE_MONSTER => {
                if skilled && !matches!(object_type, SPE_MAGIC_MAPPING | SPE_CREATE_MONSTER) {
                    self.objects.get_mut(pseudo).blessed = true;
                }
                self.scroll_effects(pseudo);
            }
            SPE_HASTE_SELF | SPE_DETECT_TREASURE | SPE_DETECT_MONSTERS | SPE_LEVITATION
            | SPE_RESTORE_ABILITY | SPE_INVISIBILITY => {
                if skilled && object_type != SPE_INVISIBILITY {
                    self.objects.get_mut(pseudo).blessed = true;
                }
                self.spell_potion(pseudo);
            }
            SPE_CURE_BLINDNESS => self.heal_up(0, 0, false, true),
            SPE_CURE_SICKNESS => {
                let was_sick = self.hero.properties[SICK].intrinsic != 0;
                let was_slimed = self.hero.properties[SLIMED].intrinsic != 0;
                // Cure conditions (which updates status) before feedback.
                self.heal_up(0, 0, true, false);
                if was_sick || !was_slimed {
                    let how = if was_sick { "no longer" } else { "not" };
                    self.you(&format!("are {how} ill."));
                }
                if was_slimed {
                    self.make_slimed(0, Some("The slime disappears!"));
                }
            }
            SPE_CREATE_FAMILIAR => {
                let at = self.hero.position;
                self.make_familiar(None, at.x, at.y, false);
            }
            SPE_CLAIRVOYANCE => {
                if self.hero.properties[CLAIRVOYANT].blocked.is_empty() {
                    self.map_vicinity(Some(pseudo));
                } else if self
                    .hero_extras
                    .worn
                    .helmet
                    .is_some_and(|h| self.objects.get(h).kind == CORNUTHAUM)
                {
                    let head = self.hero.body_part(&self.catalog, HEAD);
                    self.you(&format!("sense a pointy hat on top of your {head}."));
                }
            }
            SPE_PROTECTION => self.cast_protection(),
            SPE_JUMPING => {
                if !self.jump(role_skill.max(1)).contains(CommandResult::TIME) {
                    self.print_message("Nothing happens.");
                }
            }
            SPE_CHAIN_LIGHTNING => self.cast_chain_lightning(),
            _ => unreachable!(
                "Unknown spell {} attempted.; C reports it with impossible()",
                object_type.0
            ),
        }
        self.delete_object(pseudo, None);
        CommandResult::TIME
    }

    /// Chain lightning spreads from the hero.
    /// C: spell.c:cast_chain_lightning()
    /// C: spell.c:propagate_chain_lightning()
    fn cast_chain_lightning(&mut self) {
        const CHAIN_LIGHTNING_LIMIT: usize = 100;
        /// A bolt, with where it is going.
        /// C: struct chain_lightning_zap
        #[derive(Clone, Copy)]
        struct ChainLightningBolt {
            /// C: dir
            direction: usize,
            x: i16,
            y: i16,
            strength: u8,
        }
        if self.hero.swallowed {
            return;
        }
        const ZT_LIGHTNING: i32 = 5;
        let beam = if self.hero.hallucination() {
            self.rng.below_on_display_rng(6)
        } else {
            ZT_LIGHTNING
        };
        let propagate = |g: &mut Game,
                         q: &mut Vec<ChainLightningBolt>,
                         mut zap: ChainLightningBolt| {
            let (dx, dy) = (
                crate::command::XDIR[zap.direction],
                crate::command::YDIR[zap.direction],
            );
            zap.x += i16::from(dx);
            zap.y += i16::from(dy);
            if q.len() >= CHAIN_LIGHTNING_LIMIT || !crate::dungeon::level::is_on_map(zap.x, zap.y) {
                return;
            }
            let terrain = g.level.terrain_at(zap.x, zap.y);
            let open = terrain > Terrain::Door
                || (terrain == Terrain::Door && !g.level.closed_door(zap.x, zap.y))
                || matches!(
                    terrain,
                    Terrain::Pool | Terrain::Moat | Terrain::DrawbridgeUp | Terrain::LavaPool
                );
            if !open {
                return;
            }
            let monster = g.level.monster_at_position(zap.x, zap.y);
            if let Some(monster) = monster {
                // Chain lightning avoids peaceful and tame monsters.
                if g.monsters.get(monster).peaceful {
                    return;
                }
                // When hitting a monster that isn't resistant, it regains
                // all its power, allowing it to chain to other monsters;
                // upon hitting a shock-resistant monster it can't continue
                // any further, but still hits it to show the shield effect.
                let victim = crate::monster::traits::Creature::Monster(monster);
                let resists = g.resists_shock(victim) || g.is_defended(victim, AD_ELEC);
                zap.strength = if resists { 0 } else { 3 };
            }
            if (monster.is_none() && zap.strength == 0)
                || q.iter().any(|z| (z.x, z.y) == (zap.x, zap.y))
            {
                return;
            }
            q.push(zap);
            let glyph = crate::display::zap_direction_glyph(dx.into(), dy.into(), beam);
            g.temporary_glyph_at(crate::display::DISP_CHANGE, glyph as i16);
            g.temporary_glyph_at(zap.x, zap.y);
        };
        let glyph = crate::display::zap_direction_glyph(0, 1, beam);
        self.temporary_glyph_at(crate::display::DISP_BEAM, glyph as i16);
        let mut q = Vec::new();
        let Coord { x, y } = self.hero.position;
        for aim in 0..8 {
            let strength = 2;
            propagate(
                self,
                &mut q,
                ChainLightningBolt {
                    direction: aim,
                    x,
                    y,
                    strength,
                },
            );
        }
        self.window.delay_output();
        let mut head = 0;
        while head < q.len() {
            let tail = q.len();
            while head < tail {
                let mut zap = q[head];
                head += 1;
                if let Some(monster) = self.level.monster_at_position(zap.x, zap.y) {
                    self.lightning_hits_monster(monster, Coord { x: zap.x, y: zap.y });
                }
                if zap.strength == 0 {
                    continue; // Happens upon hitting a shock-resistant monster.
                }
                zap.strength -= 1;
                propagate(self, &mut q, zap);
                // To the sides, it only goes on from a monster, with as much
                // strength as forwards.
                if zap.strength < 2 {
                    zap.strength = 0;
                } else if self.hero.energy > 0 {
                    self.hero.energy -= 1;
                }
                for turn in [7, 1] {
                    let aim = (zap.direction + turn) % 8;
                    propagate(
                        self,
                        &mut q,
                        ChainLightningBolt {
                            direction: aim,
                            ..zap
                        },
                    );
                }
            }
            self.window.delay_output();
        }
        self.window.delay_output();
        self.window.delay_output();
        self.temporary_glyph_at(crate::display::DISP_END, 0);
    }

    /// The hero's chain lightning hits `monster` at `at`.
    /// C: spell.c:cast_chain_lightning()
    fn lightning_hits_monster(&mut self, monster: crate::game::MonsterId, at: Coord) {
        let Coord { x, y } = at;
        let at = self.context.projectile_position;
        let m = self.monsters.get(monster);
        self.context.not_on_head = m.position != (Coord { x: at.x, y: at.y });
        let damage = self.ray_burns_monster(monster, 15, 2);
        if damage != 0 {
            // Assume the hero can sense their spell hitting monsters, because
            // they can steer it away from peacefuls.
            if self.monsters.get(monster).is_dead() {
                self.hero_kills_monster(monster, crate::monster::death::XKILL_GIVEMSG);
            } else {
                let name = self.monster_name(monster);
                let end = crate::combat::monster_missiles::exclamation(damage);
                self.print_message(&format!("You shock {name}{end}"));
                if !self.can_see_monster(monster) && !self.context.not_on_head {
                    self.map_invisible(x, y);
                }
            }
        } else if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} resists."));
        }
        if !self.monsters.get(monster).is_dead() {
            // Other monsters don't see this as an attack on a peaceful one;
            // a hider comes out.
            let forced = std::mem::replace(&mut self.context.action.force_fight, true);
            self.wake_up(monster, false);
            self.context.action.force_fight = forced;
        }
    }

    /// The `+` command.
    /// C: spell.c:dovspell()
    pub(crate) fn view_spells_command(&mut self) -> CommandResult {
        if self.hero_extras.spell_count() == 0 {
            self.you("don't know any spells right now.");
            return CommandResult::OK;
        }
        // C's gs.spl_orderindx and gs.spl_sortmode, which only last as
        // long as this command.
        let mut order: Vec<usize> = (0..MAXSPELL).collect();
        let mut sort_mode = SORTBY_LETTER;
        while let Some(pick) = self.spell_menu("Currently known spells", SpellMenu::View, &order) {
            match pick {
                SpellPick::Sort => {
                    if let Some(choice) = self.spell_sort_menu(sort_mode) {
                        sort_mode = self
                            .hero_extras
                            .sort_spells(&self.catalog, choice, &mut order);
                    }
                }
                SpellPick::Spell(i) => {
                    let letter = char::from(spell_letter(i));
                    let prompt = format!("Reordering spells; swap '{letter}' with");
                    let Some(SpellPick::Spell(other)) =
                        self.spell_menu(&prompt, SpellMenu::Swap(i), &order)
                    else {
                        break;
                    };
                    self.hero_extras.spellbook.swap(i, other);
                }
            }
        }
        CommandResult::OK
    }

    /// Asks how to sort the spells, now in order `sort_mode`.
    /// C: spell.c:spellsortmenu()
    fn spell_sort_menu(&mut self, sort_mode: usize) -> Option<usize> {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        for (i, text) in SORT_CHOICES.iter().enumerate() {
            let mut let_ = b'a' + i as u8;
            if i == SORTRETAINORDER {
                let_ = b'z';
                self.add_menu_text(win, "");
            }
            let flags = if i == sort_mode {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_choice(win, let_, text, flags);
        }
        self.window
            .end_menu(win, Some("View known spells list sorted"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        // The blank line comes before the last.
        let choices: Vec<usize> = picks?.iter().map(|p| p.line.min(SORTRETAINORDER)).collect();
        match choices[..] {
            [] => None,
            [only] => Some(only),
            // The preselected choice stays picked beside a new one.
            [first, second, ..] if first == sort_mode => Some(second),
            [first, ..] => Some(first),
        }
    }

    /// Writes the hero's spells to the dumplog.
    /// C: spell.c:show_spells()
    pub(crate) fn dump_spells(&mut self) {
        if self.hero_extras.spell_count() == 0 {
            self.print_message("You didn't know any spells.");
            self.print_message_even_if_blank("");
            return;
        }
        self.print_message("Spells:");
        let order: Vec<usize> = (0..MAXSPELL).collect();
        self.spell_menu("", SpellMenu::Dump, &order);
    }

    /// Lists the hero's spells in `order`, for the player to pick one.
    /// C: spell.c:dospellmenu()
    fn spell_menu(&mut self, prompt: &str, what: SpellMenu, order: &[usize]) -> Option<SpellPick> {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let has_tabs = self.options.instance_flags.menu_tab_sep;
        let separator = if has_tabs { '\t' } else { ' ' };
        // Where a letter would go.
        let indent = if what == SpellMenu::Dump { "" } else { "    " };
        let mut heading = format!(
            "{indent}{:<20} Level {:<12} Fail Retention",
            "Name", "Category"
        );
        if has_tabs {
            heading = "Name\tLevel\tCategory\tFail\tRetention".to_owned();
        }
        if self.options.wizard_mode {
            heading.push_str(&format!("{separator}{:>6}", "turns"));
        }
        self.add_menu_heading(win, &heading);
        let n = self.hero_extras.spell_count();
        for (position, &i) in order[..n].iter().enumerate() {
            let KnownSpell {
                id: sp_id,
                level: spell_level,
                ..
            } = self.hero_extras.spellbook[i];
            let mnemonic = self.spell_type_mnemonic(self.catalog.spell_skill_type(sp_id));
            let name = self.catalog.spell_name(sp_id);
            let fails = 100 - self.percent_success(i);
            let retention = self.spell_retention(i);
            let mut line = if has_tabs {
                format!("{name}\t{spell_level}\t{mnemonic}\t{fails}%\t{retention}")
            } else {
                format!("{name:<20}  {spell_level:2}   {mnemonic:<12} {fails:3}% {retention:>9}")
            };
            if self.options.wizard_mode {
                // UB-064, bug-compatible with C: in sorted order, these are the
                // turns of another spell.
                let turns = self.hero_extras.spellbook[position].retention;
                line.push_str(&format!("{separator}{turns:6}"));
            }
            let flags = if what == SpellMenu::Swap(i) {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_choice(win, spell_letter(i), &line, flags);
        }
        let mut how = PICK_ONE;
        if what == SpellMenu::View {
            if n == 1 {
                how = PICK_NONE;
            } else {
                self.add_choice(win, b'+', "[sort spells]", MENU_ITEMFLAGS_NONE);
            }
        }
        self.window.end_menu(win, Some(prompt));
        let picks = self.select_menu(win, how);
        self.destroy_window(win);
        let picks: Vec<SpellPick> = picks
            .unwrap_or_default()
            .iter()
            .map(|p| {
                // The first line is the heading.
                order[..n]
                    .get(p.line - 1)
                    .map_or(SpellPick::Sort, |&i| SpellPick::Spell(i))
            })
            .collect();
        match (what, &picks[..]) {
            (SpellMenu::Swap(i), []) => Some(SpellPick::Spell(i)),
            (_, []) => None,
            (SpellMenu::Swap(i), [first, rest @ ..]) if *first == SpellPick::Spell(i) => {
                rest.first().copied()
            }
            (_, [first, ..]) => Some(*first),
        }
    }

    /// The percent chance of casting spell `spell`.
    /// C: spell.c:percent_success()
    fn percent_success(&self, spell: usize) -> i32 {
        const UARMHBON: i32 = 4;
        const UARMGBON: i32 = 6;
        const UARMFBON: i32 = 2;
        let KnownSpell {
            id: sp_id,
            level: spell_level,
            ..
        } = self.hero_extras.spellbook[spell];
        let spell_level = i32::from(spell_level);
        let role = &self.hero_extras.role;
        let w = &self.hero_extras.worn;
        let paladin_bonus =
            role.species == PM_KNIGHT && self.catalog.spell_skill_type(sp_id) == P_CLERIC_SPELL;
        let metallic = |object: Option<ObjectId>| {
            object.is_some_and(|o| {
                let object_type = self.objects.get(o).kind;
                (IRON..=MITHRIL)
                    .contains(&self.catalog.object_types.types[object_type.index()].material)
            })
        };
        let is = |object: Option<ObjectId>, object_type: ObjectTypeId| {
            object.is_some_and(|o| self.objects.get(o).kind == object_type)
        };
        let special = sp_id == ObjectTypeId(role.special_spell as i16);
        let mut caster_penalty = role.spell_base;
        if metallic(w.body_armor) && !paladin_bonus {
            caster_penalty += if is(w.cloak, ROBE) {
                role.spell_armor / 2
            } else {
                role.spell_armor
            };
        } else if is(w.cloak, ROBE) {
            caster_penalty -= role.spell_armor;
        }
        if w.shield.is_some() {
            caster_penalty += role.spell_shield;
        }
        if is(w.weapon, QUARTERSTAFF) {
            caster_penalty -= 3;
        }
        if !paladin_bonus {
            if metallic(w.helmet) {
                caster_penalty += UARMHBON;
            }
            if metallic(w.gloves) {
                caster_penalty += UARMGBON;
            }
            if metallic(w.boots) {
                caster_penalty += UARMFBON;
            }
        }
        if special {
            caster_penalty += role.special_spell_bonus;
        }
        if matches!(
            sp_id,
            SPE_HEALING
                | SPE_EXTRA_HEALING
                | SPE_CURE_BLINDNESS
                | SPE_CURE_SICKNESS
                | SPE_RESTORE_ABILITY
                | SPE_REMOVE_CURSE
        ) {
            caster_penalty += role.spell_heal;
        }
        caster_penalty = caster_penalty.min(20);
        let mut chance = 11 * i32::from(self.current_attribute(role.spell_attribute as usize)) / 2;
        let skill = self
            .hero
            .spell_skill(&self.catalog, sp_id)
            .max(i32::from(P_UNSKILLED))
            - 1;
        let difficulty = (spell_level - 1) * 4 - (skill * 6 + self.hero.experience_level / 3 + 1);
        if difficulty > 0 {
            chance -= nethack_data::support::util::integer_sqrt(900 * difficulty + 2000);
        } else if spell_level > 0 {
            // A spell without a level (blank paper) adds nothing.
            let learning = 15 * -difficulty / spell_level;
            chance += learning.min(20);
        }
        chance = chance.clamp(0, 120);
        let small = self.catalog.object_types.types[SMALL_SHIELD.index()].weight as i32;
        if w.shield
            .is_some_and(|s| self.objects.weight(&self.catalog, s) > small)
        {
            chance /= if special { 2 } else { 4 };
        }
        chance = chance * (20 - caster_penalty) / 15 - caster_penalty;
        chance.clamp(0, 100)
    }

    /// How well the hero remembers spell `spell`, as they can tell.
    /// C: spell.c:spellretention()
    fn spell_retention(&self, spell: usize) -> String {
        let KnownSpell {
            id: sp_id,
            retention: sp_know,
            ..
        } = self.hero_extras.spellbook[spell];
        if sp_know < 1 {
            return "(gone)".to_owned();
        }
        if sp_know >= KEEN {
            return "100%".to_owned();
        }
        let percent = (sp_know - 1) / (KEEN / 100) + 1;
        let skill = self.hero.spell_skill(&self.catalog, sp_id);
        let accuracy = if skill == i32::from(P_EXPERT) {
            2
        } else if skill == i32::from(P_SKILLED) {
            5
        } else if skill == i32::from(P_BASIC) {
            10
        } else {
            25
        };
        let percent = accuracy * ((percent - 1) / accuracy + 1);
        format!("{}%-{percent}%", percent - accuracy + 1)
    }
}

impl Hero {
    /// The skill level the hero has in spells like `object_type`.
    fn spell_skill(&self, catalog: &Catalog, object_type: ObjectTypeId) -> i32 {
        let skill = catalog.spell_skill_type(object_type);
        self.weapon_skills[skill.index()].skill.into()
    }
}

impl HeroExtras {
    /// Sorts the order spells are listed in, or the spells themselves:
    /// the sort mode after that.
    /// C: spell.c:sortspells()
    /// C: spell.c:spell_cmp()
    fn sort_spells(&mut self, catalog: &Catalog, sort_mode: usize, order: &mut [usize]) -> usize {
        let n = self.spell_count();
        if sort_mode == SORTBY_CURRENT || n < 2 {
            return sort_mode;
        }
        if sort_mode == SORTRETAINORDER {
            // C leaves the mode alone if nothing was sorted yet.
            if order.iter().enumerate().all(|(i, &o)| i == o) {
                return SORTRETAINORDER;
            }
            let book: Vec<KnownSpell> = order.iter().map(|&i| self.spellbook[i]).collect();
            for (i, spell) in book.into_iter().enumerate() {
                self.spellbook[i] = spell;
                order[i] = i;
            }
            return SORTBY_LETTER;
        }
        let key = |i: usize| {
            let object_type = self.spellbook[i].id;
            let object_class = &catalog.object_types.types[object_type.index()];
            let (level, skill) = (
                i32::from(object_class.spell_level()),
                i32::from(object_class.subtype),
            );
            let name = catalog.spell_name(object_type).to_ascii_lowercase();
            match sort_mode {
                SORTBY_LETTER => (i as i32, 0, String::new()),
                SORTBY_ALPHA => (0, 0, name),
                SORTBY_LVL_LO => (level, 0, name),
                SORTBY_LVL_HI => (-level, 0, name),
                SORTBY_SKL_AL => (skill, 0, name),
                SORTBY_SKL_LO => (skill, level, name),
                SORTBY_SKL_HI => (skill, -level, name),
                _ => unreachable!("the sort menu offers only these modes"),
            }
        };
        order[..n].sort_by_key(|&i| key(i));
        sort_mode
    }
}

impl Catalog {
    /// C: spell.c:spell_skilltype()
    pub(crate) fn spell_skill_type(&self, book_type: ObjectTypeId) -> SkillKind {
        SkillKind(self.object_types.types[book_type.index()].subtype)
    }
}

impl HeroExtras {
    /// How well the hero knows the spell of book type `object_type`.
    /// C: spell.c:known_spell()
    pub(super) fn spell_knowledge(&self, object_type: ObjectTypeId) -> SpellKnowledge {
        match self
            .spell_index(object_type)
            .map(|i| self.spellbook[i].retention)
        {
            None => SpellKnowledge::Unknown,
            Some(retention) if retention > KEEN / 10 => SpellKnowledge::Fresh,
            Some(1..) => SpellKnowledge::GoingStale,
            Some(_) => SpellKnowledge::Forgotten,
        }
    }

    /// Which of the hero's spells is type `object_type`.
    /// C: spell.c:spell_idx()
    pub(crate) fn spell_index(&self, object_type: ObjectTypeId) -> Option<usize> {
        (0..self.spell_count()).find(|&i| self.spellbook[i].id == object_type)
    }

    /// Spell knowledge fades a turn.
    /// C: spell.c:age_spells()
    pub(crate) fn age_spells(&mut self) {
        for spell in self
            .spellbook
            .iter_mut()
            .take(crate::hero::new_hero::MAXSPELL)
            .take_while(|s| s.id != crate::hero::new_hero::NO_SPELL)
        {
            if spell.retention != 0 {
                spell.retention -= 1;
            }
        }
    }

    /// How many spells the hero knows.
    /// C: spell.c:num_spells()
    pub(crate) fn spell_count(&self) -> usize {
        (0..MAXSPELL)
            .find(|&i| self.spellbook[i].id == NO_SPELL)
            .unwrap_or(MAXSPELL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's spell_let_to_idx() in spell.c: a to z are 0 to 25, A to Z 26 to
    /// 51, anything else none.
    #[test]
    fn spell_letters_index_the_spellbook() {
        for (letter, expected) in [
            (b'a', Some(0)),
            (b'z', Some(25)),
            (b'A', Some(26)),
            (b'Z', Some(51)),
            (b'0', None),
            (b'@', None),
            (b'[', None),
            (b'{', None),
        ] {
            assert_eq!(
                spell_letter_to_index(letter),
                expected,
                "{}",
                letter as char
            );
        }
    }

    /// C's num_spells(), spell_idx(), known_spell() and age_spells() in
    /// spell.c: the spellbook ends at the first empty entry; a spell is
    /// fresh above KEEN / 10 (2000), going stale above 0, else forgotten.
    #[test]
    fn spell_knowledge_fades_from_fresh_to_forgotten() {
        let spell = |id, retention| KnownSpell {
            id,
            level: 1,
            retention,
        };
        let mut extras = HeroExtras::default();
        extras.spellbook[0] = spell(SPE_FORCE_BOLT, 20000);
        extras.spellbook[1] = spell(SPE_HEALING, 2000);
        extras.spellbook[2] = spell(SPE_SLEEP, 1);
        extras.spellbook[3] = spell(SPE_LIGHT, 0);
        // Past the first empty entry nothing counts.
        extras.spellbook[5] = spell(SPE_DIG, 100);

        assert_eq!(extras.spell_count(), 4);
        assert_eq!(extras.spell_index(SPE_SLEEP), Some(2));
        assert_eq!(extras.spell_index(SPE_DIG), None);
        for (id, expected) in [
            (SPE_FORCE_BOLT, SpellKnowledge::Fresh),
            (SPE_HEALING, SpellKnowledge::GoingStale),
            (SPE_SLEEP, SpellKnowledge::GoingStale),
            (SPE_LIGHT, SpellKnowledge::Forgotten),
            (SPE_DIG, SpellKnowledge::Unknown),
        ] {
            assert_eq!(extras.spell_knowledge(id), expected, "{id:?}");
        }

        extras.age_spells();
        let retention: Vec<i32> = extras.spellbook[..6].iter().map(|s| s.retention).collect();
        assert_eq!(retention, [19999, 1999, 0, 0, 0, 100]);
        assert_eq!(extras.spell_knowledge(SPE_SLEEP), SpellKnowledge::Forgotten);
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from invent.c, pickup.c and worn.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Choosing objects without menus, as the `menustyle` options `traditional`
//! and `combination` do: the player types the classes of the objects, and is
//! then asked about each.
//!
//! C: invent.c
//! C: pickup.c

use crate::game::Game;
use crate::game::ObjectId;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::lua::obj::object_class_from_char;
use crate::object::ObjectStore;
use crate::object::inventory::SORTLOOT_INVLET;
use nethack_data::tables::DEF_OC_SYMS;
use nethack_data::tables::ids::*;

/// The choices that are no object classes: unpaid for, by curse state, and just
/// picked up.
const CATEGORIES: &[u8] = b"uBUCXP";

const ESCAPE: char = '\x1b';

/// What is being done with the objects.
/// C: the `word` and `fn` of ggetobj() and askchain()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Task {
    Drop,
    TakeOff,
    Identify,
    PutIn,
    TakeOut,
}

impl Task {
    pub(crate) fn verb(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::TakeOff => "take off",
            Self::Identify => "identify",
            Self::PutIn => "put in",
            Self::TakeOut => "take out",
        }
    }
}

/// What came of asking for classes of objects to do something with.
/// C: the result of ggetobj()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClassChoice {
    /// The objects were dealt with: how many, as the task counts them; below 0
    /// if the player quit or nothing suits.
    Done(i32),
    /// With `menustyle:combination`, all were dealt with at once.
    /// C: ALL_FINISHED
    Finished(i32),
    /// The player wants a menu, of everything or only of what
    /// `menu_classes` allows.
    Menu { everything: bool },
}

/// What the player typed for the classes of objects to take.
/// C: query_classes()
pub(crate) enum ClassAnswer {
    Cancelled,
    Menu { everything: bool },
    Classes(ChosenClasses),
}

#[derive(Debug, Default)]
pub(crate) struct ChosenClasses {
    pub(crate) classes: Vec<i8>,
    /// Ask about each object, of whatever class.
    pub(crate) one_at_a_time: bool,
    /// Do not ask about the single objects.
    pub(crate) everything: bool,
}

impl Game {
    /// Which of the letters `BUCX` for a curse state apply to `objects`.
    /// Priests see it of all of them.
    /// C: invent.c:count_buc()
    /// C: invent.c:tally_BUCX()
    pub(crate) fn curse_letters_of(&mut self, objects: &[ObjectId]) -> Vec<u8> {
        if self.hero_extras.role.species == PM_CLERIC {
            for &object in objects {
                let object = self.objects.get_mut(object);
                object.buc_known = object.class != COIN_CLASS;
            }
        }
        let applies = |&letter: &u8| {
            let mut objects = objects.iter();
            objects.any(|&object| self.objects.curse_status_of(&self.flags, object) == letter)
        };
        b"BUCX".iter().copied().filter(applies).collect()
    }

    /// Shows what there is at a spot or in a container; false if a blind
    /// hero touched a cockatrice corpse among it, which stops the listing.
    /// C: pickup.c:simple_look()
    fn list_objects(&mut self, objects: &[ObjectId]) -> bool {
        let touches = |g: &Self, object: ObjectId| {
            g.objects.get(object).location != crate::object::OBJ_INVENT
                && g.will_feel_cockatrice(object)
        };
        if let &[only] = objects {
            let name = self.full_object_name(only);
            self.print_message(&name);
            if touches(self, only) {
                self.feel_cockatrice(only);
                return false;
            }
            return true;
        }
        let window = self.window.create_window(WindowKind::Menu);
        self.window.put_string(window, TextAttribute::NONE, "");
        let mut touched = None;
        for &object in objects {
            let name = self.full_object_name(object);
            self.window.put_string(window, TextAttribute::NONE, &name);
            if touches(self, object) {
                touched = Some(object);
                break;
            }
        }
        self.window.display_window(window, true);
        self.destroy_window(window);
        if let Some(object) = touched {
            self.feel_cockatrice(object);
            return false;
        }
        true
    }

    /// Asks which classes of `objects` to `action`.
    /// C: pickup.c:query_classes()
    pub(crate) fn ask_for_classes(&mut self, action: &str, objects: &[ObjectId]) -> ClassAnswer {
        let Some(&first) = objects.first() else {
            return ClassAnswer::Cancelled;
        };
        let carried = self.hero_extras.inventory == Some(first);
        let mut symbols = self.objects.class_symbols_of(objects);
        if symbols.len() > 1 {
            symbols.extend(b" aA");
            symbols.push(if carried { b'i' } else { b':' });
        }
        symbols.push(b'm');
        if self.objects.count_unpaid(Some(first)) != 0 {
            symbols.push(b'u');
        }
        symbols.extend(self.curse_letters_of(objects));
        if self.objects.is_any_just_picked(objects) {
            symbols.push(b'P');
        }
        let shown = String::from_utf8_lossy(&symbols).into_owned();
        let query = format!("What kinds of thing do you want to {action}? [{shown}]");
        'ask: loop {
            let answer = self.ask_line(&query);
            if answer.starts_with(ESCAPE) {
                return ClassAnswer::Cancelled;
            }
            let mut chosen = ChosenClasses::default();
            let (mut lacks_one, mut filtered, mut wants_menu) = (false, false, false);
            for symbol in answer.bytes() {
                match symbol {
                    b' ' => {}
                    b'A' => chosen.one_at_a_time = true,
                    b'a' => chosen.everything = true,
                    b':' => {
                        // Stop after a dangerous touch, even if the hero
                        // survives.
                        if !self.list_objects(objects) {
                            return ClassAnswer::Cancelled;
                        }
                        let first = self.objects.get(first);
                        if first.location == crate::object::OBJ_CONTAINED
                            && let Some(container) = first.container
                        {
                            self.objects.get_mut(container).contents_known = true;
                        }
                        continue 'ask;
                    }
                    b'i' => {
                        self.display_inventory(&[], true);
                        continue 'ask;
                    }
                    b'm' => wants_menu = true,
                    _ if CATEGORIES.contains(&symbol) => {
                        self.context.loop_state.menu_classes.add(i32::from(symbol));
                        filtered = true;
                    }
                    _ if symbols.contains(&symbol) => {
                        let class = object_class_from_char(symbol as i8);
                        self.context.loop_state.menu_classes.add(i32::from(class));
                        chosen.classes.push(class);
                    }
                    _ => {
                        let symbol = char::from(symbol);
                        match action {
                            "pick up" => self.there(&format!("are no {symbol}'s here.")),
                            "take out" => self.there(&format!("are no {symbol}'s inside.")),
                            _ => self.you(&format!("have no {symbol}'s.")),
                        }
                        lacks_one = true;
                    }
                }
            }
            if wants_menu {
                let everything = (chosen.everything || chosen.classes.is_empty()) && !filtered;
                return ClassAnswer::Menu { everything };
            }
            if chosen.classes.is_empty() && (!chosen.everything || lacks_one) {
                // Nothing that is there was picked.
                chosen.one_at_a_time = true;
                chosen.everything = false;
            }
            return ClassAnswer::Classes(chosen);
        }
    }

    /// Whether `task` can be done with `object`.
    fn suits_task(&self, task: Task, object: ObjectId) -> bool {
        match task {
            Task::TakeOff => self.objects.is_worn(object),
            Task::Identify => self.objects.not_fully_identified(&self.catalog, object),
            Task::PutIn => {
                let container = self.context.loop_state.current_container;
                container.is_some_and(|container| container != object)
            }
            Task::Drop | Task::TakeOut => true,
        }
    }

    /// Says that the hero wears or wields nothing of `class`, or nothing of it
    /// can be taken off.
    /// C: invent.c:ggetobj()
    fn refuses_to_take_off(&mut self, class: i8) -> bool {
        let worn = self.hero_extras.worn;
        let in_hand = [worn.weapon, worn.swap_weapon, worn.quiver];
        let is_of_class = |object: ObjectId| self.objects.get(object).class == class;
        if in_hand.into_iter().flatten().any(is_of_class) {
            return false;
        }
        let missing = match class {
            ARMOR_CLASS if !self.hero_extras.wears_armor() => {
                self.you("are not wearing any armor.");
                return true;
            }
            WEAPON_CLASS if in_hand.iter().all(Option::is_none) => "are not wielding anything.",
            RING_CLASS if worn.right_ring.is_none() && worn.left_ring.is_none() => {
                "are not wearing rings."
            }
            AMULET_CLASS if worn.amulet.is_none() => "are not wearing an amulet.",
            TOOL_CLASS if worn.blindfold.is_none() => "are not wearing a blindfold.",
            ARMOR_CLASS | WEAPON_CLASS | RING_CLASS | AMULET_CLASS | TOOL_CLASS => return false,
            _ => {
                self.print_message("Not applicable.");
                return true;
            }
        };
        self.you(missing);
        true
    }

    /// Asks for classes of carried objects and does `task` with up to `limit`
    /// (0 for all) of them. With `combination`, the objects are chosen with
    /// a menu afterwards.
    /// C: invent.c:ggetobj()
    /// C: invent.c:taking_off()
    pub(crate) fn act_on_classes(
        &mut self,
        task: Task,
        limit: i32,
        combination: bool,
    ) -> ClassChoice {
        let verb = task.verb();
        if self.hero_extras.inventory.is_none() {
            self.you(&format!("have nothing to {verb}."));
            return ClassChoice::Finished(0);
        }
        self.context.loop_state.menu_classes.add(0);
        let carried = self.objects.object_chain(self.hero_extras.inventory);
        let is_limited = matches!(task, Task::TakeOff | Task::Identify);
        // Priests see the curse state of all they carry.
        self.curse_letters_of(&carried);
        let suitable: Vec<ObjectId> = carried
            .iter()
            .copied()
            .filter(|&object| self.suits_task(task, object))
            .collect();
        let mut symbols = self.objects.class_symbols_of(&suitable);
        if task == Task::Identify && symbols.is_empty() {
            return ClassChoice::Done(-1);
        }
        symbols.push(b' ');
        if self.objects.count_unpaid(self.hero_extras.inventory) != 0 {
            symbols.push(b'u');
        }
        symbols.extend(self.curse_letters_of(&suitable));
        if self.objects.is_any_just_picked(&carried) {
            symbols.push(b'P');
        }
        symbols.extend(b"ai");
        if !combination {
            symbols.push(b'm');
        }
        let shown = String::from_utf8_lossy(&symbols).into_owned();
        let query = format!("What kinds of thing do you want to {verb}? [{shown}]");
        let answer = loop {
            let answer = self.ask_line(&query);
            if answer.starts_with(ESCAPE) {
                return ClassChoice::Done(0);
            }
            if !answer.contains('i') {
                break answer;
            }
            let mut letters = Vec::new();
            if is_limited {
                for &object in &suitable {
                    let letter = self.objects.get(object).inventory_letter as u8;
                    if !letters.contains(&letter) {
                        letters.push(letter);
                    }
                }
            }
            if self.display_inventory(&letters, true) == ESCAPE as u8 {
                return ClassChoice::Done(0);
            }
        };
        let mut classes: Vec<i8> = Vec::new();
        let (mut everything, mut wants_menu) = (false, false);
        // Of the letters for a category, the last decides.
        let mut last_category = None;
        for symbol in answer.bytes().filter(|&symbol| symbol != b' ') {
            let class = object_class_from_char(symbol as i8);
            let is_class = class != MAXOCLASSES;
            if task == Task::TakeOff && is_class && self.refuses_to_take_off(class) {
                return ClassChoice::Done(0);
            }
            match symbol {
                b'a' => everything = true,
                b'A' => {}
                b'm' => wants_menu = true,
                _ if CATEGORIES.contains(&symbol) => {
                    self.context.loop_state.menu_classes.add(i32::from(symbol));
                    last_category = Some(symbol);
                }
                _ if !is_class => {
                    let symbol = char::from(symbol);
                    self.you(&format!("don't have any {symbol}'s."));
                }
                _ => {
                    if !classes.contains(&class) {
                        self.context.loop_state.menu_classes.add(i32::from(class));
                        classes.push(class);
                    }
                }
            }
        }
        if wants_menu {
            let everything = everything || (classes.is_empty() && last_category.is_none());
            return ClassChoice::Menu { everything };
        }
        if self.flags.menu_style != crate::flags::MENU_TRADITIONAL && combination && !everything {
            return ClassChoice::Done(0);
        }
        let count = self.act_on_each(task, &classes, everything, limit, last_category);
        if combination && everything {
            ClassChoice::Finished(count)
        } else {
            ClassChoice::Done(count)
        }
    }

    /// Does `task` with `object`, as that counts it.
    fn do_task(&mut self, task: Task, object: ObjectId) -> i32 {
        match task {
            Task::Drop => self.drop_object(object).bits(),
            Task::TakeOff => {
                self.select_off(object);
                0
            }
            Task::Identify => {
                self.identify(object);
                1
            }
            Task::PutIn => self.in_container(object),
            Task::TakeOut => self.out_container(object),
        }
    }

    /// Asks about each object of `classes` (of any class, if empty), one class
    /// after the other, unless told to take `everything`, and does `task`
    /// with those the player wants, up to `limit` if not 0.
    /// `category` is the last letter typed that is no class.
    /// C: invent.c:askchain()
    /// C: invent.c:ckunpaid()
    /// C: invent.c:ckvalidcat()
    /// C: invent.c:safeq_xprname()
    /// C: invent.c:safeq_shortxprname()
    /// C: pickup.c:ck_bag()
    /// C: pickup.c:container_gone()
    /// C: worn.c:nxt_unbypassed_loot()
    pub(crate) fn act_on_each(
        &mut self,
        task: Task,
        classes: &[i8],
        everything: bool,
        limit: i32,
        category: Option<u8>,
    ) -> i32 {
        let container = self.context.loop_state.current_container;
        let head = |game: &Self| match (task, container) {
            (Task::TakeOut, Some(container)) => game.objects.get(container).contents,
            _ => game.hero_extras.inventory,
        };
        let uses_container = matches!(task, Task::PutIn | Task::TakeOut);
        let by_category = self.context.loop_state.menu_classes.has_category();
        let chain = self.objects.object_chain(head(self));
        let sorted = self.sort_loot(&chain, SORTLOOT_INVLET);
        let mut everything = everything;
        let mut first = true;
        let (mut count, mut left) = (0, limit);
        let mut asked_any = false;
        let passes: Vec<Option<i8>> = if classes.is_empty() {
            vec![None]
        } else {
            classes.iter().copied().map(Some).collect()
        };
        for class in passes {
            let now = head(self);
            // Gold does not take the first letter.
            let mut letter = b'a' - 1;
            if now.is_some_and(|object| self.objects.get(object).class == COIN_CLASS) {
                letter -= 1;
            }
            self.objects
                .bypass_object_list(&mut self.context, now, false);
            // What is done with one object may destroy others.
            loop {
                let chain = self.objects.object_chain(head(self));
                let next = sorted
                    .iter()
                    .copied()
                    .find(|object| chain.contains(object) && !self.objects.get(*object).bypass);
                let Some(object) = next else { break };
                self.objects.bypass_object(&mut self.context, object);
                letter = match letter {
                    b'z' => b'A',
                    b'Z' => NOINVSYM,
                    _ => letter + 1,
                };
                if class.is_some_and(|class| class != self.objects.get(object).class)
                    || !self.suits_task(task, object)
                    || (category == Some(b'u') && !self.objects.is_unpaid(object))
                    || (category.is_some_and(|it| it != b'u') && !self.allow_category(object))
                    || (by_category && !self.allow_category(object))
                {
                    continue;
                }
                let mut chosen = object;
                let mut answer = b'y';
                if !everything {
                    answer = self.ask_about_item(task, object, letter, first);
                    first = false;
                }
                if answer == b'#' {
                    let number = self.window.typed_number();
                    if number == 0 {
                        answer = b'n';
                    } else {
                        answer = b'y';
                        if number < self.objects.get(object).quantity && self.splittable(object) {
                            chosen = self.split_object(object, number);
                        }
                    }
                }
                match answer {
                    b'q' => {
                        if task == Task::Identify {
                            count = -1;
                        }
                        self.clear_bypasses();
                        return count;
                    }
                    b'a' | b'y' => {
                        everything |= answer == b'a';
                        let result = self.do_task(task, chosen);
                        if result <= 0 {
                            let gone = uses_container
                                && self.context.loop_state.current_container.is_none();
                            if !gone && chosen != object {
                                self.unsplit_object(chosen);
                            }
                            if result < 0 {
                                self.clear_bypasses();
                                return count;
                            }
                        }
                        count += result;
                        left -= 1;
                        if left == 0 {
                            self.clear_bypasses();
                            return count;
                        }
                    }
                    _ => {}
                }
                asked_any = true;
            }
        }
        if task != Task::TakeOff && (asked_any || count != 0) {
            self.print_message("That was all.");
        } else if !asked_any && count == 0 {
            self.print_message("No applicable objects.");
        }
        self.clear_bypasses();
        count
    }

    /// Asks whether to do `task` with `object`, to which `letter` belongs if it
    /// has none of its own; the `first` time, says what is done.
    fn ask_about_item(&mut self, task: Task, object: ObjectId, letter: u8, first: bool) -> u8 {
        let mut prefix = String::new();
        if first && matches!(task, Task::PutIn | Task::TakeOut) {
            prefix = format!(
                "{}: ",
                crate::object::names::grammar::capitalized(task.verb().to_owned())
            );
        }
        if task != Task::TakeOut {
            let letter = if self.flags.invlet_constant {
                self.objects.get(object).inventory_letter as u8
            } else {
                letter
            };
            prefix.push_str(&format!("{} - ", char::from(letter)));
        }
        let query = self.query_about(object, &prefix, "?", "item");
        let is_single =
            matches!(task, Task::TakeOff | Task::Identify) || self.objects.get(object).quantity < 2;
        let choices = if is_single { "ynaq" } else { "yn#aq" };
        self.ask_yes_no(&query, choices, b'n', false)
    }
}

impl ObjectStore {
    /// The symbols of the classes of `objects`, each once.
    /// C: pickup.c:collect_obj_classes()
    pub(crate) fn class_symbols_of(&self, objects: &[ObjectId]) -> Vec<u8> {
        let mut symbols = Vec::new();
        for &object in objects {
            let class = self.get(object).class;
            let symbol = DEF_OC_SYMS[class as usize].symbol as u8;
            if !symbols.contains(&symbol) {
                symbols.push(symbol);
            }
        }
        symbols
    }

    pub(crate) fn is_any_just_picked(&self, objects: &[ObjectId]) -> bool {
        let mut objects = objects.iter();
        objects.any(|&object| self.get(object).previously_picked_up)
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from o_init.c and artifact.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The lists of what the hero has discovered.
//!
//! C: o_init.c

use crate::command::CommandResult;
use crate::flags::{Flags, MENU_COMBINATION, MENU_PARTIAL, MENU_TRADITIONAL};
use crate::game::{Catalog, Game, HeroExtras};
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::NO_COLOR;
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SELECTED, PICK_ONE,
};
use crate::object::inventory::class_heading_text;
use nethack_data::tables::ids::*;
use nethack_data::tables::{ArtifactNumber, ObjectTypeId};

/// The unique items listed among the discoveries, in the order of the major
/// oracularity.
/// C: uniq_objs
const UNIQUE_ITEMS: [ObjectTypeId; 4] = [
    AMULET_OF_YENDOR,
    BELL_OF_OPENING,
    SPE_BOOK_OF_THE_DEAD,
    CANDELABRUM_OF_INVOCATION,
];

/// The ways to sort discoveries: the option's letter, and what it is.
/// C: disco_order_let, disco_orders_descr
const ORDERS: [(u8, &str); 4] = [
    (b'o', "by order of discovery within each class"),
    (
        b's',
        "sortloot order (by class with some sub-class groupings)",
    ),
    (b'c', "alphabetical within each class"),
    (b'a', "alphabetical across all classes"),
];

/// The id of an object made only to show its type.
const EXAMPLE: u32 = u32::MAX;

/// What a menu of discoveries to view stands for.
#[derive(Clone, Copy)]
enum Choice {
    Unique,
    Artifacts,
    Class(i8),
}

impl Game {
    /// Asks how to list discoveries, all or of one class: false if the player
    /// gives up.
    /// C: o_init.c:choose_disco_sort()
    pub(crate) fn choose_discoveries_order(&mut self, one_class: bool) -> bool {
        let current = self.flags.discoveries_sort as u8;
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        for (letter, text) in ORDERS {
            let flags = if letter == current {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_discovery_choice(window, letter, 0, text, flags);
        }
        if one_class {
            // Full alphabetizing makes no sense here, but the order will stick.
            for text in [
                "",
                "Note: full alphabetical and alphabetical within class",
                "      are equivalent for single class discovery, but",
                "      will matter for future use of total discoveries.",
            ] {
                self.add_menu_text(window, text);
            }
        }
        self.window
            .end_menu(window, Some("Ordering of discoveries"));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        let Some(picks) = picks else {
            return false;
        };
        let mut chosen = picks.iter().map(|pick| ORDERS[pick.line].0);
        if let Some(mut letter) = chosen.next() {
            // Skip the preselected entry if there is another.
            if letter == current
                && let Some(other) = chosen.next()
            {
                letter = other;
            }
            self.flags.discoveries_sort = letter as i8;
        }
        true
    }

    fn add_discovery_choice(
        &mut self,
        window: WindowId,
        letter: u8,
        group: u8,
        text: &str,
        flags: u32,
    ) {
        self.add_menu(
            window,
            crate::display::NO_GLYPH,
            letter,
            group,
            TextAttribute::NONE.0,
            NO_COLOR,
            text,
            flags,
            true,
        );
    }

    /// Lists the discovered artifacts in `window`: how many there are.
    /// C: artifact.c:disp_artifact_discoveries()
    fn list_discovered_artifacts(&mut self, window: WindowId) -> usize {
        let found: Vec<ArtifactNumber> = self
            .catalog
            .artifacts
            .discovered
            .iter()
            .map_while(|&m| m)
            .collect();
        if !found.is_empty() {
            self.put_discovery_heading(window, "Artifacts");
        }
        for &m in &found {
            let a = self.catalog.artifacts.list[m.0 as usize];
            let name =
                crate::object::artifact::artifact_name(&self.catalog.artifacts.list, m.0.into());
            let alignment = match crate::hero::role::alignment_text(a.alignment) {
                "unaligned" => "non-aligned",
                alignment => alignment,
            };
            let kind = self
                .catalog
                .simple_type_name(&self.hero_extras, a.object_type);
            self.put_discovery(window, &format!("  {name} [{alignment} {kind}]"));
        }
        found.len()
    }

    fn put_discovery(&mut self, window: WindowId, text: &str) {
        self.window.put_string(window, TextAttribute::NONE, text);
    }

    fn put_discovery_heading(&mut self, window: WindowId, text: &str) {
        let attribute = TextAttribute(self.options.instance_flags.menu_headings.attribute);
        self.window.put_string(window, attribute, text);
    }

    /// The line for discovered type `kind`. A '*' marks one that the hero has
    /// not met. `by_loot` puts what to sort by in front of it.
    /// C: o_init.c:sortloot_descr()
    fn discovery_line(&mut self, kind: ObjectTypeId, by_loot: bool) -> (String, String) {
        let mark = if self.catalog.object_types.encountered[kind.index()] {
            "  "
        } else {
            "* "
        };
        let key = if by_loot {
            let t = &self.catalog.object_types.types[kind.index()];
            let example = self.objects.insert(crate::object::Object {
                id: EXAMPLE,
                kind,
                class: t.class,
                description_known: true,
                known: t.name_known || !t.uses_known,
                corpse_species: NON_PM.0.into(),
                special: if kind == SLIME_MOLD {
                    self.context.action.current_fruit as i8
                } else {
                    0
                },
                ..Default::default()
            });
            let (class, subclass, discovery) = self.loot_sort_key(example);
            self.objects.remove(example);
            format!("{class:02}{subclass:02}{discovery:1} ")
        } else {
            String::new()
        };
        let name = self.catalog.discovery_name(&self.hero_extras, kind);
        (format!("{key}{name}"), format!("{mark}{name}"))
    }

    /// Lists `lines`, of what to sort by and what to show.
    /// C: o_init.c:disco_output_sorted()
    /// C: o_init.c:discovered_cmp()
    fn put_sorted_discoveries(&mut self, window: WindowId, lines: &mut Vec<(String, String)>) {
        lines.sort_by(|a, b| {
            nethack_data::support::util::compare_ignore_case(a.0.as_bytes(), b.0.as_bytes()).cmp(&0)
        });
        for (_, line) in lines.drain(..) {
            self.put_discovery(window, &line);
        }
    }

    /// The `\` command: lists all that the hero has discovered.
    /// C: o_init.c:dodiscovered()
    pub(crate) fn discoveries_command(&mut self) -> CommandResult {
        self.flags.discoveries_order();
        if self.options.instance_flags.menu_requested && !self.choose_discoveries_order(false) {
            return CommandResult::OK;
        }
        let order = self.flags.discoveries_order();
        let by_loot = order == b's';
        let across_classes = order == b'a';
        let window = self.window.create_window(WindowKind::Text);
        let how = ORDERS
            .iter()
            .find(|&&(letter, _)| letter == order)
            .map_or("", |&(_, text)| text);
        self.put_discovery(window, &format!("Discoveries, {how}"));
        self.put_discovery(window, "");
        let unique = self.catalog.discovered_unique_items();
        if !unique.is_empty() {
            self.put_discovery_heading(window, "Unique items or Relics");
        }
        for &kind in &unique {
            let line = self.catalog.unique_item_line(kind);
            self.put_discovery(window, &line);
        }
        let mut count = unique.len() + self.list_discovered_artifacts(window);
        let special = count != 0;
        let mut sorted = Vec::new();
        for class in self.flags.classes_to_discover() {
            let found = self.catalog.discovered_types(&self.hero_extras, class);
            count += found.len();
            if !found.is_empty() && !across_classes {
                // Output previous class.
                self.put_sorted_discoveries(window, &mut sorted);
                let heading = class_heading_text(class, false, false);
                self.put_discovery_heading(window, &heading);
            }
            for kind in found {
                let line = self.discovery_line(kind, by_loot);
                if order == b'o' {
                    self.put_discovery(window, &line.1);
                } else {
                    sorted.push(line);
                }
            }
        }
        if count == 0 {
            self.you("haven't discovered anything yet...");
        } else {
            if !sorted.is_empty() {
                // If not alphabetizing across all classes, the header was
                // already shown.
                if special && across_classes {
                    self.put_discovery_heading(window, "Discovered items");
                }
                self.put_sorted_discoveries(window, &mut sorted);
            }
            self.window.display_window(window, true);
        }
        self.destroy_window(window);
        CommandResult::OK
    }

    /// Asks for a sort of discoveries to view.
    /// C: o_init.c:doclassdisco()
    /// C: o_init.c:oclass_to_name()
    fn choose_discoveries(&mut self) -> Option<Choice> {
        let mut choices = Vec::new();
        if !self.catalog.discovered_unique_items().is_empty() {
            choices.push((Choice::Unique, b'r', "unique items or relics".to_owned()));
        }
        if self.catalog.artifacts.discovered[0].is_some() {
            choices.push((Choice::Artifacts, 0, "artifacts".to_owned()));
        }
        for class in self.flags.classes_to_discover() {
            if !self
                .catalog
                .discovered_types(&self.hero_extras, class)
                .is_empty()
            {
                let symbol = nethack_data::tables::DEF_OC_SYMS[class as usize].symbol as u8;
                let name = class_heading_text(class, false, false);
                choices.push((Choice::Class(class), symbol, name.to_lowercase()));
            }
        }
        if choices.is_empty() {
            self.you("haven't discovered any items yet.");
            return None;
        }
        let query = "View discoveries for which sort of objects?";
        match self.flags.menu_style {
            MENU_TRADITIONAL | MENU_COMBINATION => {
                return self.ask_discovery_class(query, &choices);
            }
            // Jumps past choosing among one.
            MENU_PARTIAL if choices.len() == 1 => return Some(choices[0].0),
            _ => {}
        }
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        for (letter, (_, group, text)) in (b'a'..).zip(&choices) {
            self.add_discovery_choice(window, letter, *group, text, MENU_ITEMFLAGS_NONE);
        }
        self.window.end_menu(window, Some(query));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        picks.and_then(|picks| picks.first().map(|pick| choices[pick.line].0))
    }

    /// Asks for a sort of discoveries by its symbol. The player may also type
    /// one that is not among `choices`, for which there are none.
    /// C: o_init.c:doclassdisco()
    fn ask_discovery_class(
        &mut self,
        query: &str,
        choices: &[(Choice, u8, String)],
    ) -> Option<Choice> {
        let symbol_of = |choice: Choice| match choice {
            Choice::Unique => 'u',
            Choice::Artifacts => 'a',
            Choice::Class(class) => {
                char::from(nethack_data::tables::DEF_OC_SYMS[class as usize].symbol as u8)
            }
        };
        let mut symbols: String = choices.iter().map(|choice| symbol_of(choice.0)).collect();
        let classes = self.flags.classes_to_discover();
        let others = classes.iter().map(|&class| symbol_of(Choice::Class(class)));
        let mut has_others = false;
        for symbol in others.chain(['a', 'u', 'r']) {
            if !symbols.contains(symbol) {
                if !has_others {
                    symbols.push('\x1b');
                }
                has_others = true;
                symbols.push(symbol);
            }
        }
        match self.ask_yes_no(query, &symbols, 0, true) {
            0 => {
                let messages = self.interface.windows.message;
                self.clear_window(messages);
                None
            }
            b'u' | b'r' => Some(Choice::Unique),
            b'a' => Some(Choice::Artifacts),
            symbol => Some(Choice::Class(crate::lua::obj::object_class_from_char(
                symbol as i8,
            ))),
        }
    }

    /// The `` ` `` command: lists the discoveries of one class.
    /// C: o_init.c:doclassdisco()
    pub(crate) fn class_discoveries_command(&mut self) -> CommandResult {
        self.flags.discoveries_order();
        if self.options.instance_flags.menu_requested && !self.choose_discoveries_order(true) {
            return CommandResult::OK;
        }
        let order = self.flags.discoveries_order();
        let Some(choice) = self.choose_discoveries() else {
            return CommandResult::OK; // Player declined to make a selection.
        };
        // What there turns out to be none of.
        let mut missing = None;
        let window = self.window.create_window(WindowKind::Text);
        match choice {
            Choice::Unique => {
                self.put_discovery_heading(window, "Unique items or relics");
                let items = self.catalog.discovered_unique_items();
                if items.is_empty() {
                    missing = Some("unique items or relics".to_owned());
                }
                for kind in items {
                    let line = self.catalog.unique_item_line(kind);
                    self.put_discovery(window, &line);
                }
            }
            Choice::Artifacts => {
                if self.options.wizard_mode
                    && self.ask_yes_or_no("Dump information about all artifacts?") == b'y'
                {
                    self.list_all_artifacts(window);
                } else if self.catalog.artifacts.discovered[0].is_none() {
                    missing = Some("artifacts".to_owned());
                } else {
                    self.list_discovered_artifacts(window);
                }
            }
            Choice::Class(class) => {
                let name = class_heading_text(class, false, false);
                let how = match order {
                    b'o' => "order of discovery",
                    b's' => "'sortloot' order",
                    _ => "alphabetical order",
                };
                self.put_discovery(window, &format!("Discovered {name} in {how}"));
                let mut sorted = Vec::new();
                let kinds = self.catalog.discovered_types(&self.hero_extras, class);
                if kinds.is_empty() {
                    missing = Some(name.to_lowercase());
                }
                for kind in kinds {
                    let line = self.discovery_line(kind, order == b's');
                    if order == b'o' {
                        self.put_discovery(window, &line.1);
                    } else {
                        sorted.push(line);
                    }
                }
                self.put_sorted_discoveries(window, &mut sorted);
            }
        }
        match missing {
            Some(what) => self.you(&format!("haven't discovered any {what} yet.")),
            None => self.window.display_window(window, true),
        }
        self.destroy_window(window);
        CommandResult::OK
    }

    /// Lists what became of every artifact in `window`, for wizard mode.
    /// C: artifact.c:dump_artifact_info()
    fn list_all_artifacts(&mut self, window: WindowId) {
        self.put_discovery_heading(window, "Artifacts");
        for m in 1..=NROFARTIFACTS as usize {
            let a = &self.catalog.artifacts.states[m];
            let facts: String = [
                (a.exists, "exists;"),
                (a.found, " hero knows;"),
                (a.gift, " gift"),
                (a.wish, " wish"),
                (a.named, " named"),
                (a.via_dip, " viadip"),
                (a.level_defined, " lvldef"),
                (a.bones, " bones"),
                (a.random, " random"),
            ]
            .into_iter()
            .filter(|&(so, _)| so)
            .map(|(_, text)| text)
            .collect();
            let name =
                crate::object::artifact::artifact_name(&self.catalog.artifacts.list, m as i32);
            self.put_discovery(window, &format!("  {name:<36.36}[{facts}]"));
        }
    }

    /// Asks for a discovered type of object to name.
    /// C: o_init.c:rename_disco()
    pub(crate) fn name_discovery(&mut self) {
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let mut lines = Vec::new();
        let mut any = false;
        let order = self.flags.inventory_order;
        for class in order.into_iter().take_while(|&c| c != 0) {
            let mut headed = false;
            for kind in self.catalog.discovered_types(&self.hero_extras, class) {
                any = true;
                if !self.catalog.object_type_is_callable(kind) {
                    continue;
                }
                if !headed {
                    let heading = class_heading_text(class, false, false);
                    self.add_menu_heading(window, &heading);
                    lines.push(STRANGE_OBJECT);
                    headed = true;
                }
                let name = self.catalog.discovery_name(&self.hero_extras, kind);
                self.add_discovery_choice(window, 0, 0, &name, MENU_ITEMFLAGS_NONE);
                lines.push(kind);
            }
        }
        if !any {
            self.you("haven't discovered anything yet...");
        } else if lines.is_empty() {
            self.print_message("None of your discoveries can be assigned names...");
        } else {
            self.window
                .end_menu(window, Some("Pick an object type to name"));
            let picks = self.select_menu(window, PICK_ONE);
            if let Some(pick) = picks.as_ref().and_then(|picks| picks.first()) {
                let kind = lines[pick.line];
                let t = &self.catalog.object_types.types[kind.index()];
                let example = self.objects.insert(crate::object::Object {
                    id: EXAMPLE,
                    kind,
                    class: t.class,
                    quantity: 1,
                    known: !t.uses_known,
                    description_known: true,
                    ..Default::default()
                });
                self.call_object_type(example);
                self.objects.remove(example);
            }
        }
        self.destroy_window(window);
    }
}

impl Catalog {
    /// Whether discovered object type `kind` is worth listing.
    /// C: o_init.c:interesting_to_discover()
    fn is_worth_listing(&self, hero_extras: &HeroExtras, kind: ObjectTypeId) -> bool {
        let types = &self.object_types;
        let i = kind.index();
        // Pre-discovered objects are now printed with a '*'.
        hero_extras.has_samurai_name(kind)
            || types.called_names[i].is_some()
            || ((types.types[i].name_known || types.encountered[i])
                && types.description(i).is_some())
    }

    /// What object type `kind` is called in the list of discoveries, with
    /// the prices that the hero was quoted. A Samurai is told its ordinary name
    /// too.
    /// C: o_init.c:disco_append_typename()
    fn discovery_name(&self, hero_extras: &HeroExtras, kind: ObjectTypeId) -> String {
        let mut name = self.object_type_name(hero_extras, kind);
        if hero_extras.has_samurai_name(kind) {
            name = self.add_ordinary_name(kind, name);
        }
        name.push_str(&self.price_quote(kind));
        name
    }

    /// The types of `class` that the hero knows of, in order of discovery.
    fn discovered_types(&self, hero_extras: &HeroExtras, class: i8) -> Vec<ObjectTypeId> {
        let types = &self.object_types;
        (types.bases[class as usize] as usize..types.types.len())
            .take_while(|&i| types.types[i].class == class)
            .map(|i| types.discoveries[i])
            .filter(|&kind| kind != ObjectTypeId(0) && self.is_worth_listing(hero_extras, kind))
            .collect()
    }
}

impl Flags {
    /// The classes of things that can be discovered, in inventory order.
    fn classes_to_discover(&self) -> Vec<i8> {
        let order = self.inventory_order;
        let mut classes: Vec<i8> = order.into_iter().take_while(|&c| c != 0).collect();
        if !classes.contains(&VENOM_CLASS) {
            classes.push(VENOM_CLASS);
        }
        classes
    }
}

impl Catalog {
    /// `name` of object type `kind`, with its ordinary name.
    /// C: o_init.c:disco_typename()
    fn add_ordinary_name(&self, kind: ObjectTypeId, name: String) -> String {
        let t = &self.object_types.types[kind.index()];
        let ordinary = if !matches!(kind, MAGIC_HARP | WOODEN_HARP) || t.name_known {
            t.name.unwrap_or_default()
        } else {
            "harp"
        };
        for before in [" called", " ("] {
            if name.contains(before) {
                return name.replacen(before, &format!(" [{ordinary}]{before}"), 1);
            }
        }
        format!("{name} [{ordinary}]")
    }

    /// The discovered unique items.
    fn discovered_unique_items(&self) -> Vec<ObjectTypeId> {
        UNIQUE_ITEMS
            .into_iter()
            .filter(|&kind| {
                let i = kind.index();

                self.object_types.types[i].name_known
                    || (self.object_types.encountered[i] && kind != AMULET_OF_YENDOR)
            })
            .collect()
    }

    /// The line for unique item `kind`.
    /// C: o_init.c:disco_fmt_uniq()
    fn unique_item_line(&self, kind: ObjectTypeId) -> String {
        let t = &self.object_types.types[kind.index()];
        if t.name_known {
            return format!("  {}", t.name.unwrap_or_default());
        }
        let look = self.object_types.description(kind.index());
        let what = if t.class == SPBOOK_CLASS {
            " spellbook"
        } else {
            ""
        };
        format!("  {}{what}", look.unwrap_or_default())
    }
}

impl HeroExtras {
    /// Whether the hero, a Samurai, has another name for object type `kind`.
    fn has_samurai_name(&self, kind: ObjectTypeId) -> bool {
        self.role.species == PM_SAMURAI && crate::object::types::JAPANESE_ITEMS.contains(&kind)
    }
}

impl Flags {
    /// The letter of the order that discoveries are listed in.
    fn discoveries_order(&mut self) -> u8 {
        let order = self.discoveries_sort as u8;
        if ORDERS.iter().any(|&(letter, _)| letter == order) {
            order
        } else {
            self.discoveries_sort = b'o' as i8;
            b'o'
        }
    }

    /// What option `sortdiscoveries` says.
    /// C: o_init.c:get_sortdisco()
    pub(crate) fn discoveries_order_text(&mut self, for_file: bool) -> String {
        let order = self.discoveries_order();
        if for_file {
            return char::from(order).to_string();
        }
        let known = ORDERS.iter().find(|&&(letter, _)| letter == order);
        known.map_or_else(String::new, |(_, text)| (*text).to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::rng::GameRng;

    fn started_catalog() -> Catalog {
        let mut catalog = Catalog::default();
        catalog.object_types.init_objects(&mut GameRng::new(1, 1));
        catalog
    }

    /// C's interesting_to_discover() in o_init.c: a Samurai's Japanese
    /// items, anything called something, and anything with a description
    /// that the hero knows or has met.
    #[test]
    fn only_types_with_something_to_learn_are_listed() {
        let mut catalog = started_catalog();
        let mut hero_extras = HeroExtras::default();
        hero_extras.role.species = PM_VALKYRIE;
        let listed = |catalog: &Catalog, hero_extras: &HeroExtras, kind: ObjectTypeId| {
            catalog.is_worth_listing(hero_extras, kind)
        };
        assert!(!listed(&catalog, &hero_extras, POT_BOOZE));
        assert!(!listed(&catalog, &hero_extras, LONG_SWORD));
        assert!(!listed(&catalog, &hero_extras, SHORT_SWORD));
        catalog.object_types.encountered[POT_BOOZE.index()] = true;
        assert!(listed(&catalog, &hero_extras, POT_BOOZE));
        catalog.object_types.types[RIN_ADORNMENT.index()].name_known = true;
        assert!(listed(&catalog, &hero_extras, RIN_ADORNMENT));
        // No description: nothing to learn, even met.
        catalog.object_types.encountered[LONG_SWORD.index()] = true;
        assert!(!listed(&catalog, &hero_extras, LONG_SWORD));
        catalog.object_types.called_names[LONG_SWORD.index()] = Some("sharp".to_owned());
        assert!(listed(&catalog, &hero_extras, LONG_SWORD));
        hero_extras.role.species = PM_SAMURAI;
        assert!(listed(&catalog, &hero_extras, SHORT_SWORD));
        assert!(listed(&catalog, &hero_extras, FOOD_RATION));
        assert!(!listed(&catalog, &hero_extras, DAGGER));
    }

    /// C's disco_typename() in o_init.c for a Samurai: the ordinary name in
    /// brackets before " called", else before " (", else at the end; an
    /// undiscovered harp is just "harp".
    #[test]
    fn a_samurai_is_told_the_ordinary_name_too() {
        let mut catalog = Catalog::default();
        let add =
            |catalog: &Catalog, kind, name: &str| catalog.add_ordinary_name(kind, name.to_owned());
        assert_eq!(
            add(&catalog, FOOD_RATION, "gunyoki"),
            "gunyoki [food ration]"
        );
        assert_eq!(
            add(&catalog, SHORT_SWORD, "wakizashi called sharp"),
            "wakizashi [short sword] called sharp"
        );
        assert_eq!(
            add(&catalog, POT_BOOZE, "sake (brown)"),
            "sake [booze] (brown)"
        );
        assert_eq!(
            add(&catalog, MAGIC_HARP, "koto called loud (one of a kind)"),
            "koto [harp] called loud (one of a kind)"
        );
        assert_eq!(add(&catalog, WOODEN_HARP, "koto"), "koto [harp]");
        catalog.object_types.types[MAGIC_HARP.index()].name_known = true;
        assert_eq!(
            add(&catalog, MAGIC_HARP, "magic koto"),
            "magic koto [magic harp]"
        );
    }

    /// C's disco_fmt_uniq() in o_init.c: a unique item's name when known,
    /// else its look, with " spellbook" after a book's.
    #[test]
    fn unique_items_show_their_name_or_their_look() {
        let mut catalog = started_catalog();
        for (kind, line) in [
            (SPE_BOOK_OF_THE_DEAD, "  papyrus spellbook"),
            (CANDELABRUM_OF_INVOCATION, "  candelabrum"),
            (BELL_OF_OPENING, "  silver bell"),
            (AMULET_OF_YENDOR, "  Amulet of Yendor"),
        ] {
            assert_eq!(catalog.unique_item_line(kind), line, "{kind:?}");
        }
        for kind in [SPE_BOOK_OF_THE_DEAD, BELL_OF_OPENING] {
            catalog.object_types.types[kind.index()].name_known = true;
        }
        assert_eq!(
            catalog.unique_item_line(SPE_BOOK_OF_THE_DEAD),
            "  Book of the Dead"
        );
        assert_eq!(
            catalog.unique_item_line(BELL_OF_OPENING),
            "  Bell of Opening"
        );
    }

    /// C's get_sortdisco() in o_init.c: the order's letter for a file, its
    /// description otherwise; an unknown letter becomes 'o'.
    #[test]
    fn the_discoveries_order_is_described_or_reset() {
        let mut flags = crate::option_defaults::flags();
        for (letter, text) in [
            (b'o', "by order of discovery within each class"),
            (
                b's',
                "sortloot order (by class with some sub-class groupings)",
            ),
            (b'c', "alphabetical within each class"),
            (b'a', "alphabetical across all classes"),
        ] {
            flags.discoveries_sort = letter as i8;
            assert_eq!(flags.discoveries_order_text(false), text);
            assert_eq!(
                flags.discoveries_order_text(true),
                char::from(letter).to_string()
            );
        }
        flags.discoveries_sort = b'x' as i8;
        assert_eq!(flags.discoveries_order_text(true), "o");
        assert_eq!(flags.discoveries_sort, b'o' as i8);
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from invent.c, hack.c, o_init.c, wield.c,
// mkobj.c, dbridge.c, stairs.c and cmd.c. The Git history records each change
// and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The hero's inventory and what is here (`invent.c`): showing the
//! inventory (`i` and the like), asking for an object, `#adjust`, and
//! looking at the hero's spot (`:`).
//!
//! C: invent.c
//! C: hack.c

use crate::command::CommandResult;
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::Level;
use crate::dungeon::level::ROWNO;
use crate::dungeon::level::Terrain;
use crate::flags::{MENU_FULL, MENU_PARTIAL};
use crate::game::Catalog;
use crate::game::Context;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::interface::message::PLNMSG_ONE_ITEM_HERE;
use crate::interface::window::{TextAttribute, WindowId};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SKIPINVERT, NO_COLOR, PICK_ANY,
    PICK_NONE, PICK_ONE,
};
use crate::object::ObjectStore;
use crate::object::creation::is_container;
use crate::object::names::grammar::{an, verb_tense};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::DEFSYMS;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// The inventory letter of gold.
/// C: GOLD_SYM
const GOLD_SYM: i8 = b'$' as i8;

/// The letters a-z and A-Z.
/// C: invlet_basic
const INVLET_BASIC: i32 = 52;

/// The inventory headings for each object class.
/// C: names[]
const CLASS_NAMES: [&str; 18] = [
    "",
    "Illegal objects",
    "Weapons",
    "Armor",
    "Rings",
    "Amulets",
    "Tools",
    "Comestibles",
    "Potions",
    "Scrolls",
    "Spellbooks",
    "Wands",
    "Coins",
    "Gems/Stones",
    "Boulders/Statues",
    "Iron balls",
    "Chains",
    "Venoms",
];

/// C: SORTLOOT_*
const SORTLOOT_PACK: u32 = 0x01;
pub(crate) const SORTLOOT_INVLET: u32 = 0x02;
const SORTLOOT_LOOT: u32 = 0x04;

/// The size of `struct sortloot_item` on the 64-bit lanes: two pointers, an
/// `int` and four `xint16`s.
const SORTLOOT_ITEM_C_SIZE: usize = 32;

/// One object being sorted (`SortLootItem`).
/// C: struct sortloot_item
#[derive(Clone, Copy, Debug)]
struct SortLootItem {
    /// C: obj
    object: ObjectId,
    /// C: indx
    index: i32,
    /// C: orderclass
    order_class: i16,
    subclass: i16,
    /// C: disco
    discovery: i16,
}

/// '$' first, then 'a'-'z', 'A'-'Z' and '#'.
/// C: invent.c:invletter_value()
fn inventory_letter_value(c: u8) -> i32 {
    const INVLET_BASIC: i32 = 52;
    match c {
        b'a'..=b'z' => i32::from(c - b'a') + 2,
        b'A'..=b'Z' => i32::from(c - b'A') + 2 + 26,
        b'$' => 1,
        b'#' => 1 + INVLET_BASIC + 1,
        _ => 1 + INVLET_BASIC + 1 + 1,
    }
}

/// C: invent.c:adjust_ok()
fn adjust_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).class != COIN_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

impl Game {
    /// The `#perminv` command.
    /// C: invent.c:doperminv()
    pub(crate) fn permanent_inventory_command(&mut self) -> CommandResult {
        let (capabilities, _) = self.window.capabilities();
        if capabilities & crate::options::capabilities::PERMANENT_INVENTORY == 0 {
            let name = self.window.name();
            self.print_message(&format!(
                "Persistent inventory display is not supported by '{name}'."
            ));
        } else if !self.options.instance_flags.perm_invent {
            self.print_message(
                "Persistent inventory ('perm_invent' option) is not presently enabled.",
            );
        } else if self.hero_extras.inventory.is_none() {
            self.print_message("Persistent inventory display is empty.");
        } else {
            self.window.update_inventory();
        }
        CommandResult::OK
    }

    /// What `object` sorts by: class, subclass and discovery state.
    /// C: o_init.c:sortloot_descr()
    pub(super) fn loot_sort_key(&mut self, object: ObjectId) -> (i16, i16, i16) {
        let mut item = SortLootItem {
            object,
            index: 0,
            order_class: 0,
            subclass: 0,
            discovery: 0,
        };
        self.loot_classify(&mut item);
        (item.order_class, item.subclass, item.discovery)
    }

    /// Sets how `object` sorts: by class, subclass and discovery state.
    /// C: invent.c:loot_classify()
    fn loot_classify(&mut self, item: &mut SortLootItem) {
        // C `def_srt_order[]`, used without the sortpack option.
        const DEF_SRT_ORDER: [i8; 15] = [
            COIN_CLASS,
            AMULET_CLASS,
            RING_CLASS,
            WAND_CLASS,
            POTION_CLASS,
            SCROLL_CLASS,
            SPBOOK_CLASS,
            GEM_CLASS,
            FOOD_CLASS,
            TOOL_CLASS,
            WEAPON_CLASS,
            ARMOR_CLASS,
            ROCK_CLASS,
            BALL_CLASS,
            CHAIN_CLASS,
        ];
        let object = item.object;
        if !self.hero.blind() {
            // xname() does this; sorting wants it sooner.
            self.observe_object(object);
        }
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        let object_class = &self.catalog.object_types.types[object_type.index()];
        let discovered = object_class.name_known;
        let seen = o.description_known;

        let order: Vec<i8> = self
            .flags
            .inventory_order
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .collect();
        let class_order: &[i8] = if self.flags.sortpack {
            &order
        } else {
            &DEF_SRT_ORDER
        };
        item.order_class = match class_order.iter().position(|&c| c == class) {
            Some(p) => 1 + p as i16,
            None => 1 + class_order.len() as i16 + i16::from(class != VENOM_CLASS),
        };

        item.subclass = match class {
            ARMOR_CLASS => {
                // A different order from the ARM_* values.
                const ARMCAT: [i16; 8] = [7, 4, 1, 2, 3, 5, 6, 8];
                let k = object_class.subtype;
                ARMCAT[if (0..7).contains(&k) { k as usize } else { 7 }]
            }
            WEAPON_CLASS => {
                let k = object_class.subtype;
                if k < 0 {
                    if (-P_CROSSBOW.0..=-P_BOW.0).contains(&k) {
                        1
                    } else {
                        3
                    }
                } else if (P_BOW.0..=P_CROSSBOW.0).contains(&k) {
                    2
                } else if k == P_SPEAR.0 || k == P_DAGGER.0 || k == P_KNIFE.0 {
                    4
                } else if !self.objects.is_polearm(&self.catalog, object) {
                    5
                } else {
                    6
                }
            }
            TOOL_CLASS => {
                if seen
                    && discovered
                    && (object_type == BAG_OF_TRICKS || object_type == HORN_OF_PLENTY)
                {
                    2
                } else if is_container(object_type) {
                    1
                } else if matches!(
                    object_type,
                    WOODEN_FLUTE
                        | MAGIC_FLUTE
                        | TOOLED_HORN
                        | FROST_HORN
                        | FIRE_HORN
                        | WOODEN_HARP
                        | MAGIC_HARP
                        | BUGLE
                        | LEATHER_DRUM
                        | DRUM_OF_EARTHQUAKE
                        | HORN_OF_PLENTY
                ) {
                    3
                } else {
                    4
                }
            }
            FOOD_CLASS => match object_type {
                SLIME_MOLD => 1,
                TIN => 3,
                EGG => 4,
                CORPSE => 5,
                _ => {
                    if o.globby {
                        6
                    } else {
                        2
                    }
                }
            },
            GEM_CLASS => match object_class.material {
                GEMSTONE => {
                    if !seen {
                        1
                    } else if !discovered {
                        2
                    } else {
                        3
                    }
                }
                GLASS => {
                    if !seen {
                        1
                    } else if !discovered {
                        2
                    } else {
                        4
                    }
                }
                _ => {
                    if !seen {
                        5
                    } else if object_type != ROCK {
                        if !discovered { 6 } else { 7 }
                    } else {
                        8
                    }
                }
            },
            _ => 1,
        };
        item.discovery = if !seen {
            1
        } else if discovered
            || self
                .catalog
                .object_types
                .description(object_type.index())
                .is_none()
        {
            4
        } else if self.catalog.object_types.called_names[object_type.index()].is_some() {
            3
        } else {
            2
        };
    }

    /// The name `object` sorts by: without its prefixes or given name.
    /// C: invent.c:loot_xname()
    fn loot_name(&mut self, object: ObjectId) -> String {
        let saved = self.objects.get(object).clone();
        let o = self.objects.get_mut(object);
        if o.class == POTION_CLASS {
            // C `odiluted`.
            o.erosion = 0;
            if o.kind == POT_WATER {
                o.blessed = false;
                o.cursed = false;
            }
        }
        if o.kind == TOWEL {
            o.special = 0;
        }
        if o.globby {
            // The weight of a fresh glob.
            o.weight = 20;
        }
        if o.artifact == 0
            && let Some(x) = o.extensions.as_mut()
        {
            x.name = None;
        }
        let saved_debug = std::mem::take(&mut self.options.wizard_mode);
        if saved_debug {
            self.program.state.something_worth_saving = false;
        }
        let mut result = self.object_name_with_corpse_singular(object);
        if saved_debug {
            self.options.wizard_mode = true;
            // Upstream bug UB-116 (docs/upstream-bugs.md): bug-compatible
            // with C, which sets this whatever it was before, so that the
            // status lines come back after the game has ended.
            self.program.state.something_worth_saving = true;
        }
        let o = self.objects.get_mut(object);
        o.erosion = saved.erosion;
        o.blessed = saved.blessed;
        o.cursed = saved.cursed;
        o.special = saved.special;
        o.weight = saved.weight;
        o.extensions = saved.extensions;
        // Wet towels first, and small globs.
        if o.kind == TOWEL {
            result.push(match o.special {
                3.. => 'x',
                1..=2 => 'y',
                _ => 'z',
            });
        }
        if o.globby {
            result.push(match o.weight {
                0..=100 => 'a',
                101..=300 => 'b',
                301..=500 => 'c',
                _ => 'd',
            });
        }
        result
    }

    /// Objects `objects`, in sorted order.
    /// C: invent.c:sortloot()
    /// C: invent.c:sortloot_cmp()
    pub(crate) fn sort_loot(&mut self, objects: &[ObjectId], mode: u32) -> Vec<ObjectId> {
        let mut items: Vec<SortLootItem> = objects
            .iter()
            .enumerate()
            .map(|(i, &object_id)| SortLootItem {
                object: object_id,
                index: i as i32,
                order_class: 0,
                subclass: 0,
                discovery: 0,
            })
            .collect();
        if mode != 0 && items.len() > 1 {
            // Names, like classes, are made when first compared.
            let names = std::cell::RefCell::new(vec![None::<String>; items.len()]);
            // The comparison classifies each object the first time it
            // compares it, which observes it then; C's qsort() decides
            // that order.
            let classes = std::cell::RefCell::new(vec![None::<SortLootItem>; items.len()]);
            let game = std::cell::RefCell::new(&mut *self);
            let classify = |item: &SortLootItem| -> SortLootItem {
                let mut classes = classes.borrow_mut();
                *classes[item.index as usize].get_or_insert_with(|| {
                    let mut it = *item;
                    game.borrow_mut().loot_classify(&mut it);
                    it
                })
            };
            nethack_data::support::c_qsort::c_qsort(&mut items, SORTLOOT_ITEM_C_SIZE, |a, b| {
                if mode & (SORTLOOT_PACK | SORTLOOT_INVLET) != SORTLOOT_INVLET {
                    let (a, b) = (classify(a), classify(b));
                    if a.order_class != b.order_class {
                        return i32::from(a.order_class - b.order_class);
                    }
                    if mode & SORTLOOT_INVLET == 0 {
                        if a.subclass != b.subclass {
                            return i32::from(a.subclass - b.subclass);
                        }
                        if a.discovery != b.discovery {
                            return i32::from(a.discovery - b.discovery);
                        }
                    }
                }
                if mode & SORTLOOT_INVLET != 0 {
                    let g = game.borrow();
                    let first_value =
                        inventory_letter_value(g.objects.get(a.object).inventory_letter as u8);
                    let second_value =
                        inventory_letter_value(g.objects.get(b.object).inventory_letter as u8);
                    if first_value != second_value {
                        return first_value - second_value;
                    }
                }
                if mode & SORTLOOT_LOOT != 0 {
                    let mut names = names.borrow_mut();
                    let mut g = game.borrow_mut();
                    for item in [a, b] {
                        names[item.index as usize].get_or_insert_with(|| g.loot_name(item.object));
                    }
                    let name = |item: &SortLootItem| {
                        names[item.index as usize]
                            .as_ref()
                            .expect("both names were made above")
                            .as_bytes()
                    };
                    let d = nethack_data::support::util::compare_ignore_case(name(a), name(b));
                    if d != 0 {
                        return d;
                    }
                    let d = g
                        .objects
                        .compare_loot_quality(&g.catalog, a.object, b.object);
                    if d != 0 {
                        return d;
                    }
                }
                a.index - b.index
            });
        }
        items.into_iter().map(|l| l.object).collect()
    }

    /// Objects `objects` in the order `query_object_list()` lists them.
    pub(super) fn sort_loot_for_menu(
        &mut self,
        objects: &[ObjectId],
        use_inventory_letters: bool,
    ) -> Vec<ObjectId> {
        let mut mode = match self.flags.sortloot as u8 {
            b'f' => SORTLOOT_LOOT,
            b'l' if !use_inventory_letters => SORTLOOT_LOOT,
            _ if use_inventory_letters => SORTLOOT_INVLET,
            _ => 0,
        };
        if self.flags.sortpack {
            mode |= SORTLOOT_PACK;
        }
        self.sort_loot(objects, mode)
    }

    /// Shows `object` as an inventory line after `prefix`; `quantity`, if not 0,
    /// is how many of the stack to name.
    /// C: invent.c:prinv()
    pub(crate) fn print_inventory_item(&mut self, prefix: &str, object: ObjectId, quantity: i64) {
        let total = self.objects.get(object).quantity;
        let total_of = quantity != 0 && quantity < total;
        let space = if prefix.is_empty() { "" } else { " " };
        let line = self.inventory_line(object, !total_of, quantity);
        let total_text = if total_of && self.flags.verbose {
            format!(" ({total} in total).")
        } else {
            String::new()
        };
        self.print_message(&format!("{prefix}{space}{line}{total_text}"));
    }

    /// An inventory line for `object`, with a full stop if `dot`; `quantity`, if
    /// not 0, is how many of the stack to name. C's other text, letters
    /// and costs are for shop bills, which make their own lines.
    /// C: invent.c:xprname()
    /// C: invent.c:obj_to_let()
    fn inventory_line(&mut self, object: ObjectId, dot: bool, quantity: i64) -> String {
        if !self.flags.invlet_constant {
            self.objects.get_mut(object).inventory_letter = NOINVSYM as i8;
            self.hero_extras
                .reassign_inventory_letters(&mut self.objects);
        }
        let saved_quantity = self.objects.get(object).quantity;
        if quantity != 0 {
            self.objects.get_mut(object).quantity = quantity;
        }
        let text = self.full_object_name(object);
        self.objects.get_mut(object).quantity = saved_quantity;
        let let_ = char::from(self.objects.get(object).inventory_letter as u8);
        format!("{let_} - {text}{}", if dot { "." } else { "" })
    }

    /// How many objects (stacks, or with `quantity` items) container
    /// `container` holds: all of them with `everything`, else the unpaid
    /// ones, or with `newly_dropped` the shop's; with `nested`, inside its containers
    /// too.
    /// C: invent.c:count_contents()
    pub(crate) fn count_contents(
        &self,
        container: ObjectId,
        nested: bool,
        quantity: bool,
        everything: bool,
        newly_dropped: bool,
    ) -> i64 {
        let mut top = container;
        while self.objects.get(top).location == crate::object::OBJ_CONTAINED {
            top = self
                .objects
                .get(top)
                .container
                .expect("an object whose location is OBJ_CONTAINED has a container");
        }
        let t = self.objects.get(top);
        let for_sale = !everything
            && !newly_dropped
            && t.location == crate::object::OBJ_FLOOR
            && self.is_costly_spot(t.position.x, t.position.y);
        let mut count = 0;
        for object in self
            .objects
            .object_chain(self.objects.get(container).contents)
        {
            let item = self.objects.get(object);
            if nested && item.contents.is_some() {
                count += self.count_contents(object, nested, quantity, everything, newly_dropped);
            }
            if everything || item.unpaid || (for_sale && !item.no_charge) {
                count += if quantity { item.quantity } else { 1 };
            }
        }
        count
    }

    /// Shows the inventory, or only `lets` of it (and `extra_choice`, for
    /// bare hands, if `allow_extra`), as a menu to pick from. Returns the
    /// letter picked, 0 for none or ESC when dismissed, and the count
    /// typed or -1. With wizard mode's `override_id`, what the player picks is
    /// identified instead. C's tty game has no permanent inventory window, which
    /// this would fill as well.
    /// C: invent.c:display_pickinv()
    fn display_pick_inventory(
        &mut self,
        lets: &[u8],
        extra_choice: Option<&str>,
        query: Option<&str>,
        allow_extra: bool,
        want_reply: bool,
    ) -> (u8, i64) {
        let extra_choice = extra_choice.filter(|_| allow_extra);
        let identifies = self.options.wizard_mode && self.options.instance_flags.override_id != 0;
        assert!(
            want_reply || identifies || !lets.is_empty(),
            "only #wizidentify asks for the whole inventory without a reply, and it identifies: \
             the permanent inventory window is not ported"
        );
        let dumping = self.options.instance_flags.in_dumplog;
        if self.interface.cached_pick_inventory_window == WindowId::ERROR && !dumping {
            self.interface.cached_pick_inventory_window = self
                .window
                .create_window(crate::interface::window::WindowKind::Menu);
        }
        let win = self.interface.cached_pick_inventory_window;
        let in_use = self.flags.sortloot == b'i' as i8 && !dumping;

        let mut n = if lets.is_empty() {
            self.objects
                .object_chain(self.hero_extras.inventory)
                .len()
                .min(2)
        } else {
            lets.len()
        };
        if extra_choice.is_some() || (n == 1 && (lets.is_empty() || identifies)) {
            n += 1;
        }
        if n == 0 {
            self.print_message("Not carrying anything.");
            return (0, -1);
        }
        if !self.flags.invlet_constant {
            self.hero_extras
                .reassign_inventory_letters(&mut self.objects);
        }

        if n == 1
            && !self.options.instance_flags.force_invmenu
            && !self.options.instance_flags.menu_requested
        {
            // A single choice is a message, which the port may let the
            // player pick.
            let result = if let Some(extra) = extra_choice {
                let message = format!("- - {extra}.");
                self.window.message_menu(b'-', PICK_ONE, &message)
            } else {
                let found = self
                    .objects
                    .object_chain(self.hero_extras.inventory)
                    .into_iter()
                    .find(|&o| self.objects.get(o).inventory_letter as u8 == lets[0]);
                match found {
                    Some(o) => {
                        let message = self.inventory_line(o, true, 0);
                        let how = if want_reply { PICK_ONE } else { PICK_NONE };
                        self.window.message_menu(lets[0], how, &message)
                    }
                    None => 0,
                }
            };
            return (result, -1);
        }

        let mut sort_flags = if self.flags.sortloot == b'f' as i8 {
            SORTLOOT_LOOT
        } else {
            SORTLOOT_INVLET
        };
        if self.flags.sortpack {
            sort_flags |= SORTLOOT_PACK;
        }
        let invent = self.objects.object_chain(self.hero_extras.inventory);
        let sorted = if in_use {
            Vec::new()
        } else {
            self.sort_loot(&invent, sort_flags)
        };

        let puzzling = self
            .context
            .mark_puzzling_corpses(&self.objects, self.hero_extras.inventory)
            != 0;
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        // The letter each menu line picks.
        let mut lines: Vec<u8> = Vec::new();
        // The thing on each line, for identifying.
        let mut things: Vec<Option<ObjectId>> = Vec::new();
        if identifies {
            self.add_identify_choice(win);
            things.extend([None, None]);
            lines.extend([0, 0]);
        } else if let Some(extra) = extra_choice {
            if self.flags.sortpack {
                self.add_menu_heading(win, "Miscellaneous");
                lines.push(0);
            }
            self.add_menu(
                win,
                crate::display::NO_GLYPH,
                b'-',
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                extra,
                MENU_ITEMFLAGS_NONE,
                true,
            );
            lines.push(b'-');
        }
        if in_use {
            self.add_in_use(win, lets, &mut lines, puzzling);
        }
        // With sortpack, one pass per class in inv_order, then venom; else
        // one pass over everything.
        let passes = if in_use {
            Vec::new()
        } else {
            self.flags.class_passes(self.flags.sortpack, true)
        };
        for class in passes {
            let mut class_count = 0;
            for &object in &sorted {
                let (object_class, letter) = {
                    let o = self.objects.get(object);
                    (o.class, o.inventory_letter as u8)
                };
                if class.is_some_and(|c| object_class != c)
                    || (!lets.is_empty() && !lets.contains(&letter))
                    || (identifies && !self.objects.not_fully_identified(&self.catalog, object))
                {
                    continue;
                }
                if self.flags.sortpack && class_count == 0 {
                    let shows_symbol =
                        want_reply && self.options.instance_flags.menu_heading_object_symbol;
                    let class = class.expect("with sortpack, each pass is of one class");
                    let header = class_heading_text(class, false, shows_symbol);
                    self.add_menu_heading(win, &header);
                    lines.push(0);
                    things.push(None);
                    class_count += 1;
                }
                let object_glyph = self.object_to_glyph(object);
                let object_text = if puzzling {
                    self.full_object_name_with_gender(object)
                } else {
                    self.full_object_name(object)
                };
                let group = if identifies {
                    nethack_data::tables::DEF_OC_SYMS[object_class as usize].symbol as u8
                } else {
                    0
                };
                self.add_menu(
                    win,
                    object_glyph,
                    letter,
                    group,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    &object_text,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
                lines.push(letter);
                things.push(Some(object));
            }
        }
        if self.options.instance_flags.force_invmenu && want_reply {
            let is_partial = (allow_extra && extra_choice.is_none())
                || (!lets.is_empty()
                    && lets.len() < self.hero_extras.inventory_count(&self.objects, true));
            let choice = if is_partial {
                Some((b'*', "(list everything)"))
            } else if lets.is_empty() {
                Some((b'?', "(list likely candidates)"))
            } else {
                None
            };
            if let Some((key, text)) = choice {
                self.add_menu_heading(win, "Special");
                self.add_menu(
                    win,
                    crate::display::NO_GLYPH,
                    key,
                    0,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    text,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
                lines.extend([0, key]);
                things.extend([None, None]);
            }
        }
        self.window.end_menu(win, query);
        if identifies {
            return (self.identify_choices(win, &things), -1);
        }
        let n = self.select_menu(win, if want_reply { PICK_ONE } else { PICK_NONE });
        match n {
            None => (0x1b, -1),
            Some(picks) => picks.first().map_or((0, -1), |p| (lines[p.line], p.count)),
        }
    }

    /// Starts wizard mode's identifying menu, with a line for everything.
    /// C: invent.c:display_pickinv()
    fn add_identify_choice(&mut self, win: WindowId) {
        let unknown = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .filter(|&o| self.objects.not_fully_identified(&self.catalog, o))
            .count();
        if unknown == 0 {
            self.add_menu_text(win, "Debug Identify");
            self.add_menu_text(win, "(all items are permanently identified already)");
            return;
        }
        let s = if unknown == 1 { "" } else { "s" };
        self.add_menu_text(
            win,
            &format!("Debug Identify -- unidentified or partially identified item{s}"),
        );
        let key = self.options.instance_flags.override_id as u8;
        let text = if unknown == 1 {
            "select it to permanently identify".to_owned()
        } else {
            format!(
                "select any or all of them to permanently identify ({} for all)",
                crate::command::visible_control(key)
            )
        };
        self.add_menu(
            win,
            crate::display::NO_GLYPH,
            b'_',
            key,
            TextAttribute::NONE.0,
            NO_COLOR,
            &text,
            MENU_ITEMFLAGS_SKIPINVERT,
            true,
        );
    }

    /// Identifies what the player picks from menu `win`, with `things` on its
    /// lines and everything on the second.
    /// C: invent.c:display_pickinv()
    fn identify_choices(&mut self, win: WindowId, things: &[Option<ObjectId>]) -> u8 {
        let picks = self.select_menu(win, PICK_ANY);
        let Some(picks) = picks else {
            return 0x1b;
        };
        if !picks.is_empty() {
            self.options.instance_flags.override_id = 0;
        }
        for pick in picks {
            match things[pick.line] {
                None => {
                    self.identify_pack(0, false);
                    break;
                }
                Some(object) => {
                    if self.objects.not_fully_identified(&self.catalog, object) {
                        self.identify(object);
                    }
                }
            }
        }
        0
    }

    /// C: invent.c:display_inventory()
    pub(crate) fn display_inventory(&mut self, lets: &[u8], want_reply: bool) -> u8 {
        if let Some(entry) = self.context.pop_queued_command() {
            // C takes `lets` for class symbols here, but is only called
            // with a queue without them.
            if let crate::command::QueuedCommand::Key(key) = entry
                && self
                    .hero_extras
                    .inventory_object_at(&self.objects, key)
                    .is_some()
            {
                return key;
            }
            self.context.loop_state.canned_queue.clear();
            return 0;
        }
        self.display_pick_inventory(lets, None, None, false, want_reply)
            .0
    }

    /// Shows the inventory, or `lets` of it, and what to do with the item
    /// picked. With `in_use`, it is listed by how it is used.
    /// C: invent.c:dispinv_with_action()
    fn display_inventory_with_action(
        &mut self,
        lets: &[u8],
        in_use: bool,
        label: Option<&'static str>,
    ) -> CommandResult {
        let menu_mode = lets.len() != 1 || self.options.instance_flags.menu_requested;
        let saved_force_menu = std::mem::take(&mut self.options.instance_flags.force_invmenu);
        let saved_sort_order = self.flags.sortloot;
        if in_use {
            self.flags.sortloot = b'i' as i8;
            self.context.loop_state.in_use_label = label;
        }
        let c = self.display_inventory(lets, menu_mode);
        self.flags.sortloot = saved_sort_order;
        self.context.loop_state.in_use_label = None;
        self.options.instance_flags.force_invmenu = saved_force_menu;
        if c != 0 && c != 0x1b {
            let found = self.hero_extras.inventory_object_at(&self.objects, c);
            if let Some(object) = found {
                return self.item_actions(object);
            }
        }
        CommandResult::OK
    }

    /// The `i` command.
    /// C: invent.c:ddoinv()
    pub(crate) fn inventory_command(&mut self) -> CommandResult {
        self.display_inventory_with_action(&[], false, None)
    }

    /// The `"` command: the hero's amulet.
    /// C: invent.c:dopramulet()
    pub(crate) fn print_amulet_command(&mut self) -> CommandResult {
        let lets = self
            .objects
            .inventory_letters(&[self.hero_extras.worn.amulet]);
        if lets.is_empty() {
            self.you("are not wearing an amulet.");
            return CommandResult::OK;
        }
        self.display_inventory_with_action(&lets, true, Some("Amulet"))
    }

    /// The `[` command: the hero's armor.
    /// C: invent.c:doprarm()
    /// C: invent.c:noarmor()
    pub(crate) fn print_armor_command(&mut self) -> CommandResult {
        let w = &self.hero_extras.worn;
        let lets = self.objects.inventory_letters(&[
            w.body_armor,
            w.cloak,
            w.shield,
            w.helmet,
            w.gloves,
            w.boots,
            w.shirt,
        ]);
        if lets.is_empty() {
            let Some(skin) = self.hero_extras.worn.skin else {
                self.you("are not wearing any armor.");
                return CommandResult::OK;
            };
            // "Set of <color> dragon scales" is "<color> scales", and "<color>
            // dragon scale mail" is "<color> scale mail".
            let name = self.simple_object_names(skin);
            let name = name.strip_prefix("set of ").unwrap_or(&name);
            let name = name.replacen(" dragon ", " ", 1);
            self.you(&format!(
                "are not wearing armor but have {name} embedded in your skin."
            ));
            return CommandResult::OK;
        }
        self.display_inventory_with_action(&lets, true, None)
    }

    /// The `$` command: the hero's gold.
    /// C: invent.c:doprgold()
    pub(crate) fn print_gold_command(&mut self) -> CommandResult {
        let hero_money = self.hero_extras.money_count(&self.objects);
        let hidden_money = self.hero_extras.hidden_gold(&self.objects, false);
        if self.flags.verbose {
            let mut buf = if hero_money == 0 {
                "wallet is empty".to_owned()
            } else {
                format!(
                    "wallet contains {hero_money} {}",
                    self.hero.currency(&mut self.rng, hero_money)
                )
            };
            if hidden_money != 0 {
                let (and, more) = if hero_money != 0 {
                    ("and", "more".to_owned())
                } else {
                    ("but", self.hero.currency(&mut self.rng, hidden_money))
                };
                buf.push_str(&format!(
                    ", {and} you have {hidden_money} {more} stashed away in your pack"
                ));
            }
            self.your(&format!("{buf}."));
        } else if hero_money + hidden_money != 0 {
            let total = hero_money + hidden_money;
            let currency = self.hero.currency(&mut self.rng, total);
            self.you(&format!("are carrying a total of {total} {currency}."));
        } else {
            self.you("have no money.");
        }
        self.report_shop_finances();
        if hero_money != 0 && self.options.instance_flags.menu_requested {
            self.display_inventory_with_action(b"$", false, None);
        }
        CommandResult::OK
    }

    /// The `=` command: the hero's rings.
    /// C: invent.c:doprring()
    pub(crate) fn print_rings_command(&mut self) -> CommandResult {
        let rings = [
            self.hero_extras.worn.right_ring,
            self.hero_extras.worn.left_ring,
        ];
        let lets = self.objects.inventory_letters(&rings);
        if lets.is_empty() {
            self.you("are not wearing any rings.");
            return CommandResult::OK;
        }
        let odd = rings
            .iter()
            .flatten()
            .any(|&r| self.objects.get(r).class != RING_CLASS);
        let in_use = odd || lets.len() > 1 || self.options.instance_flags.menu_requested;
        let label = if lets.len() == 1 { "Ring" } else { "Rings" };
        self.display_inventory_with_action(&lets, in_use, Some(label))
    }

    /// The `(` command: the tools the hero is using.
    /// C: invent.c:doprtool()
    pub(crate) fn print_tools_command(&mut self) -> CommandResult {
        let tools: Vec<_> = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .filter(|&o| self.objects.tool_being_used(&self.hero_extras, o))
            .map(Some)
            .take(52)
            .collect();
        if tools.is_empty() {
            self.you("are not using any tools.");
            return CommandResult::OK;
        }
        let lets = self.objects.inventory_letters(&tools);
        self.display_inventory_with_action(&lets, true, None)
    }

    /// The `)` command: what the hero wields.
    /// C: invent.c:doprwep()
    pub(crate) fn print_weapon_command(&mut self) -> CommandResult {
        let w = [
            self.hero_extras.worn.weapon,
            self.hero_extras.worn.swap_weapon,
            self.hero_extras.worn.quiver,
        ];
        let Some(weapon) = w[0] else {
            let how = self.empty_handed();
            self.you(&format!("are {how}."));
            return CommandResult::OK;
        };
        if !self.options.instance_flags.menu_requested {
            self.print_inventory_item("", weapon, 0);
            if let Some(swap) = w[1].filter(|_| self.hero.two_weapon) {
                self.print_inventory_item("", swap, 0);
            }
            return CommandResult::OK;
        }
        let lets = self.objects.inventory_letters(&w);
        self.display_inventory_with_action(&lets, true, None)
    }

    /// How a hero wielding nothing is described.
    /// C: wield.c:empty_handed()
    pub(crate) fn empty_handed(&self) -> &'static str {
        if self.hero_extras.worn.gloves.is_some() {
            "empty handed"
        } else if self.catalog.monster_types[self.hero.current_species.index()].humanoid() {
            "bare handed"
        } else {
            "not wielding anything"
        }
    }

    /// The `*` command: everything the hero is using.
    /// C: invent.c:doprinuse()
    pub(crate) fn print_in_use_command(&mut self) -> CommandResult {
        let invent = self.objects.object_chain(self.hero_extras.inventory);
        if !invent
            .into_iter()
            .any(|o| self.objects.is_in_use(&self.hero_extras, o))
        {
            self.you("are not wearing or wielding anything.");
            return CommandResult::OK;
        }
        self.display_inventory_with_action(&[], true, None)
    }

    /// Adds what the hero is using (of `lets`) to menu `win`, recording
    /// the letter each line picks; whether there was anything.
    fn add_in_use(&mut self, win: WindowId, lets: &[u8], lines: &mut Vec<u8>, puzzling: bool) {
        // Bare hands take the place of a weapon: rating 12, "Weapons".
        let mut used: Vec<(Option<ObjectId>, usize, usize)> = Vec::new();
        if self.hero_extras.worn.weapon.is_none() {
            used.push((None, 12, 3));
        }
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.is_in_use(&self.hero_extras, object) {
                let (rating, heading) = self.objects.in_use_classify(&self.hero, object);
                used.push((Some(object), rating, heading));
            }
        }
        if let [(None, ..)] = used[..] {
            used.clear();
        }
        // Upstream bug UB-074 (docs/upstream-bugs.md): bug-compatible with C,
        // which does not classify, so gives no heading to, a lone thing.
        if let [(_, _, heading)] = &mut used[..] {
            *heading = 0;
        }
        used.sort_by_key(|u| std::cmp::Reverse(u.1));
        let mut previous = 0;
        let mut first = true;
        for (object, _, heading) in used {
            let letter = object.map_or(b'-', |o| self.objects.get(o).inventory_letter as u8);
            if !lets.is_empty() && !lets.contains(&letter) {
                continue;
            }
            if std::mem::take(&mut first) {
                self.add_menu_heading(win, "Inventory in use");
                lines.push(0);
            }
            if heading != previous {
                let text = match heading {
                    1 => "Miscellaneous",
                    2 => "Worn Armor",
                    3 => "Wielded/Readied Weapons",
                    _ => self
                        .context
                        .loop_state
                        .in_use_label
                        .unwrap_or("Accessories"),
                };
                self.add_menu_heading(win, text);
                lines.push(0);
                previous = heading;
            }
            let (glyph, name) = match object {
                Some(object) => {
                    let glyph = self.object_to_glyph(object);
                    let text = if puzzling {
                        self.full_object_name_with_gender(object)
                    } else {
                        self.full_object_name(object)
                    };
                    (glyph, text)
                }
                None => {
                    let bare = if self.hero_extras.worn.gloves.is_some() {
                        "gloved"
                    } else {
                        "bare"
                    };
                    let hands = crate::object::names::grammar::plural(
                        self.hero
                            .body_part(&self.catalog, crate::monster::body_parts::HAND),
                    );
                    (
                        crate::display::NO_GLYPH,
                        format!("{bare} {hands} (no weapon)"),
                    )
                }
            };
            self.add_menu(
                win,
                glyph,
                letter,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                &name,
                MENU_ITEMFLAGS_NONE,
                true,
            );
            lines.push(letter);
        }
    }

    /// Asks for the symbol of a class, or the letter of another kind, of which
    /// to list what the hero carries: the number of the class or the letter.
    /// None if there is nothing like that.
    /// C: invent.c:dotypeinv()
    fn ask_inventory_type(&mut self, query: &str, billed: bool) -> Option<i32> {
        let carried = self.objects.object_chain(self.hero_extras.inventory);
        let unpaid = [
            self.hero_extras.inventory,
            self.level.floor_objects,
            self.level.buried_objects,
        ]
        .into_iter()
        .any(|head| self.objects.count_unpaid(head) != 0);
        let curse_states = self.curse_letters_of(&carried);
        let just_picked = self.objects.is_any_just_picked(&carried);
        let kinds = [
            (b'u', unpaid),
            (b'x', billed),
            (b'B', curse_states.contains(&b'B')),
            (b'U', curse_states.contains(&b'U')),
            (b'C', curse_states.contains(&b'C')),
            (b'X', curse_states.contains(&b'X')),
            (b'P', just_picked),
        ];
        let mut choices = self.objects.class_symbols_of(&carried);
        let present = |is_present: bool| {
            let kinds = kinds.iter().filter(move |kind| kind.1 == is_present);
            kinds.map(|kind| kind.0)
        };
        if present(true).next().is_some() {
            choices.push(b' ');
        }
        choices.extend(present(true));
        let shown = choices.len();
        // What the player is not told of, but may ask for.
        choices.push(0x1b);
        choices.extend(present(false));
        for class in nethack_data::tables::DEF_OC_SYMS.iter() {
            let symbol = class.symbol as u8;
            if symbol != 0 && !choices.contains(&symbol) {
                choices.push(symbol);
            }
        }
        let key = if shown > 1 {
            let choices: String = choices.iter().copied().map(char::from).collect();
            let key = self.ask_yes_no(query, &choices, 0, true);
            if key == 0 {
                let messages = self.interface.windows.message;
                self.clear_window(messages);
                return None;
            }
            key
        } else if unpaid {
            b'u'
        } else if billed {
            b'x'
        } else {
            choices[0]
        };
        if key == b'x' || (key == b'X' && billed && !curse_states.contains(&b'X')) {
            if !billed {
                let on_bill = if unpaid { " on your shopping bill" } else { "" };
                self.print_message(&format!("No used-up objects{on_bill}."));
                return None;
            }
            return Some(i32::from(b'x'));
        }
        if key == b'u' || (key == b'U' && unpaid && !curse_states.contains(&b'U')) {
            if !unpaid {
                self.you("are not carrying any unpaid objects.");
                return None;
            }
            return Some(i32::from(b'u'));
        }
        if choices[shown..].contains(&key) {
            self.you(match key {
                b'B' => "have no known to be blessed objects.",
                b'U' => "have no known to be uncursed objects.",
                b'C' => "have no known to be cursed objects.",
                b'X' => "have no objects whose blessed/uncursed/cursed status is unknown.",
                b'P' => "have no objects that were just picked up.",
                _ => "have no such objects.",
            });
            return None;
        }
        Some(if b"BUCXP".contains(&key) {
            i32::from(key)
        } else {
            i32::from(crate::lua::obj::object_class_from_char(key as i8))
        })
    }

    /// The `I` command: the inventory of one kind.
    /// C: invent.c:dotypeinv()
    /// C: invent.c:this_type_only()
    /// C: invent.c:tally_BUCX()
    pub(crate) fn type_inventory_command(&mut self) -> CommandResult {
        let billed = self.hero.shops[0] != 0 && self.owes_for_used_up();
        if self.hero_extras.inventory.is_none() && !billed {
            self.you("aren't carrying anything.");
            return CommandResult::OK;
        }
        let query = "What type of object do you want an inventory of?";
        let kind = if matches!(self.flags.menu_style, MENU_FULL | MENU_PARTIAL) {
            let flags = crate::object::pickup::CategoryFlags {
                buc_types: true,
                just_picked: true,
                billed,
                include_venom: true,
                ..Default::default()
            };
            let picks = self.query_category(query, self.hero_extras.inventory, flags, PICK_ONE);
            let Some(&(kind, _)) = picks.first() else {
                return CommandResult::OK;
            };
            kind
        } else {
            match self.ask_inventory_type(query, billed) {
                Some(kind) => kind,
                None => return CommandResult::OK,
            }
        };
        if kind == i32::from(b'x') {
            self.show_used_up_bill();
            return CommandResult::OK;
        } else if kind == i32::from(b'u') {
            self.show_unpaid();
            return CommandResult::OK;
        }
        let letter = u8::try_from(kind).ok().filter(|c| b"BUCXP".contains(c));
        let title = letter.map(|c| match c {
            b'B' => "Items known to be blessed:",
            b'U' => "Items known to be uncursed:",
            b'C' => "Items known to be cursed:",
            b'X' => "Items whose blessed/uncursed/cursed status is unknown:",
            _ => "Items that were just picked up:",
        });
        let objects: Vec<ObjectId> = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .filter(|&o| match letter {
                Some(b'P') => self.objects.get(o).previously_picked_up,
                Some(c) => self.objects.curse_status_of(&self.flags, o) == c,
                None => i32::from(self.objects.get(o).class) == kind,
            })
            .collect();
        let flags = crate::object::pickup::ObjectListFlags {
            use_inventory_letters: self.flags.invlet_constant,
            in_inventory_order: true,
            include_venom: true,
            title,
            ..Default::default()
        };
        let picks = self.query_object_list("", &objects, flags, PICK_ONE);
        if let Some(&(object, _)) = picks.as_ref().and_then(|p| p.first()) {
            self.item_actions(object);
        }
        CommandResult::OK
    }

    /// The `#adjust` command: moves an object to another letter.
    /// C: invent.c:doorganize()
    pub(crate) fn organize_command(&mut self) -> CommandResult {
        let invent = self.objects.object_chain(self.hero_extras.inventory);
        let only_gold = match invent[..] {
            [only] => self.objects.get(only).class == COIN_CLASS,
            _ => false,
        };
        if invent.is_empty() || only_gold {
            let what = if only_gold { "adjustable" } else { "to adjust" };
            self.you(&format!("aren't carrying anything {what}."));
            return CommandResult::OK;
        }
        if !self.flags.invlet_constant {
            self.hero_extras
                .reassign_inventory_letters(&mut self.objects);
        }
        // C checks that gold is in its slot, or it can be adjusted.
        match self.get_object("adjust", adjust_ok, true, true) {
            Some(Chosen::Object(object)) => self.organize_core(object),
            _ => CommandResult::CANCEL,
        }
    }

    /// Splits a stack picked from the inventory menu, to another letter.
    /// C: invent.c:adjust_split()
    pub(crate) fn adjust_split(&mut self) -> CommandResult {
        use crate::command::{GC_CONDHIST, GC_ECHOFIRST};
        let Some(Chosen::Object(object)) = self.get_object("split", adjust_ok, false, false) else {
            return CommandResult::FAIL;
        };
        let quantity = self.objects.get(object).quantity;
        if quantity < 2 || self.objects.get(object).kind == GOLD_PIECE {
            return CommandResult::FAIL;
        }
        let amount = if quantity == 2 {
            1
        } else {
            let dig = self.ask_yes_no("Split off how many?", "", 0, true);
            if !dig.is_ascii_digit() {
                self.print_message("Never mind.");
                return CommandResult::CANCEL;
            }
            let (let_, n) = self.get_count(None, dig, 0, GC_ECHOFIRST | GC_CONDHIST);
            if !matches!(let_, b' ' | b'\r' | b'\n') {
                self.print_message("Never mind.");
                return CommandResult::CANCEL;
            }
            i64::from(n)
        };
        if amount < 1 || amount >= quantity {
            let what = if amount < 1 {
                "at least 1".to_owned()
            } else {
                format!("less than {quantity}")
            };
            self.print_message(&format!(
                "Amount to split from current stack must be {what}."
            ));
            return CommandResult::CANCEL;
        }
        let object = self.split_object(object, amount);
        self.organize_core(object)
    }

    /// Asks for a letter for `object`, and moves it there, merging or
    /// swapping with what is there.
    /// C: invent.c:doorganize_core()
    /// C: mkobj.c:clear_splitobjs()
    fn organize_core(&mut self, item: ObjectId) -> CommandResult {
        let mut item = item;
        let letter = self.objects.get(item).inventory_letter;
        // The stack it was split from comes before it, if it was.
        let splitting = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| {
                let o = self.objects.get(o);
                o.next == Some(item) && o.inventory_letter == letter
            });
        // The letters free, or of stacks it would merge with.
        let mut free: Vec<u8> = (b'a'..=b'z').chain(b'A'..=b'Z').collect();
        if !self.flags.invlet_constant {
            // Only up to the first open slot.
            let used = self.hero_extras.inventory_count(&self.objects, false);
            free.truncate(used + usize::from(splitting.is_none()));
        }
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if object != item && !self.mergeable(object, item) {
                let let_ = self.objects.get(object).inventory_letter as u8;
                if let_ == b'#' {
                    free.push(let_);
                } else {
                    free.retain(|&c| c != let_);
                }
            }
        }
        if free.len() > 5 {
            free = compact_letter_ranges(&free);
        }
        let what = if splitting.is_some() {
            format!("Split {}", self.objects.get(item).quantity)
        } else {
            "Adjust letter".to_owned()
        };
        let question = format!(
            "{what} to what [{}] (? see used letters)?",
            String::from_utf8_lossy(&free)
        );
        let mut tries = 1;
        let mut ever_mind = false;
        let let_ = loop {
            let mut let_ = self.ask_yes_no(&question, "", 0, true);
            let mut quit = false;
            if let_ == b'?' || let_ == b'*' {
                let avoid = if splitting.is_some() { letter as u8 } else { 0 };
                let_ = self.display_used_inventory_letters(avoid);
                if let_ == 0 {
                    // C's for loop counts this try.
                    tries += 1;
                    continue;
                }
                quit = let_ == 0x1b;
            }
            quit |= matches!(let_, b' ' | b'\r' | b'\n' | 0x1b | 0)
                || (splitting.is_some() && let_ == letter as u8);
            if !quit && let_ == b'$' {
                self.print_message("Only gold coins may be moved into the '$' slot.");
                ever_mind = true;
                quit = true;
            }
            if !quit {
                if let_.is_ascii_alphabetic() || (free.contains(&let_) && let_ != b'-') {
                    break let_ as i8;
                }
                if tries < 5 {
                    self.print_message("Select an inventory slot letter.");
                    tries += 1;
                    continue;
                }
            }
            if let Some(s) = splitting {
                self.merged(s, item);
            }
            if !ever_mind {
                self.print_message("Never mind.");
            }
            return CommandResult::OK;
        };

        let collect = let_ == letter;
        let mut adjust_type = if collect {
            "Collecting:"
        } else if splitting.is_none() {
            "Moving:"
        } else {
            "Splitting:"
        };
        let extract = |g: &mut Game, item| {
            let mut head = g.hero_extras.inventory;
            g.objects.extract_from_chain(item, &mut head);
            g.hero_extras.inventory = head;
        };
        let name = |g: &Game, o: ObjectId| g.objects.get(o).given_name().map(str::to_owned);
        extract(self, item);
        let mut bumped = None;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let (first_name, object_name) = (name(self, object), name(self, item));
            let names_fit = first_name.is_none() || first_name == object_name;
            if collect {
                if names_fit && let Some(m) = self.merged(object, item) {
                    item = m;
                    extract(self, item);
                }
                continue;
            }
            if self.objects.get(object).inventory_letter != let_ {
                continue;
            }
            if names_fit && let Some(m) = self.merged(object, item) {
                adjust_type = "Merging:";
                item = m;
                extract(self, item);
                break;
            }
            let Some(splitting) = splitting else {
                adjust_type = "Swapping:";
                self.objects.get_mut(object).inventory_letter = letter;
                break;
            };
            // Only the stack left behind keeps the name, if merging.
            if object_name.is_some() && self.objects.get(item).artifact == 0 {
                let set = |g: &mut Game, n| {
                    if let Some(x) = g.objects.get_mut(item).extensions.as_mut() {
                        x.name = n;
                    }
                };
                set(self, None);
                if !self.mergeable(object, item) {
                    set(self, object_name);
                }
            }
            if let Some(m) = self.merged(object, item) {
                adjust_type = "Splitting and merging:";
                item = m;
                extract(self, item);
            } else if self.hero_extras.inventory_count(&self.objects, false) >= 52 {
                // Undo the split.
                self.merged(splitting, item);
                self.your("pack is too full.");
                return CommandResult::OK;
            } else {
                bumped = Some(object);
                extract(self, object);
            }
            break;
        }
        let insert = |g: &mut Game, item| {
            let head = g.hero_extras.inventory;
            let o = g.objects.get_mut(item);
            o.next = head;
            o.location = crate::object::OBJ_INVENT;
            g.hero_extras.inventory = Some(item);
            g.hero_extras.reorder_inventory(&mut g.objects);
        };
        self.objects.get_mut(item).inventory_letter = let_;
        insert(self, item);
        if let Some(b) = bumped {
            self.objects
                .assign_inventory_letter(&mut self.hero_extras, b);
            insert(self, b);
        }
        self.print_inventory_item(adjust_type, item, 0);
        if let Some(b) = bumped {
            self.print_inventory_item("Moving:", b, 0);
        }
        if splitting.is_some() {
            self.context.action.object_split.parent_id = 0;
            self.context.action.object_split.child_id = 0;
        }
        self.update_inventory();
        CommandResult::OK
    }

    /// Shows the letters in use but `avoided_letter`, to pick one: 0 if none,
    /// ESC if cancelled.
    /// C: invent.c:display_used_invlets()
    fn display_used_inventory_letters(&mut self, avoided_letter: u8) -> u8 {
        let win = self
            .window
            .create_window(crate::interface::window::WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut lines = Vec::new();
        let invent = self.objects.object_chain(self.hero_extras.inventory);
        for class in self.flags.class_passes(self.flags.sortpack, false) {
            let mut first = true;
            for &object in &invent {
                let o = self.objects.get(object);
                let letter = o.inventory_letter as u8;
                if letter == avoided_letter || class.is_some_and(|c| c != o.class) {
                    continue;
                }
                if let Some(c) = class.filter(|_| std::mem::take(&mut first)) {
                    let heading = class_heading_text(c, false, false);
                    self.add_menu_heading(win, &heading);
                    lines.push(0);
                }
                let glyph = self.object_to_glyph(object);
                let name = self.full_object_name(object);
                self.add_menu(
                    win,
                    glyph,
                    letter,
                    0,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    &name,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
                lines.push(letter);
            }
        }
        self.window.end_menu(win, Some("Inventory letters used:"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        match picks {
            None => 0x1b,
            Some(p) => p.first().map_or(0, |p| lines[p.line]),
        }
    }

    /// The name of the dungeon feature at (`x`, `y`), if any.
    /// C: invent.c:dfeature_at()
    /// C: dbridge.c:is_drawbridge_wall()
    pub(super) fn feature_at(&mut self, x: i16, y: i16) -> Option<String> {
        use crate::dungeon::level::{D_BROKEN, D_ISOPEN, D_NODOOR};
        let level = *self
            .level
            .cell(Coord { x, y })
            .expect("callers ask about the hero's place, which is on the map");
        let terrain = level.terrain;
        let mut map_symbol: Option<u32> = None;
        let mut dungeon_feature: Option<String> = None;
        let stairway = self
            .level
            .stairs
            .iter()
            .find(|s| s.position == Coord { x, y });

        if terrain == Terrain::Door {
            match level.door_flags {
                D_NODOOR => map_symbol = Some(S_ndoor),
                D_ISOPEN => map_symbol = Some(S_vodoor),
                D_BROKEN => dungeon_feature = Some("broken door".to_owned()),
                _ => map_symbol = Some(S_vcdoor),
            }
            // Override door description for open drawbridge.
            if self.level.is_drawbridge_wall(x, y) {
                dungeon_feature = Some("open drawbridge portcullis".to_owned());
                map_symbol = None;
            }
        } else if terrain == Terrain::Fountain {
            map_symbol = Some(S_fountain);
        } else if terrain == Terrain::Throne {
            map_symbol = Some(S_throne);
        } else if self.level.is_lava(x, y) {
            map_symbol = Some(S_lava);
        } else if self.level.is_ice(x, y) {
            dungeon_feature = Some(self.ice_description(Coord { x, y }));
        } else if self.is_pool(x, y) {
            dungeon_feature = Some("pool of water".to_owned());
        } else if terrain == Terrain::Sink {
            map_symbol = Some(S_sink);
        } else if terrain == Terrain::Altar {
            use crate::display::AM_SANCTUM;
            // C altarmask; align.h:Amask2align(), as in a_gname_at().
            let align: i8 = match level.door_flags & 7 {
                0 => -128,
                4 => 1,
                m => m as i8 - 2,
            };
            dungeon_feature = Some(format!(
                "{}altar to {} ({})",
                if level.door_flags & AM_SANCTUM != 0 {
                    "high "
                } else {
                    ""
                },
                self.hero_extras.alignment_god_name(align),
                crate::hero::role::alignment_text(align)
            ));
        } else if let Some(stairway) = stairway {
            dungeon_feature = Some(self.topology.stairs_description(&self.hero, stairway, true));
        } else if terrain == Terrain::DrawbridgeDown {
            map_symbol = Some(S_vodbridge);
        } else if terrain == Terrain::DrawbridgeWall {
            map_symbol = Some(S_vcdbridge);
        } else if terrain == Terrain::Grave {
            map_symbol = Some(S_grave);
        } else if terrain == Terrain::Tree {
            map_symbol = Some(S_tree);
        } else if terrain == Terrain::IronBars {
            dungeon_feature = Some("set of iron bars".to_owned());
        }
        if let Some(map_symbol) = map_symbol {
            dungeon_feature = DEFSYMS[map_symbol as usize].explanation.map(str::to_owned);
        }
        dungeon_feature
    }

    /// Looks at what is at the hero's spot. `object_count` above 0 means
    /// autopickup is running; `flags` are C's `LOOKHERE_*`.
    /// C: invent.c:look_here()
    pub(super) fn look_here(&mut self, object_count: i32, flags: u32) -> CommandResult {
        const LOOKHERE_PICKED_SOME: u32 = 1;
        let blind = self.hero.blind();
        let verb = if blind { "feel" } else { "see" };
        let picked_some = flags & LOOKHERE_PICKED_SOME != 0;
        let skip_feature = flags & LOOK_HERE_SKIPS_FEATURE != 0;
        let skip_objects = self.flags.pile_limit > 0 && object_count >= self.flags.pile_limit;
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            return self.look_inside_engulfer(engulfer);
        }
        if !skip_objects {
            let region = self.level.visible_region_at(hero_x, hero_y);
            let trap = self
                .level
                .trap_at(Coord {
                    x: hero_x,
                    y: hero_y,
                })
                .filter(|&t| self.level.traps[t].seen);
            let mut here = Vec::new();
            if let Some(r) = region {
                here.push(format!("a {} cloud", self.level.cloud_kind(r)));
            }
            if let Some(t) = trap {
                let trap_type = self.level.traps[t].kind;
                here.push(an(&self.trap_name(trap_type, false)));
            }
            if !here.is_empty() {
                self.there(&format!("is {} here.", here.join(" and ")));
            }
        }

        let object =
            self.level.objects_at[hero_x as usize * crate::dungeon::level::ROWNO + hero_y as usize];
        let puzzling = self.context.mark_puzzling_corpses(&self.objects, object) != 0;
        let underwater = self.underwater();
        let dungeon_feature = self
            .feature_at(hero_x, hero_y)
            .filter(|feature| !(underwater && feature == "pool of water"));
        let mut skip_feature = skip_feature;
        if blind {
            let hero_level = self.hero.level;
            let drift = self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water");
            if dungeon_feature
                .as_deref()
                .is_some_and(|d| d.starts_with("altar "))
            {
                self.you("try to feel what is here.");
            } else if self.level.is_ice(hero_x, hero_y) {
                // Using describe_decor() to handle ice is simpler than
                // replicating it in the conditional message construction.
                let is_told = self.flags.mention_decor
                    && self.options.instance_flags.previous_decor != Terrain::Ice as i8;
                if !is_told {
                    self.force_decor(false);
                }
                self.you("try to feel what is on it.");
                skip_feature = true; // Ice already described.
            } else {
                let surface_name = self.surface(hero_x, hero_y);
                let place = if drift {
                    "floating here".to_owned()
                } else if !self.can_reach_floor(true) {
                    "lying beneath you".to_owned()
                } else {
                    format!("lying here on the {surface_name}")
                };
                self.you(&format!("try to feel what is {place}."));
                if !drift && dungeon_feature.as_deref() == Some(surface_name) {
                    skip_feature = true;
                }
            }
            let pit = self
                .level
                .trap_at(Coord {
                    x: hero_x,
                    y: hero_y,
                })
                .is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
            if !self.can_reach_floor(pit) {
                self.print_message("But you can't reach it!");
                return CommandResult::OK;
            }
        }
        let result = if blind {
            crate::command::CommandResult::TIME
        } else {
            CommandResult::OK
        };

        let mut feature_message = String::new();
        if let Some(feature) = dungeon_feature.as_deref()
            && !skip_feature
        {
            let p = feature.find(' ').map(|i| &feature[i..]);
            let article = !(feature == "molten lava"
                || feature == "iron bars"
                || feature == "ice"
                || feature.starts_with("frozen ")
                || p.is_some_and(|p| {
                    nethack_data::support::util::compare_ignore_case(p.as_bytes(), b" ice") == 0
                }));
            let feature = if article {
                an(feature)
            } else {
                feature.to_owned()
            };
            feature_message = format!(
                "There {} {feature} here.",
                verb_tense(Some(&feature), "are")
            );
        }

        if object.is_none()
            || self.level.is_lava(hero_x, hero_y)
            || (self.is_pool(hero_x, hero_y) && !self.underwater())
        {
            if dungeon_feature.is_some() && !skip_feature {
                self.print_message(&feature_message);
            }
            self.read_engraving_at(hero_x, hero_y);
            if !skip_objects && (blind || dungeon_feature.is_none()) {
                self.you(&format!("{verb} no objects here."));
            }
            return result;
        }
        let object = object.expect("the case of no objects returned above");
        if skip_objects {
            if dungeon_feature.is_some() && !skip_feature {
                self.print_message(&feature_message);
            }
            self.read_engraving_at(hero_x, hero_y);
            if object_count == 1 && self.objects.get(object).quantity == 1 {
                self.there(&format!(
                    "is {} object here.",
                    if picked_some { "another" } else { "an" }
                ));
            } else {
                let how_many = if object_count == 2 {
                    "two"
                } else if object_count < 5 {
                    "a few"
                } else if object_count < 10 {
                    "several"
                } else {
                    "many"
                };
                self.there(&format!(
                    "are {how_many}{} objects here.",
                    if picked_some { " more" } else { "" }
                ));
            }
            let felt = self
                .objects
                .next_here_chain(Some(object))
                .into_iter()
                .find(|&o| self.will_feel_cockatrice(o));
            if let Some(felt) = felt {
                let its = if object_count > 1 {
                    "Including"
                } else if self.objects.get(felt).quantity > 1 {
                    "They're"
                } else {
                    "It's"
                };
                let name = self.objects.corpse_name(
                    &self.catalog,
                    felt,
                    None,
                    crate::object::names::formatting::CXN_ARTICLE,
                );
                self.print_message(&format!("{its} {name}, unfortunately."));
                self.feel_cockatrice(felt);
            }
        } else if self.objects.get(object).next_here.is_none() {
            if dungeon_feature.is_some() && !skip_feature {
                self.print_message(&feature_message);
            }
            self.read_engraving_at(hero_x, hero_y);
            let name = self.full_object_name_with_price(object);
            self.you(&format!("{verb} here {name}."));
            self.options.instance_flags.last_msg = PLNMSG_ONE_ITEM_HERE;
            self.feel_cockatrice(object);
        } else {
            let message_window = self.interface.windows.message;
            self.window.display_window(message_window, false);
            let text_window = self
                .window
                .create_window(crate::interface::window::WindowKind::Menu);
            if dungeon_feature.is_some() && !skip_feature {
                self.window.put_string(
                    text_window,
                    crate::interface::window::TextAttribute::NONE,
                    &feature_message,
                );
                self.window.put_string(
                    text_window,
                    crate::interface::window::TextAttribute::NONE,
                    "",
                );
            }
            let buf = format!(
                "{} that {} here:",
                if picked_some {
                    "Other things"
                } else {
                    "Things"
                },
                if blind { "you feel" } else { "are" }
            );
            self.window.put_string(
                text_window,
                crate::interface::window::TextAttribute::NONE,
                &buf,
            );
            let mut felt = None;
            for item in self.objects.next_here_chain(Some(object)) {
                if self.will_feel_cockatrice(item) {
                    felt = Some(item);
                    let name = if puzzling {
                        self.full_object_name_with_gender(item)
                    } else {
                        self.full_object_name(item)
                    };
                    let name = format!("{name}...");
                    self.window.put_string(
                        text_window,
                        crate::interface::window::TextAttribute::NONE,
                        &name,
                    );
                    break;
                }
                let name = if puzzling {
                    self.full_object_name_with_price_and_gender(item)
                } else {
                    self.full_object_name_with_price(item)
                };
                self.window.put_string(
                    text_window,
                    crate::interface::window::TextAttribute::NONE,
                    &name,
                );
            }
            self.window.display_window(text_window, true);
            self.destroy_window(text_window);
            if let Some(felt) = felt {
                self.feel_cockatrice(felt);
            }
            self.read_engraving_at(hero_x, hero_y);
        }
        result
    }

    /// Shows all that `monster` has, with the hero if inside it.
    /// C: invent.c:display_minventory()
    pub(crate) fn show_monster_inventory(&mut self, monster: crate::game::MonsterId) {
        let name = self.monster_name_never_it_upper(monster);
        let title = format!(
            "{} possessions:",
            crate::object::names::grammar::possessive(&name)
        );
        let m = self.monsters.get(monster);
        let species = m.species;
        let objects = self.objects.object_chain(m.inventory);
        let flags = crate::object::pickup::ObjectListFlags {
            in_inventory_order: true,
            include_hero: self
                .hero
                .is_engulfed_by(monster)
                .then_some(self.hero.current_species),
            ..Default::default()
        };
        // So that a weapon is "in claw" and the like.
        let own = std::mem::replace(&mut self.hero.current_species, species);
        // In a shop, without prices.
        self.options.instance_flags.suppress_price += 1;
        self.query_object_list(&title, &objects, flags, PICK_NONE);
        self.options.instance_flags.suppress_price -= 1;
        self.hero.current_species = own;
    }

    /// Looks around inside `engulfer`.
    /// C: invent.c:look_here()
    /// C: invent.c:display_minventory()
    fn look_inside_engulfer(&mut self, engulfer: crate::game::MonsterId) -> CommandResult {
        use crate::monster::body_parts::STOMACH;
        let verb = if self.hero.blind() { "feel" } else { "see" };
        let whose = crate::object::names::grammar::possessive(&self.monster_name(engulfer));
        let stomach = self
            .monsters
            .monster_body_part(&self.catalog, engulfer, STOMACH);
        let place = format!("{whose} {stomach}");
        let look = if self.hero.blind() {
            "try"
        } else {
            "look around"
        };
        self.you(&format!("{look} to {verb} what is lying in {place}."));
        let inventory = self.monsters.get(engulfer).inventory;
        if inventory.is_some() {
            let objects = self.objects.object_chain(inventory);
            for &object in &objects {
                self.feel_cockatrice(object);
            }
            let title = if self.hero.blind() {
                "You feel:".to_owned()
            } else {
                format!("Contents of {place}:")
            };
            // C names the engulfer again for a title that it does not use.
            self.monster_name_never_it_upper(engulfer);
            // In a shop, without prices.
            self.options.instance_flags.suppress_price += 1;
            let flags = crate::object::pickup::ObjectListFlags {
                in_inventory_order: true,
                include_hero: Some(self.hero.current_species),
                ..Default::default()
            };
            self.query_object_list(&title, &objects, flags, PICK_NONE);
            self.options.instance_flags.suppress_price -= 1;
        } else {
            self.you(&format!("{verb} no objects here."));
        }
        if self.hero.blind() {
            crate::command::CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// The `:` command.
    /// C: invent.c:dolook()
    pub(crate) fn look_here_command(&mut self) -> CommandResult {
        // The player asked, so show even what rules for messages hide.
        use crate::interface::message::{MSGTYP_NOREP, MSGTYP_NOSHOW};
        const HIDING: u32 = 1 << MSGTYP_NOREP | 1 << MSGTYP_NOSHOW;
        self.options.suspend_message_rules(true, HIDING);
        let result = self.look_here(0, 0);
        self.options.suspend_message_rules(false, HIDING);
        result
    }
}

/// The inventory heading for object class `let_`.
/// C: invent.c:let_to_name()
pub(crate) fn class_heading_text(let_: i8, unpaid: bool, show_symbol: bool) -> String {
    let class_name = CLASS_NAMES[let_ as usize];
    let unpaid = if unpaid { "Unpaid " } else { "" };
    if !show_symbol {
        return format!("{unpaid}{class_name}");
    }
    // C pads to eight, but leaves room for one more.
    let padding = 7usize.saturating_sub(class_name.len());
    let symbol = char::from(nethack_data::tables::DEF_OC_SYMS[let_ as usize].symbol as u8);
    format!("{unpaid}{class_name}{:padding$}  ('{symbol}')", "")
}

impl DungeonTopology {
    /// What the hero calls stairway `stairway`: "staircase" (with `staircase`)
    /// or "stairs", or "ladder", up or down, and where to.
    /// C: stairs.c:stairs_description()
    /// C: stairs.c:known_branch_stairs()
    fn stairs_description(
        &self,
        hero: &Hero,
        stairway: &crate::dungeon::level::Stairway,
        staircase: bool,
    ) -> String {
        let destination = stairway.destination;
        let stairs = if stairway.is_ladder {
            "ladder"
        } else if staircase {
            "staircase"
        } else {
            "stairs"
        };
        let up_or_down = if stairway.up { "up" } else { "down" };
        let known_branch = destination.dungeon != hero.level.dungeon && stairway.traversed;
        if !known_branch {
            let mut out = format!("{stairs} {up_or_down}");
            if stairway.traversed {
                let special = destination.dungeon == self.special_dungeons.quest;
                let to_level = if special {
                    i32::from(destination.level)
                } else {
                    self.depth(destination)
                };
                out.push_str(&format!(" to level {to_level}"));
            }
            out
        } else if hero.level.dungeon == 0 && hero.level.level == 1 && stairway.up {
            if hero.special_items.amulet {
                // Minimize our expectations about what comes next.
                let plane = ["earth", "air", "fire", "water"]
                    .iter()
                    .any(|name| self.is_named(destination, name));
                let to = if plane {
                    "to the Elemental Planes"
                } else {
                    "to the end game"
                };
                format!("branch {stairs} {up_or_down} {to}")
            } else {
                format!("{stairs} {up_or_down} out of the dungeon")
            }
        } else {
            let dungeon_name = &self.dungeons[destination.dungeon as usize].definition.name;
            format!("branch {stairs} {up_or_down} to {dungeon_name}").replace("The ", "the ")
        }
    }
}

impl ObjectStore {
    /// How `object` sorts among things in use, most important highest, and
    /// its heading.
    /// C: invent.c:inuse_classify()
    fn in_use_classify(&self, hero: &Hero, object: ObjectId) -> (usize, usize) {
        const LEFT_HANDED: u8 = 1;
        let o = self.get(object);
        let w = o.worn_mask & (W_ACCESSORY | W_WEAPONS | W_ARMOR);
        let (off, main) = if hero.handedness == LEFT_HANDED {
            (W_RINGR, W_RINGL)
        } else {
            (W_RINGL, W_RINGR)
        };
        let uses = [
            (1, w.is_empty() && o.kind == LEASH && o.corpse_species != 0),
            (1, w.is_empty() && o.class == TOOL_CLASS && o.lit),
            (2, w.contains(W_ARMU)),
            (2, w.contains(W_ARMF)),
            (2, w.contains(W_ARMG)),
            (2, w.contains(W_ARMH)),
            (2, w.contains(W_ARMS)),
            (2, w.contains(W_ARMC)),
            (2, w.contains(W_ARM)),
            (3, w.contains(W_QUIVER)),
            (3, w.contains(W_SWAPWEP)),
            (3, w.contains(W_WEP)),
            (4, w.contains(W_TOOL)),
            (4, w.contains(off)),
            (4, w.contains(main)),
            (4, w.contains(W_AMUL)),
        ];
        match uses.iter().position(|u| u.1) {
            Some(i) => (i + 1, uses[i].0),
            None => (0, 0),
        }
    }
}

impl Context {
    /// Marks the letters of corpses in the list from `head` on (by `next`,
    /// even for a pile on the floor) that are of one species but did not
    /// stack, because their genders differ, so that their names can tell
    /// them apart. Returns how many pairs there are.
    /// C: invent.c:check_for_puzzling_nonmerge()
    pub fn mark_puzzling_corpses(&mut self, objects: &ObjectStore, head: Option<ObjectId>) -> i32 {
        const LETTERS: usize = INVLET_BASIC as usize;
        // Upstream bug UB-109 (docs/upstream-bugs.md): bug-compatible with
        // C, where a letter with no corpse counts as a giant ant (species 0)
        // of gender 0, which differs from any corpse's: a giant ant corpse
        // is always puzzling.
        let mut species = [0; LETTERS + 1];
        let mut genders = [0; LETTERS + 1];
        let mut count = 0;
        self.loop_state.puzzling_letters = 0;
        let mut at_least_one = false;
        for object in objects.object_chain(head) {
            let o = objects.get(object);
            if o.kind == CORPSE
                && (0..i32::from(NUMMONS)).contains(&o.corpse_species)
                && let Some(index) =
                    crate::object::names::formatting::inventory_letter_index(o.inventory_letter)
            {
                species[index] = o.corpse_species;
                genders[index] = if o.special & CORPSTAT_MALE != 0 {
                    CORPSTAT_MALE
                } else {
                    CORPSTAT_FEMALE
                };
                at_least_one = true;
            }
        }
        if at_least_one {
            for i in 0..LETTERS {
                for k in i + 1..LETTERS {
                    if species[k] == species[i] && genders[k] != genders[i] {
                        count += 1;
                        self.loop_state.puzzling_letters |= 1 << i | 1 << k;
                    }
                }
            }
        }
        count
    }
}

impl HeroExtras {
    /// Gives the inventory new letters in its order, with gold first.
    /// C: invent.c:reassign()
    pub(crate) fn reassign_inventory_letters(&mut self, objects: &mut ObjectStore) {
        let items = objects.object_list(self.inventory, false);
        let is_gold = |&item: &ObjectId| objects.get(item).class == COIN_CLASS;
        let gold = items.iter().copied().find(is_gold);
        let mut previous = gold;
        let mut count = 0;
        self.inventory = gold.or(items.first().copied());
        for item in items.into_iter().filter(|&item| Some(item) != gold) {
            if let Some(previous) = previous {
                objects.get_mut(previous).next = Some(item);
            }
            let object = objects.get_mut(item);
            object.next = None;
            object.inventory_letter = match count {
                0..26 => b'a' as i8 + count as i8,
                26..52 => b'A' as i8 + (count - 26) as i8,
                _ => NOINVSYM as i8,
            };
            previous = Some(item);
            count += 1;
        }
        if let Some(gold) = gold {
            objects.get_mut(gold).inventory_letter = b'$' as i8;
        }
        self.last_inventory_letter = count.min(51);
    }

    /// The carried object with letter `inventory_letter`.
    fn inventory_object_at(&self, objects: &ObjectStore, letter: u8) -> Option<ObjectId> {
        objects
            .object_chain(self.inventory)
            .into_iter()
            .find(|&o| objects.get(o).inventory_letter as u8 == letter)
    }
}

impl ObjectStore {
    /// Whether the hero is using tool `object`.
    /// C: invent.c:tool_being_used()
    fn tool_being_used(&self, hero_extras: &HeroExtras, object: ObjectId) -> bool {
        let o = self.get(object);
        o.worn_mask.intersects(W_TOOL | W_SADDLE)
            || (o.class == TOOL_CLASS
                && (Some(object) == hero_extras.worn.weapon
                    || o.lit
                    || (o.kind == LEASH && o.corpse_species != 0)))
    }

    /// Whether carried `object` is in use.
    /// C: invent.c:is_inuse()
    fn is_in_use(&self, hero_extras: &HeroExtras, object: ObjectId) -> bool {
        self.is_worn(object) || self.tool_being_used(hero_extras, object)
    }

    /// Orders two objects of the same name for a loot menu, most
    /// interesting first.
    /// C: invent.c:sortloot_cmp()
    fn compare_loot_quality(&self, catalog: &Catalog, first: ObjectId, second: ObjectId) -> i32 {
        let (o1, o2) = (self.get(first), self.get(second));
        let buc_unknown = |o: &crate::object::Object| match (o.buc_known, o.blessed, o.cursed) {
            (false, ..) => 0,
            (_, true, _) => 3,
            (_, _, false) => 2,
            _ => 1,
        };
        let erosion = |o: &crate::object::Object| i32::from(o.erosion.max(o.corrosion));
        let proof = |o: &crate::object::Object| i32::from(o.erosion_proof_known && o.erosion_proof);
        let diffs = [
            buc_unknown(o2) - buc_unknown(o1),
            i32::from(o2.greased) - i32::from(o1.greased),
            erosion(o1) - erosion(o2),
            proof(o2) - proof(o1),
        ];
        if let Some(&d) = diffs.iter().find(|&&d| d != 0) {
            return d;
        }
        if catalog.object_types.types[o1.kind.index()].uses_known && o1.class != FOOD_CLASS {
            let special =
                |o: &crate::object::Object| if o.known { i32::from(o.special) } else { -1000 };
            return special(o2) - special(o1);
        }
        0
    }
}

impl Hero {
    /// What `amount` of money is called.
    /// C: invent.c:currency()
    pub(crate) fn currency(&self, rng: &mut GameRng, amount: i64) -> String {
        const CURRENCIES: [&str; 21] = [
            "Altarian Dollar",
            "Ankh-Morpork Dollar",
            "auric",
            "buckazoid",
            "cirbozoid",
            "credit chit",
            "cubit",
            "Flainian Pobble Bead",
            "fretzer",
            "imperial credit",
            "Hong Kong Luna Dollar",
            "kongbuck",
            "nanite",
            "quatloo",
            "simoleon",
            "solari",
            "spacebuck",
            "sporebuck",
            "Triganic Pu",
            "woolong",
            "zorkmid",
        ];
        let name = if self.hallucination() {
            CURRENCIES[rng.below(CURRENCIES.len() as i32) as usize]
        } else {
            "zorkmid"
        };
        if amount == 1 {
            name.to_owned()
        } else {
            crate::object::names::grammar::plural(name)
        }
    }
}

impl ObjectStore {
    /// The letters of the objects in `slots`.
    fn inventory_letters(&self, slots: &[Option<ObjectId>]) -> Vec<u8> {
        slots
            .iter()
            .flatten()
            .map(|&o| self.get(o).inventory_letter as u8)
            .collect()
    }

    /// Whether `object` is worn or wielded.
    /// C: invent.c:is_worn()
    pub(crate) fn is_worn(&self, object: ObjectId) -> bool {
        self.get(object)
            .worn_mask
            .intersects(W_ARMOR | W_ACCESSORY | W_SADDLE | W_WEAPONS)
    }
}

/// Of `look_here()`: what is on the floor itself has been told.
/// C: LOOKHERE_SKIP_DFEATURE
pub(super) const LOOK_HERE_SKIPS_FEATURE: u32 = 2;

/// How suitable `get_object()`'s callback finds an object.
/// C: enum getobj_callback_returns
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd)]
pub(crate) enum ObjectSuitability {
    Exclude,
    ExcludeNoninvent,
    ExcludeInaccess,
    ExcludeSelectable,
    Downplay,
    Suggest,
}

/// What the player chose at a `get_object()` prompt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Chosen {
    Object(ObjectId),
    /// No object (`-`).
    /// C: &pseudoobj[pseudo_hands]
    Hands,
}

/// The letters a `get_object()` prompt offers.
struct ObjectChoices {
    /// Whether bare hands (`-`) may be chosen.
    allow_none: bool,
    /// The choices the prompt shows.
    buf: Vec<u8>,
    /// The inventory letters that suit.
    lets: Vec<u8>,
    /// Choices only offered when nothing better is.
    other_letters: Vec<u8>,
}

impl Game {
    /// Asks which inventory object to `word` ("drop", "wear"...). The
    /// callback says what suits (`None` asks about bare hands); C's
    /// `GETOBJ_ALLOWCNT` and `GETOBJ_PROMPT` are `allow_count` and `prompt`.
    /// C: invent.c:getobj()
    /// C: cmd.c:cmdq_add_int()
    pub(crate) fn get_object(
        &mut self,
        word: &str,
        object_ok: fn(&Game, Option<ObjectId>) -> ObjectSuitability,
        allow_count: bool,
        prompt: bool,
    ) -> Option<Chosen> {
        use crate::command::QueuedCommand;
        if let Some(answer) = self.answer_from_queue(object_ok, allow_count) {
            return answer;
        }
        let ObjectChoices {
            allow_none,
            buf,
            lets,
            other_letters,
        } = self.object_choices(word, object_ok, prompt)?;
        let shown = String::from_utf8_lossy(&buf).into_owned();
        // Stashing into a container names it.
        let question = match self.context.loop_state.current_container {
            Some(container) if word == "stash" => {
                self.query_about(container, "What do you want to stash in ", "?", "it")
            }
            _ => format!("What do you want to {word}?"),
        };
        // With option `force_invmenu`, the menu opens at once.
        let mut letter = 0;
        let mut forced = false;
        let (chosen, count) = 'ask: loop {
            let mut count = None;
            // Upstream bug UB-108 (docs/upstream-bugs.md): C appends the
            // choices past the end of its buffer when a long container name
            // filled it; the port shows the whole prompt.
            let ask = if shown.is_empty() {
                format!("{question} [*]")
            } else {
                format!("{question} [{shown} or ?*]")
            };
            letter = if self.context.loop_state.repeating_command {
                self.read_command_char()
            } else if self.options.instance_flags.force_invmenu {
                if forced {
                    letter
                } else {
                    forced = true;
                    self.window.put_message_history(Some(&question), false);
                    if lets.is_empty() && other_letters.is_empty() {
                        b'*'
                    } else {
                        b'?'
                    }
                }
            } else {
                self.ask_yes_no(&ask, "", 0, false)
            };
            if letter.is_ascii_digit() {
                if !allow_count {
                    self.print_message("No count allowed with this command.");
                    continue;
                }
                let (key, n) = self.get_count(
                    None,
                    letter,
                    crate::command::LARGEST_INT,
                    crate::command::GC_SAVEHIST,
                );
                letter = key;
                if n != 0 {
                    count = Some(i64::from(n));
                }
            }
            // C quitchars[]
            if matches!(letter, b' ' | b'\r' | b'\n' | 0x1b | 0) {
                if self.flags.verbose {
                    self.print_message("Never mind.");
                }
                return None;
            }
            if letter == b'-' {
                if !allow_none {
                    self.mime_action(word);
                }
                return allow_none.then_some(Chosen::Hands);
            }
            while letter == b'?' || letter == b'*' {
                let allowed: &[u8] = match letter {
                    b'?' if lets.is_empty() => &other_letters,
                    b'?' => &lets,
                    _ => &[],
                };
                let hands = (matches!(allowed.first(), None | Some(b'-'))
                    || buf.first() == Some(&b'-'))
                .then(|| self.get_object_hands_text(word));
                let allowed = allowed.to_vec();
                let query = self
                    .options
                    .instance_flags
                    .force_invmenu
                    .then(|| question.clone());
                let (picked, n) = self.display_pick_inventory(
                    &allowed,
                    hands.as_deref(),
                    query.as_deref(),
                    allow_none,
                    true,
                );
                letter = picked;
                match letter {
                    0 if forced => return None,
                    0 => continue 'ask,
                    b'-' => return Some(Chosen::Hands),
                    0x1b => {
                        if self.flags.verbose {
                            self.print_message("Never mind.");
                        }
                        return None;
                    }
                    _ => {}
                }
                if allow_count && n >= 0 && !matches!(letter, b'?' | b'*') {
                    count = Some(n);
                }
            }
            let object = self
                .objects
                .object_chain(self.hero_extras.inventory)
                .into_iter()
                .find(|&o| self.objects.get(o).inventory_letter as u8 == letter);
            let gold = object.is_some_and(|o| self.objects.get(o).class == COIN_CLASS);
            if (letter == b'$' || gold)
                && object.is_some_and(|o| object_ok(self, Some(o)) == ObjectSuitability::Exclude)
            {
                self.you(&format!("cannot {word} gold."));
                return None;
            }
            if (letter == b'$' || gold) && count.is_some_and(|n| n <= 0) {
                return None;
            }
            // Permit counts for throwing gold, but don't accept counts for other
            // things since the throw code will split off a single item anyway.
            if word == "throw"
                && let Some(count) = count
            {
                const ONLY_ONE: &str = "can only throw one at a time";
                let chosen = object.filter(|_| count != 0)?;
                let quantity = self.objects.get(chosen).quantity;
                if count > 1 && (!gold || count > quantity) {
                    self.you(&if count <= quantity {
                        format!("{ONLY_ONE}.")
                    } else if !gold && quantity > 1 {
                        format!("only have {quantity} and {ONLY_ONE}.")
                    } else {
                        format!("only have {quantity}.")
                    });
                    continue;
                }
            }
            // The amount of money may have changed.
            self.display.state.update_status = true;
            if object.is_some() && !self.context.loop_state.repeating_command {
                if let Some(n) = count
                    && n > 0
                {
                    self.context
                        .loop_state
                        .repeat_queue
                        .push_back(QueuedCommand::Int(n as i32));
                }
                self.context
                    .loop_state
                    .repeat_queue
                    .push_back(QueuedCommand::Key(letter));
            }
            match object {
                Some(o) if count.is_some_and(|n| n > self.objects.get(o).quantity) => {
                    let quantity = self.objects.get(o).quantity;
                    self.you(&format!("don't have that many!  You have only {quantity}."));
                    if self.context.loop_state.repeating_command {
                        return None;
                    }
                }
                Some(o) => break (o, count),
                None => {
                    self.you("don't have that object.");
                    if self.context.loop_state.repeating_command {
                        return None;
                    }
                }
            }
        };
        if object_ok(self, Some(chosen)) == ObjectSuitability::Exclude {
            self.refuse_silly_thing(word, chosen);
            return None;
        }
        match count {
            Some(0) => None,
            Some(n) => Some(Chosen::Object(self.split_chosen(chosen, n))),
            None => Some(Chosen::Object(chosen)),
        }
    }

    /// The answer to a `get_object()` prompt waiting in the command queue,
    /// perhaps after a count; `None` if there is none and the player is to be
    /// asked.
    /// C: invent.c:getobj()
    fn answer_from_queue(
        &mut self,
        object_ok: fn(&Game, Option<ObjectId>) -> ObjectSuitability,
        allow_count: bool,
    ) -> Option<Option<Chosen>> {
        use crate::command::QueuedCommand;
        let suits = |g: &Game, o| {
            matches!(
                object_ok(g, o),
                ObjectSuitability::Suggest | ObjectSuitability::Downplay
            )
        };
        // A queued answer, perhaps after a queued count.
        let mut queued = self.context.pop_queued_command();
        let mut queued_count = None;
        if let Some(QueuedCommand::Int(n)) = queued {
            if !allow_count {
                self.context.loop_state.canned_queue.clear();
                return Some(None);
            }
            queued_count = Some(i64::from(n));
            queued = self.context.pop_queued_command();
            match queued {
                None => return Some(None),
                // A second count.
                Some(QueuedCommand::Int(_)) => {
                    self.context.loop_state.canned_queue.clear();
                    return Some(None);
                }
                _ => {}
            }
        }
        match queued {
            None | Some(QueuedCommand::UserInput) => {}
            Some(QueuedCommand::Key(key)) => {
                let found = if key == b'-' {
                    suits(self, None).then_some(Chosen::Hands)
                } else {
                    self.objects
                        .object_chain(self.hero_extras.inventory)
                        .into_iter()
                        .find(|&o| {
                            self.objects.get(o).inventory_letter as u8 == key
                                && suits(self, Some(o))
                        })
                        .map(Chosen::Object)
                };
                if found.is_none() {
                    self.context.loop_state.canned_queue.clear();
                }
                // A count the stack does not have takes all of it.
                if let (Some(Chosen::Object(o)), Some(n)) = (found, queued_count)
                    && n >= 1
                    && self.objects.get(o).quantity > n
                {
                    return Some(Some(Chosen::Object(self.split_chosen(o, n))));
                }
                return Some(found);
            }
            Some(_) => {
                self.context.loop_state.canned_queue.clear();
                return Some(None);
            }
        }
        None
    }

    /// The inventory letters a `get_object()` prompt to `word` offers; `None`,
    /// having said so, if the hero has nothing to offer.
    /// C: invent.c:getobj()
    fn object_choices(
        &mut self,
        word: &str,
        object_ok: fn(&Game, Option<ObjectId>) -> ObjectSuitability,
        prompt: bool,
    ) -> Option<ObjectChoices> {
        let mut force_prompt = prompt;
        let mut allow_none = false;
        let mut inaccessible = false;
        let mut buf = Vec::new();
        match object_ok(self, None) {
            ObjectSuitability::Suggest => {
                allow_none = true;
                buf.extend(b"- ");
            }
            ObjectSuitability::Downplay
            | ObjectSuitability::ExcludeInaccess
            | ObjectSuitability::ExcludeSelectable => {
                allow_none = true;
            }
            ObjectSuitability::ExcludeNoninvent => {
                force_prompt = false;
                inaccessible = true;
            }
            ObjectSuitability::Exclude => {}
        }
        if !self.flags.invlet_constant {
            self.hero_extras
                .reassign_inventory_letters(&mut self.objects);
        }
        let mut lets = Vec::new();
        // Choices only offered when nothing better is.
        let mut other_letters = Vec::new();
        if allow_none && buf.is_empty() {
            other_letters.push(b'-');
        }
        let invent = self.objects.object_chain(self.hero_extras.inventory);
        for o in self.sort_loot(&invent, SORTLOOT_INVLET) {
            match object_ok(self, Some(o)) {
                ObjectSuitability::Suggest => lets.push(self.objects.get(o).inventory_letter as u8),
                ObjectSuitability::Downplay => {
                    force_prompt = true;
                    other_letters.push(self.objects.get(o).inventory_letter as u8);
                }
                ObjectSuitability::ExcludeInaccess => inaccessible = true,
                _ => {}
            }
        }
        if lets.is_empty() && buf.last() == Some(&b' ') {
            buf.pop();
        }
        if lets.is_empty() && !force_prompt && !allow_none {
            let else_ = if inaccessible { "else " } else { "" };
            self.you(&format!("don't have anything {else_}to {word}."));
            return None;
        }
        buf.extend(if lets.len() > 5 {
            compact_letter_ranges(&lets)
        } else {
            lets.clone()
        });
        Some(ObjectChoices {
            allow_none,
            buf,
            lets,
            other_letters,
        })
    }

    /// Says that `chosen` is a silly thing to `word`.
    /// C: invent.c:silly_thing()
    fn refuse_silly_thing(&mut self, word: &str, chosen: ObjectId) {
        // Known fakes are silly things, too.
        let o = self.objects.get(chosen);
        if word == "call"
            && (o.kind == AMULET_OF_YENDOR || (o.kind == FAKE_AMULET_OF_YENDOR && !o.known))
        {
            self.print_message_the("Amulet doesn't like being called names.");
            return;
        }
        self.print_message(&format!("That is a silly thing to {word}."));
    }

    /// `count` of carried stack `object`, split off if it can be.
    /// C: invent.c:getobj()
    fn split_chosen(&mut self, object: ObjectId, count: i64) -> ObjectId {
        if count == self.objects.get(object).quantity {
            object
        } else if self.splittable(object) {
            self.split_object(object, count)
        } else {
            let o = self.objects.get_mut(object);
            if o.kind == LOADSTONE && o.cursed {
                // For canletgo()'s message.
                o.corpse_species = count as i32;
            }
            object
        }
    }

    /// C: invent.c:splittable()
    pub(crate) fn splittable(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        !((o.kind == LOADSTONE && o.cursed) || self.welded(object))
    }

    /// The hero's hands, as a choice for doing `action`.
    /// C: invent.c:getobj_hands_txt()
    fn get_object_hands_text(&mut self, action: &str) -> String {
        let hands = crate::object::names::grammar::plural(
            self.hero
                .body_part(&self.catalog, crate::monster::body_parts::HAND),
        );
        match action {
            "grease" => format!(
                "your {}",
                if self.hero_extras.worn.gloves.is_some() {
                    "gloves".to_owned()
                } else {
                    crate::object::names::grammar::plural(
                        self.hero
                            .body_part(&self.catalog, crate::monster::body_parts::FINGER),
                    )
                }
            ),
            "write with" => format!(
                "your {}",
                self.hero
                    .body_part(&self.catalog, crate::monster::body_parts::FINGERTIP)
            ),
            "wield" => format!(
                "your {} {hands}{}",
                if self.hero_extras.worn.gloves.is_some() {
                    "gloved"
                } else {
                    "bare"
                },
                if self.hero_extras.worn.weapon.is_none() {
                    " (wielded)"
                } else {
                    ""
                }
            ),
            "ready" => format!(
                "empty quiver{}",
                if self.hero_extras.worn.quiver.is_none() {
                    " (nothing readied)"
                } else {
                    ""
                }
            ),
            _ => format!("your {hands}"),
        }
    }

    /// Doing `word` with nothing.
    /// C: invent.c:mime_action()
    fn mime_action(&mut self, word: &str) {
        // "rub on the stone" and "rub the jelly on"
        let (word, suffix) = match word.find(" on the ") {
            Some(i) => word.split_at(i),
            None => (word, ""),
        };
        let two = word
            .strip_prefix("rub the ")
            .is_some_and(|r| r.contains(" on"))
            || word
                .strip_prefix("dip ")
                .is_some_and(|r| r.contains(" into"));
        let (word, prefix) = if two { word.split_at(3) } else { (word, "") };
        let verb = match word.split_once(" or ") {
            Some((first, second)) => {
                if self.rng.below(2) != 0 {
                    first
                } else {
                    second
                }
            }
            None => word,
        };
        let ing = nethack_data::support::util::ing_suffix(verb.as_bytes());
        self.you(&format!(
            "mime {}{prefix} something{suffix}.",
            String::from_utf8_lossy(&ing)
        ));
    }

    /// Uses up inventory object `object`, the whole stack.
    /// C: invent.c:useupall()
    pub(crate) fn use_up_all(&mut self, object: ObjectId) {
        self.set_not_worn(Some(object));
        self.remove_from_inventory(object);
        self.delete_object(object, None);
    }

    /// Uses up one of carried `object`.
    /// C: invent.c:useup()
    pub(crate) fn use_up(&mut self, object: ObjectId) {
        if self.objects.get(object).quantity > 1 {
            let o = self.objects.get_mut(object);
            o.in_use = false;
            o.quantity -= 1;
            self.objects.get_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
            self.update_inventory();
        } else {
            self.use_up_all(object);
        }
    }

    /// Uses up `used_count` of floor object `object`; a shop's is to be paid for.
    /// C: invent.c:useupf()
    pub(crate) fn use_up_count(&mut self, object: ObjectId, used_count: i64) {
        let object = if self.objects.get(object).quantity > used_count {
            self.split_object(object, used_count)
        } else {
            object
        };
        let o = self.objects.get(object);
        let (x, y) = (o.position.x, o.position.y);
        if !self.context.action.monster_moving && self.is_costly_spot(x, y) {
            let room = self.level.in_rooms(x, y, None).first().copied();
            if room.is_some_and(|room| self.hero.rooms.contains(&room)) {
                self.add_to_bill(object, false, false, false);
            } else {
                self.steal_from_shop(object, x, y, false, false);
            }
        }
        self.destroy_object(object);
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        if self.hero.is_at(x, y) && self.hero.undetected && you.hides_under() {
            self.hero_hide_under();
        }
    }

    /// Adds free `object` to the inventory, or drops it, saying `drop_msg`,
    /// if the hero cannot hold it. Says `hold_msg` with its name if held.
    /// C: invent.c:hold_another_object()
    pub fn hold_another_object(
        &mut self,
        object: ObjectId,
        drop_msg: Option<&str>,
        hold_msg: Option<&str>,
    ) -> Option<ObjectId> {
        if !self.hero.blind() {
            self.observe_object(object);
        }
        if self.objects.get(object).artifact != 0 {
            // In case touching this object turns out to be fatal, it is on
            // the floor, which may change these.
            let o = self.objects.get(object);
            let (kind, proof) = (o.kind, o.erosion_proof);
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            let was_polymorphed = self.hero.is_polymorphed();
            self.place_object(object, x, y);
            let touch = self.hero_touches_artifact(object);
            if touch == crate::object::artifact::ArtifactTouch::Evaded {
                self.extract_object(object);
                self.drop_free(object, false);
                return Some(object);
            }
            if was_polymorphed && !self.hero.is_polymorphed() {
                // The hero loses their grip in changing back.
                if let Some(msg) = drop_msg {
                    self.print_message(msg);
                }
                self.extract_object(object);
                self.drop_free(object, false);
                return Some(object);
            }
            self.extract_object(object);
            if kind == nethack_data::tables::ids::CRYSKNIFE {
                let o = self.objects.get_mut(object);
                (o.kind, o.erosion_proof) = (kind, proof);
            }
        }
        let o = self.objects.get(object);
        let mut object = object;
        let mut drop = false;
        if self.hero.fumbling() {
            self.objects.get_mut(object).no_merge = true;
            object = self.add_to_inventory_without_update(object);
            drop = true;
        } else if o.kind == CORPSE && o.use_count != 0 && self.hand_is_petrified_by(object) {
            // Just wished for; C calls the count `wishedfor`.
            self.objects.get_mut(object).use_count = 0;
            object = self.add_to_inventory_without_update(object);
            drop = true;
        } else {
            let old_quantity = o.quantity;
            let previous = self.near_capacity().max(self.flags.pickup_burden);
            object = self.add_to_inventory_without_update(object);
            let o = self.objects.get(object);
            let stuck = o.kind == LOADSTONE && o.cursed;
            if self.hero_extras.inventory_count(&self.objects, false) > 52
                || (!stuck && self.near_capacity() > previous)
            {
                if self.objects.get(object).quantity > old_quantity {
                    object = self.split_object(object, old_quantity);
                }
                drop = true;
            } else {
                let worn = self.hero_extras.worn;
                if self.flags.autoquiver
                    && worn.quiver.is_none()
                    && self.objects.get(object).worn_mask.is_empty()
                    && (self.objects.is_missile(&self.catalog, object)
                        || self
                            .objects
                            .ammo_and_launcher(&self.catalog, object, worn.weapon)
                        || self
                            .objects
                            .ammo_and_launcher(&self.catalog, object, worn.swap_weapon))
                {
                    self.set_quiver(Some(object));
                }
                if hold_msg.is_some() || drop_msg.is_some() {
                    self.print_inventory_item(hold_msg.unwrap_or(""), object, old_quantity);
                }
                self.update_inventory();
                self.encumbrance_message();
            }
        }
        if !drop {
            return Some(object);
        }
        if let Some(msg) = drop_msg {
            self.print_message(msg);
        }
        self.objects.get_mut(object).no_merge = false;
        if self.can_reach_floor(true) || self.hero.swallowed {
            self.drop_carried(object);
        } else {
            self.remove_from_inventory(object);
            self.hit_floor(object, false);
        }
        None
    }

    /// Takes `object` out of the inventory.
    /// C: invent.c:freeinv()
    pub(crate) fn remove_from_inventory(&mut self, object: ObjectId) {
        let mut invent = self.hero_extras.inventory;
        self.objects.extract_from_chain(object, &mut invent);
        self.hero_extras.inventory = invent;
        self.remove_from_inventory_core(object);
        self.update_inventory();
    }

    /// The hero no longer carries `object`.
    /// C: invent.c:freeinv_core()
    pub(crate) fn remove_from_inventory_core(&mut self, object: ObjectId) {
        use nethack_data::tables::ids::*;
        let o = self.objects.get_mut(object);
        o.previously_picked_up = false;
        let (object_type, timed) = (o.kind, o.timer_count);
        let (class, is_artifact) = (o.class, o.artifact != 0);
        let held = &mut self.hero.special_items;
        match object_type {
            AMULET_OF_YENDOR => held.amulet = false,
            CANDELABRUM_OF_INVOCATION => held.menorah = false,
            BELL_OF_OPENING => held.bell = false,
            SPE_BOOK_OF_THE_DEAD => held.book = false,
            _ if is_artifact => {
                if self.objects.is_quest_artifact(&self.hero_extras, object) {
                    self.hero.special_items.quest_artifact = false;
                }
                self.set_artifact_powers(object, false, W_ART);
            }
            _ => {}
        }
        if class == COIN_CLASS {
            self.display.state.update_status = true;
        } else if object_type == LOADSTONE {
            self.curse(object);
        } else if self.objects.confers_luck(&self.catalog, object) {
            self.set_luck_bonus();
            self.display.state.update_status = true;
        } else if object_type == FIGURINE && timed != 0 {
            self.stop_timer(
                crate::timer::FIG_TRANSFORM,
                crate::timer::TimerArg::Object(object),
            );
        }
        if self.context.action.tin.tin == Some(object) {
            self.context.action.tin.tin = None;
            self.context.action.tin.tin_id = 0;
        }
    }

    /// Destroys `object`.
    /// C: invent.c:delobj()
    /// C: invent.c:delobj_core()
    pub(crate) fn destroy_object(&mut self, object: ObjectId) {
        if self
            .objects
            .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
        {
            self.objects.get_mut(object).in_use = false;
            return;
        }
        let o = self.objects.get(object);
        let (on_floor, x, y) = (
            o.location == crate::object::OBJ_FLOOR,
            o.position.x,
            o.position.y,
        );
        self.extract_object(object);
        if on_floor {
            self.maybe_unhide_at(x, y);
            self.update_location(x, y);
        }
        self.delete_object(object, None);
    }

    /// Adds free object `object` to the inventory, merging it into a stack if
    /// it can; returns what it became.
    /// C: invent.c:addinv()
    /// C: invent.c:addinv_core0()
    pub(crate) fn add_to_inventory(&mut self, object: ObjectId) -> ObjectId {
        self.add_to_inventory_before(object, None)
    }

    /// Puts free object `object` back in the inventory, as it is, before
    /// object `before`; as [`Game::add_to_inventory`] does if that is not there.
    /// C: invent.c:addinv_before()
    pub(crate) fn add_to_inventory_before(
        &mut self,
        object: ObjectId,
        before: Option<ObjectId>,
    ) -> ObjectId {
        let object = self.add_to_inventory_at(object, before);
        self.update_inventory();
        object
    }

    /// [`Game::add_to_inventory`] without showing the inventory, as C's
    /// `update_perm_invent` asks.
    /// C: invent.c:addinv_core0()
    pub(crate) fn add_to_inventory_without_update(&mut self, item: ObjectId) -> ObjectId {
        self.add_to_inventory_at(item, None)
    }

    /// The side effects of carrying `object`: special items and achievements.
    /// C: invent.c:addinv_core1()
    pub(crate) fn note_special_item_gained(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.class == COIN_CLASS {
            self.display.state.update_status = true;
        }
        /// C: ACH_BELL
        const ACHIEVEMENT_BELL: i8 = 1;
        /// C: ACH_CNDL
        const ACHIEVEMENT_CANDELABRUM: i8 = 3;
        /// C: ACH_BOOK
        const ACHIEVEMENT_BOOK: i8 = 4;
        use crate::command::chronicle::{MINES_PRIZE, SOKOBAN_PRIZE};
        use crate::end_of_game::ACHIEVEMENT_AMULET;
        let (id, is_artifact) = (o.id, o.artifact != 0);
        let held = &mut self.hero.special_items;
        match o.kind {
            AMULET_OF_YENDOR => {
                held.amulet = true;
                self.record_achievement(ACHIEVEMENT_AMULET);
            }
            CANDELABRUM_OF_INVOCATION => {
                held.menorah = true;
                self.record_achievement(ACHIEVEMENT_CANDELABRUM);
            }
            BELL_OF_OPENING => {
                held.bell = true;
                self.record_achievement(ACHIEVEMENT_BELL);
            }
            SPE_BOOK_OF_THE_DEAD => {
                held.book = true;
                self.record_achievement(ACHIEVEMENT_BOOK);
            }
            _ if is_artifact => {
                if self.objects.is_quest_artifact(&self.hero_extras, object) {
                    self.hero.special_items.quest_artifact = true;
                    self.quest_artifact_is_touched(object);
                }
                self.set_artifact_powers(object, true, W_ART);
            }
            _ => {}
        }
        // "Special achievements".
        let prizes = &mut self.context.action.achievements;
        let achievement = if id == prizes.mines_prize_id {
            prizes.mines_prize_id = 0;
            Some(MINES_PRIZE)
        } else if id == prizes.sokoban_prize_id {
            prizes.sokoban_prize_id = 0;
            Some(SOKOBAN_PRIZE)
        } else {
            None
        };
        if let Some(achievement) = achievement {
            self.record_achievement(achievement);
            self.objects.get_mut(object).no_merge = false;
        }
    }

    /// The side effects of carrying `object` once it is in the inventory.
    /// C: invent.c:addinv_core2()
    pub(crate) fn note_item_now_carried(&mut self, object: ObjectId) {
        if self.objects.confers_luck(&self.catalog, object) {
            self.set_luck_bonus();
        }
        let o = self.objects.get(object);
        let object_type = o.kind;
        if self.hero_extras.role_is(PM_ARCHEOLOGIST)
            && o.class == SCROLL_CLASS
            && object_type != SCR_BLANK_PAPER
            && !self.hero.blind()
            && !self.catalog.object_types.types[object_type.index()].name_known
        {
            // Archeologists can read a scroll's label.
            self.observe_object(object);
            let name = self.your_object_name(object);
            self.print_message(&format!("You decipher the label on {name}."));
            self.make_known(object_type);
            self.becomes_literate("deciphering a scroll label");
        }
    }

    /// C: invent.c:carry_obj_effects()
    pub(crate) fn carry_object_effects(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.kind == FIGURINE
            && o.cursed
            && o.corpse_species != i32::from(NON_PM.0)
            && !self.catalog.dead_species(o.corpse_species, true)
        {
            self.attach_figurine_transform_timeout(object);
        }
    }

    /// The hero learns everything about object `object`.
    /// C: invent.c:fully_identify_obj()
    pub(crate) fn fully_identify_object(&mut self, object: crate::game::ObjectId) {
        let object_type = self.objects.get(object).kind;
        self.make_known(object_type);
        let o = self.objects.get(object);
        let artifact = i16::from(o.artifact);
        if artifact != 0 {
            self.discover_artifact(ArtifactNumber(artifact));
        }
        let o = self.objects.get(object);
        let egg =
            (o.kind == EGG && o.corpse_species != i32::from(NON_PM.0)).then_some(o.corpse_species);
        self.observe_object(object);
        // A hallucinating hero doesn't see what it looks like.
        let seen = self.objects.get(object).description_known;
        self.objects.mark_as_identified(object);
        self.objects.get_mut(object).description_known = seen;
        if let Some(species) = egg {
            self.learn_egg_type(species);
        }
    }
}

impl Level {
    /// Whether an object of type `object_type` lies at (`x`, `y`).
    /// C: invent.c:sobj_at()
    pub(crate) fn object_kind_at(
        &self,
        objects: &ObjectStore,
        object_type: ObjectTypeId,
        x: i16,
        y: i16,
    ) -> bool {
        self.first_object_of_kind_at(objects, object_type, x, y)
            .is_some()
    }

    /// The topmost object of type `object_type` at (`x`, `y`).
    /// C: invent.c:sobj_at()
    pub(crate) fn first_object_of_kind_at(
        &self,
        objects: &ObjectStore,
        object_type: ObjectTypeId,
        x: i16,
        y: i16,
    ) -> Option<ObjectId> {
        let head = self.objects_at[x as usize * ROWNO + y as usize];
        objects
            .next_here_chain(head)
            .into_iter()
            .find(|&o| objects.get(o).kind == object_type)
    }
}

impl HeroExtras {
    /// The gold the hero carries.
    /// C: hack.c:money_cnt()
    pub(crate) fn money_count(&self, objects: &ObjectStore) -> i64 {
        objects
            .object_chain(self.inventory)
            .into_iter()
            .map(|o| objects.get(o))
            .find(|item| item.class == nethack_data::tables::ids::COIN_CLASS)
            .map_or(0, |item| item.quantity)
    }

    /// The first object of type `object_type` in the hero's inventory.
    /// C: invent.c:carrying()
    pub(crate) fn carrying(
        &self,
        objects: &ObjectStore,
        object_type: ObjectTypeId,
    ) -> Option<ObjectId> {
        objects
            .object_chain(self.inventory)
            .into_iter()
            .find(|&o| objects.get(o).kind == object_type)
    }

    /// Sorts the inventory by letter (C `inv_rank()`: the letter with
    /// case swapped).
    /// C: invent.c:reorder_invent()
    pub(crate) fn reorder_inventory(&mut self, objects: &mut ObjectStore) {
        let rank = |objects: &ObjectStore, o: ObjectId| objects.get(o).inventory_letter ^ 0o40;
        loop {
            let mut need_more_sorting = false;
            let mut previous: Option<ObjectId> = None;
            let mut object = self.inventory;
            while let Some(o) = object {
                let next = objects.get(o).next;
                if let Some(n) = next
                    && rank(objects, n) < rank(objects, o)
                {
                    need_more_sorting = true;
                    match previous {
                        Some(p) => objects.get_mut(p).next = Some(n),
                        None => self.inventory = Some(n),
                    }
                    objects.get_mut(o).next = objects.get(n).next;
                    objects.get_mut(n).next = Some(o);
                    previous = Some(n);
                } else {
                    previous = Some(o);
                    object = next;
                }
            }
            if !need_more_sorting {
                break;
            }
        }
    }

    /// How many things the hero carries.
    /// C: hack.c:inv_cnt()
    pub(crate) fn inventory_count(&self, objects: &ObjectStore, include_gold: bool) -> usize {
        objects
            .object_chain(self.inventory)
            .into_iter()
            .filter(|&o| include_gold || objects.get(o).inventory_letter as u8 != b'$')
            .count()
    }
}

impl ObjectStore {
    /// Gives `otmp` an inventory letter, keeping its own if that is free.
    /// C: invent.c:assigninvlet()
    pub(crate) fn assign_inventory_letter(
        &mut self,
        hero_extras: &mut HeroExtras,
        object: ObjectId,
    ) {
        if self.get(object).class == COIN_CLASS {
            self.get_mut(object).inventory_letter = GOLD_SYM;
            return;
        }
        let mut in_use = [false; INVLET_BASIC as usize];
        for o in self.object_chain(hero_extras.inventory) {
            if o != object {
                let i = i32::from(self.get(o).inventory_letter);
                if (i32::from(b'a')..=i32::from(b'z')).contains(&i) {
                    in_use[(i - i32::from(b'a')) as usize] = true;
                } else if (i32::from(b'A')..=i32::from(b'Z')).contains(&i) {
                    in_use[(i - i32::from(b'A') + 26) as usize] = true;
                }
                if i == i32::from(self.get(object).inventory_letter) {
                    self.get_mut(object).inventory_letter = 0;
                }
            }
        }
        let i = self.get(object).inventory_letter as u8;
        if i != 0 && i.is_ascii_alphabetic() {
            return;
        }
        let mut i = hero_extras.last_inventory_letter + 1;
        while i != hero_extras.last_inventory_letter {
            if i == INVLET_BASIC {
                i = -1;
                i += 1;
                continue;
            }
            if !in_use[i as usize] {
                break;
            }
            i += 1;
        }
        self.get_mut(object).inventory_letter = if in_use[i as usize] {
            NOINVSYM as i8
        } else if i < 26 {
            (b'a' + i as u8) as i8
        } else {
            (b'A' + (i - 26) as u8) as i8
        };
        hero_extras.last_inventory_letter = i;
    }

    /// Whether `object` is in the hero's inventory.
    /// C macro: obj.h:carried()
    pub(crate) fn carried(&self, object: ObjectId) -> bool {
        self.get(object).location == crate::object::OBJ_INVENT
    }

    /// The hero knows all about `object` itself.
    /// C: invent.c:set_cknown_lknown()
    pub(crate) fn mark_as_identified(&mut self, object: crate::game::ObjectId) {
        let o = self.get_mut(object);
        o.description_known = true;
        o.known = true;
        o.buc_known = true;
        o.erosion_proof_known = true;
        if (LARGE_BOX..=BAG_OF_TRICKS).contains(&o.kind) || o.kind == STATUE {
            o.contents_known = true;
            o.lock_known = true;
        } else if o.kind == TIN {
            o.contents_known = true;
        }
    }
}

/// Shortens a list of inventory letters by dashing runs of them.
/// C: invent.c:compactify()
fn compact_letter_ranges(lets: &[u8]) -> Vec<u8> {
    let mut buf = lets.to_vec();
    // C's string is NUL-terminated.
    buf.push(0);
    let (mut i1, mut i2) = (1, 1);
    let (mut letter2, mut letter1) = (buf[0], buf[1]);
    i2 += 1;
    i1 += 1;
    buf[i2] = buf[i1];
    let mut letter = buf[i1];
    while letter != 0 {
        if letter == letter1 + 1 {
            if letter1 == letter2 + 1 {
                buf[i2 - 1] = b'-';
                letter1 = b'-';
            } else if letter2 == b'-' {
                letter1 += 1;
                buf[i2 - 1] = letter1;
                i1 += 1;
                buf[i2] = buf[i1];
                letter = buf[i1];
                continue;
            }
        } else if letter == b'#' {
            // The overflow slot: three or more become "#-#".
            if i2 >= 2 && buf[i2 - 2..i2] == *b"##" {
                buf[i2 - 1] = b'-';
            } else if i2 >= 3 && buf[i2 - 3..i2] == *b"#-#" {
                i2 -= 1;
            }
        }
        letter2 = letter1;
        letter1 = letter;
        i2 += 1;
        i1 += 1;
        buf[i2] = buf[i1];
        letter = buf[i1];
    }
    buf.truncate(i2);
    buf
}

#[cfg(test)]
mod loot_name_tests {
    use super::*;

    #[test]
    fn a_wizard_s_sort_marks_the_game_worth_saving_again() {
        // UB-116: C sets the flag after naming, whatever it was.
        let mut game = Game::new(1, 1);
        let towel = game.make_object(TOWEL, false, false);
        game.program.state.something_worth_saving = false;
        game.loot_name(towel);
        assert!(!game.program.state.something_worth_saving);
        game.options.wizard_mode = true;
        game.loot_name(towel);
        assert!(game.program.state.something_worth_saving);
        assert!(game.options.wizard_mode);
    }
}

#[cfg(test)]
mod getobj_tests {
    use super::compact_letter_ranges;

    #[test]
    fn runs_of_letters_are_dashed() {
        let c = |s: &str| String::from_utf8(compact_letter_ranges(s.as_bytes())).expect("ASCII");
        assert_eq!(c("abcdef"), "a-f");
        assert_eq!(c("abdefgk"), "abd-gk");
        assert_eq!(c("acegik"), "acegik");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;
    use nethack_data::tables::OBJECTS;
    use nethack_data::tables::WornSlots;

    fn put(
        objects: &mut ObjectStore,
        kind: ObjectTypeId,
        change: impl FnOnce(&mut Object),
    ) -> ObjectId {
        let mut object = Object {
            id: objects.len() as u32 + 1,
            kind,
            class: OBJECTS[kind.index()].class,
            quantity: 1,
            ..Object::default()
        };
        change(&mut object);
        objects.insert(object)
    }

    /// Links `items` into a `next` list and returns its head.
    fn chain(objects: &mut ObjectStore, items: &[ObjectId]) -> Option<ObjectId> {
        for pair in items.windows(2) {
            objects.get_mut(pair[0]).next = Some(pair[1]);
        }
        if let Some(&last) = items.last() {
            objects.get_mut(last).next = None;
        }
        items.first().copied()
    }

    /// An inventory of objects with the given letters.
    fn inventory(objects: &mut ObjectStore, letters: &[u8]) -> Vec<ObjectId> {
        letters
            .iter()
            .map(|&letter| {
                let kind = if letter == b'$' { GOLD_PIECE } else { DAGGER };
                put(objects, kind, |o| o.inventory_letter = letter as i8)
            })
            .collect()
    }

    fn letters(objects: &ObjectStore, head: Option<ObjectId>) -> String {
        objects
            .object_chain(head)
            .into_iter()
            .map(|o| char::from(objects.get(o).inventory_letter as u8))
            .collect()
    }

    /// C's invletter_value() in invent.c: '$', then a to z, A to Z, '#',
    /// and anything else last.
    #[test]
    fn inventory_letters_order_gold_lower_upper_then_the_rest() {
        for (letter, value) in [
            (b'$', 1),
            (b'a', 2),
            (b'z', 27),
            (b'A', 28),
            (b'Z', 53),
            (b'#', 54),
            (b'?', 55),
            (b'0', 55),
            (0, 55),
        ] {
            assert_eq!(
                inventory_letter_value(letter),
                value,
                "{:?}",
                char::from(letter)
            );
        }
    }

    /// C's compactify() in invent.c: runs of three or more letters become
    /// "x-y", and three or more '#' become "#-#".
    #[test]
    fn letter_runs_and_unlettered_runs_are_dashed() {
        let compact =
            |s: &str| String::from_utf8(compact_letter_ranges(s.as_bytes())).expect("ASCII");
        for (letters, compacted) in [
            ("ab", "ab"),
            ("abc", "a-c"),
            ("abcde", "a-e"),
            ("$abc", "$a-c"),
            ("abxyz", "abx-z"),
            ("abcxyz", "a-cx-z"),
            ("zAB", "zAB"),
            ("XYZ", "X-Z"),
            ("ab##", "ab##"),
            ("ab###", "ab#-#"),
            ("ab####", "ab#-#"),
            ("a##b", "a##b"),
        ] {
            assert_eq!(compact(letters), compacted, "{letters}");
        }
    }

    /// C's let_to_name() in invent.c: the class name, perhaps "Unpaid ", and
    /// with the symbol after padding the name to seven.
    #[test]
    fn class_headings_pad_the_name_before_the_symbol() {
        for (class, unpaid, symbol, heading) in [
            (WEAPON_CLASS, false, false, "Weapons"),
            (WEAPON_CLASS, true, false, "Unpaid Weapons"),
            (WEAPON_CLASS, false, true, "Weapons  (')')"),
            (ARMOR_CLASS, false, true, "Armor    ('[')"),
            (RING_CLASS, true, true, "Unpaid Rings    ('=')"),
            (AMULET_CLASS, false, true, "Amulets  ('\"')"),
            (FOOD_CLASS, false, true, "Comestibles  ('%')"),
            (COIN_CLASS, false, true, "Coins    ('$')"),
            (GEM_CLASS, false, true, "Gems/Stones  ('*')"),
            (VENOM_CLASS, false, true, "Venoms   ('.')"),
        ] {
            assert_eq!(class_heading_text(class, unpaid, symbol), heading);
        }
    }

    /// C's reassign() in invent.c: gold moves to the front as '$', and the
    /// rest are lettered a to z, A to Z, then '#', in order.
    #[test]
    fn reassigning_letters_puts_gold_first() {
        let mut objects = ObjectStore::default();
        let mut hero_extras = HeroExtras::default();
        let items = inventory(&mut objects, b"qz$Bc");
        hero_extras.inventory = chain(&mut objects, &items);
        hero_extras.reassign_inventory_letters(&mut objects);
        assert_eq!(letters(&objects, hero_extras.inventory), "$abcd");
        assert_eq!(hero_extras.last_inventory_letter, 4);

        let mut objects = ObjectStore::default();
        let mut hero_extras = HeroExtras::default();
        let items = inventory(&mut objects, &[b'x'; 54]);
        hero_extras.inventory = chain(&mut objects, &items);
        hero_extras.reassign_inventory_letters(&mut objects);
        let expected: String = ('a'..='z').chain('A'..='Z').chain("##".chars()).collect();
        assert_eq!(letters(&objects, hero_extras.inventory), expected);
        assert_eq!(hero_extras.last_inventory_letter, 51);
    }

    /// C's assigninvlet() in invent.c: gold is '$'; an object keeps a free
    /// letter of its own, else takes the first free one after the last
    /// given, wrapping, or '#' when none is free.
    #[test]
    fn a_new_object_takes_the_next_free_letter() {
        let mut objects = ObjectStore::default();
        let mut hero_extras = HeroExtras::default();
        let carried = inventory(&mut objects, b"abd");
        hero_extras.inventory = chain(&mut objects, &carried);
        let mut assign = |objects: &mut ObjectStore, letter: u8, last: i32| {
            let object = put(objects, DAGGER, |o| o.inventory_letter = letter as i8);
            hero_extras.last_inventory_letter = last;
            objects.assign_inventory_letter(&mut hero_extras, object);
            (
                objects.get(object).inventory_letter as u8,
                hero_extras.last_inventory_letter,
            )
        };
        assert_eq!(assign(&mut objects, b'q', 1), (b'q', 1));
        assert_eq!(assign(&mut objects, b'a', 1), (b'c', 2));
        assert_eq!(assign(&mut objects, 0, 0), (b'c', 2));
        assert_eq!(assign(&mut objects, b'#', 2), (b'e', 4));
        assert_eq!(assign(&mut objects, 0, 25), (b'A', 26));
        assert_eq!(assign(&mut objects, 0, 51), (b'c', 2));
        let gold = put(&mut objects, GOLD_PIECE, |o| {
            o.inventory_letter = b'a' as i8
        });
        hero_extras.last_inventory_letter = 7;
        objects.assign_inventory_letter(&mut hero_extras, gold);
        assert_eq!(objects.get(gold).inventory_letter as u8, b'$');
        assert_eq!(hero_extras.last_inventory_letter, 7);

        let mut objects = ObjectStore::default();
        let all: Vec<u8> = (b'a'..=b'z').chain(b'A'..=b'Z').collect();
        let carried = inventory(&mut objects, &all);
        hero_extras.inventory = chain(&mut objects, &carried);
        let extra = put(&mut objects, DAGGER, |o| o.inventory_letter = b'k' as i8);
        hero_extras.last_inventory_letter = 9;
        objects.assign_inventory_letter(&mut hero_extras, extra);
        assert_eq!(objects.get(extra).inventory_letter as u8, b'#');
        assert_eq!(hero_extras.last_inventory_letter, 9);
    }

    /// C's reorder_invent() in invent.c sorts by the letter with its case
    /// swapped: '#' and '$' first, then a to z, then A to Z.
    #[test]
    fn the_inventory_sorts_lower_case_before_upper_case() {
        let mut objects = ObjectStore::default();
        let mut hero_extras = HeroExtras::default();
        let items = inventory(&mut objects, b"Baz$A#c");
        hero_extras.inventory = chain(&mut objects, &items);
        hero_extras.reorder_inventory(&mut objects);
        assert_eq!(letters(&objects, hero_extras.inventory), "#$aczAB");
    }

    /// C's money_cnt() and inv_cnt() in hack.c: the first stack of coins
    /// counts as the money, and gold is left out of the count by its '$'.
    #[test]
    fn money_is_the_first_stack_of_coins() {
        let mut objects = ObjectStore::default();
        let mut hero_extras = HeroExtras::default();
        assert_eq!(hero_extras.money_count(&objects), 0);
        assert_eq!(hero_extras.inventory_count(&objects, true), 0);
        let items = inventory(&mut objects, b"a$b$");
        objects.get_mut(items[1]).quantity = 50;
        objects.get_mut(items[3]).quantity = 7;
        // Coins not lettered '$' still count as money, but not as gold here.
        let stray = put(&mut objects, GOLD_PIECE, |o| {
            o.quantity = 3;
            o.inventory_letter = b'c' as i8;
        });
        hero_extras.inventory = chain(&mut objects, &[items[0], stray, items[1], items[2]]);
        assert_eq!(hero_extras.money_count(&objects), 3);
        hero_extras.inventory = chain(&mut objects, &items);
        assert_eq!(hero_extras.money_count(&objects), 50);
        assert_eq!(hero_extras.inventory_count(&objects, true), 4);
        assert_eq!(hero_extras.inventory_count(&objects, false), 2);
    }

    /// C's is_worn() in invent.c: armor, accessories, a saddle and the
    /// weapon slots count; ball and chain do not.
    #[test]
    fn only_worn_and_wielded_slots_count_as_worn() {
        let mut objects = ObjectStore::default();
        for (slot, worn) in [
            (WornSlots::empty(), false),
            (W_ARM, true),
            (W_ARMU, true),
            (W_RINGL, true),
            (W_AMUL, true),
            (W_TOOL, true),
            (W_SADDLE, true),
            (W_WEP, true),
            (W_SWAPWEP, true),
            (W_QUIVER, true),
            (W_BALL, false),
            (W_CHAIN, false),
            (W_ART, false),
        ] {
            let object = put(&mut objects, DAGGER, |o| o.worn_mask = slot);
            assert_eq!(objects.is_worn(object), worn, "{slot:?}");
        }
    }

    /// C's inuse_classify() in invent.c: a rating from 1 (attached leash)
    /// to 16 (amulet) and its heading; which ring is the off hand's depends
    /// on handedness.
    #[test]
    fn things_in_use_rate_by_slot() {
        let mut objects = ObjectStore::default();
        let mut hero = Hero::default();
        let classify =
            |objects: &mut ObjectStore, hero: &Hero, kind, slot, change: fn(&mut Object)| {
                let object = put(objects, kind, |o| {
                    o.worn_mask = slot;
                    change(o);
                });
                objects.in_use_classify(hero, object)
            };
        let none = WornSlots::empty();
        let plain: fn(&mut Object) = |_| {};
        let leashed: fn(&mut Object) = |o| o.corpse_species = 5;
        assert_eq!(classify(&mut objects, &hero, LEASH, none, leashed), (1, 1));
        assert_eq!(
            classify(&mut objects, &hero, LEASH, W_WEP, leashed),
            (12, 3)
        );
        assert_eq!(
            classify(&mut objects, &hero, OIL_LAMP, none, |o| o.lit = true),
            (2, 1)
        );
        for (slot, rating, heading) in [
            (W_ARMU, 3, 2),
            (W_ARMF, 4, 2),
            (W_ARMG, 5, 2),
            (W_ARMH, 6, 2),
            (W_ARMS, 7, 2),
            (W_ARMC, 8, 2),
            (W_ARM, 9, 2),
            (W_QUIVER, 10, 3),
            (W_SWAPWEP, 11, 3),
            (W_WEP, 12, 3),
            (W_TOOL, 13, 4),
            (W_RINGL, 14, 4),
            (W_RINGR, 15, 4),
            (W_AMUL, 16, 4),
        ] {
            assert_eq!(
                classify(&mut objects, &hero, DAGGER, slot, plain),
                (rating, heading),
                "{slot:?}"
            );
        }
        hero.handedness = 1;
        assert_eq!(
            classify(&mut objects, &hero, DAGGER, W_RINGR, plain),
            (14, 4)
        );
        assert_eq!(
            classify(&mut objects, &hero, DAGGER, W_RINGL, plain),
            (15, 4)
        );
    }

    /// The tie-breaking part of C's sortloot_cmp() in invent.c: blessed,
    /// uncursed, cursed, unknown; greased first; less eroded first; known
    /// erosion-proof first; then higher known enchantment, for types that
    /// use it, unknown counting as -1000.
    #[test]
    fn loot_of_one_name_sorts_best_first() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let mut compare = |first: fn(&mut Object), second: fn(&mut Object), kind| {
            let a = put(&mut objects, kind, first);
            let b = put(&mut objects, kind, second);
            objects.compare_loot_quality(&catalog, a, b)
        };
        let unknown: fn(&mut Object) = |_| {};
        let blessed: fn(&mut Object) = |o| {
            o.buc_known = true;
            o.blessed = true;
        };
        let uncursed: fn(&mut Object) = |o| o.buc_known = true;
        let cursed: fn(&mut Object) = |o| {
            o.buc_known = true;
            o.cursed = true;
        };
        assert_eq!(compare(blessed, uncursed, DAGGER), -1);
        assert_eq!(compare(uncursed, blessed, DAGGER), 1);
        assert_eq!(compare(cursed, unknown, DAGGER), -1);
        assert_eq!(compare(unknown, blessed, DAGGER), 3);
        assert_eq!(compare(|o| o.greased = true, unknown, DAGGER), -1);
        assert_eq!(compare(|o| o.erosion = 2, |o| o.corrosion = 3, DAGGER), -1);
        assert_eq!(compare(|o| o.corrosion = 3, unknown, DAGGER), 3);
        assert_eq!(
            compare(
                |o| o.erosion_proof = true,
                |o| {
                    o.erosion_proof = true;
                    o.erosion_proof_known = true;
                },
                DAGGER
            ),
            1
        );
        let plus_two: fn(&mut Object) = |o| {
            o.known = true;
            o.special = 2;
        };
        let minus_one: fn(&mut Object) = |o| {
            o.known = true;
            o.special = -1;
        };
        assert_eq!(compare(plus_two, minus_one, DAGGER), -3);
        assert_eq!(compare(unknown, minus_one, DAGGER), 999);
        // Food and types that do not use `known` ignore the enchantment.
        assert_eq!(compare(plus_two, minus_one, EGG), 0);
        assert_eq!(compare(plus_two, minus_one, BOULDER), 0);
        assert_eq!(compare(unknown, unknown, DAGGER), 0);
    }

    /// C's check_for_puzzling_nonmerge() in invent.c: pairs of lettered
    /// corpses of one species and different genders; a letter with no
    /// corpse counts as a giant ant of no gender (UB-109).
    #[test]
    fn corpses_of_one_species_and_two_genders_are_puzzling() {
        let mut objects = ObjectStore::default();
        let mut context = Context::default();
        let newt = i32::from(PM_NEWT.0);
        let corpse = |objects: &mut ObjectStore, letter: u8, species, special| {
            put(objects, CORPSE, |o| {
                o.inventory_letter = letter as i8;
                o.corpse_species = species;
                o.special = special;
            })
        };
        assert_eq!(context.mark_puzzling_corpses(&objects, None), 0);
        let male = corpse(&mut objects, b'a', newt, 2);
        let female = corpse(&mut objects, b'c', newt, 1);
        let other_female = corpse(&mut objects, b'd', newt, 0);
        let unlettered = corpse(&mut objects, b'#', newt, 2);
        let head = chain(&mut objects, &[male, female, other_female, unlettered]);
        // a with c and with d.
        assert_eq!(context.mark_puzzling_corpses(&objects, head), 2);
        assert_eq!(
            context.loop_state.puzzling_letters,
            1 << 26 | 1 << 28 | 1 << 29
        );

        let head = chain(&mut objects, &[female, other_female]);
        assert_eq!(context.mark_puzzling_corpses(&objects, head), 0);
        assert_eq!(context.loop_state.puzzling_letters, 0);

        // A giant ant corpse differs from each of the 51 empty letters.
        let ant = corpse(&mut objects, b'B', i32::from(PM_GIANT_ANT.0), 1);
        let head = chain(&mut objects, &[ant]);
        assert_eq!(context.mark_puzzling_corpses(&objects, head), 51);
        assert_eq!(context.loop_state.puzzling_letters, (1 << 52) - 1);
    }
}

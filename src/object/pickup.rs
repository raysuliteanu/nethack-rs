// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pickup.c, hack.c, options.c, invent.c
// and mkobj.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! Picking things up (`pickup.c`): the `,` command, autopickup, and the
//! menus of objects that other commands share.
//! C: pickup.c

use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::flags::Flags;
use crate::game::Catalog;
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::hero::movement::{EXT_ENCUMBER, HVY_ENCUMBER, MOD_ENCUMBER, SLT_ENCUMBER};
use crate::interface::menu_styles::{ChosenClasses, ClassAnswer};
use crate::interface::window::{MenuPick, TextAttribute, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SKIPINVERT, NO_COLOR, PICK_ANY,
    PICK_ONE,
};
use crate::object::ObjectStore;
use crate::object::inventory::class_heading_text;
use nethack_data::support::coord::Coord;
use nethack_data::tables::DEF_OC_SYMS;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What an object menu lists, from C's `query_objlist()` flags.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ObjectListFlags {
    /// `BY_NEXTHERE`: a pile on the floor, not a `next` list.
    #[expect(dead_code, reason = "C's flag, set but not read yet")]
    pub(crate) by_next_here: bool,
    /// `AUTOSELECT_SINGLE`: take the only choice without asking.
    pub(crate) autoselect_single: bool,
    /// `USE_INVLET`: items keep their inventory letters.
    pub(crate) use_inventory_letters: bool,
    /// `INVORDER_SORT`: group by class.
    pub(crate) in_inventory_order: bool,
    /// `INCLUDE_VENOM`.
    pub(crate) include_venom: bool,
    /// `INCLUDE_HERO`: also the hero, inside an engulfer, as the species they
    /// are.
    pub(crate) include_hero: Option<Species>,
    /// A blind hero who feels a cockatrice corpse stops looking.
    /// C: FEEL_COCKATRICE
    pub(crate) feels_corpses: bool,
    /// Leave out what is fully identified by now; naming a thing for the menu
    /// may show the hero the last that was unknown about it.
    pub(crate) unidentified_only: bool,
    /// A first line.
    /// C: gt.this_title
    pub(crate) title: Option<&'static str>,
}

/// What `query_category()` offers besides the classes, from its flags.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CategoryFlags {
    pub(crate) by_next_here: bool,
    /// `ALL_TYPES`.
    pub(crate) all_types: bool,
    /// `CHOOSE_ALL`.
    pub(crate) choose_all: bool,
    /// `BUCX_TYPES`: by blessed, cursed, uncursed and unknown.
    /// C: bucx
    pub(crate) buc_types: bool,
    /// `WORN_TYPES`: only what is worn or wielded.
    pub(crate) worn: bool,
    /// Only what was just picked up.
    /// C: JUSTPICKED
    pub(crate) just_picked: bool,
    /// Things used up that the hero still owes for.
    /// C: BILLED_TYPES
    pub(crate) billed: bool,
    pub(crate) include_venom: bool,
}

/// C: ALL_TYPES_SELECTED
pub(crate) const ALL_TYPES_SELECTED: i32 = -2;

/// The classes and kinds a menu is limited to.
/// C: valid_menu_classes[]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct MenuClasses(Vec<i32>);

/// What came of picking things up without a menu.
enum ByClass {
    Cancelled,
    Picked {
        tried: bool,
        picked: i32,
    },
    /// The player asked for a menu, and picked these.
    Menu(Vec<(ObjectId, i64)>),
}

impl MenuClasses {
    /// C: pickup.c:add_valid_menu_class()
    pub(crate) fn add(&mut self, c: i32) {
        if c == 0 {
            self.0.clear();
        } else if !self.0.contains(&c) {
            self.0.push(c);
        }
    }

    /// Whether it is limited to what has a certain curse state, is unpaid for
    /// or was just picked up.
    pub(crate) fn has_category(&self) -> bool {
        b"uBUCXP".iter().any(|&c| self.has(c))
    }

    /// C: pickup.c:menu_class_present()
    pub(crate) fn has(&self, c: u8) -> bool {
        self.0.contains(&i32::from(c))
    }
}

/// C: pickup.c's overloadpfx and the rest.
fn load_prefix(load: i32) -> Option<&'static str> {
    if load >= EXT_ENCUMBER {
        Some("You have extreme difficulty")
    } else if load >= HVY_ENCUMBER {
        Some("You have much trouble")
    } else if load >= MOD_ENCUMBER {
        Some("You have trouble")
    } else if load >= SLT_ENCUMBER {
        Some("You have a little trouble")
    } else {
        None
    }
}

impl Game {
    /// The `,` command.
    /// C: hack.c:dopickup()
    pub(crate) fn pickup_command(&mut self) -> CommandResult {
        let count = self.context.command_count;
        self.context.multi_turn = 0;
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            if !self.engulfer_has_things(engulfer) {
                return CommandResult::TIME;
            }
        } else if !self.pickup_checks() {
            return CommandResult::OK;
        }
        if self.pickup(-count) != 0 {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// The `@` command: turns autopickup on or off.
    /// C: options.c:dotogglepickup()
    /// C: options.c:oc_to_str()
    /// C: options.c:count_apes()
    pub(crate) fn toggle_autopickup_command(&mut self) -> CommandResult {
        self.flags.autopickup = !self.flags.autopickup;
        if self.flags.autopickup {
            let types: String = self
                .flags
                .pickup_types
                .iter()
                .take_while(|&&c| c != 0)
                .map(|&c| char::from(DEF_OC_SYMS[c as usize].symbol as u8))
                .collect();
            let types = if types.is_empty() { "all" } else { &types };
            let exceptions = match self.options.state.autopickup_exceptions.len() {
                0 => "",
                1 => ", with one exception",
                _ => ", with some exceptions",
            };
            let line = format!("Autopickup: ON, for {types} objects{exceptions}.");
            self.print_message(&line);
        } else {
            self.print_message("Autopickup: OFF.");
        }
        CommandResult::OK
    }

    /// Whether the hero can pick things up inside monster `engulfer`, saying
    /// why not.
    /// C: hack.c:pickup_checks()
    fn engulfer_has_things(&mut self, engulfer: crate::game::MonsterId) -> bool {
        if self.monsters.get(engulfer).inventory.is_some() {
            return true;
        }
        if self
            .monsters
            .monster_type_of(&self.catalog, engulfer)
            .digests()
        {
            let whose = crate::object::names::grammar::possessive(&self.monster_name(engulfer));
            self.you(&format!("pick up {whose} tongue."));
            self.print_message("But it's kind of slimy, so you drop it.");
        } else {
            let see = if self.hero.blind() { "feel" } else { "see" };
            self.you(&format!("don't {see} anything in here to pick up."));
        }
        false
    }

    /// Whether the hero can pick things up here, saying why not.
    /// C: hack.c:pickup_checks()
    fn pickup_checks(&mut self) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let t = self.creature_type(crate::monster::traits::Creature::Hero);
        let above = self.hero.water_walking(&self.topology)
            || t.is_floater()
            || t.is_clinger()
            || (self.flying() && !self.hero.breathless(&self.catalog));
        if self.is_pool(hero_x, hero_y) {
            if above {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.you(&format!("cannot dive into the {water} to pick things up."));
                return false;
            } else if !self.underwater() {
                self.you_cant("even see the bottom, let alone pick up something.");
                return false;
            }
        }
        if self.level.is_lava(hero_x, hero_y) {
            if above {
                self.you_cant("reach the bottom to pick things up.");
                return false;
            } else if !t.likes_lava() {
                self.you("would burn to a crisp trying to pick things up.");
                return false;
            }
        }
        if self.level.objects_at[crate::dungeon::level::cell_index(hero_x, hero_y)].is_none() {
            let cell = *self
                .level
                .cell(Coord {
                    x: hero_x,
                    y: hero_y,
                })
                .expect("the hero is on the map");
            use crate::dungeon::level::D_ISOPEN;
            match cell.terrain {
                Terrain::Throne => {
                    // C `looted`, which is in the same flag bits.
                    let almost = if cell.door_flags != 0 { " almost" } else { "" };
                    self.print_message(&format!("It must weigh{almost} a ton!"));
                }
                Terrain::Sink => self.print_message_the("plumbing connects it to the floor."),
                Terrain::Grave => self.you("don't need a gravestone.  Yet."),
                Terrain::Fountain => {
                    let water =
                        self.hero
                            .hallucination_liquid(&self.program, &mut self.rng, "water");
                    self.you(&format!("could drink the {water}..."));
                }
                Terrain::Door if cell.door_flags & D_ISOPEN != 0 => {
                    self.print_message("It won't come off the hinges.");
                }
                Terrain::Altar => self.print_message("Moving the altar would be a very bad idea."),
                Terrain::Stairs => self.print_message_the("stairs are solidly affixed."),
                _ => self.there("is nothing here to pick up."),
            }
            return false;
        }
        let trap = self.level.trap_at(Coord {
            x: hero_x,
            y: hero_y,
        });
        let trap_type = trap.map(|t| i32::from(self.level.traps[t].kind));
        if !self.can_reach_floor(trap_type.is_some_and(crate::dungeon::trap::is_pit)) {
            if trap.is_some_and(|t| self.hero.teeters_at_pit(&self.level, t)) {
                self.you("cannot reach the bottom of the pit.");
            } else if self.hero.rides_unskilled() {
                self.rider_cant_reach();
            } else if self.hero.blind() {
                self.you("cannot reach anything here.");
            } else {
                let surface_name = match trap_type {
                    Some(HOLE) => "edge of the hole",
                    Some(TRAPDOOR) => "trap door",
                    _ => self.surface(hero_x, hero_y),
                };
                self.you(&format!("cannot reach the {surface_name}."));
            }
            return false;
        }
        true
    }

    /// Waits with saying what the hero is over, or does it after all.
    /// C: pickup.c:deferred_decor()
    pub(crate) fn defer_decor(&mut self, defers: bool) {
        if defers {
            self.options.instance_flags.defer_decor = self.flags.mention_decor;
            return;
        }
        if self.flags.mention_decor {
            self.describe_decor();
        }
        self.options.instance_flags.defer_decor = false;
    }

    /// Says what the hero is over, when out of reach of it or, with option
    /// `mention_decor`, when that changed. False if it did not.
    /// C: pickup.c:describe_decor()
    fn describe_decor(&mut self) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if self.hero.properties[FUMBLING].intrinsic & crate::hero::attributes::TIMEOUT == 1
            && !self.options.instance_flags.defer_decor
            && !self.context.loop_state.decor_fumble_override
        {
            // The hero is about to trip; that comes first.
            self.defer_decor(true);
            return false;
        }
        let terrain = self.level.surface_at(x, y);
        let previous = Terrain::from_c(self.options.instance_flags.previous_decor as u8);
        let previous = previous.unwrap_or(Terrain::Stone);
        let feature = self.feature_at(x, y).filter(|feature| {
            feature != "open door"
                && feature != "doorway"
                && !self.underwater()
                && !(terrain == Terrain::Ice && previous.is_pool_type())
        });
        let mut changed = true;
        if terrain == previous && !terrain.is_furniture() {
            changed = false;
        } else if let Some(feature) = feature {
            let feature = if feature == "pool of water" {
                self.water_body_name(x, y)
            } else {
                feature
            };
            let feature = if feature == "swamp" || terrain == Terrain::Ice {
                feature
            } else {
                crate::object::names::grammar::an(&feature)
            };
            let text = if self.flags.verbose {
                format!("There is {feature} here.")
            } else {
                format!("{}.", crate::object::names::grammar::capitalized(feature))
            };
            if terrain == Terrain::Ice && self.flags.mention_decor {
                self.message_no_repeat(&text);
            } else {
                self.print_message(&text);
            }
        } else if !self.underwater()
            && (previous.is_pool_type()
                || matches!(previous, Terrain::LavaPool | Terrain::LavaWall)
                || previous == Terrain::Ice)
            && self.options.instance_flags.last_msg
                != crate::interface::message::PLNMSG_BACK_ON_GROUND
        {
            self.back_on_ground(false);
        }
        let seen = if self.flags.mention_decor {
            terrain
        } else {
            Terrain::Stone
        };
        self.options.instance_flags.previous_decor = seen as i8;
        changed
    }

    /// Says what the hero is over in any case, if `via_probing` even when they
    /// float above it.
    /// C: pickup.c:force_decor()
    pub(crate) fn force_decor(&mut self, via_probing: bool) {
        self.context.loop_state.decor_fumble_override = true;
        self.context.loop_state.decor_levitate_override = via_probing;
        self.options.instance_flags.previous_decor = 0;
        self.describe_decor();
        self.context.loop_state.decor_fumble_override = false;
        self.context.loop_state.decor_levitate_override = false;
        let Coord { x, y } = self.hero.position;
        let terrain = self.level.terrain_at(x, y);
        self.level.memory[crate::dungeon::level::cell_index(x, y)].last_seen_terrain = terrain;
    }

    /// Picks up what is at the hero's spot: automatically when the hero
    /// arrives (`what` > 0), or by choice, limited to `-what` of one
    /// thing if `what` is negative.
    /// C: pickup.c:pickup()
    pub(crate) fn pickup(&mut self, what: i32) -> i32 {
        let autopickup = what > 0;
        if autopickup && self.context.multi_turn < 0 && self.hero.unaware(&self.context) {
            self.options.instance_flags.previous_decor = 0;
            return 0;
        }
        self.context.loop_state.pickup_encumbrance = 0;
        let count = if what < 0 { i64::from(-what) } else { 0 };
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            self.context.loop_state.menu_classes.add(0);
            let head = self.monsters.get(engulfer).inventory;
            return self.pick_up_from(head, false, autopickup, count);
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let index = crate::dungeon::level::cell_index(hero_x, hero_y);
        let object_here = self.level.objects_at[index].is_some();
        // No autopickup on a no-pick move, with nothing here, or in a pool.
        if autopickup
            && (self.context.action.no_pickup
                || !object_here
                || (self.is_pool(hero_x, hero_y) && !self.underwater())
                || self.level.is_lava(hero_x, hero_y))
        {
            if self.flags.mention_decor {
                self.describe_decor();
            }
            self.read_engraving_at(hero_x, hero_y);
            return 0;
        }
        let t = self.level.trap_at(Coord {
            x: hero_x,
            y: hero_y,
        });
        let pit =
            t.is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
        if !self.can_reach_floor(pit) {
            self.describe_decor();
            if (self.context.multi_turn != 0 && self.context.action.run_mode == 0)
                || (autopickup && !self.flags.autopickup)
                || t.is_some_and(|t| {
                    self.hero.teeters_at_pit(&self.level, t)
                        || self.hero.escaped_shaft(&self.level, t)
                })
            {
                self.read_engraving_at(hero_x, hero_y);
            }
            return 0;
        }
        // In the middle of some other action, or not picking up.
        let cannot_take =
            self.catalog.monster_types[self.hero.current_species.index()].cant_pick_up();
        if (self.context.multi_turn != 0 && self.context.action.run_mode == 0)
            || (autopickup && !self.flags.autopickup)
            || cannot_take
        {
            self.check_here(false);
            if cannot_take && object_here && (autopickup || self.flags.autopickup) {
                self.you("are physically incapable of picking anything up.");
            }
            return 0;
        }
        // Anything here stops running.
        if object_here
            && self.context.action.run_mode != 0
            && self.context.action.run_mode != 8
            && !self.context.action.no_pickup
        {
            self.set_multi_turn(0);
        }
        self.context.loop_state.menu_classes.add(0);
        self.pick_up_from(self.level.objects_at[index], true, autopickup, count)
    }

    /// Picks up some of the objects at `head`, on the floor or else inside the
    /// monster that has engulfed the hero: `count` of one thing, if not 0.
    /// C: pickup.c:pickup()
    /// C: pickup.c:n_or_more()
    /// C: pickup.c:all_but_uchain()
    fn pick_up_from(
        &mut self,
        head: Option<ObjectId>,
        on_floor: bool,
        autopickup: bool,
        count: i64,
    ) -> i32 {
        let traditional = self.flags.menu_style == crate::flags::MENU_TRADITIONAL
            && !self.options.instance_flags.menu_requested;
        let mut chosen_by_class = None;
        if traditional && !autopickup {
            match self.pick_up_by_class(head, on_floor, count) {
                ByClass::Cancelled => {
                    self.context.loop_state.pickup_encumbrance = 0;
                    self.context.loop_state.menu_classes.add(0);
                    return 0;
                }
                ByClass::Picked { tried, picked } => {
                    return self.finish_pickup(on_floor, false, tried, picked);
                }
                ByClass::Menu(picks) => chosen_by_class = Some(picks),
            }
        }
        let picks: Vec<(ObjectId, i64)> = if let Some(picks) = chosen_by_class {
            picks
        } else if autopickup {
            self.autopickup_objects(head, on_floor)
        } else {
            let flags = ObjectListFlags {
                by_next_here: on_floor,
                autoselect_single: true,
                in_inventory_order: self.flags.sortpack,
                ..ObjectListFlags::default()
            };
            if count != 0 {
                let enough: Vec<ObjectId> = self
                    .objects
                    .object_list(head, on_floor)
                    .into_iter()
                    .filter(|&o| {
                        Some(o) != self.hero_extras.worn.chain
                            && self.objects.get(o).quantity >= count
                    })
                    .collect();
                let prompt = format!("Pick {count} of what?");
                self.query_object_list(&prompt, &enough, flags, PICK_ONE)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(o, _)| (o, count))
                    .collect()
            } else {
                let all: Vec<ObjectId> = self
                    .objects
                    .object_list(head, on_floor)
                    .into_iter()
                    .filter(|&o| Some(o) != self.hero_extras.worn.chain)
                    .collect();
                let flags = ObjectListFlags {
                    feels_corpses: true,
                    ..flags
                };
                self.query_object_list("Pick up what?", &all, flags, PICK_ANY)
                    .unwrap_or_default()
            }
        };
        if !picks.is_empty() {
            self.objects.reset_just_picked(&self.hero_extras);
        }
        let mut n_picked = 0;
        for &(object, count) in &picks {
            let result = self.pickup_object(object, count, false);
            if result < 0 {
                break;
            }
            n_picked += result;
        }
        self.finish_pickup(on_floor, autopickup, !picks.is_empty(), n_picked)
    }

    /// Picks up objects of the classes the player types, asking about each.
    /// C: pickup.c:pickup()
    fn pick_up_by_class(&mut self, head: Option<ObjectId>, on_floor: bool, count: i64) -> ByClass {
        let objects = self.objects.object_list(head, on_floor);
        let (mut tried, mut picked) = (false, 0);
        if let [only] = objects[..]
            && count != 0
        {
            let count = count.min(self.objects.get(only).quantity);
            self.objects.reset_just_picked(&self.hero_extras);
            let picked = i32::from(self.pickup_object(only, count, false) > 0);
            return ByClass::Picked {
                tried: true,
                picked,
            };
        }
        let mut chosen = ChosenClasses {
            everything: true,
            ..ChosenClasses::default()
        };
        if objects.len() >= 2 {
            let many = if objects.len() <= 10 {
                "several"
            } else {
                "many"
            };
            self.there(&format!("are {many} objects here."));
            match self.ask_for_classes("pick up", &objects) {
                ClassAnswer::Cancelled => return ByClass::Cancelled,
                ClassAnswer::Classes(classes) => chosen = classes,
                ClassAnswer::Menu { everything } => {
                    let mut allowed = objects;
                    allowed.retain(|&object| everything || self.allow_category(object));
                    // C sorts them if 'A' was typed too.
                    let flags = ObjectListFlags {
                        by_next_here: on_floor,
                        in_inventory_order: false,
                        ..ObjectListFlags::default()
                    };
                    let picks = self.query_object_list("Pick up what?", &allowed, flags, PICK_ANY);
                    return ByClass::Menu(picks.unwrap_or_default());
                }
            }
        }
        let classes = &self.context.loop_state.menu_classes;
        let by_curse_state = b"BUCX".iter().any(|&letter| classes.has(letter));
        for object in objects {
            let class = self.objects.get(object).class;
            let is_chosen = if by_curse_state {
                self.allow_category(object)
            } else {
                chosen.one_at_a_time || chosen.classes.is_empty() || chosen.classes.contains(&class)
            };
            if !is_chosen {
                continue;
            }
            let quantity = self.objects.get(object).quantity;
            let mut count = quantity;
            if !chosen.everything {
                let query = self.query_about(object, "Pick up ", "?", "something");
                let choices = if quantity < 2 { "ynaq" } else { "yn#aq" };
                match self.ask_yes_no(&query, choices, b'y', true) {
                    b'q' => break,
                    b'n' => continue,
                    b'a' => {
                        chosen.everything = true;
                        if chosen.one_at_a_time {
                            chosen.one_at_a_time = false;
                            chosen.classes = vec![class];
                        }
                    }
                    b'#' => {
                        count = self.window.typed_number().min(quantity);
                        if count == 0 {
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            if !tried {
                self.objects.reset_just_picked(&self.hero_extras);
            }
            tried = true;
            let result = self.pickup_object(object, count, false);
            if result < 0 {
                break;
            }
            picked += result;
        }
        ByClass::Picked { tried, picked }
    }

    /// What follows picking up `n_picked` objects; whether any was `tried`.
    /// C: pickup.c:pickup()
    fn finish_pickup(
        &mut self,
        on_floor: bool,
        autopickup: bool,
        tried: bool,
        n_picked: i32,
    ) -> i32 {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if !on_floor {
            self.context.loop_state.pickup_encumbrance = 0;
            self.context.loop_state.menu_classes.add(0);
            return i32::from(tried);
        }
        if self.catalog.monster_types[self.hero.current_species.index()].hides_under() {
            self.hero_hide_under();
        }
        // The spot may need redrawing, for an invisible hero.
        if n_picked != 0 {
            self.update_location_forced(hero_x, hero_y);
        }
        // Whatever else is here after autopickup.
        if autopickup {
            self.check_here(n_picked > 0);
        }
        self.context.loop_state.pickup_encumbrance = 0;
        self.context.loop_state.menu_classes.add(0);
        i32::from(tried)
    }

    /// Looks at the objects here after arriving.
    /// C: pickup.c:check_here()
    fn check_here(&mut self, picked_some: bool) {
        let described = self.flags.mention_decor && self.describe_decor();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let count = self
            .objects
            .object_list(
                self.level.objects_at[crate::dungeon::level::cell_index(hero_x, hero_y)],
                true,
            )
            .into_iter()
            .filter(|&o| Some(o) != self.hero_extras.worn.chain)
            .count() as i32;
        if count != 0 {
            if self.context.action.run_mode != 0 {
                self.set_multi_turn(0);
            }
            self.flush_screen(true);
            let mut look_flags = u32::from(picked_some);
            if described {
                look_flags |= crate::object::inventory::LOOK_HERE_SKIPS_FEATURE;
            }
            self.look_here(count, look_flags);
        } else {
            self.read_engraving_at(hero_x, hero_y);
        }
    }

    /// Whether autopickup takes floor object `object`.
    /// C: pickup.c:autopick_testobj()
    pub(crate) fn autopickup_test_object(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        // First check: reject if an unpaid item in a shop.
        if o.location == crate::object::OBJ_FLOOR
            && !o.no_charge
            && self.is_costly_spot(o.position.x, o.position.y)
        {
            return false;
        }
        // Or if it's in use, such as a bag of holding blowing up.
        if o.in_use {
            return false;
        }
        if (self.flags.pickup_thrown && o.how_lost == LOST_THROWN)
            || (self.flags.pickup_stolen && o.how_lost == LOST_STOLEN)
        {
            return true;
        }
        if (self.flags.no_pickup_dropped && o.how_lost == LOST_DROPPED)
            || o.how_lost == LOST_EXPLODING
        {
            return false;
        }
        let types = &self.flags.pickup_types;
        let picks_up =
            types[0] == 0 || types.iter().take_while(|&&c| c != 0).any(|&c| c == o.class);
        self.autopickup_exception(object).unwrap_or(picks_up)
    }

    /// What the first of the player's exceptions that matches `object` says:
    /// whether to pick it up.
    /// C: pickup.c:check_autopickup_exceptions()
    fn autopickup_exception(&mut self, object: ObjectId) -> Option<bool> {
        if self.options.state.autopickup_exceptions.is_empty() {
            return None;
        }
        let name = self.full_object_name(object);
        let name = crate::object::names::grammar::make_singular(name.as_bytes());
        let name = String::from_utf8_lossy(&name);
        let mut exceptions = self.options.state.autopickup_exceptions.iter();
        let matching = exceptions.find(|exception| exception.pattern.matches(&name))?;
        Some(matching.pick_up)
    }

    /// What autopickup takes from the pile at `head`.
    /// C: pickup.c:autopick()
    fn autopickup_objects(
        &mut self,
        head: Option<ObjectId>,
        on_floor: bool,
    ) -> Vec<(ObjectId, i64)> {
        let mut objects = self.objects.object_list(head, on_floor);
        objects.retain(|&object| self.autopickup_test_object(object));
        let quantity = |&object: &ObjectId| (object, self.objects.get(object).quantity);
        objects.iter().map(quantity).collect()
    }

    /// The first object of the list that `object` is on: C's `olist`, which
    /// every caller of `query_objlist()` passes whole.
    fn list_head(&self, object: ObjectId) -> Option<ObjectId> {
        let o = self.objects.get(object);
        match o.location {
            crate::object::OBJ_INVENT => self.hero_extras.inventory,
            crate::object::OBJ_FLOOR => {
                let (x, y) = (o.position.x as usize, o.position.y as usize);
                self.level.objects_at[x * crate::dungeon::level::ROWNO + y]
            }
            crate::object::OBJ_CONTAINED => o.container.and_then(|c| self.objects.get(c).contents),
            crate::object::OBJ_MINVENT => o.carrier.and_then(|m| self.monsters.get(m).inventory),
            crate::object::OBJ_BURIED => self.level.buried_objects,
            _ => Some(object),
        }
    }

    /// Asks with a menu which of `objects` (those a callback allows) to act
    /// on: the choices with their counts, or `None` if it was cancelled.
    /// C: pickup.c:query_objlist()
    pub(crate) fn query_object_list(
        &mut self,
        prompt: &str,
        objects: &[ObjectId],
        flags: ObjectListFlags,
        how: i32,
    ) -> Option<Vec<(ObjectId, i64)>> {
        if objects.is_empty() && flags.include_hero.is_none() {
            return Some(Vec::new());
        }
        let worn_by_engulfer = |g: &Self, o: ObjectId| {
            let o = g.objects.get(o);
            g.hero.swallowed && o.location == crate::object::OBJ_MINVENT && !o.worn_mask.is_empty()
        };
        if let ([only], true) = (objects, flags.autoselect_single)
            && !worn_by_engulfer(self, *only)
        {
            return Some(vec![(*only, self.objects.get(*only).quantity)]);
        }
        let head = objects.first().and_then(|&o| self.list_head(o));
        let puzzling = self.context.mark_puzzling_corpses(&self.objects, head) != 0;
        let sorted = self.sort_loot_for_menu(objects, flags.use_inventory_letters);
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        // The object each menu line picks.
        let mut lines: Vec<Option<ObjectId>> = Vec::new();
        if let Some(title) = flags.title {
            self.add_menu_text(win, title);
            lines.push(None);
        }
        let mut first = true;
        let passes = self
            .flags
            .class_passes(flags.in_inventory_order, flags.include_venom);
        for class in passes {
            let mut printed_type_name = false;
            for &object in &sorted {
                let o = self.objects.get(object);
                let (object_class, letter) = (o.class, o.inventory_letter as u8);
                if class.is_some_and(|c| c != object_class) {
                    continue;
                }
                if flags.feels_corpses && self.will_feel_cockatrice(object) {
                    self.destroy_window(win); // Stop the menu and revert.
                    self.look_here(0, 0);
                    return Some(Vec::new());
                }
                if flags.unidentified_only
                    && !self.objects.not_fully_identified(&self.catalog, object)
                {
                    continue;
                }
                if let Some(c) = class
                    && !printed_type_name
                {
                    let shows_symbol = how != crate::interface::window_helpers::PICK_NONE
                        && self.options.instance_flags.menu_heading_object_symbol;
                    let heading = class_heading_text(c, false, shows_symbol);
                    self.add_menu_heading(win, &heading);
                    lines.push(None);
                    printed_type_name = true;
                }
                let glyph = self.object_to_glyph(object);
                let ch = if flags.use_inventory_letters {
                    letter
                } else if first && object_class == COIN_CLASS {
                    b'$'
                } else {
                    0
                };
                let name = if puzzling {
                    self.full_object_name_with_price_and_gender(object)
                } else {
                    self.full_object_name_with_price(object)
                };
                self.add_menu(
                    win,
                    glyph,
                    ch,
                    DEF_OC_SYMS[object_class as usize].symbol as u8,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    &name,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
                lines.push(Some(object));
                first = false;
            }
        }
        if let Some(species) = flags.include_hero {
            let engulfer = self
                .hero
                .stuck_to
                .expect("the hero is listed only while swallowed, by the engulfer");
            if flags.in_inventory_order && !objects.is_empty() {
                let how = if self
                    .monsters
                    .monster_type_of(&self.catalog, engulfer)
                    .digests()
                {
                    "Swallowed"
                } else {
                    "Engulfed"
                };
                self.add_menu_heading(win, &format!("{how} Creatures"));
                lines.push(None);
            }
            const CONTAINED_SYM: u8 = b'>';
            // UB-039: the hero looks like the engulfer, bug-compatible with C.
            let glyph = self.monster_glyph_as_male(engulfer);
            let shown = std::mem::replace(&mut self.hero.current_species, species);
            let name = crate::object::names::grammar::an(&self.look_at_self());
            self.hero.current_species = shown;
            self.add_menu(
                win,
                glyph,
                CONTAINED_SYM,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                &name,
                MENU_ITEMFLAGS_NONE,
                true,
            );
            lines.push(None);
        }
        self.window
            .end_menu(win, (!prompt.is_empty()).then_some(prompt));
        let picks = self.select_menu(win, how);
        self.destroy_window(win);
        let picks = picks?;
        let mut chosen = Vec::new();
        for MenuPick { line, count } in picks {
            let Some(object) = lines[line] else { continue };
            if worn_by_engulfer(self, object) {
                let name = self.your_simple_name(object);
                self.you_cant(&format!("pick {name} up."));
                continue;
            }
            let quantity = self.objects.get(object).quantity;
            let count = if count == -1 || count > quantity {
                quantity
            } else {
                count
            };
            chosen.push((object, count));
        }
        Some(chosen)
    }

    /// Asks with a menu which kinds of the inventory's objects to act on:
    /// classes, `ALL_TYPES_SELECTED`, 'A' for everything at once, and the
    /// like, with the counts typed.
    /// C: pickup.c:query_category()
    /// C: pickup.c:count_categories()
    /// C: invent.c:count_buc()
    pub(crate) fn query_category(
        &mut self,
        prompt: &str,
        head: Option<ObjectId>,
        flags: CategoryFlags,
        how: i32,
    ) -> Vec<(i32, i64)> {
        let mut list = self.objects.object_list(head, flags.by_next_here);
        if list.is_empty() {
            return Vec::new();
        }
        // All callers ask for these (C's UNPAID_TYPES).
        let unpaid = list
            .iter()
            .any(|&o| self.objects.get(o).unpaid || self.objects.count_unpaid_in(o) != 0);
        // Blessed, cursed, uncursed and unknown, by letter.
        let mut buc_unknown = Vec::new();
        if flags.buc_types {
            if self.hero_extras.role.species == PM_CLERIC {
                for &o in &list {
                    let o = self.objects.get_mut(o);
                    o.buc_known = o.class != COIN_CLASS;
                }
            }
            if flags.worn {
                list.retain(|&o| self.objects.is_worn(o));
            }
            for c in *b"BCUX" {
                if list
                    .iter()
                    .any(|&o| self.objects.curse_status_of(&self.flags, o) == c)
                {
                    buc_unknown.push(c);
                }
            }
        }
        let just: Vec<ObjectId> = if flags.just_picked {
            list.iter()
                .copied()
                .filter(|&o| self.objects.get(o).previously_picked_up)
                .collect()
        } else {
            Vec::new()
        };
        // C does not count venom, which is not in inv_order.
        let cursed_count = self
            .flags
            .class_passes(true, false)
            .into_iter()
            .flatten()
            .filter(|&c| list.iter().any(|&o| self.objects.get(o).class == c))
            .count();
        if cursed_count == 1 && !unpaid && buc_unknown.len() <= 1 && !flags.billed {
            return vec![(i32::from(self.objects.get(list[0]).class), 0)];
        }
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut lines: Vec<Option<i32>> = Vec::new();
        let show_a = flags.all_types && cursed_count > 1;
        let item = |g: &mut Game, lines: &mut Vec<Option<i32>>, id, ch, group, text: &str, f| {
            g.add_menu(
                win,
                crate::display::NO_GLYPH,
                ch,
                group,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                f,
                true,
            );
            lines.push(Some(id));
        };
        let confirms_all = flags.choose_all
            && how == PICK_ANY
            && self.flags.is_careful(crate::flags::PARANOID_AUTO_ALL);
        if flags.choose_all {
            item(
                self,
                &mut lines,
                i32::from(b'A'),
                b'A',
                0,
                "Auto-select every relevant item",
                MENU_ITEMFLAGS_SKIPINVERT,
            );
            let hint = if !confirms_all {
                self.context.loop_state.a_command_first_hint += 1;
                (self.context.loop_state.a_command_first_hint == 1)
                    .then_some("    (ignored unless some other choices are also picked)")
            } else if show_a {
                self.context.loop_state.a_command_second_hint += 1;
                (self.context.loop_state.a_command_second_hint == 1)
                    .then_some("    (if no other choices are picked, 'a' is implied)")
            } else {
                None
            };
            let hint = hint.or(if !self.options.instance_flags.cmdassist {
                None
            } else if !confirms_all {
                Some("    (ignored unless some other choices are also picked)")
            } else if show_a {
                Some("    (if no other choices are picked, 'a' is implied)")
            } else {
                None
            });
            if let Some(hint) = hint {
                self.add_menu_text(win, hint);
                lines.push(None);
            }
            self.add_menu_text(win, "");
            lines.push(None);
        }
        let mut letter = b'a';
        if show_a {
            item(
                self,
                &mut lines,
                ALL_TYPES_SELECTED,
                letter,
                0,
                if flags.worn {
                    "All worn and wielded types"
                } else {
                    "All types"
                },
                MENU_ITEMFLAGS_SKIPINVERT,
            );
            letter += 1;
        }
        for class in self
            .flags
            .class_passes(true, flags.include_venom)
            .into_iter()
            .flatten()
        {
            if list.iter().any(|&o| self.objects.get(o).class == class) {
                let shows_symbol = how != crate::interface::window_helpers::PICK_NONE
                    && self.options.instance_flags.menu_heading_object_symbol;
                let name = class_heading_text(class, false, shows_symbol);
                let symbol = DEF_OC_SYMS[class as usize].symbol as u8;
                item(
                    self,
                    &mut lines,
                    i32::from(class),
                    letter,
                    symbol,
                    &name,
                    MENU_ITEMFLAGS_NONE,
                );
                letter += 1;
            }
        }
        if unpaid || flags.billed || !buc_unknown.is_empty() || !just.is_empty() {
            self.add_menu_text(win, "");
            lines.push(None);
        }
        if unpaid {
            item(
                self,
                &mut lines,
                i32::from(b'u'),
                b'u',
                0,
                "Unpaid items",
                MENU_ITEMFLAGS_SKIPINVERT,
            );
        }
        if flags.billed {
            item(
                self,
                &mut lines,
                i32::from(b'x'),
                b'x',
                0,
                "Unpaid items already used up",
                MENU_ITEMFLAGS_SKIPINVERT,
            );
        }
        for c in buc_unknown {
            let text = match c {
                b'B' => "Items known to be Blessed",
                b'C' => "Items known to be Cursed",
                b'U' => "Items known to be Uncursed",
                _ => "Items of unknown Bless/Curse status",
            };
            item(
                self,
                &mut lines,
                i32::from(c),
                c,
                0,
                text,
                MENU_ITEMFLAGS_SKIPINVERT,
            );
        }
        if !just.is_empty() {
            let text = if let [only] = just[..] {
                format!("Just picked up: {}", self.full_object_name(only))
            } else {
                "Items you just picked up".to_owned()
            };
            item(
                self,
                &mut lines,
                i32::from(b'P'),
                b'P',
                0,
                &text,
                MENU_ITEMFLAGS_SKIPINVERT,
            );
        }
        self.window.end_menu(win, Some(prompt));
        let mut picks: Vec<(i32, i64)> = self
            .select_menu(win, how)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| lines[p.line].map(|id| (id, p.count)))
            .collect();
        let all = picks.iter().position(|&(id, _)| id == i32::from(b'A'));
        if let Some(at) = all.filter(|_| confirms_all) {
            let careful = self.flags.is_careful(crate::flags::PARANOID_CONFIRM);
            match self.ask_or_quit(careful, "Really autoselect All?", true) {
                b'y' => {}
                b'n' if picks.len() > 1 => {
                    picks.remove(at);
                }
                // Then the next menu offers all.
                b'n' if flags.all_types => picks[0].0 = ALL_TYPES_SELECTED,
                _ => picks.clear(),
            }
        } else if !confirms_all
            && let [(id, _)] = picks[..]
            && id == i32::from(b'A')
        {
            // Not by itself without paranoid_confirm:Autoall.
            picks.clear();
            self.print_message("No relevant items selected.");
        }
        self.destroy_window(win);
        picks
    }

    /// Whether `object` is of a kind the menu is limited to.
    /// C: pickup.c:allow_category()
    pub(crate) fn allow_category(&mut self, object: ObjectId) -> bool {
        let classes = self.context.loop_state.menu_classes.clone();
        let buc_unknown = b"BUCX".iter().any(|&c| classes.has(c));
        let picked = classes.has(b'P');
        let unpaid = classes.has(b'u');
        // Class numbers are below any letter.
        let class = classes.0.iter().any(|&c| c < i32::from(b' '));
        let has_none = !class && !buc_unknown && !picked && !unpaid;
        if has_none && !self.flags.is_careful(crate::flags::PARANOID_AUTO_ALL) {
            return false;
        }
        let object_class = self.objects.get(object).class;
        if object_class == COIN_CLASS && class {
            return classes.0.contains(&i32::from(COIN_CLASS));
        }
        if self.hero_extras.role.species == PM_CLERIC {
            self.set_buc_known(object, true);
        }
        !(class && !classes.0.contains(&i32::from(object_class))
            || unpaid
                && !self.objects.get(object).unpaid
                && self.objects.count_unpaid_in(object) == 0
            || buc_unknown && !classes.has(self.objects.curse_status_of(&self.flags, object))
            || picked && !self.objects.get(object).previously_picked_up)
    }

    /// Notes whether the hero knows `object`'s curse state.
    /// C: mkobj.c:set_bknown()
    pub(crate) fn set_buc_known(&mut self, object: ObjectId, known: bool) {
        if self.objects.get(object).buc_known != known {
            self.objects.get_mut(object).buc_known = known;
            if self.objects.get(object).location == crate::object::OBJ_INVENT
                && self.clock.moves > 1
            {
                self.update_inventory();
            }
        }
    }

    /// Picks up `count` of `object`: 1 if picked (or used up trying), 0 if
    /// not, -1 to stop picking up.
    /// C: pickup.c:pickup_object()
    pub(crate) fn pickup_object(&mut self, object: ObjectId, count: i64, telekinesis: bool) -> i32 {
        let mut object = object;
        let mut count = count;
        if !self.hero.blind() {
            self.observe_object(object);
        }
        if Some(object) == self.hero_extras.worn.chain {
            return 0;
        }
        if self.hero_touches_artifact(object) == crate::object::artifact::ArtifactTouch::Evaded {
            return 0;
        }
        let o = self.objects.get(object);
        if o.kind == CORPSE {
            if self.fatal_corpse_mistake(object) || self.riders_corpse_revives(object, false) {
                return -1;
            }
        } else if o.kind == SCR_SCARE_MONSTER {
            let quantity = o.quantity;
            let want = if count != 0 { count } else { quantity };
            let (n, _, _) = self.carry_count(object, None, want, false);
            count = n;
            if count < 1 {
                return -1;
            }
            if count < quantity {
                object = self.split_object(object, count);
            }
            let o = self.objects.get_mut(object);
            let quantity = o.quantity;
            if o.blessed {
                o.blessed = false;
            } else if o.special == 0 && !o.cursed {
                o.special = 1;
            } else {
                let s = if quantity == 1 { "" } else { "s" };
                let turn = self.objects.object_tense(&self.catalog, object, "turn");
                let verb = if telekinesis { "raise" } else { "pick" };
                let it = if self.objects.get(object).quantity == 1 {
                    "it"
                } else {
                    "them"
                };
                self.print_message_the(&format!("scroll{s} {turn} to dust as you {verb} {it} up."));
                self.try_call(object);
                self.use_up_count(object, quantity);
                return 1;
            }
        }
        let result = self.lift_object(object, None, &mut count, telekinesis);
        if result <= 0 {
            return result;
        }
        let o = self.objects.get(object);
        if o.class == COIN_CLASS {
            self.display.state.update_status = true;
        }
        if o.quantity != count && o.kind != LOADSTONE {
            object = self.split_object(object, count);
        }
        let object = self.pick_object(object);
        self.context.loop_state.merging_into_wielded = self.hero_extras.worn.weapon == Some(object);
        self.pickup_print_inventory(object, count, "lifting");
        self.adjust_ghostly_object(object);
        self.context.loop_state.merging_into_wielded = false;
        1
    }

    /// Moves floor object `object` to the inventory; returns what it became.
    /// C: pickup.c:pick_obj()
    fn pick_object(&mut self, object: ObjectId) -> ObjectId {
        let o = self.objects.get(object);
        let from_floor = o.location == crate::object::OBJ_FLOOR;
        let (object_x, object_y) = (o.position.x, o.position.y);
        self.extract_object(object);
        if from_floor {
            self.update_location(object_x, object_y);
        }
        let mut robs_shop = Some(object) != self.hero_extras.worn.ball
            && !self.hero.swallowed
            && self.is_costly_spot(object_x, object_y);
        if robs_shop {
            // Billing cares about your location rather than the object's;
            // usually they'll be the same.
            let room = self.level.shop_room_at(object_x, object_y);
            let shops = self.hero.shops;
            self.hero.shops = Default::default();
            self.hero.shops[0] = room;
            self.add_to_bill(object, true, false, false);
            self.hero.shops = shops;
            robs_shop = self.objects.get(object).unpaid && !self.hero.shop_rooms().contains(&room);
        }
        let object = self.add_to_inventory(object);
        // If you're taking a shop item from outside the shop, make shk notice.
        if robs_shop {
            self.remote_burglary(object_x, object_y);
        }
        object
    }

    /// Says what was just picked up, with any trouble lifting it.
    /// C: pickup.c:pickup_prinv()
    pub(super) fn pickup_print_inventory(&mut self, object: ObjectId, count: i64, verb: &str) {
        let near_load = self.near_capacity();
        let prefix = if near_load == self.context.loop_state.pickup_encumbrance {
            None
        } else {
            self.context.loop_state.pickup_encumbrance = near_load;
            load_prefix(near_load)
        };
        let prefix = prefix.map_or(String::new(), |p| format!("{p} {verb}"));
        self.print_inventory_item(&prefix, object, count);
    }

    /// Whether the hero can and will lift `count` of `object`, perhaps out
    /// of `container`; `count` becomes how many. 1 to lift, 0 to leave it,
    /// -1 to stop.
    /// C: pickup.c:lift_object()
    /// C: invent.c:nxtobj()
    pub(super) fn lift_object(
        &mut self,
        object: ObjectId,
        container: Option<ObjectId>,
        count: &mut i64,
        telekinesis: bool,
    ) -> i32 {
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        if object_type == BOULDER && self.sokoban_rules() {
            let hand = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::HAND);
            self.you(&format!("cannot get your {hand} around this boulder."));
            return -1;
        }
        let room = self.hero_extras.inventory_count(&self.objects, false) < INVLET_BASIC;
        let giant = self.catalog.monster_types[self.hero.current_species.index()].throws_rocks();
        if object_type == LOADSTONE || (object_type == BOULDER && giant) {
            if room
                || self
                    .hero_extras
                    .carrying(&self.objects, object_type)
                    .is_none()
                || self.merge_choice(object).is_some()
            {
                // Lifted regardless.
                return 1;
            }
            let name = self.object_name(object);
            let how = if self.objects.get(object).quantity == 1 {
                "another"
            } else {
                "more"
            };
            self.you(&format!(
                "are carrying too much stuff to pick up {how} {name}."
            ));
            return -1;
        }
        let (n, old_weight, new_weight) = self.carry_count(object, container, *count, telekinesis);
        *count = n;
        let mut result;
        if n < 1 {
            result = -1;
        } else if class != COIN_CLASS && !room && self.merge_choice(object).is_none() {
            // As C's `nxtobj()`, the gold after `obj` in its pile or container.
            let o = self.objects.get(object);
            let floor = o.location == crate::object::OBJ_FLOOR;
            let rest = self
                .objects
                .object_list(if floor { o.next_here } else { o.next }, floor);
            let gold = if rest
                .into_iter()
                .any(|o| self.objects.get(o).kind == GOLD_PIECE)
            {
                " (except gold)"
            } else {
                ""
            };
            self.your(&format!(
                "knapsack cannot accommodate any more items{gold}."
            ));
            result = -1;
        } else {
            result = 1;
            let previous = self.near_capacity().max(self.flags.pickup_burden);
            let next = self.calculate_capacity(new_weight - old_weight);
            if next > previous {
                if telekinesis {
                    result = 0;
                } else {
                    let saved_quantity = self.objects.get(object).quantity;
                    self.objects.get_mut(object).quantity = n;
                    let prefix =
                        load_prefix(next).expect("a load above another is not unencumbered");
                    let verb = if container.is_some() {
                        "removing"
                    } else {
                        "lifting"
                    };
                    let rest = format!("{prefix} {verb} .  Continue?").len();
                    let name = self
                        .fit_name(
                            object,
                            rest,
                            |g, o| g.full_object_name(o),
                            |g, o| g.a_simple_object_name(o),
                        )
                        .unwrap_or_else(|| "something".to_owned());
                    let query = format!("{prefix} {verb} {name}.  Continue?");
                    self.objects.get_mut(object).quantity = saved_quantity;
                    match self.ask_yes_no(&query, "ynq", b'q', true) {
                        b'q' => result = -1,
                        b'n' => result = 0,
                        _ => {}
                    }
                    let win = self.interface.windows.message;
                    self.clear_window(win);
                }
            }
        }
        if object_type == SCR_SCARE_MONSTER && result <= 0 && container.is_none() {
            self.objects.get_mut(object).special = 0;
        }
        result
    }

    /// How many of `count` of `object` the hero can carry, saying so if
    /// fewer; with the load before and after.
    /// C: pickup.c:carry_count()
    /// C: hack.c:max_capacity()
    fn carry_count(
        &mut self,
        object: ObjectId,
        container: Option<ObjectId>,
        count: i64,
        telekinesis: bool,
    ) -> (i64, i32, i32) {
        let carried = container.filter(|&c| self.objects.carried(c));

        // C GOLD_WT(), GOLD_CAPACITY()
        let gold_weight = |n: i64| ((n + 50) / 100) as i32;
        let is_gold = self.objects.get(object).class == COIN_CLASS;
        let (saved_quantity, saved_weight) = (
            self.objects.get(object).quantity,
            self.objects.get(object).weight,
        );
        let hero_money = self.hero_extras.money_count(&self.objects);
        let mut weight_over = self.inventory_weight() - 2 * self.hero_extras.weight_capacity;
        let before = weight_over;
        if count != saved_quantity {
            self.objects.get_mut(object).quantity = count;
            self.objects.get_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        }
        let mut weight = weight_over + self.objects.get(object).weight as i32;
        if let Some(c) = carried {
            weight -= self.objects.weight_change(&self.catalog, c, object);
        }
        if is_gold {
            weight -=
                gold_weight(hero_money) + gold_weight(count) - gold_weight(hero_money + count);
        }
        if count != saved_quantity {
            self.objects.get_mut(object).quantity = saved_quantity;
            self.objects.get_mut(object).weight = saved_weight;
        }
        if weight < 0 {
            return (count, before, weight);
        }
        let mut gold_count;
        if is_gold {
            weight_over -= gold_weight(hero_money);
            if let Some(c) = carried {
                let mut old_gold_weight = 0;
                gold_count = 50 - (hero_money % 100) - 1;
                if gold_count < 0 {
                    gold_count += 100;
                }
                while gold_count <= count {
                    let o = self.objects.get_mut(object);
                    o.quantity = gold_count;
                    o.weight = gold_weight(gold_count) as u32;
                    let gold_weight_now = gold_weight(hero_money + gold_count)
                        - self.objects.weight_change(&self.catalog, c, object);
                    if weight_over + gold_weight_now >= 0 {
                        break;
                    }
                    old_gold_weight = gold_weight_now;
                    gold_count += 100;
                }
                weight_over -= old_gold_weight;
                gold_count -= 100;
                self.objects.get_mut(object).quantity = saved_quantity;
                self.objects.get_mut(object).weight = saved_weight;
            } else {
                // C GOLD_CAPACITY()
                gold_count = i64::from(weight_over) * -100 - (hero_money + 50) - 1;
            }
            gold_count = gold_count.max(0).min(count);
            weight = weight_over + gold_weight(hero_money + gold_count);
        } else if count > 1 || count < saved_quantity {
            gold_count = 1;
            while gold_count <= count {
                self.objects.get_mut(object).quantity = gold_count;
                let mut gold_weight_now = self.objects.weight(&self.catalog, object);
                self.objects.get_mut(object).weight = gold_weight_now as u32;
                if let Some(c) = carried {
                    gold_weight_now -= self.objects.weight_change(&self.catalog, c, object);
                }
                if weight_over + gold_weight_now >= 0 {
                    break;
                }
                weight = weight_over + gold_weight_now;
                gold_count += 1;
            }
            gold_count -= 1;
            self.objects.get_mut(object).quantity = saved_quantity;
            self.objects.get_mut(object).weight = saved_weight;
        } else {
            gold_count = 0;
        }
        let verb = if container.is_some() {
            "carry"
        } else if telekinesis {
            "acquire"
        } else {
            "lift"
        };
        let in_container = match container {
            Some(c) if gold_count < count => {
                let name = self.object_name(c);
                Some(format!("in {}", self.catalog.the(&mut self.program, &name)))
            }
            _ => None,
        };
        let name = if gold_count < count {
            self.full_object_name(object)
        } else {
            String::new()
        };
        if gold_count > 0 {
            if gold_count < count {
                let some = if gold_count == 1 { "one" } else { "some" };
                self.you(&format!(
                    "can only {verb} {some} of the {name} {}.",
                    in_container.as_deref().unwrap_or("lying here")
                ));
            }
            return (gold_count, before, weight);
        }
        let are = self.objects.object_tense(&self.catalog, object, "are");
        let here = in_container.as_deref().unwrap_or("here");
        if self.hero_extras.inventory.is_some() || hero_money != 0 {
            self.there(&format!(
                "{are} {name} {here}, but you cannot {verb} any more."
            ));
        } else {
            let it = if self.objects.get(object).quantity == 1 {
                "it "
            } else {
                "even one "
            };
            self.there(&format!(
                "{are} {name} {here}, but {it}is too heavy for you to {verb}."
            ));
        }
        (0, before, weight)
    }

    /// The carried stack `object` would merge into.
    /// C: invent.c:merge_choice()
    pub(crate) fn merge_choice(&self, object: ObjectId) -> Option<ObjectId> {
        if self.objects.get(object).kind == SCR_SCARE_MONSTER {
            return None;
        }
        self.objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| self.mergeable(o, object))
    }
}

impl ObjectStore {
    /// What the hero knows of `object`'s curse state, as a menu letter.
    pub(crate) fn curse_status_of(&self, flags: &Flags, object: ObjectId) -> u8 {
        let o = self.get(object);
        if o.class == COIN_CLASS {
            // C `flags.goldX`
            if flags.gold_x { b'X' } else { b'U' }
        } else if !o.buc_known {
            b'X'
        } else if o.blessed {
            b'B'
        } else if o.cursed {
            b'C'
        } else {
            b'U'
        }
    }

    /// Nothing carried counts as just picked up any more.
    /// C: pickup.c:reset_justpicked()
    pub(crate) fn reset_just_picked(&mut self, hero_extras: &HeroExtras) {
        for o in self.object_chain(hero_extras.inventory) {
            self.get_mut(o).previously_picked_up = false;
        }
    }

    /// How much lighter `container` is without `object`.
    /// C: pickup.c:delta_cwt()
    fn weight_change(&mut self, catalog: &Catalog, container: ObjectId, object: ObjectId) -> i32 {
        let c = self.get(container);
        if c.kind != BAG_OF_HOLDING {
            return self.get(object).weight as i32;
        }
        let (weight, head) = (c.weight as i32, c.contents);
        let next = self.get(object).next;
        let previous = self
            .object_chain(head)
            .into_iter()
            .find(|&o| self.get(o).next == Some(object));
        // Take it out for a moment.
        match previous {
            Some(p) => self.get_mut(p).next = next,
            None => self.get_mut(container).contents = next,
        }
        let new_weight = self.weight(catalog, container);
        match previous {
            Some(p) => self.get_mut(p).next = Some(object),
            None => self.get_mut(container).contents = Some(object),
        }
        weight - new_weight
    }

    /// The objects of the list from `head`, by pile or by `next`.
    pub(super) fn object_list(&self, head: Option<ObjectId>, by_next_here: bool) -> Vec<ObjectId> {
        if by_next_here {
            self.next_here_chain(head)
        } else {
            self.object_chain(head)
        }
    }

    /// How many unpaid things container `object` holds.
    fn count_unpaid_in(&self, object: ObjectId) -> i32 {
        self.count_unpaid(self.get(object).contents) as i32
    }
}

/// How many inventory letters there are.
/// C: invlet_basic
const INVLET_BASIC: usize = 52;

impl Flags {
    /// The classes a menu goes through, in order: one pass for everything
    /// (`None`) unless it groups by class.
    pub(crate) fn class_passes(&self, sorted: bool, venom: bool) -> Vec<Option<i8>> {
        if !sorted {
            return vec![None];
        }
        self.inventory_order
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .chain(venom.then_some(VENOM_CLASS))
            .map(Some)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{OBJ_CONTAINED, Object};
    use nethack_data::tables::OBJECTS;
    use nethack_data::tables::ObjectTypeId;

    /// The burden prefixes of C's pickup_prinv() (and lift_object()) in
    /// pickup.c: none when unencumbered, then one per level of burden,
    /// overloaded sharing the strongest.
    #[test]
    fn heavier_loads_give_stronger_complaints() {
        for (load, prefix) in [
            (0, None),
            (1, Some("You have a little trouble")),
            (2, Some("You have trouble")),
            (3, Some("You have much trouble")),
            (4, Some("You have extreme difficulty")),
            (5, Some("You have extreme difficulty")),
        ] {
            assert_eq!(load_prefix(load), prefix, "load {load}");
        }
    }

    /// C's add_valid_menu_class() and menu_class_present() in pickup.c:
    /// 0 empties the list, a class is kept once, and the categories are
    /// the curse states, unpaid and just picked up.
    #[test]
    fn menu_classes_are_kept_once_and_cleared_by_zero() {
        let mut classes = MenuClasses::default();
        classes.add(i32::from(b')'));
        classes.add(i32::from(b'['));
        classes.add(i32::from(b')'));
        assert_eq!(classes, MenuClasses(vec![i32::from(b')'), i32::from(b'[')]));
        assert!(classes.has(b'['));
        assert!(!classes.has(b'%'));
        assert!(!classes.has_category());
        for category in *b"uBUCXP" {
            let mut with = classes.clone();
            with.add(i32::from(category));
            assert!(with.has_category(), "{}", char::from(category));
        }
        classes.add(0);
        assert_eq!(classes, MenuClasses::default());
        assert!(!classes.has(b')'));
    }

    /// C's delta_cwt() in pickup.c: what taking `object` out of a bag of
    /// holding saves is the bag's recorded weight less its weight without
    /// it; for any other container, the object's own weight.
    #[test]
    fn taking_from_a_bag_of_holding_saves_its_share() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let put = |objects: &mut ObjectStore, kind: ObjectTypeId, change: &dyn Fn(&mut Object)| {
            let mut object = Object {
                id: objects.len() as u32 + 1,
                kind,
                class: OBJECTS[kind.index()].class,
                quantity: 1,
                ..Object::default()
            };
            change(&mut object);
            objects.insert(object)
        };
        // A long sword weighs 40, an arrow 1, a bag of holding 15.
        for (blessed, cursed, recorded, sword_saves, arrows_save) in [
            (false, false, 37, 20, 2),
            (true, false, 26, 10, 1),
            (false, true, 101, 80, 6),
            // A recorded weight out of date counts as it is.
            (false, false, 50, 33, 15),
        ] {
            let bag = put(&mut objects, BAG_OF_HOLDING, &|o| {
                o.blessed = blessed;
                o.cursed = cursed;
                o.weight = recorded;
            });
            let sword = put(&mut objects, LONG_SWORD, &|o| o.weight = 40);
            let arrows = put(&mut objects, ARROW, &|o| {
                o.quantity = 3;
                o.weight = 3;
            });
            for (object, next) in [(sword, Some(arrows)), (arrows, None)] {
                let o = objects.get_mut(object);
                o.location = OBJ_CONTAINED;
                o.container = Some(bag);
                o.next = next;
            }
            objects.get_mut(bag).contents = Some(sword);
            assert_eq!(
                objects.weight_change(&catalog, bag, sword),
                sword_saves,
                "{recorded}"
            );
            assert_eq!(
                objects.weight_change(&catalog, bag, arrows),
                arrows_save,
                "{recorded}"
            );
            // The contents are put back as they were.
            assert_eq!(
                objects.object_chain(objects.get(bag).contents),
                [sword, arrows]
            );
        }
        let sack = put(&mut objects, SACK, &|o| o.weight = 99);
        let sword = put(&mut objects, LONG_SWORD, &|o| o.weight = 41);
        objects.get_mut(sack).contents = Some(sword);
        assert_eq!(objects.weight_change(&catalog, sack, sword), 41);
    }
}

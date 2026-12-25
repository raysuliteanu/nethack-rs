// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from detect.c, drawing.c and read.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Michael Allison 2022.
// Copyright (c) NetHack Development Team 1992.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Detecting monsters, objects, gold, food, traps and furniture on the whole
//! level, mapping it, gazing into crystal balls, and showing only part of
//! what is known of the map. Searching is in `detect.rs`.
//!
//! C: detect.c

use crate::dungeon::DungeonTopology;
use crate::dungeon::level::D_TRAPPED;
use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain, cell_index};
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::Options;
use crate::game::{Game, MonsterId, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::interface::pick_position::{glyph_is_object, glyph_is_warning};
use crate::monster::MonsterStore;
use crate::monster::body_parts::{FOOT, HEAD, NOSE, TOE};
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::monster::names::{Article, SUPPRESS_SADDLE};
use crate::monster::traits::Creature;
use crate::object::names::grammar::plural;
use crate::object::{Object, ObjectStore};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// C: TER_TRP and friends: what of the map to show or to describe.
pub(crate) const TER_MAP: u32 = 0x01;
pub(crate) const TER_TRP: u32 = 0x02;
pub(crate) const TER_OBJ: u32 = 0x04;
pub(crate) const TER_MON: u32 = 0x08;
pub(crate) const TER_FULL: u32 = 0x10;
pub(crate) const TER_DETECT: u32 = 0x20;

/// Any class of object, to [`Game::clear_stale_map`].
/// C: ALL_CLASSES
const ALL_CLASSES: i8 = MAXOCLASSES + 1;

/// Where [`Game::find_object_traps`] found trapped boxes: none, under the
/// hero, or elsewhere.
/// C: OTRAP_HERE, OTRAP_THERE
#[derive(Clone, Copy, Debug, Default)]
struct TrappedBoxes {
    here: bool,
    there: bool,
}

/// What a detection finds: a class of objects, or everything made of gold.
/// C: o_in(), o_material()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Sought {
    Class(i8),
    Gold,
}

/// Whether the map shows stairs, an altar or the like with `glyph`.
/// C macro: sym.h:is_cmap_furniture()
fn shows_furniture(glyph: i32) -> bool {
    crate::display::glyph_is_map_symbol(glyph)
        && (S_upstair..=S_fountain).contains(&crate::display::glyph_map_symbol(glyph))
}

/// Whether `symbol` is drawn for some kind of furniture.
/// C: drawing.c:def_char_is_furniture()
fn symbol_is_furniture(symbol: u8) -> bool {
    nethack_data::tables::DEFSYMS
        .iter()
        .skip_while(|s| !s.explanation.unwrap_or_default().starts_with("stair"))
        .take(1 + (S_fountain - S_upstair) as usize)
        .any(|s| s.symbol == symbol)
}

impl Game {
    /// Lets the player look around the map, which shows `shown` (`TER_*`),
    /// until done.
    /// C: detect.c:browse_map()
    fn browse_map(&mut self, shown: u32, goal: &str) {
        let mut cursor = self.hero.position; // Starting spot.
        let describes = self.options.instance_flags.autodescribe;
        self.options.instance_flags.autodescribe = true;
        self.options.instance_flags.terrain_mode = shown;
        self.get_position(&mut cursor, false, Some(goal));
        self.options.instance_flags.terrain_mode = 0;
        self.options.instance_flags.autodescribe = describes;
    }

    /// Shows the map as the hero knows it again.
    /// C: detect.c:map_redisplay()
    fn redisplay_map(&mut self) {
        self.hero.reconstrain_map(&mut self.options);
        self.redraw_screen(); // Remove unseen traps from the map.
        if self.hero.underwater {
            self.under_water(2);
        }
        if self.hero.buried {
            self.under_ground(2);
        }
    }

    /// The first of what is `sought` that `monster` carries.
    fn monster_carries_sought(&self, monster: MonsterId, sought: Sought) -> Option<ObjectId> {
        self.objects
            .object_chain(self.monsters.get(monster).inventory)
            .into_iter()
            .find_map(|object| self.objects.object_sought(&self.catalog, object, sought))
    }

    /// The hero gets to know the looks of `object` and what is in it.
    /// C: detect.c:observe_recursively()
    fn observe_with_contents(&mut self, object: ObjectId) {
        self.observe_object(object);
        for inside in self.objects.object_chain(self.objects.get(object).contents) {
            self.observe_with_contents(inside);
        }
    }

    /// Whether the map shows an object of `class` (or of gold, if
    /// `gold_too`) at (`x`, `y`) that is gone.
    /// C: detect.c:check_map_spot()
    fn map_spot_is_stale(&self, x: i16, y: i16, class: i8, gold_too: bool) -> bool {
        let glyph = self.glyph_at(x, y);
        if !glyph_is_object(glyph) {
            return false;
        }
        let monster = self.level.monster_at_position(x, y);
        let pile = self.level.objects_at[cell_index(x, y)];
        if class == ALL_CLASSES {
            return pile.is_none()
                && monster.is_none_or(|m| self.monsters.get(m).inventory.is_none());
        }
        let shown =
            &self.catalog.object_types.types[crate::command::look::glyph_object(glyph).index()];
        let sought = if gold_too && shown.material == GOLD {
            Sought::Gold
        } else if class != 0 && shown.class == class {
            Sought::Class(class)
        } else {
            return false;
        };
        !self
            .objects
            .next_here_chain(pile)
            .into_iter()
            .any(|object| {
                self.objects
                    .object_sought(&self.catalog, object, sought)
                    .is_some()
            })
            && monster.is_none_or(|m| self.monster_carries_sought(m, sought).is_none())
    }

    /// Detection reveals that remembered objects of `class` are gone; whether
    /// any were.
    /// C: detect.c:clear_stale_map()
    fn clear_stale_map(&mut self, class: i8, gold_too: bool) -> bool {
        let mut changed = false;
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                if self.map_spot_is_stale(x, y, class, gold_too) {
                    self.unmap_object(x, y);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Shows `found`, perhaps carried or in a container, at (`x`, `y`).
    fn map_found_object(&mut self, found: ObjectId, x: i16, y: i16) {
        let o = self.objects.get_mut(found);
        o.position.x = x;
        o.position.y = y;
        self.map_object(found, true);
    }

    /// Shows an object that is not there, of `kind`, at (`x`, `y`).
    fn map_imaginary_object(&mut self, kind: ObjectTypeId, corpse_species: i32, x: i16, y: i16) {
        let object = self.objects.insert(Object {
            kind,
            corpse_species,
            quantity: 1,
            position: Coord { x, y },
            ..Object::default()
        });
        self.map_object(object, true);
        self.objects.remove(object);
    }

    /// Detects gold with scroll (or spell) `source`, which is used up if that
    /// finds nothing: whether it was.
    /// C: detect.c:gold_detect()
    pub(super) fn detect_gold(&mut self, source: ObjectId) -> bool {
        let blessed = self.objects.get(source).blessed;
        let hero = self.hero.position;
        let stale = self.clear_stale_map(COIN_CLASS, blessed);
        self.context.loop_state.effect_known = stale;
        let has_gold = |g: &Self, monster: MonsterId| {
            g.monsters.get(monster).species == PM_GOLD_GOLEM
                || g.monster_carries_sought(monster, Sought::Class(COIN_CLASS))
                    .is_some()
                || (blessed && g.monster_carries_sought(monster, Sought::Gold).is_some())
        };
        // Look for gold carried by monsters (might be in a container).
        let mut steed_has_gold = false;
        let mut away = false;
        for monster in self.monsters.detectable_monsters(&self.level) {
            if has_gold(self, monster) {
                if Some(monster) == self.hero.steed {
                    steed_has_gold = true;
                } else {
                    away = true;
                    break;
                }
            }
        }
        let gold_in = |g: &Self, object: ObjectId| {
            (if blessed {
                g.objects.object_sought(&g.catalog, object, Sought::Gold)
            } else {
                None
            })
            .or_else(|| g.objects.object_of_class(object, COIN_CLASS))
        };
        // Look for gold objects.
        let floor = self.objects.object_chain(self.level.floor_objects);
        if !away {
            for &object in &floor {
                if gold_in(self, object).is_some() {
                    self.context.loop_state.effect_known = true;
                    let o = self.objects.get(object);
                    if o.position
                        != (Coord {
                            x: hero.x,
                            y: hero.y,
                        })
                    {
                        away = true;
                        break;
                    }
                }
            }
        }
        if !away {
            if !self.context.loop_state.effect_known {
                // No gold found on floor or monster's inventory. Adjust
                // message if you have gold in your inventory.
                let text = if self.hero.current_species == PM_GOLD_GOLEM {
                    let currency = self.hero.currency(&mut self.rng, 2);
                    format!("You feel like a million {currency}!")
                } else if self.hero_extras.money_count(&self.objects) != 0
                    || self.hero_extras.hidden_gold(&self.objects, true) != 0
                {
                    "You feel worried about your future financial situation.".to_owned()
                } else if let Some(steed) = self.hero.steed.filter(|_| steed_has_gold) {
                    let article = if self.monsters.get(steed).tameness != 0 {
                        Article::Your
                    } else {
                        Article::The
                    };
                    let name = self.monster_name_with(steed, article, None, SUPPRESS_SADDLE, false);
                    let whose = crate::object::names::grammar::possessive(&name);
                    format!("You feel interested in {whose} financial situation.")
                } else {
                    "You feel materially poor.".to_owned()
                };
                self.strange_feeling(Some(source), Some(&text));
                return true;
            }
            // Only under me - no separate display required.
            if stale {
                self.redraw_screen();
            }
            let feet = plural(self.hero.body_part(&self.catalog, FOOT));
            self.you(&format!("notice some gold between your {feet}."));
            return false;
        }
        self.context.loop_state.effect_known = true;
        self.clear_screen();
        self.hero.unconstrain_map(&mut self.options);
        // Discover gold locations.
        let mut under_hero = false;
        for &object in &floor {
            if let Some(gold) = gold_in(self, object) {
                let o = self.objects.get(object);
                let (x, y) = (o.position.x, o.position.y);
                self.map_found_object(gold, x, y);
                under_hero |= self.hero.is_at(x, y);
            }
        }
        for monster in self.monsters.detectable_monsters(&self.level) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let loose = self.objects.gold_in(m.inventory).is_some();
            if loose || self.monsters.get(monster).species == PM_GOLD_GOLEM {
                self.rng.roll(10); // Usually more than 1.
                self.map_imaginary_object(GOLD_PIECE, 0, x, y);
                under_hero |= self.hero.is_at(x, y);
                continue;
            }
            let found = self
                .objects
                .object_chain(self.monsters.get(monster).inventory)
                .into_iter()
                .find_map(|object| gold_in(self, object));
            if let Some(gold) = found {
                self.map_found_object(gold, x, y);
                under_hero |= self.hero.is_at(x, y);
            }
        }
        let mut shown = TER_DETECT | TER_OBJ;
        if !under_hero {
            self.update_location(hero.x, hero.y);
            shown |= TER_MON; // So autodescribe will recognize hero.
        }
        self.you_feel("very greedy, and sense gold!");
        self.exercise(A_WIS, true);
        self.browse_map(shown, "gold");
        self.redisplay_map();
        false
    }

    /// The smell of food makes the hero able to tell what is safe to eat.
    fn nose_starts_to_tingle(&mut self) {
        if !self.hero.senses_edibility {
            let nose = self.hero.body_part(&self.catalog, NOSE);
            self.your(&format!("{nose} starts to tingle."));
        }
        self.hero.senses_edibility = true;
    }

    /// Detects food, or potions if that goes wrong, with `source`, a scroll or
    /// spell, which is used up if that finds nothing: whether it was.
    /// C: detect.c:food_detect()
    pub(super) fn detect_food(&mut self, source: Option<ObjectId>) -> bool {
        let (blessed, cursed) = source.map_or((false, false), |source| {
            let o = self.objects.get(source);
            (o.blessed, o.cursed)
        });
        let confused = self.hero.confusion() || cursed;
        let (class, what) = if confused {
            (POTION_CLASS, "something")
        } else {
            (FOOD_CLASS, "food")
        };
        let stale = self.clear_stale_map(class, false);
        self.monsters.steed_shares_position(&self.hero);
        let hero = self.hero.position;
        let floor = self.objects.object_chain(self.level.floor_objects);
        let (mut away, mut here) = (false, false);
        for &object in &floor {
            if self.objects.object_of_class(object, class).is_some() {
                let o = self.objects.get(object);
                if o.position
                    == (Coord {
                        x: hero.x,
                        y: hero.y,
                    })
                {
                    here = true;
                } else {
                    away = true;
                }
            }
        }
        for monster in self.monsters.detectable_monsters(&self.level) {
            if self
                .monster_carries_sought(monster, Sought::Class(class))
                .is_some()
            {
                let m = self.monsters.get(monster);
                if m.position
                    == (Coord {
                        x: hero.x,
                        y: hero.y,
                    })
                {
                    here = true; // Steed or an engulfer with inventory.
                } else {
                    away = true;
                }
            }
        }
        if !away && !here {
            self.context.loop_state.effect_known = stale && !confused;
            if stale {
                self.redraw_screen();
                self.you(&format!("sense a lack of {what} nearby."));
                if blessed {
                    self.nose_starts_to_tingle();
                }
            } else if let Some(source) = source {
                let nose = self.hero.body_part(&self.catalog, NOSE);
                let starts = blessed && !self.hero.senses_edibility;
                let tingles = if starts { " then starts to tingle" } else { "" };
                let text = format!("Your {nose} twitches{tingles}.");
                // Prevent non-delivery of message.
                let beginner = self.flags.beginner;
                if starts {
                    self.flags.beginner = false;
                }
                self.strange_feeling(Some(source), Some(&text));
                if starts {
                    self.flags.beginner = beginner;
                    self.hero.senses_edibility = true;
                }
            }
            return !stale;
        }
        self.context.loop_state.effect_known = true;
        if !away {
            let how = if source.is_some() { "smell" } else { "sense" };
            self.you(&format!("{how} {what} nearby."));
            if blessed {
                self.nose_starts_to_tingle();
            }
            return false;
        }
        self.clear_screen();
        self.hero.unconstrain_map(&mut self.options);
        for &object in &floor {
            if let Some(food) = self.objects.object_of_class(object, class) {
                let o = self.objects.get(object);
                let (x, y) = (o.position.x, o.position.y);
                self.map_found_object(food, x, y);
            }
        }
        for monster in self.monsters.detectable_monsters(&self.level) {
            if let Some(food) = self.monster_carries_sought(monster, Sought::Class(class)) {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.map_found_object(food, x, y);
            }
        }
        let mut shown = TER_DETECT | TER_OBJ;
        if !here {
            self.update_location(hero.x, hero.y);
            shown |= TER_MON; // For autodescribe of self.
        }
        if source.is_some() {
            let nose = self.hero.body_part(&self.catalog, NOSE);
            if blessed {
                let how = if self.hero.senses_edibility {
                    "continues"
                } else {
                    "starts"
                };
                self.your(&format!("{nose} {how} to tingle and you smell {what}."));
                self.hero.senses_edibility = true;
            } else {
                self.your(&format!("{nose} tingles and you smell {what}."));
            }
        } else {
            self.you(&format!("sense {what}."));
        }
        self.exercise(A_WIS, true);
        self.browse_map(shown, "food");
        self.redisplay_map();
        false
    }

    /// Detects objects of `class`, or all with 0, with `detector`, a potion or
    /// spell, or a crystal ball if none: whether that found nothing (and used
    /// up `detector`).
    /// C: detect.c:object_detect()
    pub(super) fn detect_objects(&mut self, detector: Option<ObjectId>, class: i8) -> bool {
        let (cursed, observes) = detector.map_or((false, false), |detector| {
            let o = self.objects.get(detector);
            (
                o.cursed,
                o.blessed && matches!(o.class, POTION_CLASS | SPBOOK_CLASS),
            )
        });
        let what = if self.hero.hallucination() || (self.hero.confusion() && class == SCROLL_CLASS)
        {
            "something"
        } else if class != 0 {
            nethack_data::tables::DEF_OC_SYMS[class as usize]
                .name
                .unwrap_or_default()
        } else {
            "objects"
        };
        let sought = |g: &Self, object: ObjectId| {
            if class == 0 {
                Some(object)
            } else {
                g.objects.object_of_class(object, class)
            }
        };
        if observes {
            for object in self.objects.object_chain(self.hero_extras.inventory) {
                self.observe_with_contents(object);
            }
        }
        let hero = self.hero.position;
        let (mut away, mut here) = (false, false);
        for list in [self.level.floor_objects, self.level.buried_objects] {
            for object in self.objects.object_chain(list) {
                if sought(self, object).is_some() {
                    let o = self.objects.get(object);
                    if o.position
                        == (Coord {
                            x: hero.x,
                            y: hero.y,
                        })
                    {
                        here = true;
                    } else {
                        away = true;
                    }
                }
                if observes {
                    self.observe_with_contents(object);
                }
            }
        }
        self.monsters.steed_shares_position(&self.hero);
        // A monster that looks like such an object.
        let mimicked = |g: &Self, monster: MonsterId| {
            let m = g.monsters.get(monster);
            cursed
                && m.appearance_kind() == APPEARANCE_OBJECT
                && (class == 0
                    || class == g.catalog.object_types.types[m.appearance as usize].class)
        };
        let gold_too = class == 0 || class == COIN_CLASS;
        for monster in self.monsters.detectable_monsters(&self.level) {
            for object in self
                .objects
                .object_chain(self.monsters.get(monster).inventory)
            {
                away |= sought(self, object).is_some();
                if observes {
                    self.observe_with_contents(object);
                }
            }
            let carries_gold = gold_too
                && self
                    .objects
                    .gold_in(self.monsters.get(monster).inventory)
                    .is_some();
            if mimicked(self, monster) || carries_gold {
                away = true;
                break;
            }
        }
        let stale = self.clear_stale_map(if class == 0 { ALL_CLASSES } else { class }, false);
        if !stale && !away {
            if !here {
                if let Some(detector) = detector {
                    self.strange_feeling(Some(detector), Some("You feel a lack of something."));
                }
                return true;
            }
            self.you(&format!("sense {what} nearby."));
            return false;
        }
        self.clear_screen();
        self.hero.unconstrain_map(&mut self.options);
        // Map all buried objects first.
        for object in self.objects.object_chain(self.level.buried_objects) {
            if let Some(found) = sought(self, object) {
                let o = self.objects.get(object);
                let (x, y) = (o.position.x, o.position.y);
                self.map_found_object(found, x, y);
            }
        }
        // Then, map all top objects.
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let pile = self.level.objects_at[cell_index(x, y)];
                let found = self
                    .objects
                    .next_here_chain(pile)
                    .into_iter()
                    .find_map(|object| sought(self, object));
                if let Some(found) = found {
                    self.map_found_object(found, x, y);
                }
            }
        }
        // Objects in the monster's inventory override floor objects.
        for monster in self.monsters.detectable_monsters(&self.level) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let found = self
                .objects
                .object_chain(m.inventory)
                .into_iter()
                .find_map(|object| sought(self, object));
            if let Some(found) = found {
                self.map_found_object(found, x, y);
            }
            // Allow a mimic to override the detected objects it is carrying.
            if mimicked(self, monster) {
                let m = self.monsters.get(monster);
                let kind = ObjectTypeId(m.appearance as i16);
                let species = m
                    .extensions
                    .as_ref()
                    .map(|e| e.corpse_species)
                    .filter(|&species| species != i32::from(NON_PM.0))
                    .unwrap_or(i32::from(PM_TENGU.0));
                self.map_imaginary_object(kind, species, x, y);
            } else if gold_too
                && self
                    .objects
                    .gold_in(self.monsters.get(monster).inventory)
                    .is_some()
            {
                self.rng.roll(10); // Usually more than 1.
                self.map_imaginary_object(GOLD_PIECE, 0, x, y);
            }
        }
        let mut shown = TER_DETECT | TER_OBJ;
        if !glyph_is_object(self.glyph_at(hero.x, hero.y)) {
            self.update_location(hero.x, hero.y);
            shown |= TER_MON;
        }
        let presence = if away { "presence" } else { "absence" };
        self.you(&format!("detect the {presence} of {what}."));
        if away {
            self.browse_map(shown, "object");
        } else {
            self.show_map_until_key();
        }
        self.redisplay_map();
        false
    }

    /// Shows the map window and waits for the player.
    fn show_map_until_key(&mut self) {
        let map = self.interface.windows.map;
        self.window.display_window(map, true);
    }

    /// Shows `monster`, with the tail of a long worm if `with_tail`.
    /// C: detect.c:map_monst()
    fn map_monster(&mut self, monster: MonsterId, with_tail: bool) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let glyph = if t.symbol == S_GHOST {
            self.detected_monster_glyph(monster)
        } else if self.monsters.get(monster).tameness != 0 {
            self.pet_monster_glyph(monster)
        } else {
            self.true_monster_glyph(monster)
        };
        let m = self.monsters.get(monster);
        self.show_glyph(m.position.x, m.position.y, glyph);
        if with_tail && self.monsters.get(monster).species == PM_LONG_WORM {
            self.show_worm_tail(monster);
        }
    }

    /// Detects monsters of `class`, or all with 0, with `detector`, a potion or
    /// spell, if any: whether there was nothing to find (which uses it up).
    /// C: detect.c:monster_detect()
    pub(super) fn detect_monsters_on_level(
        &mut self,
        detector: Option<ObjectId>,
        class: i8,
    ) -> bool {
        // Note: This used to just check fmon for a non-zero value but in
        // versions since 3.3.0 fmon can test TRUE due to the presence of dmons,
        // so we have to find at least one with positive hit-points to know for
        // sure.
        let monsters = self.monsters.detectable_monsters(&self.level);
        if monsters.is_empty() {
            if let Some(detector) = detector {
                let text = if self.hero.hallucination() {
                    "You get the heebie jeebies."
                } else {
                    "You feel threatened."
                };
                self.strange_feeling(Some(detector), Some(text));
            }
            return true;
        }
        let (blessed, cursed) = detector.map_or((false, false), |detector| {
            let o = self.objects.get(detector);
            (o.blessed, o.cursed)
        });
        let swallowed = self.hero.swallowed; // Before unconstrain_map().
        let mut woken = false;
        self.clear_screen();
        let unconstrained = self.hero.unconstrain_map(&mut self.options);
        for monster in monsters {
            if class == 0
                || self.monsters.monster_type_of(&self.catalog, monster).symbol == class
                || (self.monsters.get(monster).species == PM_LONG_WORM && class == S_WORM_TAIL)
            {
                self.map_monster(monster, true);
            }
            if cursed && self.monsters.get(monster).is_helpless() {
                let m = self.monsters.get_mut(monster);
                m.sleeping = false;
                m.frozen_timeout = 0;
                m.can_move = true;
                woken = true;
            }
        }
        if !swallowed {
            self.display_self();
        }
        self.you("sense the presence of monsters.");
        if woken {
            self.print_message("Monsters sense the presence of you.");
        }
        if blessed && !unconstrained {
            // Persistent detection--just show updated map.
            self.show_map_until_key();
        } else {
            // One-shot detection--allow player to move cursor around and get
            // autodescribe feedback.
            self.hero.properties[DETECT_MONSTERS].extrinsic |= WornSlots::SPECIAL;
            self.browse_map(TER_DETECT | TER_MON, "monster of interest");
            self.hero.properties[DETECT_MONSTERS].extrinsic &= !WornSlots::SPECIAL;
        }
        self.redisplay_map();
        false
    }

    /// Shows `trap`, or a trapped door or box (`trap` is none) at `at`, which a
    /// cursed scroll of gold detection shows as gold.
    /// C: detect.c:sense_trap()
    pub(super) fn sense_trap(&mut self, trap: Option<usize>, kind: i32, at: Coord, as_gold: bool) {
        let hallucinating = self.hero.hallucination();
        if hallucinating || as_gold {
            let kind = if hallucinating {
                ObjectTypeId(
                    (self
                        .rng
                        .below(NUM_OBJECTS as i32 - i32::from(FIRST_OBJECT.0))
                        + i32::from(FIRST_OBJECT.0)) as i16,
                )
            } else {
                GOLD_PIECE
            };
            if kind == GOLD_PIECE {
                self.rng.roll(10);
            } else if self.catalog.object_types.types[kind.index()].merge {
                self.rng.roll(2);
            }
            let species = self.rng.below(i32::from(NUMMONS)); // For a corpse.
            self.map_imaginary_object(kind, species, at.x, at.y);
        } else if let Some(trap) = trap {
            self.map_trap(trap, true);
            self.level.traps[trap].seen = true;
        } else {
            let glyph = self
                .topology
                .map_symbol_glyph(&self.hero, S_arrow_trap + kind as u32 - 1);
            self.level.remember_glyph(at.x, at.y, glyph);
            self.show_glyph(at.x, at.y, glyph);
        }
    }

    /// Looks for trapped boxes among the objects from `first` on and what they
    /// hold: where they are. Shows them if `shows`, as gold if `as_gold`.
    /// C: detect.c:detect_obj_traps()
    fn find_object_traps(
        &mut self,
        first: Option<ObjectId>,
        shows: bool,
        as_gold: bool,
    ) -> TrappedBoxes {
        let mut found = TrappedBoxes::default();
        for object in self.objects.object_chain(first) {
            let o = self.objects.get(object);
            let trapped = matches!(o.kind, LARGE_BOX | CHEST) && o.trapped;
            let contents = o.contents;
            if !trapped && contents.is_none() {
                continue;
            }
            let Some((x, y)) = self.contained_location(object) else {
                continue;
            };
            if trapped {
                self.objects.get_mut(object).trap_known = true;
                self.observe_object(object);
                if self.hero.is_at(x, y) {
                    found.here = true;
                } else {
                    found.there = true;
                }
                if shows {
                    self.sense_trap(None, TRAPPED_CHEST, Coord { x, y }, as_gold);
                }
            }
            if contents.is_some() {
                let inside = self.find_object_traps(contents, shows, as_gold);
                found.here |= inside.here;
                found.there |= inside.there;
            }
        }
        found
    }

    /// Shows all the traps on the level, as gold if `as_gold`.
    /// C: detect.c:display_trap_map()
    fn display_trap_map(&mut self, as_gold: bool) {
        self.clear_screen();
        self.hero.unconstrain_map(&mut self.options);
        // Show chest traps first, first buried chests then floor chests, so
        // that subsequent floor trap display will override if both types are
        // present at the same location.
        for list in [self.level.buried_objects, self.level.floor_objects] {
            self.find_object_traps(list, true, as_gold);
        }
        for monster in self.monsters.detectable_monsters(&self.level) {
            let inventory = self.monsters.get(monster).inventory;
            self.find_object_traps(inventory, true, as_gold);
        }
        self.find_object_traps(self.hero_extras.inventory, true, as_gold);
        for trap in 0..self.level.traps.len() {
            let t = &self.level.traps[trap];
            let (kind, at) = (i32::from(t.kind), t.position);
            self.sense_trap(Some(trap), kind, at, as_gold);
        }
        for at in self.level.trapped_doors() {
            self.sense_trap(None, TRAPPED_DOOR, at, as_gold);
        }
        // Redisplay hero unless sense_trap() revealed something at <ux,uy>.
        let hero = self.hero.position;
        let mut shown = TER_DETECT | if as_gold { TER_OBJ } else { TER_TRP };
        let glyph = self.glyph_at(hero.x, hero.y);
        if !crate::display::glyph_is_trap(glyph) && !glyph_is_object(glyph) {
            self.update_location(hero.x, hero.y);
            shown |= TER_MON; // For autodescribe at the hero's spot.
        }
        self.you_feel(if as_gold {
            "very greedy."
        } else {
            "entrapped."
        });
        self.browse_map(shown, if as_gold { "gold" } else { "trap of interest" });
        self.redisplay_map();
    }

    /// Detects traps with `source`, a scroll of gold detection gone wrong, or
    /// none if with a crystal ball: whether there was nothing to find (which
    /// uses it up).
    /// C: detect.c:trap_detect()
    pub(super) fn detect_traps(&mut self, source: Option<ObjectId>) -> bool {
        self.monsters.steed_shares_position(&self.hero);
        let as_gold = source.is_some_and(|source| self.objects.get(source).cursed);
        let hero = self.hero.position;
        let mut here = false;
        // Floor/ceiling traps.
        for trap in 0..self.level.traps.len() {
            if self.level.traps[trap].position != hero {
                self.display_trap_map(as_gold);
                return false;
            }
            here = true;
        }
        // Chest traps (might be buried or carried).
        let mut lists = vec![self.level.floor_objects, self.level.buried_objects];
        lists.extend(
            self.monsters
                .detectable_monsters(&self.level)
                .into_iter()
                .map(|monster| self.monsters.get(monster).inventory),
        );
        for list in lists {
            let found = self.find_object_traps(list, false, false);
            if found.there {
                self.display_trap_map(as_gold);
                return false;
            }
            here |= found.here;
        }
        let carried = self.find_object_traps(self.hero_extras.inventory, false, false);
        here |= carried.here || carried.there;
        // Door traps.
        for at in self.level.trapped_doors() {
            if at != hero {
                self.display_trap_map(as_gold);
                return false;
            }
            here = true;
        }
        let toes = plural(self.hero.body_part(&self.catalog, TOE));
        if !here {
            let text = format!("Your {toes} stop itching.");
            self.strange_feeling(source, Some(&text));
            return true;
        }
        // Traps exist, but only under me - no separate display required.
        self.your(&format!("{toes} itch."));
        false
    }

    /// Shows stairs, altars, fountains and the like.
    /// C: detect.c:furniture_detect()
    fn detect_furniture(&mut self) {
        self.hero.unconstrain_map(&mut self.options);
        let (mut found, mut revealed) = (false, false);
        for y in 0..ROWNO as i16 {
            for x in 1..COLNO as i16 {
                let glyph = self.glyph_at(x, y);
                if self.level.terrain_at(x, y).is_furniture() {
                    found = true;
                    self.magic_map_background(x, y, true);
                } else if shows_furniture(glyph) {
                    found = true;
                    let monster = self.level.monster_at_position(x, y);
                    if let Some(monster) = monster
                        && self.monsters.get(monster).appearance_kind() == APPEARANCE_FURNITURE
                    {
                        self.reveal_mimic(monster);
                    }
                    if monster.is_none_or(|m| !self.can_spot_monster(m)) {
                        self.map_invisible(x, y);
                    }
                }
                revealed |= self.glyph_at(x, y) != glyph;
            }
        }
        if !found {
            self.there("seems to be nothing of interest on this level.");
        } else if !revealed {
            self.your("map already shows all relevant locations.");
        }
        if revealed {
            self.browse_map(
                TER_DETECT | TER_MAP | TER_TRP | TER_OBJ | TER_MON,
                "location",
            );
        } else {
            self.show_map_until_key();
        }
        self.redisplay_map();
    }

    /// The hero gazes into crystal ball `ball`.
    /// C: detect.c:use_crystal_ball()
    pub(crate) fn use_crystal_ball(&mut self, ball: ObjectId) {
        if self.hero.blind() {
            let name = self.object_name(ball);
            let name = self.catalog.the(&mut self.program, &name);
            self.print_message(&format!("Too bad you can't see {name}."));
            return;
        }
        let o = self.objects.get(ball);
        let (charged, cancelled) = (o.special > 0, o.special < 0);
        let (blessed, cursed, artifact) = (o.blessed, o.cursed, o.artifact != 0);
        let difficulty = if self.objects.is_quest_artifact(&self.hero_extras, ball) {
            8
        } else if blessed {
            16
        } else {
            20
        };
        let intelligence = i32::from(self.current_attribute(A_INT));
        if charged && (cursed || self.rng.roll(difficulty) > intelligence) {
            self.crystal_ball_overwhelms(ball, artifact || blessed);
            return;
        }
        if self.hero.hallucination() {
            let turns = self.rng.roll(if charged { 4 } else { 2 });
            self.set_multi_turn(-turns);
            self.context.loop_state.multi_reason =
                Some("gazing into a Magic 8-Ball (tm)".to_owned());
            self.context.loop_state.can_move_message = Some(String::new());
            if charged {
                self.hallucinate_in_crystal_ball();
                self.consume_object_charge(ball);
            } else {
                let color = self.hero.hallucination_color(&mut self.rng, None);
                self.print_message(&format!("All you see is funky {color} haze."));
                if cancelled {
                    self.crystal_ball_implodes(ball);
                }
            }
            return;
        }
        // Read a single character.
        if self.flags.verbose {
            self.you("may look for an object, monster, or special map symbol.");
        }
        let symbol = self.ask_yes_no("What do you look for?", "", 0, true);
        // Don't filter out ' ' here; it has a use.
        if symbol != b' ' && matches!(symbol, 0 | b'\n' | b'\r' | 0x1b | b'q') {
            if self.flags.verbose {
                self.print_message("Never mind.");
            }
            return;
        }
        let name = self.object_name(ball);
        let name = self.catalog.the(&mut self.program, &name);
        self.you(&format!("peer into {name}..."));
        let turns = self.rng.roll(if charged { 10 } else { 2 });
        self.set_multi_turn(-turns);
        self.context.loop_state.multi_reason = Some("gazing into a crystal ball".to_owned());
        self.context.loop_state.can_move_message = Some(String::new());
        if !charged {
            self.print_message_the("vision is unclear.");
            if cancelled {
                // Destroy ball if used after being cancelled.
                self.crystal_ball_implodes(ball);
            }
            return;
        }
        self.make_known(CRYSTAL_BALL);
        self.consume_object_charge(ball);
        self.look_in_crystal_ball_for(symbol);
    }

    /// C: detect.c:use_crystal_ball()
    fn crystal_ball_implodes(&mut self, ball: ObjectId) {
        // No damage to hero but the turns lost stay.
        let what = self.the_object_with_verb(ball, Some("implode"));
        self.print_message(&format!("{what}!"));
        self.use_up(ball);
    }

    /// C: detect.c:use_crystal_ball()
    fn crystal_ball_overwhelms(&mut self, ball: ObjectId, sturdy: bool) {
        let intelligence = i32::from(self.current_attribute(A_INT));
        let haze_turns = self.rng.roll(100 - 3 * intelligence);
        let fate = self.rng.roll(if sturdy { 4 } else { 5 });
        let verb = ["are", "confuse", "damage", "zap", "explode"][fate as usize - 1];
        let resists = fate == 3 && self.resists_blinding(Creature::Hero);
        let verb = if resists { "assault" } else { verb };
        let what = self.the_object_with_verb(ball, Some(verb));
        match fate {
            1 => self.print_message(&format!("{what} too much to comprehend!")),
            2 => {
                self.print_message(&format!("{what} you!"));
                let turns = self.hero.timeout_plus(CONFUSION, haze_turns);
                self.make_confused(turns, false);
            }
            3 if resists => {
                self.print_message(&format!("{what} your vision."));
                self.you("are unaffected!");
            }
            3 => {
                self.print_message(&format!("{what} your vision!"));
                let turns =
                    (self.hero.properties[BLINDED].intrinsic & TIMEOUT) + i64::from(haze_turns);
                self.make_blinded(turns, false);
                if !self.hero.blind() {
                    self.your("vision quickly clears.");
                }
            }
            4 => {
                self.print_message(&format!("{what} your mind!"));
                let turns = self.hero.timeout_plus(HALLUC, haze_turns);
                self.make_hallucinated(turns, false, WornSlots::empty());
            }
            _ => {
                self.print_message(&format!("{what}!"));
                self.use_up(ball);
                // Physical damage caused by the shards and force.
                let damage = self.rng.roll(30);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "exploding crystal ball");
                return;
            }
        }
        self.consume_object_charge(ball);
    }

    /// C: detect.c:use_crystal_ball()
    fn hallucinate_in_crystal_ball(&mut self) {
        match self.rng.roll(6) {
            1 => self.you("grok some groovy globs of incandescent lava."),
            2 => {
                let who = if self.hero_form_gender() == 1 {
                    "babe"
                } else {
                    "dude"
                };
                self.print_message(&format!("Whoa!  Psychedelic colors, {who}!"));
            }
            3 => {
                let color = self.hero.hallucination_color(&mut self.rng, None);
                self.print_message_the(&format!("crystal pulses with sinister {color} light!"));
            }
            4 => self.you_see("goldfish swimming above fluorescent rocks."),
            5 => self.you_see("tiny snowflakes spinning around a miniature farmhouse."),
            _ => self.print_message("Oh wow... like a kaleidoscope!"),
        }
    }

    /// The crystal ball shows what `symbol` stands for.
    /// C: detect.c:use_crystal_ball()
    fn look_in_crystal_ball_for(&mut self, symbol: u8) {
        // Special case: accept ']' as synonym for mimic; we have to do this
        // before the class checks.
        let symbol = if symbol == b']' { b'm' } else { symbol };
        let object_class = nethack_data::tables::DEF_OC_SYMS
            .iter()
            .skip(1)
            .position(|s| s.symbol as u8 == symbol)
            .map(|i| i as i8 + 1);
        let monster_class = nethack_data::tables::DEF_MONSYMS
            .iter()
            .skip(1)
            .position(|s| s.symbol as u8 == symbol)
            .map(|i| i as i8 + 1);
        let failed = if symbol_is_furniture(symbol) {
            self.detect_furniture();
            false
        } else if let Some(class) = object_class {
            self.detect_objects(None, class)
        } else if let Some(class) = monster_class {
            self.detect_monsters_on_level(None, class)
        } else if symbol == b'^' {
            self.detect_traps(None)
        } else {
            const PLACES: [(&str, &str); 4] = [
                ("Delphi", "oracle"),
                ("Medusa's lair", "medusa"),
                ("a castle", "castle"),
                ("the Wizard of Yendor's tower", "wizard1"),
            ];
            let (what, name) = PLACES[self.rng.below(PLACES.len() as i32) as usize];
            let level = self
                .topology
                .named_levels
                .get(name)
                .copied()
                .unwrap_or_default();
            let distance = self
                .hero
                .level_distance(&self.topology, &mut self.rng, level);
            self.you_see(&format!("{what}, {distance}."));
            false
        };
        if failed {
            if self.rng.below(100) == 0 {
                // Make them nervous.
                self.you_see("the Wizard of Yendor gazing out at you.");
            } else {
                self.print_message_the("vision is unclear.");
            }
        }
    }

    /// The whole level becomes known, as far as a confused hero can grasp it.
    /// C: detect.c:do_mapping()
    pub(crate) fn map_level(&mut self) {
        let unconstrained = self.hero.unconstrain_map(&mut self.options);
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let confused = self.hero.confusion();
                self.show_map_spot(x, y, confused);
            }
        }
        if !self.level.hero_memory || unconstrained {
            self.flush_screen(true); // Flush temp screen.
            self.browse_map(
                TER_DETECT | TER_MAP | TER_TRP | TER_OBJ,
                "anything of interest",
            );
            self.redisplay_map();
        } else {
            self.hero.reconstrain_map(&mut self.options);
        }
        self.exercise(A_WIS, true);
    }

    /// The hero senses their surroundings, through `spell` (a fake spellbook)
    /// or by clairvoyance.
    /// C: detect.c:do_vicinity_map()
    pub(crate) fn map_vicinity(&mut self, spell: Option<ObjectId>) {
        use crate::display::vision::IN_SIGHT;
        let hero = self.hero.position;
        let extended =
            spell.is_some_and(|spell| self.objects.get(spell).blessed || self.hero.clairvoyant());
        let rows = (hero.y - 5).max(0)..=if hero.y + 6 >= ROWNO as i16 {
            ROWNO as i16 - 1
        } else {
            hero.y + 6
        };
        let columns = (hero.x - 9).max(1)..=if hero.x + 10 >= COLNO as i16 {
            COLNO as i16 - 1
        } else {
            hero.x + 10
        };
        let mut shown = TER_DETECT | TER_MAP | TER_TRP | TER_OBJ;
        // If hero is engulfed, show engulfer at the hero's spot.
        let vision = self.display.vision.could_see_bits_at(hero.x, hero.y);
        if self.hero.swallowed {
            self.display
                .vision
                .set_could_see_bits_at(hero.x, hero.y, vision | IN_SIGHT);
        }
        let detects = self.hero.properties[DETECT_MONSTERS].extrinsic;
        self.hero.properties[DETECT_MONSTERS].extrinsic |= WornSlots::SPECIAL;
        let unconstrained = self.hero.unconstrain_map(&mut self.options);
        let (mut monsters_found, mut objects_found) = (false, false);
        for x in columns.clone() {
            for y in rows.clone() {
                let old_glyph = self.glyph_at(x, y);
                // This will remove 'remembered, unseen mon' (and objects).
                let confused = self.hero.confusion();
                self.show_map_spot(x, y, confused);
                // If there are any objects here, see the top one.
                if let Some(object) = self.level.objects_at[cell_index(x, y)] {
                    // Not vobj_at(); this is not vision-based access; unlike
                    // object detection, we don't notice buried items.
                    if extended {
                        self.observe_object(object);
                    }
                    self.map_object(object, true);
                    // If object is underwater, we'll need to redisplay the
                    // water.
                    if self.glyph_at(x, y) != old_glyph && self.covers_objects(x, y) {
                        objects_found = true;
                    }
                }
                // If there is a monster here, see or detect it, possibly as
                // "remembered, unseen monster"; skip worm tails.
                let monster = self.level.monster_at_position(x, y).filter(|&monster| {
                    let m = self.monsters.get(monster);
                    m.position == (Coord { x, y })
                });
                if let Some(monster) = monster {
                    if (unconstrained || !self.level.hero_memory)
                        && !extended
                        && (x, y) != (hero.x, hero.y)
                        && !crate::display::glyph_is_monster(old_glyph)
                    {
                        self.map_invisible(x, y);
                    } else {
                        self.map_monster(monster, false);
                    }
                    let glyph = self.glyph_at(x, y);
                    monsters_found |= extended
                        && glyph != old_glyph
                        && !crate::display::glyph_is_invisible(glyph);
                }
            }
        }
        if spell.is_none() && self.flags.quick_farsight {
            monsters_found = false;
            objects_found = false;
        }
        let browses = !self.level.hero_memory || unconstrained || monsters_found || objects_found;
        if browses {
            self.flush_screen(true); // Flush temp screen.
            // The getpos() prompt from browse_map() is only shown when
            // flags.verbose is set, but make this unconditional so that not
            // only the first time will show it.
            self.you("sense your surroundings.");
            if extended || crate::display::glyph_is_monster(self.glyph_at(hero.x, hero.y)) {
                shown |= TER_MON;
            }
            self.browse_map(shown, "anything of interest");
        }
        self.hero.reconstrain_map(&mut self.options);
        self.hero.properties[DETECT_MONSTERS].extrinsic = detects;
        self.display
            .vision
            .set_could_see_bits_at(hero.x, hero.y, vision);
        // Replace monsters with remembered, unseen monsters, then run
        // see_monsters() to update visible ones and warned-of ones.
        for x in columns {
            for y in rows.clone() {
                if self.hero.is_at(x, y) {
                    continue;
                }
                let glyph = self.glyph_at(x, y);
                if crate::display::glyph_is_monster(glyph)
                    && crate::display::glyph_species(glyph) != Some(PM_LONG_WORM_TAIL)
                    && self
                        .level
                        .monster_at_position(x, y)
                        .is_none_or(|monster| !self.can_spot_monster(monster))
                {
                    self.map_invisible(x, y);
                }
            }
        }
        self.see_monsters();
        if browses {
            self.redraw_screen();
        }
    }

    /// Opens everything around the hero that is closed: how much, or -1 if
    /// that let the hero out of an engulfer.
    /// C: detect.c:openit()
    pub(super) fn open_everything_near(&mut self) -> i32 {
        const BOLT_LIM: i32 = 8;
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            if self
                .monsters
                .monster_type_of(&self.catalog, engulfer)
                .digests()
            {
                // Purple worm.
                if self.hero.blind() {
                    self.print_message("Its mouth opens!");
                } else {
                    let name = self.monster_name_upper(engulfer);
                    self.print_message(&format!("{name} opens its mouth!"));
                }
            }
            self.expel_hero(engulfer, true);
            return -1;
        }
        let hero = self.hero.position;
        let mut count = 0;
        self.do_clear_area(hero.x, hero.y, BOLT_LIM, true, |game, x, y| {
            count += game.open_everything_at(x, y);
        });
        count
    }

    /// Opens what is at (`x`, `y`): how many things it opened.
    /// C: detect.c:openone()
    fn open_everything_at(&mut self, x: i16, y: i16) -> i32 {
        use crate::dungeon::level::{D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR};
        let mut count = 0;
        let at = Coord { x, y };
        let pile = self.level.objects_at[cell_index(x, y)];
        for object in self.objects.next_here_chain(pile) {
            let o = self.objects.get_mut(object);
            if matches!(o.kind, LARGE_BOX | CHEST) && o.locked {
                o.locked = false;
                count += 1;
            }
        }
        // Let it fall to the next cases. Could be on trap.
        let cell = *self
            .level
            .cell(at)
            .expect("do_clear_area() visits only spots on the map");
        if cell.terrain == Terrain::SecretDoor
            || (cell.terrain == Terrain::Door && cell.door_flags & (D_CLOSED | D_LOCKED) != 0)
        {
            if cell.terrain == Terrain::SecretDoor {
                self.secret_door_to_door(at);
            }
            let trapped = self.level.door_flags_at(x, y) & D_TRAPPED != 0;
            if trapped {
                if self.hero.distance_to(x, y) < 3 {
                    self.body_part_trapped("door", false);
                } else {
                    let how = if self.display.vision.can_see_location(x, y) {
                        "see"
                    } else if !self.hero.deaf() {
                        "hear"
                    } else {
                        "feel the shock of"
                    };
                    self.message_no_repeat(&format!("You {how} an explosion!"));
                }
                self.wake_monsters_near(x, y, 11 * 11);
            }
            let cell = self
                .level
                .cell_mut(at)
                .expect("do_clear_area() visits only spots on the map");
            cell.door_flags = if trapped { D_NODOOR } else { D_ISOPEN };
            self.display.unblock_point(x, y);
            self.update_location(x, y);
            count += 1;
        } else if cell.terrain == Terrain::SecretCorridor {
            self.level
                .cell_mut(at)
                .expect("do_clear_area() visits only spots on the map")
                .terrain = Terrain::Corridor;
            self.display.unblock_point(x, y);
            self.update_location(x, y);
            count += 1;
        } else if let Some(trap) = self.level.trap_at(at) {
            let t = &mut self.level.traps[trap];
            if !t.seen && i32::from(t.kind) != STATUE_TRAP {
                t.seen = true;
                self.update_location(x, y);
                count += 1;
            }
            let mut noticed = false;
            let opened = if self.hero.is_at(x, y) {
                self.holding_trap_frees_hero()
                    || self.falling_trap_opens_under_hero(true, &mut noticed)
            } else {
                self.level.monster_at_position(x, y).is_some_and(|monster| {
                    self.holding_trap_opens(monster, &mut noticed)
                        || self.falling_trap_opens(monster, &mut noticed)
                })
            };
            if opened {
                count += 1;
            }
        } else if let Some(span) = self.level.drawbridge_span(x, y) {
            // Make sure it isn't an open drawbridge.
            self.open_drawbridge(span);
            count += 1;
        }
        count
    }

    /// Whether the map shows a trapped chest of `kind` at (`x`, `y`).
    /// C: detect.c:trapped_chest_at()
    pub(crate) fn trapped_chest_at(&mut self, kind: i32, x: i16, y: i16) -> bool {
        if !crate::display::glyph_is_trap(self.glyph_at(x, y))
            || kind != TRAPPED_CHEST
            || (self.hero.hallucination() && self.rng.below(20) != 0)
        {
            return false;
        }
        // On map, presence of any trappable container will do.
        if self.level.object_kind_at(&self.objects, CHEST, x, y)
            || self.level.object_kind_at(&self.objects, LARGE_BOX, x, y)
        {
            return true;
        }
        // In inventory, we need to find one which is actually trapped.
        let has_trapped = |list: Option<ObjectId>| {
            self.objects.object_chain(list).into_iter().any(|object| {
                let o = self.objects.get(object);
                matches!(o.kind, LARGE_BOX | CHEST) && o.trapped
            })
        };
        let carries = |monster: MonsterId| has_trapped(self.monsters.get(monster).inventory);
        (self.hero.is_at(x, y)
            && (has_trapped(self.hero_extras.inventory) || self.hero.steed.is_some_and(carries)))
            || self.level.monster_at_position(x, y).is_some_and(carries)
    }

    /// Whether the map shows a trapped door of `kind` at `at`.
    /// C: detect.c:trapped_door_at()
    pub(crate) fn trapped_door_at(&mut self, kind: i32, at: Coord) -> bool {
        let Coord { x, y } = at;
        use crate::dungeon::level::{D_BROKEN, D_ISOPEN, D_NODOOR};
        if !crate::display::glyph_is_trap(self.glyph_at(x, y))
            || kind != TRAPPED_DOOR
            || (self.hero.hallucination() && self.rng.below(20) != 0)
            || self.level.terrain_at(x, y) != Terrain::Door
        {
            return false;
        }
        let flags = self.level.door_flags_at(x, y);
        // C takes doorless for a bit that a doormask could have, which it
        // never is.
        !(flags & (D_NODOOR | D_BROKEN | D_ISOPEN) != 0 && self.trapped_chest_at(kind, x, y))
    }

    /// Shows the map without some of what covers it: `shown` (`TER_*`) says
    /// what stays.
    /// C: detect.c:reveal_terrain()
    pub(crate) fn reveal_terrain(&mut self, shown: u32) {
        // 'full' overrides haze_turnsment and implies no-traps, no-objs, no-mons.
        let full = shown & TER_FULL != 0;
        if (self.hero.hallucination() || self.hero.stunned() || self.hero.confusion()) && !full {
            self.you("are too disoriented for this.");
            return;
        }
        let traps = shown & TER_TRP != 0;
        let objects = shown & TER_OBJ != 0;
        let monsters = shown & TER_MON != 0;
        let swallowed = self.hero.swallowed; // Before unconstrain_map().
        if self.hero.unconstrain_map(&mut self.options) {
            self.redraw_screen();
        }
        let empty = self.topology.map_symbol_glyph(
            &self.hero,
            if self.level.arboreal { S_tree } else { S_stone },
        );
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let glyph = self.revealed_glyph(x, y, swallowed, empty, shown);
                self.show_glyph(x, y, glyph);
            }
        }
        // Hero's location is not highlighted, but getpos() starts with cursor
        // there, and after moving it anywhere '@' moves it back.
        self.flush_screen(true);
        let mut what = if full {
            "underlying terrain"
        } else {
            "known terrain"
        }
        .to_owned();
        if !full {
            if traps {
                what += if objects || monsters {
                    ", traps"
                } else {
                    " and traps"
                };
            }
            if objects {
                what += if traps || monsters { "," } else { "" };
                what += if monsters { "" } else { " and" };
                what += " objects";
            }
            if monsters {
                what += if traps || objects { "," } else { "" };
                what += " and monsters";
            }
        }
        self.print_message(&format!("Showing {what} only..."));
        // Allow player to move cursor around and get autodescribe feedback
        // based on what is visible now rather than what is on 'real' map.
        self.browse_map(shown | TER_MAP, "anything of interest");
        self.redisplay_map();
    }

    /// Writes the known map to the dumplog, without the empty rows at its top
    /// and with at most one at its bottom.
    /// C: detect.c:dump_map()
    pub(crate) fn dump_map(&mut self) {
        let shown = TER_MAP | TER_TRP | TER_OBJ | TER_MON;
        let empty = self.topology.map_symbol_glyph(
            &self.hero,
            if self.level.arboreal { S_tree } else { S_stone },
        );
        let swallowed = self.hero.swallowed;
        let mut at_top = true;
        let mut skipped = 0;
        for y in 0..ROWNO as i16 {
            let row: String = (1..COLNO as i16)
                .map(|x| {
                    let glyph = self.revealed_glyph(x, y, swallowed, empty, shown);
                    char::from(self.glyph_info(x, y, glyph, 0).tty_char)
                })
                .collect();
            let row = row.trim_end_matches(' ');
            if row.is_empty() {
                skipped += 1;
                continue;
            }
            for _ in 0..if at_top { 0 } else { skipped } {
                self.dump_line("");
            }
            at_top = false;
            skipped = 0;
            self.dump_line(row);
        }
        if skipped > 0 {
            self.dump_line("");
        }
    }

    /// The glyph at (`x`, `y`) when only `shown` of the map is.
    /// C: detect.c:reveal_terrain_getglyph()
    fn revealed_glyph(&mut self, x: i16, y: i16, swallowed: bool, empty: i32, shown: u32) -> i32 {
        use crate::display::{
            GLYPH_UNEXPLORED, glyph_is_invisible, glyph_is_monster, glyph_is_swallow, glyph_is_trap,
        };
        let index = cell_index(x, y);
        let traps = shown & TER_TRP != 0;
        let objects = shown & TER_OBJ != 0;
        let monsters = shown & TER_MON != 0;
        let full = shown & TER_FULL != 0;
        let seen_angles = if full || self.level.hero_memory {
            self.level.memory[index].seen_angles
        } else if self.display.vision.can_see_location(x, y) {
            0xff
        } else {
            0
        };
        let mut glyph;
        if full {
            let saved = std::mem::replace(&mut self.level.memory[index].seen_angles, 0xff);
            glyph = self.back_to_glyph(x, y);
            self.level.memory[index].seen_angles = saved;
        } else {
            let region = self
                .level
                .visible_region_at(x, y)
                .map(|region| self.level.regions[region].glyph);
            let is_gas_cloud = |glyph: i32| {
                let symbol = crate::display::glyph_map_symbol(glyph);
                crate::display::glyph_is_map_symbol(glyph)
                    && (symbol == S_cloud || symbol == S_poisoncloud)
            };
            let mut was_monster = false;
            // For 'full', show the actual terrain for the entire level,
            // otherwise what the hero remembers for seen locations with
            // monsters, objects, and/or traps removed as caller dictates.
            let under = if self.level.hero_memory {
                self.level.memory[index].glyph
            } else if seen_angles != 0 {
                self.back_to_glyph(x, y)
            } else {
                empty
            };
            // glyph_at() returns the displayed glyph, which might be for a
            // monster or such; levl[][].glyph contains the remembered one.
            glyph = if swallowed {
                under
            } else {
                self.glyph_at(x, y)
            };
            if let Some(engulfer) = self
                .hero
                .stuck_to
                .filter(|_| monsters && swallowed && self.hero.is_at(x, y))
            {
                glyph = self.true_monster_glyph(engulfer);
            } else if (!monsters && (glyph_is_monster(glyph) || glyph_is_warning(glyph)))
                || glyph_is_swallow(glyph)
            {
                glyph = under;
                was_monster = true;
            }
            let trap_glyph = |g: &Self| {
                g.level
                    .trap_at(Coord { x, y })
                    .map(|t| &g.level.traps[t])
                    .filter(|t| t.seen)
                    .map(|t| {
                        g.topology
                            .map_symbol_glyph(&g.hero, S_arrow_trap + u32::from(t.kind) - 1)
                    })
            };
            if ((!objects && glyph_is_object(glyph)) || glyph_is_invisible(glyph))
                && traps
                && !self.covers_objects(x, y)
                && let Some(trap) = trap_glyph(self)
            {
                glyph = trap;
            }
            if (!objects && glyph_is_object(glyph))
                || (!traps && (glyph_is_trap(glyph) || (region.is_some() && is_gas_cloud(glyph))))
                || (region.is_some() && was_monster)
                || glyph_is_invisible(glyph)
            {
                let cell = *self
                    .level
                    .cell(Coord { x, y })
                    .expect("reveal_terrain() walks the spots of the map");
                let last_seen = self.level.memory[index].last_seen_terrain;
                let mimic = self.level.monster_at_position(x, y).filter(|&monster| {
                    self.monsters.get(monster).appearance_kind() == APPEARANCE_FURNITURE
                });
                glyph = if seen_angles == 0 {
                    if region.is_none() {
                        empty
                    } else {
                        GLYPH_UNEXPLORED
                    }
                } else if let Some(cloud) =
                    region.filter(|_| traps && (is_gas_cloud(glyph) || was_monster))
                {
                    trap_glyph(self).unwrap_or(cloud)
                } else if last_seen == cell.terrain {
                    self.back_to_glyph(x, y)
                } else if let Some(mimic) = mimic {
                    self.topology
                        .map_symbol_glyph(&self.hero, self.monsters.get(mimic).appearance)
                } else {
                    // We have a topology type but we want a screen symbol in
                    // order to derive a glyph. Some screen symbols need the
                    // flags field of levl[][] in addition to the type (to
                    // disambiguate STAIRS to S_upstair or S_dnstair, for
                    // example). Current flags might not be intended for
                    // remembered type, but we've got no other choice.
                    self.level
                        .cell_mut(Coord { x, y })
                        .expect("reveal_terrain() walks the spots of the map")
                        .terrain = last_seen;
                    if last_seen.is_wall() || last_seen == Terrain::SecretDoor {
                        self.level.set_wall_state_at(x, y);
                    }
                    let glyph = self.back_to_glyph(x, y);
                    *self
                        .level
                        .cell_mut(Coord { x, y })
                        .expect("reveal_terrain() walks the spots of the map") = cell;
                    glyph
                };
            }
        }
        // FIXME in C: dirty hack.
        if glyph == self.topology.map_symbol_glyph(&self.hero, S_darkroom) {
            self.topology.map_symbol_glyph(&self.hero, S_room)
        } else if glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr) {
            self.topology.map_symbol_glyph(&self.hero, S_corr)
        } else {
            glyph
        }
    }

    /// What a scroll or spell of magic mapping does.
    /// C: read.c:seffect_magic_mapping()
    pub(super) fn magic_mapping(&mut self, source: ObjectId) {
        let o = self.objects.get(source);
        let (scroll, blessed, cursed) = (o.class == SCROLL_CLASS, o.blessed, o.cursed);
        let confused = self.hero.confusion();
        let unmappable = self.level.no_magic_mapping;
        if scroll && unmappable {
            self.your("mind is filled with crazy lines!");
            if self.hero.hallucination() {
                self.print_message("Wow!  Modern art.");
            } else {
                let head = self.hero.body_part(&self.catalog, HEAD);
                self.your(&format!("{head} spins in bewilderment."));
            }
        } else if unmappable {
            let head = self.hero.body_part(&self.catalog, HEAD);
            self.your(&format!("{head} spins as something blocks the spell!"));
        }
        if unmappable {
            let more = i64::from(self.rng.roll(30));
            let turns = self.hero.properties[CONFUSION].intrinsic + more;
            self.make_confused(turns, false);
            return;
        }
        if scroll {
            if blessed {
                let rogue = self.topology.is_named(self.hero.level, "rogue");
                for x in 1..COLNO as i16 {
                    for y in 0..ROWNO as i16 {
                        if self.level.terrain_at(x, y) == Terrain::SecretDoor {
                            self.secret_door_to_door(Coord { x, y });
                            if rogue {
                                self.display.unblock_point(x, y);
                            }
                        }
                    }
                }
                // do_mapping() already reveals secret passages.
            }
            self.context.loop_state.effect_known = true;
        }
        self.print_message("A map coalesces in your mind!");
        let spoiled = cursed && !confused;
        if spoiled {
            self.hero.properties[CONFUSION].intrinsic = 1; // To screw up map.
        }
        self.options.accessibility.notices_blocked += 1;
        self.map_level();
        self.options.accessibility.notices_blocked -= 1;
        if spoiled {
            self.hero.properties[CONFUSION].intrinsic = 0; // Restore.
            self.print_message("Unfortunately, you can't grasp the details.");
        }
    }
}

impl Hero {
    /// Takes the hero out of the water, the ground or an engulfer, so that the
    /// whole map can be shown; whether that was needed.
    /// C: detect.c:unconstrain_map()
    fn unconstrain_map(&mut self, options: &mut Options) -> bool {
        let flags = &mut options.instance_flags;
        let constrained = self.underwater || self.buried || self.swallowed;
        // Bypass set_uinwater().
        flags.saved_underwater = std::mem::take(&mut self.underwater);
        flags.saved_buried = std::mem::take(&mut self.buried);
        flags.saved_swallowed = std::mem::take(&mut self.swallowed);
        constrained
    }

    /// Undoes [`Hero::unconstrain_map`].
    /// C: detect.c:reconstrain_map()
    fn reconstrain_map(&mut self, options: &mut Options) {
        let flags = &mut options.instance_flags;
        self.underwater = std::mem::take(&mut flags.saved_underwater);
        self.buried = std::mem::take(&mut flags.saved_buried);
        self.swallowed = std::mem::take(&mut flags.saved_swallowed);
    }
}

impl MonsterStore {
    /// The living monsters of the level, without a guard who is away.
    fn detectable_monsters(&self, level: &Level) -> Vec<MonsterId> {
        self.monster_chain(level.monsters)
            .into_iter()
            .filter(|&monster| {
                let m = self.get(monster);
                !m.is_dead() && !(m.is_guard && m.position.x == 0)
            })
            .collect()
    }
}

impl Hero {
    /// How far off level `there` is.
    /// C: detect.c:level_distance()
    fn level_distance(
        &self,
        topology: &DungeonTopology,
        rng: &mut GameRng,
        there: crate::dungeon::LevelAddress,
    ) -> &'static str {
        let here = self.level;
        let higher = topology.depth(here) - topology.depth(there);
        let same_dungeon = here.dungeon == there.dungeon;
        let far = match higher {
            ..0 => higher < -8 - rng.below(3),
            0 => false,
            _ => higher > 8 + rng.below(3),
        };
        match (higher, same_dungeon) {
            (0, true) => "near you",
            (_, false) if far => "far away",
            (-1..=1, false) => "in the distance",
            (..-1, false) => "away below you",
            (_, false) => "away above you",
            (..0, true) if far => "far below",
            (-1, true) => "just below",
            (..0, true) => "below you",
            (_, true) if far => "far above",
            (1, true) => "just above",
            (_, true) => "above you",
        }
    }
}

impl ObjectStore {
    /// `object`, or something in it, that is made of `material`.
    /// C: detect.c:o_material()
    fn object_of_material(
        &self,
        catalog: &Catalog,
        object: ObjectId,
        material: u8,
    ) -> Option<ObjectId> {
        let o = self.get(object);
        if catalog.object_types.types[o.kind.index()].material == material {
            return Some(object);
        }
        self.object_chain(o.contents)
            .into_iter()
            .find_map(|inside| self.object_of_material(catalog, inside, material))
    }

    fn object_sought(
        &self,
        catalog: &Catalog,
        object: ObjectId,
        sought: Sought,
    ) -> Option<ObjectId> {
        match sought {
            Sought::Class(class) => self.object_of_class(object, class),
            Sought::Gold => self.object_of_material(catalog, object, GOLD),
        }
    }

    /// `object`, or something in it, that is of `class`.
    /// C: detect.c:o_in()
    fn object_of_class(&self, object: ObjectId, class: i8) -> Option<ObjectId> {
        let o = self.get(object);
        if o.class == class {
            return Some(object);
        }
        // C would look in a box that might hold a live cat too late: its
        // contents are not yet decided.
        if o.contents.is_none() || self.is_schroedingers_box(object) {
            return None;
        }
        self.object_chain(o.contents)
            .into_iter()
            .find_map(|inside| self.object_of_class(inside, class))
    }
}

impl Level {
    /// The doors with a trap, other than secret ones.
    fn trapped_doors(&self) -> Vec<Coord> {
        self.doors
            .iter()
            .copied()
            .filter(|&at| {
                self.cell(at).is_ok_and(|cell| {
                    cell.terrain != Terrain::SecretDoor && cell.door_flags & D_TRAPPED != 0
                })
            })
            .collect()
    }
}

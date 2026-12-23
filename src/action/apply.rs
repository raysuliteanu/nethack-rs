// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from apply.c, hack.c, do_wear.c, invent.c,
// mondata.c, timeout.c, uhitm.c, makemon.c, mkobj.c, do.c, shk.c and trap.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Using tools (`apply.c`): the `a` command, jumping and rubbing.
//! C: apply.c

use crate::action::eat::{SICK_ALL, SICK_NONVOMITABLE};
use crate::command::item_actions::plural;
use crate::command::look::{glyph_is_statue, glyph_object};
use crate::command::{ECMD_CANCEL, ECMD_FAIL, ECMD_OK, ECMD_TIME};
use crate::display::{
    DISP_BEAM, DISP_END, glyph_is_invisible, glyph_is_map_symbol, glyph_map_symbol,
};
use crate::dungeon::level::{Coord, Terrain};
use crate::game::{Game, MonsterId, ObjectId};
use crate::game_loop::OccupationAction;
use crate::hero::attributes::TIMEOUT;
use crate::hero::hurtling::walk_path;
use crate::interface::window::WindowKind;
use crate::interface::window_helpers::{MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_ONE};
use crate::monster::traits::Creature;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::body_parts::{FACE, FOOT, HAND, HEAD, LEG, NOSE};
use crate::object::names::grammar::{an, plural_suffix, verb_tense};
use crate::support::util::{integer_sqrt, s_suffix};
use crate::tables::ids::*;
use crate::timer::{FIG_TRANSFORM, HATCH_EGG, REVIVE_MON, TimerArg};

/// The state of a door.
/// C: D_ISOPEN
const D_ISOPEN: u8 = 2;

/// C: c_obj_colors[]
pub(crate) const OBJ_COLORS: [&str; 16] = [
    "black",
    "red",
    "green",
    "brown",
    "blue",
    "magenta",
    "cyan",
    "gray",
    "transparent",
    "orange",
    "bright green",
    "yellow",
    "bright blue",
    "bright magenta",
    "bright cyan",
    "white",
];

const NOT_ENOUGH_ROOM: &str = "There's not enough room here to use that.";
const WHERE_TO_HIT: &str = "Where do you want to hit?";
const CANT_SEE_SPOT: &str = "won't hit anything if you can't see that spot.";
const CANT_REACH: &str = "can't reach that spot from here.";

/// A trap the hero is setting.
/// C: struct trapinfo
#[derive(Clone, Copy, Debug, Default)]
pub struct TrapSetting {
    /// The hero, reaching from a steed, sets it off.
    /// C: force_bungle
    pub bungled: bool,
    /// C: tobj
    pub object: Option<ObjectId>,
    /// C: tx
    pub x: i16,
    /// C: ty
    pub y: i16,
    pub time_needed: i32,
}

/// Whether `object_type` is a gray stone.
/// C macro: obj.h:is_graystone()
fn is_gray_stone(object_type: i16) -> bool {
    matches!(object_type, LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE)
}

/// C: apply.c:rub_ok()
fn rub_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object.map(|o| game.objects.get(o).kind) {
        Some(OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN | LUMP_OF_ROYAL_JELLY) => {
            ObjectSuitability::Suggest
        }
        Some(object_type) if is_gray_stone(object_type) => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

/// C: apply.c:jelly_ok()
fn jelly_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).kind == EGG => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

/// C: apply.c:grease_ok()
fn grease_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).class == COIN_CLASS => ObjectSuitability::Exclude,
        Some(o) if game.inaccessible_equipment(o, false) => ObjectSuitability::ExcludeInaccess,
        _ => ObjectSuitability::Suggest,
    }
}

/// C: apply.c:touchstone_ok()
fn touchstone_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    let known = o.description_known && game.object_types.types[o.kind as usize].name_known;
    if o.class == COIN_CLASS || (o.class == GEM_CLASS && !known) {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Downplay
    }
}

/// C: apply.c:get_valid_jump_position()
fn get_valid_jump_position(game: &Game, x: i16, y: i16) -> bool {
    crate::dungeon::teleport::is_on_map(x, y)
        && (game.terrain_at(x, y) >= Terrain::Door || game.has_property(PASSES_WALLS))
        && game
            .jump_obstacle(x, y, game.loop_state.jumping_is_magic)
            .is_none()
}

/// C: apply.c:display_jump_positions()
fn display_jump_positions(game: &mut Game, on_off: bool) {
    display_positions(game, on_off, 4, get_valid_jump_position, false);
}

/// C macro: apply.c:glyph_is_poleable()
fn glyph_is_polearm_target(glyph: i32) -> bool {
    crate::display::glyph_is_monster(glyph) || glyph_is_invisible(glyph) || glyph_is_statue(glyph)
}

/// C: apply.c:get_valid_polearm_position()
fn get_valid_polearm_position(game: &Game, x: i16, y: i16) -> bool {
    if !crate::dungeon::teleport::is_on_map(x, y) {
        return false;
    }
    let (min, max) = game.loop_state.polearm_range;
    (min..=max).contains(&game.distance_to_hero(x, y))
        && (game.vision.can_see_location(x, y)
            || (game.vision.could_see(x, y) && glyph_is_polearm_target(game.glyph_at(x, y))))
}

/// C: apply.c:display_polearm_positions()
fn display_polearm_positions(game: &mut Game, on_off: bool) {
    display_positions(game, on_off, 3, get_valid_polearm_position, true);
}

/// C: apply.c:can_grapple_location()
fn can_grapple_location(game: &Game, x: i16, y: i16) -> bool {
    crate::dungeon::teleport::is_on_map(x, y)
        && game.vision.can_see_location(x, y)
        && game.distance_to_hero(x, y) <= game.grapple_range()
}

/// C: apply.c:display_grapple_positions()
fn display_grapple_positions(game: &mut Game, on_off: bool) {
    display_positions(game, on_off, 3, can_grapple_location, false);
}

/// Shows the `valid` spots within `reach` of the hero, or clears them.
fn display_positions(
    game: &mut Game,
    on_off: bool,
    reach: i16,
    valid: fn(&Game, i16, i16) -> bool,
    own: bool,
) {
    if !on_off {
        game.temporary_glyph_at(DISP_END, 0);
        return;
    }
    let glyph = game.map_symbol_glyph(S_goodpos);
    game.temporary_glyph_at(DISP_BEAM, glyph as i16);
    let at = game.hero.position;
    for x in at.x - reach..=at.x + reach {
        for y in at.y - reach..=at.y + reach {
            if valid(game, x, y) && (own || !game.hero_at(x, y)) {
                game.temporary_glyph_at(x, y);
            }
        }
    }
}

/// How suitable `object` is to apply.
/// C: apply.c:apply_ok()
/// C macro: obj.h:is_pick()
/// C macro: obj.h:is_axe()
/// C macro: obj.h:is_pole()
/// C macro: obj.h:is_graystone()
fn apply_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    let class = &game.object_types.types[o.kind as usize];
    match o.class {
        TOOL_CLASS | WAND_CLASS | SPBOOK_CLASS => return ObjectSuitability::Suggest,
        COIN_CLASS => return ObjectSuitability::Downplay,
        WEAPON_CLASS
            if i32::from(class.subtype) == i32::from(P_PICK_AXE)
                || i32::from(class.subtype) == i32::from(P_AXE)
                || i32::from(class.subtype) == i32::from(P_POLEARMS)
                || i32::from(class.subtype) == i32::from(P_LANCE)
                || o.kind == BULLWHIP =>
        {
            return ObjectSuitability::Suggest;
        }
        POTION_CLASS => {
            if !o.description_known || !class.name_known {
                return ObjectSuitability::Downplay;
            }
            if o.kind == POT_OIL {
                return ObjectSuitability::Suggest;
            }
        }
        _ => {}
    }
    match o.kind {
        CREAM_PIE | EUCALYPTUS_LEAF | LUMP_OF_ROYAL_JELLY => ObjectSuitability::Suggest,
        BANANA if game.hallucination() => ObjectSuitability::Downplay,
        // As C's `is_graystone()`; only one known not to be a touchstone is out.
        LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE => {
            if o.description_known
                && o.kind != TOUCHSTONE
                && (game.object_types.types[TOUCHSTONE as usize].name_known || class.name_known)
            {
                ObjectSuitability::ExcludeSelectable
            } else {
                ObjectSuitability::Suggest
            }
        }
        _ => ObjectSuitability::ExcludeSelectable,
    }
}

impl Game {
    /// Whether the hero carries too much to do something.
    /// C: hack.c:check_capacity()
    pub fn check_capacity(&mut self, msg: Option<&str>) -> bool {
        if self.near_capacity() < crate::hero::movement::EXT_ENCUMBER {
            return false;
        }
        match msg {
            Some(msg) => self.print_message(msg),
            None => self.you_cant("do that while carrying so much stuff."),
        }
        true
    }

    /// The `a` command.
    /// C: apply.c:doapply()
    /// C: do_wear.c:cursed()
    /// C macro: obj.h:is_pole()
    pub fn apply_command(&mut self) -> i32 {
        if self.monster_types[self.hero.current_species as usize].has_no_hands() {
            self.you("aren't able to use or apply tools in your current form.");
            return ECMD_OK;
        }
        if self.check_capacity(None) {
            return ECMD_OK;
        }
        let object = match self.get_object("use or apply", apply_ok, false, false) {
            Some(Chosen::Object(object)) => object,
            _ => return ECMD_CANCEL,
        };
        if !self.retouch_object(object, false) {
            return ECMD_TIME; // Evading your grasp costs a turn; just be grateful.
        }
        match self.objects.get(object).class {
            WAND_CLASS => return self.do_break_wand(object),
            SPBOOK_CLASS => return self.flip_through_book(object),
            COIN_CLASS => return self.flip_coin(object),
            _ => {}
        }
        let Some(result) = self.apply_tool(object) else {
            self.print_message("Sorry, I don't know how to use that.");
            return ECMD_FAIL;
        };
        if self.objects.contains(object) && self.objects.get(object).artifact != 0 {
            return result | self.artifact_speaks(object);
        }
        result
    }

    /// Applies `object`, if the hero knows how.
    /// C: apply.c:doapply()
    fn apply_tool(&mut self, object: ObjectId) -> Option<i32> {
        let object_type = self.objects.get(object).kind;
        Some(match object_type {
            BLINDFOLD | LENSES => {
                match self.worn.blindfold {
                    Some(worn) if worn == object => {
                        if !self.cursed(object) {
                            self.blindfold_off(object);
                        }
                    }
                    None => self.blindfold_on(object),
                    Some(worn) => {
                        let how = match self.objects.get(worn).kind {
                            TOWEL => "covered by a towel",
                            BLINDFOLD => "wearing a blindfold",
                            _ => "wearing lenses",
                        };
                        self.you(&format!("are already {how}."));
                    }
                }
                ECMD_TIME
            }
            CREAM_PIE => self.use_cream_pie(object),
            LUMP_OF_ROYAL_JELLY => self.use_royal_jelly(object),
            BULLWHIP => self.use_whip(object),
            GRAPPLING_HOOK => self.use_grapple(object),
            LARGE_BOX | CHEST | ICE_BOX | SACK | BAG_OF_HOLDING | OILSKIN_SACK => {
                self.use_container(object, true, false)
            }
            BAG_OF_TRICKS => {
                self.use_bag_of_tricks(object, false);
                ECMD_TIME
            }
            CAN_OF_GREASE => self.use_grease(object),
            LOCK_PICK | CREDIT_CARD | SKELETON_KEY => {
                if self.pick_lock(Some(object), None, None) {
                    ECMD_TIME
                } else {
                    ECMD_OK
                }
            }
            PICK_AXE | DWARVISH_MATTOCK => self.apply_digging_tool(object),
            TINNING_KIT => {
                self.use_tinning_kit(object);
                ECMD_TIME
            }
            LEASH => self.use_leash(object),
            SADDLE => self.use_saddle(object),
            MAGIC_WHISTLE => {
                self.use_magic_whistle(object);
                ECMD_TIME
            }
            TIN_WHISTLE => {
                self.use_whistle(object);
                ECMD_TIME
            }
            EUCALYPTUS_LEAF => {
                if self.objects.get(object).blessed {
                    self.use_magic_whistle(object);
                    if self.rng.below(49) == 0 {
                        if !self.blind() {
                            let glows =
                                self.your_object_with_verb_capitalized(object, Some("glow"));
                            let color = self.hallucination_color(Some("brown"));
                            self.print_message(&format!("{glows} {color}."));
                            self.set_buc_known(object, true);
                        }
                        self.unbless(object);
                    }
                } else {
                    self.use_whistle(object);
                }
                ECMD_TIME
            }
            STETHOSCOPE => self.use_stethoscope(object),
            MIRROR => self.use_mirror(object),
            BELL | BELL_OF_OPENING => {
                self.use_bell(object);
                ECMD_TIME
            }
            CANDELABRUM_OF_INVOCATION => {
                self.use_candelabrum(object);
                ECMD_TIME
            }
            WAX_CANDLE | TALLOW_CANDLE => {
                self.use_candle(object);
                ECMD_TIME
            }
            OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN => {
                self.use_lamp(object);
                ECMD_TIME
            }
            POT_OIL => {
                self.light_cocktail(object);
                ECMD_TIME
            }
            EXPENSIVE_CAMERA => self.use_camera(object),
            TOWEL => self.use_towel(object),
            CRYSTAL_BALL => {
                self.use_crystal_ball(object);
                ECMD_TIME
            }
            MAGIC_MARKER => self.write_command(object),
            TIN_OPENER => self.use_tin_opener(object),
            FIGURINE => self.use_figurine(object),
            UNICORN_HORN => {
                self.use_unicorn_horn(Some(object));
                ECMD_TIME
            }
            WOODEN_FLUTE | MAGIC_FLUTE | TOOLED_HORN | FROST_HORN | FIRE_HORN | WOODEN_HARP
            | MAGIC_HARP | BUGLE | LEATHER_DRUM | DRUM_OF_EARTHQUAKE => {
                self.play_instrument(object)
            }
            HORN_OF_PLENTY => {
                self.use_horn_of_plenty(object, false, None);
                ECMD_TIME
            }
            LAND_MINE | BEARTRAP => {
                self.use_trap(object);
                ECMD_TIME
            }
            FLINT | LUCKSTONE | LOADSTONE | TOUCHSTONE => self.use_stone(object),
            BANANA if self.hallucination() => {
                self.print_message("It rings! ... But no-one answers.");
                ECMD_TIME
            }
            _ => {
                let skill = if self.objects.get(object).class == WEAPON_CLASS {
                    self.object_types.types[object_type as usize].subtype
                } else {
                    P_NONE
                };
                match skill {
                    P_POLEARMS | P_LANCE => self.use_pole(object, false),
                    P_PICK_AXE | P_AXE => self.apply_digging_tool(object),
                    _ => return None,
                }
            }
        })
    }

    /// Lights lamp or candles `object`, or puts them out.
    /// C: apply.c:use_lamp()
    fn use_lamp(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let object_type = o.kind;
        let candle = object_type == TALLOW_CANDLE || object_type == WAX_CANDLE;
        let lamp = match object_type {
            OIL_LAMP | MAGIC_LAMP => Some("lamp"),
            BRASS_LANTERN => Some("lantern"),
            _ => None,
        };
        if o.lit {
            if let Some(lamp) = lamp {
                let whose = self.shopkeeper_your(object);
                let whose = crate::object::names::grammar::capitalized(whose);
                self.print_message(&format!("{whose}{lamp} is now off."));
            } else {
                let name = self.your_object_name(object);
                self.you(&format!("snuff out {name}."));
            }
            self.end_burn(object, true);
            return;
        }
        if self.underwater() {
            self.print_message(if candle {
                "Sorry, fire and water don't mix."
            } else {
                "This is not a diving lamp."
            });
            return;
        }
        if (!candle && o.age == 0) || (object_type == MAGIC_LAMP && o.special == 0) {
            if object_type == BRASS_LANTERN {
                if self.blind() {
                    self.print_message("Nothing seems to happen.");
                } else {
                    self.your("lantern is out of power.");
                }
            } else {
                let name = self.object_name(object);
                self.print_message(&format!("This {name} has no oil."));
            }
            return;
        }
        if o.cursed && self.rng.below(2) == 0 {
            if object_type != BRASS_LANTERN && lamp.is_some() && self.rng.below(3) == 0 {
                let what = self.fingers_or_gloves(true);
                self.print_message_the(&format!("lamp spills and covers your {what} with oil."));
                let n = self.intrinsic_timeout_of(GLIB) + i64::from(self.rng.dice(2, 10));
                self.make_glib(n);
            } else if self.blind() {
                self.print_message("Nothing seems to happen.");
            } else {
                let flickers = self.the_object_with_verb(object, Some("flicker"));
                let dies = self.object_tense(object, "die");
                self.print_message(&format!("{flickers} for a moment, then {dies}."));
            }
            return;
        }
        match lamp {
            Some(lamp) => {
                self.charge_for_use(object, false);
                let whose = self.shopkeeper_your(object);
                let whose = crate::object::names::grammar::capitalized(whose);
                self.print_message(&format!("{whose}{lamp} is now on."));
            }
            None => {
                let name = self.your_object_name_capitalized(object);
                let whose = String::from_utf8_lossy(&s_suffix(name.as_bytes())).into_owned();
                let flames = plural_suffix(self.objects.get(object).quantity);
                let burn = self.object_tense(object, "burn");
                let end = if self.blind() { "." } else { " brightly!" };
                self.print_message(&format!("{whose} flame{flames} {burn}{end}"));
                let hero = self.hero.position;
                let o = self.objects.get(object);
                let new = o.age == 20 * i64::from(self.object_types.types[o.kind as usize].cost);
                if o.unpaid && self.is_costly_spot(hero.x, hero.y) && new {
                    let it = if o.quantity > 1 { "them" } else { "it" };
                    self.verbalize(&format!("You burn {it}, you bought {it}!"));
                    self.bill_dummy_object(object);
                }
            }
        }
        self.begin_burn(object, false);
    }

    /// Uses a charge of `object`, for a fee if it is a shop's.
    /// C: invent.c:consume_obj_charge()
    pub fn consume_object_charge(&mut self, object: ObjectId) {
        self.charge_for_use(object, false);
        let o = self.objects.get_mut(object);
        o.special -= 1;
        if o.known {
            self.update_inventory();
        }
    }

    /// Breaks wand `object` in two.
    /// C: apply.c:do_break_wand()
    /// C: apply.c:discard_broken_wand()
    fn do_break_wand(&mut self, object: ObjectId) -> i32 {
        let object_type = self.objects.get(object).kind;
        let fragile = matches!(
            self.object_types.description(object_type as usize),
            Some("balsa" | "glass")
        );
        if self.creature_type(Creature::Hero).has_no_hands() {
            let name = self.your_object_name(object);
            self.you_cant(&format!("break {name} without hands!"));
            return ECMD_OK;
        }
        if !self.freehand() {
            let hands = plural(self.body_part(HAND));
            self.your(&format!("{hands} are occupied!"));
            return ECMD_OK;
        }
        if self.current_attribute(A_STR) < if fragile { 5 } else { 10 } {
            let name = self.your_object_name(object);
            self.you(&format!("don't have the strength to break {name}!"));
            return ECMD_OK;
        }
        const ASK: &str = "Are you really sure you want to break ";
        let name = self
            .fit_name(
                object,
                ASK.len() + 1,
                Game::your_object_name,
                Game::your_simple_name,
            )
            .unwrap_or_else(|| "the wand".to_owned());
        if !self.ask_if(crate::flags::PARANOID_BREAK_WAND, &format!("{ASK}{name}?")) {
            return ECMD_OK;
        }
        let name = self.your_object_name(object);
        let head = self.body_part(HEAD);
        let how = if fragile { "snap" } else { "break" };
        self.print_message(&format!(
            "Raising {name} high above your {head}, you {how} it in two!"
        ));
        if self.objects.get(object).unpaid {
            self.charge_for_use(object, false); // Extra charge for use.
            self.pay_for_alteration(object, crate::shop::goods::Alteration::Destroy);
        }
        self.remove_from_inventory(object);
        self.set_not_worn(Some(object));
        if self.zappable(object) {
            // Put the charge it used back.
            let o = self.objects.get_mut(object);
            o.special += 1;
            if o.special == 0 {
                let n = self.rng.roll(3);
                self.objects.get_mut(object).special = n as i8;
            }
            if self.broken_wand_explodes(object) {
                self.discard_broken_wand(object);
                return ECMD_TIME;
            }
        }
        self.print_message("But nothing else happens...");
        self.discard_broken_wand(object);
        ECMD_TIME
    }

    /// C: apply.c:discard_broken_wand()
    fn discard_broken_wand(&mut self, wand: ObjectId) {
        self.loop_state.current_wand = None;
        if self.objects.contains(wand) {
            self.destroy_object(wand);
        }
        self.set_multi_turn(0);
    }

    /// What is left in broken wand `wand` gets out: false if nothing happens.
    /// C: apply.c:do_break_wand()
    /// C: apply.c:broken_wand_explode()
    fn broken_wand_explodes(&mut self, wand: ObjectId) -> bool {
        use crate::combat::explosions::{BlastLook, BlastSource};
        let hero = self.hero.position;
        // Destroying items might reset this.
        self.loop_state.current_wand = Some(wand);
        let o = self.objects.get_mut(wand);
        (o.x, o.y) = (hero.x, hero.y);
        let kind = o.kind;
        let charges = i32::from(o.special);
        let mut damage = charges * 4;
        let mut affects_objects = false;
        let blast = |g: &mut Game, damage, look| {
            let source = BlastSource::Wand(kind);
            g.explode(
                hero.x,
                hero.y,
                -i32::from(kind),
                damage,
                source,
                look,
                false,
            );
        };
        let ray = match kind {
            WAN_OPENING if self.hero.stuck_to.is_some() => {
                self.release_hold();
                if self.objects.get(wand).description_known {
                    self.make_known(WAN_OPENING);
                }
                return true;
            }
            WAN_OPENING
            | WAN_WISHING
            | WAN_NOTHING
            | WAN_LOCKING
            | WAN_PROBING
            | WAN_ENLIGHTENMENT
            | WAN_SECRET_DOOR_DETECTION
            | WAN_STASIS => return false,
            WAN_DEATH | WAN_LIGHTNING => Some((4, BlastLook::Magical)),
            WAN_FIRE => Some((2, BlastLook::Fiery)),
            WAN_COLD => Some((2, BlastLook::Frosty)),
            WAN_MAGIC_MISSILE => Some((1, BlastLook::Magical)),
            WAN_STRIKING => {
                // We want this before the explosion instead of at the very end.
                self.print_message("A wall of force smashes down around you!");
                damage = self.rng.dice(1 + charges, 6); // Normally 2d12.
                affects_objects = true;
                None
            }
            WAN_CANCELLATION | WAN_POLYMORPH | WAN_TELEPORTATION | WAN_UNDEAD_TURNING => {
                affects_objects = true;
                None
            }
            _ => None,
        };
        if let Some((times, look)) = ray {
            blast(self, damage * times, look);
            self.make_known(kind); // The explosion describes the effect.
            return true;
        }
        // Magical explosion and its visual effect occur before specific
        // effects.
        let damage = self.rng.roll(damage);
        blast(self, damage, BlastLook::Magical);
        self.loop_state.object_zapped = false;
        let (mut shop_damage, mut filled) = (false, false);
        // This makes it hit us last, so that we can see the action first.
        for direction in 0..=8 {
            let x = hero.x + i16::from(crate::command::XDIR[direction]);
            let y = hero.y + i16::from(crate::command::YDIR[direction]);
            self.projectile_position = Coord { x, y };
            if !crate::dungeon::teleport::is_on_map(x, y) {
                continue;
            }
            if kind == WAN_DIGGING {
                shop_damage |= self.broken_wand_digs(wand, Coord { x, y }, &mut filled);
                continue;
            }
            if kind == WAN_CREATE_MONSTER {
                // The hero's position creates it near them; the place itself
                // might be in rock.
                let hero = self.hero.position;
                self.make_monster(None, hero.x, hero.y, 0);
                continue;
            }
            let at_hero = self.hero_at(x, y);
            if !at_hero && let Some(monster) = self.monster_at_position(x, y) {
                self.zap_hits_monster(monster, wand);
            }
            if affects_objects
                && self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_some()
            {
                self.beam_hit_pile(wand, x, y, 0);
                self.update_status_if_needed(); // Potion effects.
            }
            if at_hero {
                let damage = self.zap_yourself(wand, false);
                if damage != 0 {
                    let him = if self.flags.female { "her" } else { "him" };
                    let damage = self.maybe_half_physical_damage(damage);
                    let story = format!("killed {him}self by breaking a wand");
                    self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
                }
                self.update_status_if_needed(); // Blindness.
            }
        }
        // Potentially give post zap/break feedback.
        if std::mem::take(&mut self.loop_state.object_zapped) {
            self.you_feel("shuddering vibrations.");
        }
        if shop_damage {
            self.pay_for_damage("dig into", false);
        }
        if kind == WAN_LIGHT {
            self.light_room(true, Some(wand)); // Only needs to be done once.
        }
        true
    }

    fn update_status_if_needed(&mut self) {
        if self.display_state.update_status {
            self.update_status_lines();
        }
    }

    /// C: apply.c:flip_through_book()
    fn flip_through_book(&mut self, object: ObjectId) -> i32 {
        if self.underwater() {
            self.you("don't want to get the pages even more soggy, do you?");
            return ECMD_OK;
        }
        let name = self.the_simple_object_name(object);
        self.you(&format!("flip through the pages of {name}."));
        let o = self.objects.get(object);
        let (object_type, studied) = (o.kind, o.use_count);
        let hallucinating = self.hallucination();
        if object_type == SPE_BOOK_OF_THE_DEAD {
            if !self.deaf() {
                let sound = if hallucinating {
                    "chuckling"
                } else {
                    "rustling"
                };
                self.you_hear(&format!("the pages make an unpleasant {sound} sound."));
            } else if !self.blind() {
                let red = self.hallucination_color(Some("red"));
                self.you_see(&format!("the pages glow faintly {red}."));
            } else {
                self.you_feel("the pages tremble.");
            }
        } else if self.blind() {
            let how = if hallucinating {
                "freshly picked"
            } else {
                "rough and dry"
            };
            self.print_message(&format!("The pages feel {how}."));
        } else if object_type == SPE_BLANK_PAPER {
            let how = if hallucinating {
                "doesn't have much of a plot"
            } else {
                "has nothing written in it"
            };
            self.print_message(&format!("This spellbook {how}."));
            self.make_known(object_type);
        } else if hallucinating {
            self.you("enjoy the animated initials.");
        } else if object_type == SPE_NOVEL {
            self.print_message("This looks like it might be interesting to read.");
        } else {
            const FADENESS: [&str; 5] = [
                "fresh",
                "slightly faded",
                "very faded",
                "extremely faded",
                "barely visible",
            ];
            const MAX_SPELL_STUDY: i32 = 3;
            let fade = FADENESS[studied.min(MAX_SPELL_STUDY) as usize];
            let magical = if self.object_types.types[object_type as usize].magic {
                " magical"
            } else {
                ""
            };
            self.print_message(&format!("The{magical} ink in this spellbook is {fade}."));
        }
        ECMD_TIME
    }

    /// C: apply.c:flip_coin()
    fn flip_coin(&mut self, object: ObjectId) -> i32 {
        let name = an(&self.singular(object, Game::object_name));
        self.you(&format!("flip {name}."));
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let lose = if self.underwater() {
            self.print_message("It tumbles away.");
            true
        } else if self.glib()
            || self.fumbling()
            || (dexterity < 10 && self.rng.below(dexterity) == 0)
        {
            let what = self.fingers_or_gloves(false);
            self.print_message(&format!("It slips between your {what}."));
            true
        } else {
            false
        };
        if lose {
            let coin = if self.objects.get(object).quantity > 1 {
                self.split_object(object, 1)
            } else {
                object
            };
            self.drop_carried(coin);
        } else if self.hallucination() {
            let msg = if self.rng.below(100) != 0 {
                "Wow, a double header!"
            } else {
                "The coin miraculously lands on its edge!"
            };
            self.print_message(msg);
        } else {
            let side = if self.rng.below(2) != 0 {
                "heads"
            } else {
                "tails"
            };
            self.print_message(&format!("It comes up {side}."));
        }
        ECMD_TIME
    }

    /// C: apply.c:use_cream_pie()
    /// C: mondata.c:can_blnd()
    fn use_cream_pie(&mut self, object: ObjectId) -> i32 {
        let was_blind = self.blind();
        let was_creamed = self.hero.creamed != 0;
        let several = self.objects.get(object).quantity > 1;
        let object = if several {
            self.split_object(object, 1)
        } else {
            object
        };
        let face = self.body_part(FACE);
        if self.hallucination() {
            self.you("give yourself a facial.");
        } else {
            let name = self.object_name(object);
            let name = self.the(&name);
            let what = if several {
                format!("one of {}", plural(&name))
            } else {
                name
            };
            self.you(&format!("immerse your {face} in {what}."));
        }
        if self.hero.properties[BLINDED].extrinsic == 0 {
            let increase = self.rng.roll(25);
            self.hero.creamed += increase as u32;
            let n = self.intrinsic_timeout_of(BLINDED) + i64::from(increase);
            self.make_blinded(n, false);
            if !self.blind() || was_blind {
                let more = if was_creamed { "more " } else { "" };
                self.print_message(&format!("There's {more}sticky goop all over your {face}."));
            } else {
                self.you_cant(&format!("see through all the sticky goop on your {face}."));
            }
        }
        self.set_not_worn(Some(object));
        self.pay_for_alteration(object, crate::shop::goods::Alteration::Splatter);
        self.extract_object(object);
        self.destroy_object(object);
        ECMD_OK
    }

    /// C: apply.c:use_royal_jelly()
    /// C: invent.c:addinv_nomerge()
    /// C: timeout.c:kill_egg()
    fn use_royal_jelly(&mut self, object: ObjectId) -> i32 {
        let split = self.objects.get(object).quantity > 1;
        let object = if split {
            self.split_object(object, 1)
        } else {
            object
        };
        // So that it is not offered to rub on itself.
        self.remove_from_inventory(object);
        let egg = match self.get_object("rub the royal jelly on", jelly_ok, false, true) {
            Some(Chosen::Object(o)) => o,
            _ => {
                if split {
                    self.unsplit_object(object);
                    self.update_inventory();
                } else {
                    self.objects.get_mut(object).no_merge = true;
                    let object = self.add_to_inventory(object);
                    self.objects.get_mut(object).no_merge = false;
                }
                return ECMD_CANCEL;
            }
        };
        let name = self.your_object_name(egg);
        self.you(&format!("smear royal jelly all over {name}."));
        let jelly = self.objects.get(object);
        let (cursed, blessed) = (jelly.cursed, jelly.blessed);
        if self.objects.get(egg).kind != EGG {
            self.print_message("Nothing happens.");
        } else {
            let o = self.objects.get_mut(egg);
            let (old_species, was_timed) = (o.corpse_species, o.timer_count != 0);
            if old_species == i32::from(PM_KILLER_BEE) {
                o.corpse_species = i32::from(PM_QUEEN_BEE);
            }
            let changed = o.corpse_species != old_species;
            let quivers = if cursed {
                was_timed || changed
            } else {
                if o.corpse_species != i32::from(NON_PM) {
                    if !was_timed {
                        self.attach_egg_hatch_timeout(egg, 0);
                    }
                    let o = self.objects.get_mut(egg);
                    if blessed && o.special == 0 {
                        // It will take the hero for a parent.
                        o.special = 2;
                    }
                }
                let o = self.objects.get(egg);
                (o.timer_count != 0 && !was_timed) || o.special == 2 || changed
            };
            if quivers {
                let name = self.object_name(egg);
                let quiver = self.object_tense(egg, "quiver");
                let how = if cursed { "feebly" } else { "briefly" };
                self.print_message(&format!("The {name} {quiver} {how}."));
            } else {
                self.print_message("Nothing seems to happen.");
            }
            if cursed {
                self.stop_timer(HATCH_EGG, TimerArg::Object(egg));
            }
        }
        self.set_not_worn(Some(object));
        self.delete_object(object, None);
        ECMD_TIME
    }

    /// C: apply.c:use_whip()
    pub(crate) fn use_whip(&mut self, object: ObjectId) -> i32 {
        if Some(object) != self.worn.weapon {
            return self.wield_to_apply(object, "lash");
        }
        if !self.get_direction(None) {
            return ECMD_CANCEL;
        }
        if self.hero.swallowed {
            self.print_message("There is not enough room to flick your bullwhip.");
            return ECMD_TIME;
        }
        self.confused_direction(false);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy, dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        let (target_x, target_y) = (hero_x + dx as i16, hero_y + dy as i16);
        if !crate::dungeon::teleport::is_on_map(target_x, target_y) {
            self.you("miss.");
            return ECMD_OK;
        }
        let target = self.monster_at_position(target_x, target_y);
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let mut proficient = i32::from(self.role.species == PM_ARCHEOLOGIST);
        if dexterity < 6 {
            proficient -= 1;
        } else if dexterity >= 14 {
            proficient += dexterity - 14;
        }
        if self.fumbling() {
            proficient -= 1;
        }
        let proficient = proficient.clamp(0, 3);
        let liquid = matches!(
            self.terrain_at(target_x, target_y),
            Terrain::Water | Terrain::LavaWall
        );
        let here_wet = self.is_pool(hero_x, hero_y) || self.is_lava(hero_x, hero_y);
        if self.underwater() {
            self.print_message("There is too much resistance to flick your bullwhip.");
        } else if dz < 0 {
            let ceiling = self.ceiling(hero_x, hero_y);
            self.you(&format!("flick a bug off of the {ceiling}."));
        } else if (dz > 0 || (dx == 0 && dy == 0))
            && (dz != 0 || !liquid)
            && let Some(steed) = self.hero.steed
            && self.rng.below(proficient + 2) == 0
        {
            // Sometimes you hit your steed by mistake.
            let name = self.monster_name(steed);
            self.you(&format!("whip {name}!"));
            self.kick_steed();
        } else if (dz == 0 && liquid) || ((dz > 0 || (dx == 0 && dy == 0)) && here_wet) {
            self.you("cause a small splash.");
            if self.terrain_at(target_x, target_y) == Terrain::LavaWall && dz == 0 {
                self.fire_damage(object, false, target_x, target_y);
            } else if self.is_lava(hero_x, hero_y) {
                self.fire_damage(object, false, hero_x, hero_y);
            }
        } else if dz > 0 || (dx == 0 && dy == 0) {
            if self.levitation() || self.flying() || self.hero.steed.is_some() {
                let top = self.level.objects_at[crate::dungeon::level::cell_index(hero_x, hero_y)];
                if let Some(top) = top {
                    let o = self.objects.get(top);
                    let horse = [PM_PONY, PM_HORSE, PM_WARHORSE].map(i32::from);
                    if o.kind == CORPSE && horse.contains(&o.corpse_species) {
                        self.print_message("Why beat a dead horse?");
                        return ECMD_TIME;
                    }
                    if proficient != 0 {
                        let name = an(&self.singular(top, Game::object_name));
                        let floor = self.surface(hero_x, hero_y);
                        self.you(&format!("wrap your bullwhip around {name} on the {floor}."));
                        let luck = self.luck();
                        if self.rng.luck_adjusted(6, luck) != 0
                            || self.pickup_object(top, 1, true) < 1
                        {
                            self.print_message("The bullwhip slips free.");
                        }
                        return ECMD_TIME;
                    }
                }
            }
            let damage = self.rng.roll(2)
                + self.strength_damage_bonus()
                + i32::from(self.objects.get(object).special);
            let foot = self.body_part(FOOT);
            self.you(&format!("hit your {foot} with your bullwhip."));
            let damage = self.maybe_half_physical_damage(damage.max(1));
            let (him, his) = if self.flags.female {
                ("her", "her")
            } else {
                ("him", "his")
            };
            let story = format!("killed {him}self with {his} bullwhip");
            self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
        } else if (self.fumbling() || self.glib()) && self.rng.below(5) == 0 {
            let hand = self.body_part(HAND);
            self.print_message_the(&format!("bullwhip slips out of your {hand}."));
            self.drop_carried(object);
        } else if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::TT_PIT {
            return self.whip_out_of_pit(
                target,
                Coord {
                    x: target_x,
                    y: target_y,
                },
                proficient,
            );
        } else if let Some(monster) = target {
            return self.whip_monster(
                monster,
                Coord {
                    x: target_x,
                    y: target_y,
                },
                proficient,
            );
        } else {
            let hero_level = self.hero.level;
            if self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water")
            {
                self.you("snap your whip through thin air.");
            } else {
                self.print_message("Snap!");
            }
        }
        ECMD_TIME
    }

    /// The hero, in a pit, tries to pull themself out by what is at `at`, or
    /// whips the `target` there.
    /// C: apply.c:use_whip()
    fn whip_out_of_pit(&mut self, target: Option<MonsterId>, at: Coord, proficient: i32) -> i32 {
        let mut anchor = if self.object_kind_at(BOULDER, at.x, at.y) {
            Some("a boulder".to_owned())
        } else if self.terrain_at(at.x, at.y).is_furniture() {
            Some("something".to_owned())
        } else {
            None
        };
        if let Some(monster) = target {
            // If a big monster is known to be present, target it in preference
            // to boulder or furniture; if any small or medium monster is
            // present, or an unseen big one, use the boulder or furniture if
            // available, otherwise attack.
            if self.monster_type_of(monster).is_big() && self.can_spot_monster(monster) {
                anchor = Some(self.monster_name(monster));
            }
            if anchor.is_none() {
                return self.whip_monster(monster, at, proficient);
            }
        }
        let Some(anchor) = anchor else {
            self.print_message("Snap!");
            return ECMD_TIME;
        };
        self.you(&format!("wrap your bullwhip around {anchor}."));
        if proficient != 0 && self.rng.below(proficient + 2) != 0 {
            let spot = if target.is_some() {
                self.nearby_position(at.x, at.y, self.hero.current_species)
            } else {
                Some(at)
            };
            if let Some(spot) = spot {
                self.you("yank yourself out of the pit!");
                self.free_hero_from_trap(true);
                self.teleport_hero_to(spot.x, spot.y, crate::hero::teleport::MOVE_ALLOW_DRAG);
                self.vision.full_recalc = true;
            }
        } else {
            self.print_message("The bullwhip slips free.");
        }
        if let Some(monster) = target {
            self.wake_up(monster, true);
        }
        ECMD_TIME
    }

    /// The hero whips `monster`, met at `at`: disarms it, or else attacks it.
    /// C: apply.c:use_whip()
    fn whip_monster(&mut self, monster: MonsterId, at: Coord, proficient: i32) -> i32 {
        // If monster is unseen, can't attempt to disarm it.
        let mut weapon = None;
        if self.can_spot_monster(monster) {
            weapon = self.monsters.get(monster).weapon;
        } else {
            // Bring non-mimic hider out of hiding, which might expose it.
            self.monsters.get_mut(monster).undetected = false;
            let spotted = self.can_spot_monster(monster);
            if spotted
                || !glyph_is_invisible(
                    self.level.memory[crate::dungeon::level::cell_index(at.x, at.y)].glyph,
                )
            {
                let who = if spotted {
                    self.a_monster_name_upper(monster)
                } else {
                    "A monster".to_owned()
                };
                let how = if self.blind() {
                    "hadn't noticed"
                } else {
                    "couldn't see"
                };
                self.print_message(&format!("{who} is there that you {how}."));
                if spotted {
                    self.update_location(at.x, at.y);
                } else {
                    self.map_invisible(at.x, at.y);
                }
            }
        }
        if let Some(weapon) = weapon {
            self.whip_disarms_monster(monster, weapon, proficient);
        } else {
            // It isn't wielding a weapon; attack it.
            let mut snaps = true;
            if self.monsters.get(monster).appearance_kind() != 0
                && !self.has_property(PROT_FROM_SHAPE_CHANGERS)
                && !self.senses_monster(monster)
            {
                self.stumble_onto_mimic(monster);
                snaps = false;
            } else {
                let name = self.monster_name(monster);
                self.you(&format!("flick your bullwhip towards {name}."));
            }
            if proficient != 0 && self.force_attack(monster) {
                return ECMD_TIME;
            }
            if snaps {
                self.print_message("Snap!");
            }
        }
        // Regardless of the monster's weapon or hero's proficiency.
        self.wake_up(monster, true);
        ECMD_TIME
    }

    /// The hero attacks `monster` without being asked whether to.
    /// C: uhitm.c:force_attack()
    fn force_attack(&mut self, monster: MonsterId) -> bool {
        let saved = self.action_context.force_fight;
        // Always for hostiles and peacefuls, not for pets.
        if self.monsters.get(monster).tameness == 0 {
            self.action_context.force_fight = true;
        }
        let attacked = self.hero_attacks(monster);
        self.action_context.force_fight = saved;
        attacked
    }

    /// The hero's bullwhip is around `weapon` that `monster` wields.
    /// C: apply.c:use_whip()
    fn whip_disarms_monster(&mut self, monster: MonsterId, weapon: ObjectId, proficient: i32) {
        let name = self.object_name_with_corpse(weapon);
        let mut pulls = proficient != 0 && (!self.fumbling() || self.rng.below(10) == 0);
        let mut hand = String::new();
        if pulls {
            hand = self.monster_body_part(monster, HAND).to_owned();
            if self.bimanual(weapon) {
                hand = plural(&hand);
            }
        }
        let whose = self.your_object_name(weapon);
        self.you(&format!("wrap your bullwhip around {whose}."));
        if pulls && self.is_welded_to_monster(weapon) {
            let o = self.objects.get(weapon);
            let (one, known) = (o.quantity == 1, o.buc_known);
            let it = if one { "It is" } else { "They are" };
            let his = self.monster_his(monster);
            let end = if known { '.' } else { '!' };
            self.print_message(&format!("{it} welded to {his} {hand}{end}"));
            self.set_buc_known(weapon, true);
            pulls = false; // Can't pull it free.
        }
        if !pulls {
            self.print_message("The bullwhip slips free.");
            return;
        }
        self.extract_object(weapon);
        self.monster_may_unwield(monster, false);
        self.set_not_wielded(monster, Some(weapon));
        let hero = self.hero.position;
        match self.rng.below(proficient + 1) {
            2 => {
                // To floor near you.
                let whose = self.your_object_name(weapon);
                let floor = self.surface(hero.x, hero.y);
                self.you(&format!("yank {whose} to the {floor}!"));
                self.place_object(weapon, hero.x, hero.y);
                self.stack_object(weapon);
            }
            3 => {
                // Right into your inventory.
                let whose = self.your_object_name(weapon);
                self.you(&format!("snatch {whose}!"));
                if self.is_petrifying_corpse(weapon)
                    && self.worn.gloves.is_none()
                    && !self.resists_stoning(Creature::Hero)
                    && !self.stone_makes_golem()
                {
                    let what = if self.objects.get(weapon).quantity == 1 {
                        an(&name)
                    } else {
                        name
                    };
                    self.print_message(&format!("Snatching {what} is a fatal mistake."));
                    // It must be somewhere for the bones.
                    self.place_object(weapon, hero.x, hero.y);
                    self.petrify_hero(&what);
                    // Life-saved; free the corpse again.
                    self.extract_object(weapon);
                }
                let what = self.full_object_name(weapon);
                self.hold_another_object(weapon, Some(&format!("You drop {what}!")), None);
            }
            _ => {
                // To floor beneath it.
                let what = self.the(&name);
                let from = crate::monster::death::possessive(&self.monster_name(monster));
                self.you(&format!("yank {what} from {from} {hand}!"));
                self.object_no_longer_held(weapon);
                let m = self.monsters.get(monster);
                let (x, y) = (m.x, m.y);
                self.place_object(weapon, x, y);
                self.stack_object(weapon);
            }
        }
    }

    /// Wields `object` so that the hero can `verb` with it, and applies it
    /// again.
    pub(crate) fn wield_to_apply(&mut self, object: ObjectId, verb: &str) -> i32 {
        if !self.wield_tool(object, verb) {
            return ECMD_OK;
        }
        let letter = self.objects.get(object).inventory_letter as u8;
        self.queue_extended_command("apply");
        self.queue_key(letter);
        ECMD_TIME
    }

    /// C: apply.c:grapple_range()
    fn grapple_range(&self) -> i32 {
        let skill = self.wielded_weapon_skill_type();
        if skill == P_NONE || self.skill_level(skill) <= P_BASIC {
            4
        } else if self.skill_level(skill) == P_SKILLED {
            5
        } else {
            8
        }
    }

    /// C: apply.c:use_grapple()
    fn use_grapple(&mut self, object: ObjectId) -> i32 {
        if self.hero.swallowed {
            self.print_message(NOT_ENOUGH_ROOM);
            return ECMD_OK;
        }
        if Some(object) != self.worn.weapon {
            return self.wield_to_apply(object, "cast");
        }
        self.print_message(WHERE_TO_HIT);
        let mut spot = self.hero.position;
        self.set_position_highlight(Some(display_grapple_positions), Some(can_grapple_location));
        if self.get_position(&mut spot, true, Some("the spot to hit")) < 0 {
            return ECMD_CANCEL;
        }
        let skill = self.wielded_weapon_skill_type();
        if self.distance_to_hero(spot.x, spot.y) > self.grapple_range() {
            self.print_message("Too far!");
            return ECMD_OK;
        } else if !self.vision.can_see_location(spot.x, spot.y) {
            self.you(CANT_SEE_SPOT);
            return ECMD_OK;
        } else if !self.vision.could_see(spot.x, spot.y) {
            self.you(CANT_REACH);
            return ECMD_OK;
        }
        let surface = self.surface(spot.x, spot.y);
        let mut to_hit = self.rng.below(5);
        if skill != P_NONE && self.skill_level(skill) >= P_SKILLED {
            let win = self.window.create_window(WindowKind::Menu);
            self.window.start_menu(win, MENU_BEHAVE_STANDARD);
            for text in [
                &format!("an object on the {surface}"),
                "a monster",
                &format!("the {surface}"),
            ] {
                self.add_choice(win, 0, text, MENU_ITEMFLAGS_NONE);
            }
            self.window.end_menu(win, Some("Aim for what?"));
            to_hit = self.rng.below(4);
            let picks = self.select_menu(win, PICK_ONE);
            if let Some(pick) = picks.as_ref().and_then(|p| p.first()) {
                let odds = if self.skill_level(skill) > P_SKILLED {
                    20
                } else {
                    2
                };
                if self.rng.below(odds) != 0 {
                    to_hit = pick.line as i32 + 1;
                }
            }
            self.destroy_window(win);
        }
        if to_hit == 2 || self.rng.below(2) == 0 {
            let n = self.rng.roll(2);
            self.hero_wipe_engraving(n);
        }
        match to_hit {
            1 => {
                let top = self.level.objects_at[crate::dungeon::level::cell_index(spot.x, spot.y)];
                if let Some(top) = top {
                    self.you(&format!("snag an object from the {surface}!"));
                    self.pickup_object(top, 1, false);
                    self.update_location(spot.x, spot.y);
                    return ECMD_TIME;
                }
            }
            2 | 3 => {
                if to_hit == 2 {
                    let Some(monster) = self.monster_at_position(spot.x, spot.y) else {
                        self.print_message("Nothing happens.");
                        return ECMD_TIME;
                    };
                    if self.grapple_monster(monster, object, spot) {
                        return ECMD_TIME;
                    }
                }
                let air = matches!(
                    self.terrain_at(spot.x, spot.y),
                    Terrain::Air | Terrain::Cloud
                );
                if air || self.is_pool(spot.x, spot.y) {
                    self.print_message_the(&format!("hook slices through the {surface}."));
                } else {
                    self.you(&format!("are yanked toward the {surface}!"));
                    let at = self.hero.position;
                    let (dx, dy) = ((spot.x - at.x).signum(), (spot.y - at.y).signum());
                    self.hurtle(dx.into(), dy.into(), 1, false);
                    self.spot_effects(true);
                }
                return ECMD_TIME;
            }
            4 if self.skill_level(skill) <= P_BASIC => {
                self.you("hook yourself!");
                let damage = self.rng.range(10, 10);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By("a grappling hook"));
                return ECMD_TIME;
            }
            _ => {}
        }
        self.print_message("Nothing happens.");
        ECMD_TIME
    }

    /// The grappling hook `hook` is thrown at `monster`, met at `at`; false if
    /// the hero is pulled towards it instead.
    /// C: apply.c:use_grapple()
    fn grapple_monster(&mut self, monster: MonsterId, hook: ObjectId, at: Coord) -> bool {
        self.projectile_position = at;
        let m = self.monsters.get(monster);
        self.not_on_head = (m.x, m.y) != (at.x, at.y);
        let t = self.monster_type_of(monster);
        let pulled_to = if t.is_very_small() && self.rng.below(4) == 0 {
            let hero = self.hero.position;
            self.nearby_position(hero.x, hero.y, NON_PM)
        } else {
            None
        };
        if pulled_to.is_none() && (t.is_big() || t.is_strong()) && self.rng.below(4) == 0 {
            return false;
        }
        let confirm = std::mem::replace(&mut self.flags.confirm, false);
        self.attack_is_stopped(monster, Some(hook));
        self.flags.confirm = confirm;
        self.check_dishonor(monster); // Despite fact there's no damage.
        if let Some(to) = pulled_to {
            let name = self.monster_name(monster);
            self.you(&format!("pull in {name}!"));
            self.monsters.get_mut(monster).undetected = false;
            self.relocate_monster_to(monster, to.x, to.y);
        } else {
            self.missile_meets_monster(monster, hook);
        }
        true
    }

    /// C: apply.c:calc_pole_range()
    fn polearm_range(&mut self) {
        // The same reach as a grappling hook's.
        self.loop_state.polearm_range = (4, self.grapple_range());
    }

    /// The monster last hit with a polearm, if it can be hit again.
    fn last_polearm_victim(&self) -> Option<MonsterId> {
        let (min_range, max_range) = self.loop_state.polearm_range;
        self.action_context.polearm.hit_monster.filter(|&m| {
            self.monsters.contains(m)
                && !self.monsters.get(m).is_dead()
                && self.senses_monster(m)
                && {
                    let m = self.monsters.get(m);
                    (min_range..=max_range).contains(&self.distance_to_hero(m.x, m.y))
                }
        })
    }

    /// Whether there is someone to hit with the wielded polearm.
    /// C: apply.c:could_pole_mon()
    pub(crate) fn could_hit_with_polearm(&mut self) -> bool {
        self.polearm_range();
        self.find_polearm_target().is_some() || self.last_polearm_victim().is_some()
    }

    /// The only spot with something to hit with a polearm, if there is
    /// just one.
    /// C: apply.c:find_poleable_mon()
    fn find_polearm_target(&self) -> Option<Coord> {
        let impaired = self.confusion() || self.stunned() || self.hallucination();
        let at = self.hero.position;
        let reach = integer_sqrt(self.loop_state.polearm_range.1) as i16;
        let mut found = None;
        for x in at.x - reach..=at.x + reach {
            for y in at.y - reach..=at.y + reach {
                if !get_valid_polearm_position(self, x, y) {
                    continue;
                }
                let glyph = self.glyph_at(x, y);
                if !impaired
                    && crate::display::glyph_is_monster(glyph)
                    && self.monster_at_position(x, y).is_some_and(|m| {
                        let m = self.monsters.get(m);
                        m.tameness != 0 || (m.peaceful && self.flags.confirm)
                    })
                {
                    continue;
                }
                if glyph_is_polearm_target(glyph) && (!glyph_is_statue(glyph) || impaired) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(Coord { x, y });
                }
            }
        }
        found
    }

    /// The hero hits from afar with polearm `object`: someone they pick, or
    /// `at_once` whom they can.
    /// C: apply.c:use_pole()
    /// C: apply.c:snickersnee_used_dist_attk()
    pub(crate) fn use_pole(&mut self, object: ObjectId, at_once: bool) -> i32 {
        if self.hero.swallowed {
            self.print_message(NOT_ENOUGH_ROOM);
            return ECMD_OK;
        }
        if Some(object) != self.worn.weapon {
            return self.wield_to_apply(object, "swing");
        }
        self.polearm_range();
        let (min_range, max_range) = self.loop_state.polearm_range;
        if !at_once {
            self.print_message(WHERE_TO_HIT);
        }
        // Failing that, the last one hit.
        let last = self.last_polearm_victim();
        let mut spot = self.find_polearm_target().unwrap_or_else(|| {
            last.map_or(self.hero.position, |m| {
                let m = self.monsters.get(m);
                Coord { x: m.x, y: m.y }
            })
        });
        if !at_once {
            self.set_position_highlight(
                Some(display_polearm_positions),
                Some(get_valid_polearm_position),
            );
            if self.get_position(&mut spot, true, Some("the spot to hit")) < 0 {
                return ECMD_CANCEL;
            }
        }
        let Coord { x, y } = spot;
        let glyph = self.glyph_at(x, y);
        if self.distance_to_hero(x, y) > max_range {
            self.print_message("Too far!");
            return ECMD_FAIL;
        } else if self.distance_to_hero(x, y) < min_range {
            self.print_message(if at_once && self.hero_at(x, y) {
                "Don't know what to hit."
            } else {
                "Too close!"
            });
            return ECMD_FAIL;
        } else if !self.vision.can_see_location(x, y) && !glyph_is_polearm_target(glyph) {
            self.you(CANT_SEE_SPOT);
            return ECMD_FAIL;
        } else if !self.vision.could_see(x, y) {
            self.you(CANT_REACH);
            return ECMD_FAIL;
        }
        self.action_context.polearm.hit_monster = None;
        self.projectile_position = spot;
        let mut free_hit = false;
        if let Some(monster) = self.monster_at_position(x, y) {
            if self.attack_is_stopped(monster, self.worn.weapon) {
                return if self.action_context.hero_moved {
                    ECMD_TIME
                } else {
                    ECMD_OK
                };
            }
            if self.overexertion() {
                return ECMD_TIME; // Burn nutrition; maybe pass out.
            }
            self.action_context.polearm.hit_monster = Some(monster);
            let snickersnee = self.wields_artifact(ART_SNICKERSNEE);
            if snickersnee && self.action_context.snickersnee_turn == self.moves {
                self.print_message_the("blade doesn't reach there!");
                return ECMD_FAIL;
            }
            self.check_dishonor(monster);
            let m = self.monsters.get(monster);
            self.not_on_head = (m.x, m.y) != (x, y);
            // Snickersnee allows one free hit from a distance per turn.
            if snickersnee {
                free_hit = true;
                self.action_context.snickersnee_turn = self.moves;
                if !self.deaf() {
                    self.print_message("Shkinng!");
                }
            }
            self.missile_meets_monster(monster, object);
        } else if glyph_is_statue(glyph) && self.object_kind_at(STATUE, x, y) {
            let trap = self
                .trap_at(spot)
                .filter(|&t| i32::from(self.level.traps[t].kind) == STATUE_TRAP);
            if trap.is_none_or(|t| self.statue_trap_goes_off(t, spot, false).is_none()) {
                self.print_message("Thump!  Your blow bounces harmlessly off the statue.");
                self.wake_monsters_near(x, y, 25);
            }
        } else {
            self.unmap_invisible(x, y);
            let terrain = self.terrain_at(x, y);
            if glyph_object(glyph) == BOULDER && self.object_kind_at(BOULDER, x, y) {
                self.print_message("Thump!  Your blow bounces harmlessly off the boulder.");
                self.wake_monsters_near(x, y, 25);
            } else if !self.accessible(x, y) || terrain.is_furniture() {
                let what = if matches!(terrain, Terrain::Stone | Terrain::SecretCorridor) {
                    "stone".to_owned()
                } else if glyph_is_map_symbol(glyph) {
                    let symbol = &crate::tables::DEFSYMS[glyph_map_symbol(glyph) as usize];
                    self.the(symbol.explanation.unwrap_or(""))
                } else {
                    "an unknown obstacle".to_owned()
                };
                self.you(&format!("uselessly attack {what}."));
            } else {
                self.you("miss; there is no one there to hit.");
            }
        }
        self.hero_wipe_engraving(2);
        if free_hit { ECMD_OK } else { ECMD_TIME }
    }

    /// Makes monsters appear from bag `bag`, perhaps by `tipping` it: how many,
    /// and how many of them the hero sees.
    /// C: makemon.c:bagotricks()
    pub fn use_bag_of_tricks(&mut self, bag: ObjectId, tipping: bool) -> (i32, i32) {
        let o = self.objects.get(bag);
        if o.special < 1 {
            let empty = tipping && o.contents_known;
            let (description_known, object_type) = (o.description_known, o.kind);
            self.print_message(if empty {
                "It's empty."
            } else {
                "Nothing happens."
            });
            if description_known && self.object_types.types[object_type as usize].name_known {
                self.objects.get_mut(bag).contents_known = true;
                self.update_inventory();
            }
            return (0, 0);
        }
        if tipping {
            // Without a usage fee.
            self.objects.get_mut(bag).special -= 1;
            if self.objects.get(bag).known {
                self.update_inventory();
            }
        } else {
            self.consume_object_charge(bag);
        }
        let mut created_count = 1;
        if self.rng.below(23) == 0 {
            created_count += self.rng.roll(7);
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let (mut made, mut seen) = (0, 0);
        for _ in 0..created_count {
            let Some(monster) = self.make_monster(None, x, y, 0) else {
                continue;
            };
            made += 1;
            let undisguised = matches!(
                self.monsters.get(monster).appearance_kind(),
                crate::monster::creation::APPEARANCE_NOTHING
                    | crate::monster::creation::APPEARANCE_MONSTER
            );
            if (undisguised && self.can_see_monster(monster)) || self.senses_monster(monster) {
                seen += 1;
            }
        }
        if seen != 0 {
            if self.objects.get(bag).description_known {
                self.make_known(BAG_OF_TRICKS);
                self.update_inventory();
            }
        } else if !tipping {
            self.print_message(if made == 0 {
                "Nothing happens."
            } else {
                "Nothing seems to happen."
            });
        }
        (made, seen)
    }

    /// Pours something out of horn `horn`, into `target` if `tipping`
    /// into a box: how many things.
    /// C: mkobj.c:hornoplenty()
    /// C: mkobj.c:fixup_oil()
    pub fn use_horn_of_plenty(
        &mut self,
        horn: ObjectId,
        tipping: bool,
        target: Option<ObjectId>,
    ) -> i32 {
        if self.objects.get(horn).special < 1 {
            self.print_message("Nothing happens.");
            if !self.objects.get(horn).contents_known {
                self.objects.get_mut(horn).contents_known = true;
                self.update_inventory();
            }
            return 0;
        }
        self.consume_object_charge(horn);
        let (object, what) = if self.rng.below(13) == 0 {
            let object = self.make_random_object(POTION_CLASS, false);
            let object_type = self.objects.get(object).kind;
            if self.object_types.types[object_type as usize].magic {
                let object_type = loop {
                    let object_type = self.random_type_in_range(POT_BOOZE, POT_WATER);
                    if object_type != POT_SICKNESS {
                        break object_type;
                    }
                };
                let o = self.objects.get_mut(object);
                o.kind = object_type;
                if object_type == POT_OIL {
                    const MAX_OIL_IN_FLASK: i64 = 400;
                    o.age = MAX_OIL_IN_FLASK;
                }
            }
            let many = self.objects.get(object).quantity > 1;
            (object, if many { "Some potions" } else { "A potion" })
        } else {
            let object = self.make_random_object(FOOD_CLASS, false);
            if self.objects.get(object).kind == FOOD_RATION && self.rng.below(7) == 0 {
                self.objects.get_mut(object).kind = LUMP_OF_ROYAL_JELLY;
            }
            (object, "Some food")
        };
        let spill = verb_tense(Some(what), "spill");
        self.print_message(&format!("{what} {spill} out."));
        let h = self.objects.get(horn);
        let (blessed, cursed, description_known) = (h.blessed, h.cursed, h.description_known);
        let o = self.objects.get_mut(object);
        o.blessed = blessed;
        o.cursed = cursed;
        let weight = self.weight(object) as u32;
        self.objects.get_mut(object).weight = weight;
        // Using a shop's horn of plenty entails a usage fee and also confers
        // ownership of the created item to the shopkeeper.
        if self.objects.get(horn).unpaid {
            self.add_to_bill(object, false, false, tipping);
        }
        // Its price is not to be part of its name in the next message.
        self.instance_flags.suppress_price += 1;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if !tipping {
            let hero_level = self.hero.level;
            let terrain = self.terrain_at(x, y);
            let away = self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water")
                || terrain < Terrain::IronBars
                || terrain >= Terrain::Ice;
            let name = self.object_name_with_verb(object, Some("slip"));
            let name = self.the_upper(&name);
            let where_ = if self.hero.swallowed {
                "out of your reach"
            } else if away {
                "away from you"
            } else {
                "to the floor"
            };
            self.hold_another_object(object, Some(&format!("Oops!  {name} {where_}!")), None);
        } else if let Some(target) = target {
            self.add_to_container(target, object);
            let weight = self.weight(target) as u32;
            self.objects.get_mut(target).weight = weight;
            if self.carried(target) {
                self.encumbrance_message();
                self.update_inventory();
            }
        } else if !self.can_reach_floor(true) {
            self.hit_floor(object, true);
        } else {
            if self.terrain_at(x, y) == Terrain::Altar {
                self.altar_object(object);
            } else {
                let name = self.full_object_name_capitalized(object);
                let drop = self.object_tense(object, "drop");
                let floor = self.surface(x, y);
                self.print_message(&format!("{name} {drop} to the {floor}."));
            }
            self.drop_free(object, false);
        }
        self.instance_flags.suppress_price -= 1;
        if description_known {
            self.make_known(HORN_OF_PLENTY);
        }
        1
    }

    /// C: apply.c:use_grease()
    fn use_grease(&mut self, object: ObjectId) -> i32 {
        let slips = |g: &mut Game| {
            let name = g.the_object_with_verb(object, Some("slip"));
            let what = g.fingers_or_gloves(false);
            g.print_message(&format!("{name} from your {what}."));
            g.drop_carried(object);
            ECMD_TIME
        };
        if self.glib() {
            return slips(self);
        }
        let o = self.objects.get(object);
        let (special, cursed, known) = (o.special, o.cursed, o.known);
        if special > 0 {
            if (cursed || self.fumbling()) && self.rng.below(2) == 0 {
                self.consume_object_charge(object);
                return slips(self);
            }
            let Some(chosen) = self.get_object("grease", grease_ok, false, true) else {
                return ECMD_CANCEL;
            };
            if let Chosen::Object(o) = chosen
                && self.refuse_inaccessible(o, "grease")
            {
                return ECMD_OK;
            }
            self.consume_object_charge(object);
            let old_slippery = self.intrinsic_timeout_of(GLIB);
            match chosen {
                Chosen::Object(o) => {
                    let name = self.your_object_name(o);
                    self.you(&format!("cover {name} with a thick layer of grease."));
                    self.objects.get_mut(o).greased = true;
                    if cursed && !self.creature_type(Creature::Hero).has_no_hands() {
                        let n = self.rng.range(6, 10);
                        self.make_glib(old_slippery + i64::from(n));
                        let what = self.fingers_or_gloves(true);
                        self.print_message(&format!(
                            "Some of the grease gets all over your {what}."
                        ));
                    }
                }
                Chosen::Hands => {
                    let n = self.rng.range(11, 5);
                    self.make_glib(old_slippery + i64::from(n));
                    let what = self.fingers_or_gloves(true);
                    self.you(&format!("coat your {what} with grease."));
                }
            }
        } else if known {
            let name = self.the_object_with_verb(object, Some("are"));
            self.print_message(&format!("{name} empty."));
        } else {
            let name = self.the_object_with_verb(object, Some("seem"));
            self.print_message(&format!("{name} to be empty."));
        }
        self.update_inventory();
        ECMD_TIME
    }

    /// Rubs something on stone `stone`.
    /// C: apply.c:use_stone()
    /// C macro: obj.h:is_flimsy()
    fn use_stone(&mut self, stone: ObjectId) -> i32 {
        const SCRITCH: &str = "\"scritch, scritch\"";
        if !self.blind() {
            self.observe_object(stone);
        }
        let t = self.objects.get(stone);
        let touchstone = t.kind == TOUCHSTONE;
        let (blessed, cursed) = (t.blessed, t.cursed);
        let known = touchstone
            && t.description_known
            && self.object_types.types[TOUCHSTONE as usize].name_known;
        let stones = format!("stone{}", plural_suffix(t.quantity));
        let ok = if known {
            touchstone_ok
        } else {
            crate::action::stairs_and_dropping::any_object_ok
        };
        let Some(Chosen::Object(object)) =
            self.get_object(&format!("rub on the {stones}"), ok, false, true)
        else {
            return ECMD_CANCEL;
        };
        let o = self.objects.get(object);
        let (object_type, class, quantity, object_known) = (o.kind, o.class, o.quantity, o.known);
        if object == stone && quantity == 1 {
            let name = self.object_name(object);
            let name = self.the(&name);
            self.you_cant(&format!("rub {name} on itself."));
            return ECMD_OK;
        }
        if touchstone
            && cursed
            && class == GEM_CLASS
            && !is_gray_stone(object_type)
            && !self.object_resists(object, 80, 100)
        {
            if self.blind() {
                self.you_feel("something shatter.");
            } else if self.hallucination() {
                self.print_message("Oh, wow, look at the pretty shards.");
            } else {
                let name = self.object_name(object);
                let name = self.the(&name);
                let one = if quantity > 1 { "one of " } else { "" };
                self.print_message(&format!("A sharp crack shatters {one}{name}."));
            }
            self.use_up(object);
            return ECMD_TIME;
        }
        if self.blind() {
            self.print_message(SCRITCH);
            return ECMD_TIME;
        } else if self.hallucination() {
            self.print_message("Oh wow, man: Fractals!");
            return ECMD_TIME;
        }
        let object_class = self.object_types.types[object_type as usize];
        let color = OBJ_COLORS[object_class.color as usize];
        let gemmy = class == GEM_CLASS
            || (class == RING_CLASS && matches!(object_class.material, GEMSTONE | MINERAL));
        let (scratch, streak) = if gemmy {
            if !touchstone {
                (true, Some(color))
            } else if class == GEM_CLASS
                && (blessed
                    || (!cursed
                        && (self.role.species == PM_ARCHEOLOGIST || self.race.species == PM_GNOME)))
            {
                self.make_known(TOUCHSTONE);
                self.make_known(object_type);
                self.print_inventory_item("", object, 0);
                return ECMD_TIME;
            } else if object_class.material == GLASS {
                (true, None)
            } else {
                (false, Some(color))
            }
        } else {
            match object_class.material {
                CLOTH => {
                    let name = self.the_object_with_verb(stone, Some("look"));
                    self.print_message(&format!("{name} a little more polished now."));
                    return ECMD_TIME;
                }
                LIQUID => {
                    if object_known {
                        let name = self.the_object_with_verb(stone, Some("are"));
                        self.print_message(&format!("{name} a little wetter now."));
                    } else {
                        self.you("must think this is a wetstone, do you?");
                    }
                    return ECMD_TIME;
                }
                WAX => (false, Some("waxy")),
                WOOD => (false, Some("wooden")),
                GOLD => (true, Some("golden")),
                SILVER => (true, Some("silvery")),
                m if m <= LEATHER || object_type == RUBBER_HOSE => (false, Some(color)),
                _ => (!touchstone, None),
            }
        };
        match (scratch, streak) {
            (true, Some(color)) => {
                self.you(&format!("make {color} scratch marks on the {stones}."));
            }
            (true, None) => self.you(&format!("make scratch marks on the {stones}.")),
            (false, Some(color)) => self.you_see(&format!("{color} streaks on the {stones}.")),
            (false, None) => self.print_message(SCRITCH),
        }
        ECMD_TIME
    }

    /// C: apply.c:use_tinning_kit()
    fn use_tinning_kit(&mut self, object: ObjectId) {
        const HOMEMADE_TIN: i32 = 1;
        if self.objects.get(object).special <= 0 {
            self.you("seem to be out of tins.");
            return;
        }
        let Some(corpse) = self.floor_food("tin") else {
            return;
        };
        let c = self.objects.get(corpse);
        let corpse_species = c.corpse_species;
        if c.nutrition_left != 0 {
            self.you("cannot tin something which is partly eaten.");
            return;
        }
        if self.hand_is_petrified_by(corpse) {
            let name = an(&self.object_name_with_corpse(corpse));
            if self.becomes_golem_when_stoned(Creature::Hero) {
                self.you(&format!("tin {name} without wearing gloves."));
            } else {
                self.print_message(&format!(
                    "Tinning {name} without wearing gloves is a fatal mistake..."
                ));
            }
            self.petrify_hero(&format!("trying to tin {name} without gloves"));
        }
        let monster_type = &self.monster_types[corpse_species as usize];
        if monster_type.is_rider() {
            if self.revive_corpse(corpse) {
                self.verbalize("Yes...  But War does not preserve its enemies...");
            } else {
                self.print_message_the("corpse evades your grasp.");
            }
            return;
        }
        if monster_type.corpse_nutrition == 0 {
            self.print_message("That's too insubstantial to tin.");
            return;
        }
        self.consume_object_charge(object);
        let can = self.make_object(TIN, false, false);
        let kit = self.objects.get(object);
        let (cursed, blessed) = (kit.cursed, kit.blessed);
        let o = self.objects.get_mut(can);
        o.corpse_species = corpse_species;
        o.cursed = cursed;
        o.blessed = blessed;
        let weight = self.weight(can) as u32;
        let o = self.objects.get_mut(can);
        o.weight = weight;
        o.known = true;
        self.set_tin_variety(can, HOMEMADE_TIN);
        let carried = self.carried(corpse);
        let o = self.objects.get(corpse);
        let (unpaid, free, x, y) = (o.unpaid, o.no_charge, o.x, o.y);
        if if carried {
            unpaid
        } else {
            !free && self.is_costly_spot(x, y)
        } {
            self.verbalize("You tin it, you bought it!");
        }
        if carried {
            self.use_up(corpse);
        } else {
            self.use_up_count(corpse, 1);
        }
        let name = self.full_object_name(can);
        let msg = format!("You make, but cannot pick up, {name}.");
        self.hold_another_object(can, Some(&msg), None);
    }

    /// C: apply.c:use_whistle()
    /// C: mondata.c:can_blow()
    fn use_whistle(&mut self, object: ObjectId) {
        let cursed = self.objects.get(object).cursed;
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.you("are incapable of using the whistle.");
        } else if self.underwater() {
            let name = self.your_object_name(object);
            self.you(&format!("blow bubbles through {name}."));
        } else {
            if self.deaf() {
                let nose = self.body_part(NOSE);
                self.you_feel(&format!("rushing air tickle your {nose}."));
            } else {
                let how = if cursed { "shrill" } else { "high" };
                self.you(&format!("produce a {how} whistling sound."));
            }
            self.wake_nearby_monsters(true);
            if cursed {
                self.summon_vault_guard();
            }
        }
    }

    /// C: apply.c:use_magic_whistle()
    fn use_magic_whistle(&mut self, object: ObjectId) {
        let very = self.underwater();
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.you("are incapable of using the whistle.");
        } else if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            let very = if very { "very " } else { "" };
            let what = if self.deaf() {
                "frequency vibration"
            } else {
                "pitched humming noise"
            };
            self.you(&format!("produce a {very}high-{what}."));
            self.wake_nearby_monsters(true);
            if self.rng.below(2) == 0 && !self.no_teleport_level_for_hero() {
                self.teleport_to_random_pet();
            }
        } else {
            let deaf = self.deaf();
            let how = if self.hallucination() {
                "normal"
            } else if very && !deaf {
                "strange, high-pitched"
            } else {
                "strange"
            };
            self.you(&if deaf {
                format!("produce a {how}, sharp vibration.")
            } else {
                format!("produce a {how} whistling sound.")
            });
            self.whistle_brings_pets(object);
        }
    }

    /// C: apply.c:use_stethoscope()
    fn use_stethoscope(&mut self, object: ObjectId) -> i32 {
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let interferes = engulfer.filter(|&m| self.monster_type_of(m).is_whirly());
        let odds = if self.role.species == PM_HEALER {
            10
        } else {
            3
        };
        let interferes = interferes.filter(|_| self.rng.below(odds) == 0);
        if self.creature_type(Creature::Hero).has_no_hands() {
            self.you("have no hands!");
            return ECMD_OK;
        }
        if self.deaf() {
            self.you_cant("hear anything!");
            return ECMD_OK;
        }
        if !self.freehand() {
            let hand = self.body_part(HAND);
            self.you(&format!("have no free {hand}."));
            return ECMD_OK;
        }
        if !self.get_direction(None) {
            return ECMD_CANCEL;
        }
        let mut result =
            if self.loop_state.hero_sequence == self.action_context.stethoscope_sequence {
                ECMD_TIME
            } else {
                ECMD_OK
            };
        self.action_context.stethoscope_sequence = self.loop_state.hero_sequence;
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let dz = self.hero.dz;
        // Tentative, reset below.
        self.projectile_position = self.hero.position;
        self.not_on_head = engulfer.is_some();
        if let Some(steed) = self.hero.steed.filter(|_| dz > 0) {
            self.report_monster_status(steed);
            return result;
        }
        if let Some(engulfer) = engulfer
            && (self.hero.dx, self.hero.dy, dz) != (0, 0, 0)
        {
            self.report_monster_status(engulfer);
            return result;
        }
        if let Some(engulfer) = interferes {
            let name = self.monster_name_upper(engulfer);
            self.print_message(&format!("{name} interferes."));
            self.report_monster_status(engulfer);
            return result;
        }
        if dz != 0 {
            if self.underwater() {
                self.you_hear("faint splashing.");
            } else if dz < 0 {
                let ceiling = self.ceiling(hero_x, hero_y);
                self.you_cant(&format!("reach the {ceiling}."));
            } else if !self.can_reach_floor(true) {
                self.cant_reach_floor(hero_x, hero_y, true, false);
            } else if self.its_dead(hero_x, hero_y, &mut result) {
                // It has said so.
            } else if self.topology.is_named(self.hero.level, "castle") {
                self.you_hear("the crackling of hellfire.");
            } else {
                let floor = self.surface(hero_x, hero_y);
                self.print_message_the(&format!("{floor} seems healthy enough."));
            }
            return result;
        }
        if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            self.you_hear("your heart beat.");
            return result;
        }
        self.confused_direction(false);
        if (self.hero.dx, self.hero.dy) == (0, 0) {
            self.report_hero_status();
            return result;
        }
        let (target_x, target_y) = (hero_x + self.hero.dx as i16, hero_y + self.hero.dy as i16);
        if !crate::dungeon::teleport::is_on_map(target_x, target_y) {
            self.you_hear("a faint typing noise.");
            return ECMD_OK;
        }
        if let Some(monster) = self.monster_at_position(target_x, target_y) {
            self.listen_to_monster(monster, target_x, target_y);
            return result;
        }
        if self.unmap_invisible(target_x, target_y) {
            self.print_message_the("invisible monster must have moved.");
        }
        let at = Coord {
            x: target_x,
            y: target_y,
        };
        match self.terrain_at(target_x, target_y) {
            Terrain::SecretDoor => {
                self.you_hear("a hollow sound.  This must be a secret door!");
                self.secret_door_to_door(at);
                self.recalculate_block_point(target_x, target_y);
                self.feel_or_update_location(target_x, target_y);
                return result;
            }
            Terrain::SecretCorridor => {
                self.you_hear("a hollow sound.  This must be a secret passage!");
                let cell = self.level.cell_mut(at).expect("on the map");
                cell.terrain = Terrain::Corridor;
                cell.door_flags = 0;
                self.unblock_point(target_x, target_y);
                self.feel_or_update_location(target_x, target_y);
                return result;
            }
            _ => {}
        }
        if !self.its_dead(target_x, target_y, &mut result) {
            self.you("hear nothing special.");
        }
        result
    }

    /// Whether there is a corpse or statue to listen to at (`target_x`, `target_y`),
    /// which the hero does.
    /// C: apply.c:its_dead()
    fn its_dead(&mut self, target_x: i16, target_y: i16, result: &mut i32) -> bool {
        let pile = self.objects.next_here_chain(
            self.level.objects_at[crate::dungeon::level::cell_index(target_x, target_y)],
        );
        let reaches = self.can_reach_floor(true);
        let tiny = |g: &Game, o: ObjectId| {
            g.monster_types[g.objects.get(o).corpse_species as usize].size == MZ_TINY
        };
        // Whichever is on top.
        let top = pile.iter().position(|&o| match self.objects.get(o).kind {
            CORPSE => reaches,
            STATUE => reaches || !tiny(self, o),
            _ => false,
        });
        let Some(top) = top else {
            return false;
        };
        let object = pile[top];
        let o = self.objects.get(object);
        let (corpse_species, quantity) = (o.corpse_species, o.quantity);
        let is_corpse = o.kind == CORPSE;
        let corpses: Vec<ObjectId> = pile[top..]
            .iter()
            .copied()
            .filter(|&o| self.objects.get(o).kind == CORPSE)
            .collect();
        let one = quantity == 1 && corpses.len() == 1;
        let here = self.hero_at(target_x, target_y);
        let monster_type = &self.monster_types[corpse_species as usize];
        let healer = self.role.species == PM_HEALER;
        if self.hallucination() {
            let who = if !is_corpse {
                "You're both stoned"
            } else if !one {
                "They're dead"
            } else if monster_type.is_female() {
                "She's dead"
            } else if monster_type.is_male() {
                "He's dead"
            } else {
                "It's dead"
            };
            self.you_hear(&format!("a voice say, \"{who}, Jim.\""));
            *result = ECMD_TIME;
        } else if is_corpse {
            let glyph = self.object_to_glyph(object);
            if self.blind() && self.glyph_at(target_x, target_y) != glyph {
                self.map_object(object, true);
            }
            let reviver = healer
                && corpses
                    .iter()
                    .any(|&o| self.peek_timer(REVIVE_MON, TimerArg::Object(o)) != 0);
            let that = match (one, here) {
                (true, true) => "this",
                (true, false) => "that",
                (false, true) => "these",
                (false, false) => "those",
            };
            let (s, are) = if one { ("", "is") } else { ("s", "are") };
            let mostly = if reviver { " mostly" } else { "" };
            self.you(&format!(
                "determine that {that} unfortunate being{s} {are}{mostly} dead."
            ));
        } else {
            let what = if self.blind() {
                let that = if here { "This" } else { "That" };
                let kind = if monster_type.humanoid() {
                    "person"
                } else {
                    "creature"
                };
                format!("{that} {kind}")
            } else {
                let is_proper_name = monster_type.type_is_proper_name();
                let name = self.object_monster_name(object);
                if is_proper_name {
                    name.to_owned()
                } else {
                    self.the_upper(name)
                }
            };
            let trapped = self
                .trap_at(Coord {
                    x: target_x,
                    y: target_y,
                })
                .is_some_and(|t| i32::from(self.level.traps[t].kind) == STATUE_TRAP);
            let how = if healer && trapped {
                "extraordinary"
            } else if healer && self.objects.get(object).contents.is_some() {
                "remarkable"
            } else {
                "fine"
            };
            self.print_message(&format!("{what} is in {how} health for a statue."));
        }
        true
    }

    /// C: apply.c:use_mirror()
    fn use_mirror(&mut self, object: ObjectId) -> i32 {
        if !self.get_direction(None) {
            return ECMD_CANCEL;
        }
        let hero_sees_it = !self.blind() && (!self.invisible() || self.see_invisible());
        let visage = self.beautiful();
        let mirror = self.simple_object_names(object);
        if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            if self.blind() {
                self.print_message("Nothing seems to happen.");
            } else {
                self.print_message_the(&format!("{mirror} fogs up and doesn't reflect!"));
            }
            return ECMD_TIME;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy, dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        if (dx, dy, dz) == (0, 0, 0) {
            if !hero_sees_it {
                let face = self.body_part(FACE);
                self.you_cant(&format!("see your {visage} {face}."));
            } else if self.hero.current_species == PM_FLOATING_EYE {
                self.gaze_at_own_reflection(&mirror);
            } else if self.monster_types[self.hero.current_species as usize].is_vampire()
                || self.hero_is_shifted_vampire()
            {
                self.you("don't have a reflection.");
            } else if self.hero.current_species == PM_UMBER_HULK {
                self.print_message("Huh?  That doesn't look like you!");
                let turns = self.hero.properties[CONFUSION].intrinsic;
                let turns = turns + i64::from(self.rng.dice(3, 4));
                self.make_confused(turns, false);
            } else if self.hallucination() {
                let color = self.hallucination_color(None);
                self.you(&format!("look {color}."));
            } else if self.hero.properties[SICK].intrinsic != 0 {
                self.you("look peaked.");
            } else if self.hero.hunger_state >= WEAK {
                self.you("look undernourished.");
            } else if self.hero_polymorphed() {
                let form = an(self.hero_form_name());
                self.you(&format!("look like {form}."));
            } else {
                self.you(&format!("look as {visage} as ever."));
            }
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            if hero_sees_it {
                let whose = crate::monster::death::possessive(&self.monster_name(engulfer));
                let stomach =
                    self.monster_body_part(engulfer, crate::object::names::body_parts::STOMACH);
                self.you(&format!("reflect {whose} {stomach}."));
            }
        } else if self.underwater() {
            if hero_sees_it {
                self.you(if self.hallucination() {
                    "give the fish a chance to fix their makeup."
                } else {
                    "reflect the murky water."
                });
            }
        } else if dz != 0 {
            if hero_sees_it {
                let what = if dz > 0 {
                    self.surface(hero_x, hero_y)
                } else {
                    self.ceiling(hero_x, hero_y)
                };
                self.you(&format!("reflect the {what}."));
            }
        } else {
            self.mirror_faces_monster(object, &mirror);
        }
        ECMD_TIME
    }

    /// A floating eye hero gazes at itself.
    /// C: apply.c:use_mirror()
    fn gaze_at_own_reflection(&mut self, mirror: &str) {
        if self.hero.properties[FREE_ACTION].extrinsic != 0 {
            self.you("stiffen momentarily under your gaze.");
            return;
        }
        let hallucinating = self.hallucination();
        self.print_message(&if hallucinating {
            format!("Yow!  The {mirror} stares back!")
        } else {
            "Yikes!  You've frozen yourself!".to_owned()
        });
        if !hallucinating || self.rng.below(4) == 0 {
            let turns = self.rng.roll(30 + 6 - self.hero.experience_level);
            self.set_multi_turn(-turns);
            self.loop_state.multi_reason = Some("gazing into a mirror".to_owned());
        }
        self.loop_state.can_move_message = None; // "You can move again."
    }

    /// C: apply.c:use_camera()
    fn use_camera(&mut self, object: ObjectId) -> i32 {
        if self.underwater() {
            self.print_message("Using your camera underwater would void the warranty.");
            return ECMD_OK;
        }
        if !self.get_direction(None) {
            return ECMD_CANCEL;
        }
        if self.objects.get(object).special <= 0 {
            self.print_message("Nothing happens.");
            return ECMD_TIME;
        }
        self.consume_object_charge(object);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let dz = self.hero.dz;
        if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            self.zap_yourself(object, true);
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let whose = crate::monster::death::possessive(&self.monster_name(engulfer));
            let stomach =
                self.monster_body_part(engulfer, crate::object::names::body_parts::STOMACH);
            self.you(&format!("take a picture of {whose} {stomach}."));
        } else if dz != 0 {
            let what = if dz > 0 {
                self.surface(hero_x, hero_y)
            } else {
                self.ceiling(hero_x, hero_y)
            };
            self.you(&format!("take a picture of the {what}."));
        } else if (self.hero.dx, self.hero.dy) == (0, 0) {
            self.zap_yourself(object, true);
        } else {
            self.camera_flashes(object);
        }
        ECMD_TIME
    }

    /// C: apply.c:use_bell()
    fn use_bell(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let cursed = o.cursed;
        let is_relic = o.kind == BELL_OF_OPENING;
        let ordinary = !is_relic || o.special == 0;
        let at = self.hero.position;
        let invoking = is_relic
            && self.is_invocation_spot(at.x, at.y)
            && self.stairway_at(at.x, at.y).is_none();
        let name = self.object_name(object);
        let name = self.the(&name);
        self.you(&format!("ring {name}."));
        if self.underwater() || (self.hero.swallowed && ordinary) {
            self.print_message("But the sound is muffled.");
            return;
        }
        if invoking && ordinary {
            // Needs to be recharged...
            self.print_message("But it makes no sound.");
            self.learn_bell_of_opening(object); // Help player figure out why.
            return;
        }
        if !ordinary {
            self.ring_bell_of_opening(object);
            return;
        }
        const G_GONE: u8 = 0x03;
        let nymphs = [PM_WOOD_NYMPH, PM_WATER_NYMPH, PM_MOUNTAIN_NYMPH];
        if cursed
            && self.rng.below(4) == 0
            && nymphs
                .iter()
                .all(|&n| self.monster_vitals[n as usize].flags & G_GONE == 0)
        {
            let species = self.random_species_of_class(S_NYMPH, 0);
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            let nymph = self.make_monster(species, x, y, NO_MINVENT | MM_NOMSG);
            if let Some(nymph) = nymph {
                let name = self.a_monster_name(nymph);
                self.you(&format!("summon {name}!"));
                if !self.object_resists(object, 93, 100) {
                    let what = self.the_object_with_verb(object, Some("have"));
                    self.print_message(&format!("{what} shattered!"));
                    self.use_up(object);
                } else {
                    match self.rng.below(3) {
                        1 => self.monster_changes_speed(nymph, 2, None, false),
                        2 => {
                            // No explanation; it just happens...
                            self.loop_state.can_move_message = Some(String::new());
                            self.loop_state.multi_reason = None;
                            let turns = self.rng.roll(2);
                            self.set_multi_turn(-turns);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.wake_nearby_monsters(true);
    }

    /// C: apply.c:use_candelabrum()
    fn use_candelabrum(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (special, cursed, lit) = (o.special, o.cursed, o.lit);
        let s = if special == 1 { "candle" } else { "candles" };
        let blind = self.blind();
        if lit {
            self.you(&format!("snuff the {s}."));
            self.end_burn(object, true);
            return;
        }
        if special <= 0 {
            let name = self.object_name(object);
            self.print_message(&format!("This {name} has no {s}."));
            let candles = self
                .objects
                .object_chain(self.inventory)
                .into_iter()
                .any(|o| Game::is_candle(self.objects.get(o).kind));
            if candles {
                let name = self.object_name(object);
                self.print_message(&format!(
                    "To attach candles, apply them instead of the {name}."
                ));
            }
            return;
        }
        if self.underwater() {
            self.you("cannot make fire under water.");
            return;
        }
        if self.hero.swallowed || cursed {
            if !blind {
                let flicker = verb_tense(Some(s), "flicker");
                let die = verb_tense(Some(s), "die");
                self.print_message_the(&format!("{s} {flicker} for a moment, then {die}."));
            }
            return;
        }
        let name = self.object_name(object);
        if special < 7 {
            let are = verb_tense(Some(s), "are");
            let name = self.the(&name);
            self.print_message(&format!("There {are} only {special} {s} in {name}."));
            if !blind {
                let lit = if special == 1 { "It is" } else { "They are" };
                let shines = self.the_object_with_verb(object, Some("shine"));
                self.print_message(&format!("{lit} lit.  {shines} dimly."));
            }
        } else {
            let name = self.the_upper(&name);
            let end = if blind { "." } else { " brightly!" };
            self.print_message(&format!("{name}'s {s} burn{end}"));
        }
        let here = self.hero.position;
        if self.level.invocation_position != Some(here)
            || self.stairway_at(here.x, here.y).is_some()
        {
            let are = verb_tense(Some(s), "are");
            self.print_message_the(&format!("{s} {are} being rapidly consumed!"));
            // An age of 0 would make the candelabrum impossible to refill.
            let o = self.objects.get_mut(object);
            o.age = (o.age + 1) / 2;
        } else {
            if special == 7 {
                let radiates =
                    self.the_object_with_verb(object, Some(if blind { "radiate" } else { "glow" }));
                self.print_message(&if blind {
                    format!("{radiates} a strange warmth!")
                } else {
                    format!("{radiates} with a strange light!")
                });
            }
            self.objects.get_mut(object).known = true;
        }
        self.begin_burn(object, false);
    }

    /// Lights candles `object`, or attaches them to a candelabrum.
    /// C: apply.c:use_candle()
    fn use_candle(&mut self, object: ObjectId) {
        if self.hero.swallowed {
            self.you("don't have enough elbow-room to maneuver.");
            return;
        }
        let holder = self
            .carrying(CANDELABRUM_OF_INVOCATION)
            .filter(|&c| self.objects.get(c).special != 7);
        let Some(holder) = holder else {
            self.use_lamp(object);
            return;
        };
        let name = self.your_object_name(object);
        let to = self.your_object_name(holder);
        if self.y_n(&format!("Attach {name} to {to}?")) == b'n' {
            self.use_lamp(object);
            return;
        }
        let special = i64::from(self.objects.get(holder).special);
        let object = if special + self.objects.get(object).quantity > 7 {
            self.split_object(object, 7 - special)
        } else {
            object
        };
        let lamp_was_lit = self.objects.get(object).lit;
        if lamp_was_lit {
            // So that its age is right.
            self.end_burn(object, true);
        }
        let o = self.objects.get(object);
        let (quantity, age) = (o.quantity, o.age);
        let s = if quantity == 1 { "candle" } else { "candles" };
        let more = if special == 0 { "" } else { " more" };
        let name = self.object_name(holder);
        let the = self.the(&name);
        self.you(&format!("attach {quantity}{more} {s} to {the}."));
        let h = self.objects.get_mut(holder);
        if special == 0 || h.age > age {
            h.age = age;
        }
        h.special += quantity as i8;
        let (lit, full) = (h.lit, h.special == 7);
        if lit && !lamp_was_lit {
            let ignite = verb_tense(Some(s), "ignite");
            self.print_message_the(&format!("new {s} magically {ignite}!"));
        } else if !lit && lamp_was_lit {
            let go = if quantity > 1 { "They go" } else { "It goes" };
            self.print_message(&format!("{go} out."));
        }
        if quantity < 7 && full {
            let name = self.object_name(holder);
            let the = self.the_upper(&name);
            let lit = if lit { " lit" } else { "" };
            self.print_message(&format!("{the} now has seven{lit} candles attached."));
        }
        if lit {
            self.object_merge_light_sources(holder, holder);
        }
        self.use_up_all(object);
        let weight = self.weight(holder) as u32;
        self.objects.get_mut(holder).weight = weight;
        self.update_inventory();
    }

    /// Lights potion of oil `object`, or puts it out.
    /// C: apply.c:light_cocktail()
    fn light_cocktail(&mut self, object: ObjectId) {
        if self.hero.swallowed {
            self.you("don't have enough elbow-room to maneuver.");
            return;
        }
        if self.objects.get(object).lit {
            self.you("snuff the lit potion.");
            self.end_burn(object, true);
            if self.objects.get(object).worn_mask == 0 {
                // It may merge again.
                self.remove_from_inventory(object);
                self.add_to_inventory(object);
            }
            return;
        }
        if self.underwater() {
            self.print_message("There is not enough oxygen to sustain a fire.");
            return;
        }
        let split = self.objects.get(object).quantity > 1;
        let object = if split {
            self.split_object(object, 1)
        } else {
            object
        };
        let your = self.shopkeeper_your(object);
        let is_dim = if self.blind() {
            ""
        } else {
            "  It gives off a dim light."
        };
        self.you(&format!("light {your}potion.{is_dim}"));
        let hero = self.hero.position;
        if self.objects.get(object).unpaid && self.is_costly_spot(hero.x, hero.y) {
            // Normally, we shouldn't both partially and fully charge for an
            // item, but (Yendorian Fuel) Taxes are inevitable...
            self.charge_for_use(object, false);
            self.verbalize("That's in addition to the cost of the potion, of course.");
            self.bill_dummy_object(object);
        }
        self.make_known(POT_OIL);
        self.begin_burn(object, false);
        if split {
            self.extract_object(object);
            self.objects.get_mut(object).no_merge = true;
            let name = self.full_object_name(object);
            let held = self.hold_another_object(object, Some(&format!("You drop {name}!")), None);
            if let Some(object) = held {
                self.objects.get_mut(object).no_merge = false;
            }
        }
    }

    /// The `#rub` command.
    /// C: apply.c:dorub()
    pub fn rub_command(&mut self) -> i32 {
        if self.creature_type(Creature::Hero).has_no_hands() {
            self.you("aren't able to rub anything without hands.");
            return ECMD_OK;
        }
        let Some(Chosen::Object(object)) = self.get_object("rub", rub_ok, false, false) else {
            return ECMD_CANCEL;
        };
        let o = self.objects.get(object);
        let (object_type, special) = (o.kind, o.special);
        if matches!(o.class, GEM_CLASS | FOOD_CLASS) {
            if is_gray_stone(object_type) {
                return self.use_stone(object);
            } else if object_type == LUMP_OF_ROYAL_JELLY {
                return self.use_royal_jelly(object);
            }
            self.print_message("Sorry, I don't know how to use that.");
            return ECMD_OK;
        }
        if Some(object) != self.worn.weapon {
            if !self.wield_tool(object, "rub") {
                return ECMD_OK;
            }
            let letter = self.objects.get(object).inventory_letter as u8;
            self.queue_extended_command("rub");
            self.queue_key(letter);
            return ECMD_TIME;
        }
        if object_type == MAGIC_LAMP {
            if special > 0 && self.rng.below(3) == 0 {
                self.charge_for_use(object, true);
                let age = self.rng.range(500, 1000);
                let o = self.objects.get_mut(object);
                o.kind = OIL_LAMP;
                o.special = 0;
                o.age = age.into();
                if o.lit {
                    self.begin_burn(object, true);
                }
                self.djinni_appears(object);
                self.make_known(MAGIC_LAMP);
                self.update_inventory();
            } else if self.rng.below(2) != 0 {
                let how = if self.blind() {
                    "smell"
                } else {
                    "see a puff of"
                };
                self.you(&format!("{how} smoke."));
            } else {
                self.print_message("Nothing happens.");
            }
        } else if object_type == BRASS_LANTERN {
            self.print_message("Rubbing the electric lamp is not particularly rewarding.");
            self.print_message("Anyway, nothing exciting happens.");
        } else {
            self.print_message("Nothing happens.");
        }
        ECMD_TIME
    }

    /// Jumps: by magic of skill level `magic`, unless it is 0.
    /// C: apply.c:jump()
    /// C: apply.c:dojump()
    pub fn jump(&mut self, magic: i32) -> i32 {
        let jumping = self.has_property(JUMPING);
        let physical = magic == 0;
        if physical
            && !jumping
            && self
                .spellbook
                .iter()
                .any(|s| s.id == SPE_JUMPING && s.retention > 0)
        {
            return self.spell_effects(SPE_JUMPING, false);
        }
        let hero_level = self.hero.level;
        let t = self.creature_type(Creature::Hero);
        if physical && (t.has_no_limbs() || t.slithy()) {
            self.you_cant("jump; you have no legs!");
            return ECMD_OK;
        } else if physical && !jumping {
            self.you_cant("jump very far.");
            return ECMD_OK;
        } else if self.hero.swallowed {
            if !physical {
                self.you("bounce around a little.");
                return ECMD_TIME;
            }
            self.print_message("You've got to be kidding!");
            return ECMD_OK;
        } else if self.hero.underwater {
            if !physical {
                self.you("swish around a little.");
                return ECMD_TIME;
            }
            self.print_message("This calls for swimming, not jumping!");
            return ECMD_OK;
        } else if physical && self.steed_is_stuck(false) {
            return ECMD_OK; // The steed cannot jump.
        } else if let Some(holder) = self.hero.stuck_to {
            let m = self.monsters.get(holder);
            let lets_go = m.tameness != 0 && !self.conflict() && !m.confused;
            if lets_go {
                self.set_hero_stuck_to(None);
                let name = self.monster_name(holder);
                self.you(&format!("pull free from {name}."));
                return ECMD_TIME;
            }
            let name = self.monster_name(holder);
            if !physical {
                self.you(&format!("writhe a little in the grasp of {name}!"));
                return ECMD_TIME;
            }
            self.you(&format!("cannot escape from {name}!"));
            return ECMD_OK;
        } else if self.levitation()
            || self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water")
        {
            if !physical {
                self.you("flail around a little.");
                return ECMD_TIME;
            }
            self.you("don't have enough traction to jump.");
            return ECMD_OK;
        } else if physical && self.near_capacity() > 0 {
            self.you("are carrying too much to jump!");
            return ECMD_OK;
        } else if physical && (self.hero.nutrition <= 100 || self.current_attribute(A_STR) < 6) {
            self.you("lack the strength to jump!");
            return ECMD_OK;
        } else if physical && self.has_property(WOUNDED_LEGS) {
            self.legs_in_no_shape("jumping", true);
            return ECMD_OK;
        } else if let Some(steed) = self.hero.steed.filter(|_| self.hero.trap_turns != 0) {
            let name = self.monster_name_upper(steed);
            self.print_message(&format!("{name} is stuck in a trap."));
            return ECMD_OK;
        }
        self.print_message("Where do you want to jump?");
        let mut spot = self.hero.position;
        self.loop_state.jumping_is_magic = magic;
        self.set_position_highlight(Some(display_jump_positions), Some(get_valid_jump_position));
        if self.get_position(&mut spot, true, Some("the desired position")) < 0 {
            return ECMD_CANCEL;
        }
        if let Some(msg) = self.jump_obstacle(spot.x, spot.y, magic) {
            self.print_message(msg);
            return ECMD_FAIL;
        }
        if let Some(steed) = self.hero.steed.filter(|_| self.hero_at(spot.x, spot.y)) {
            let name = self.monster_name_your_upper(steed);
            self.print_message(&format!("{name} isn't capable of jumping in place."));
            return ECMD_FAIL;
        }
        let was_trapped = self.hero.trap_turns != 0;
        if was_trapped {
            if !self.jump_out_of_trap() {
                return ECMD_TIME;
            }
            if self.hero.trap_type == crate::dungeon::trap::TT_LAVA {
                spot = self.hero.position;
            }
            self.free_hero_from_trap(true);
        }
        if self.hero_at(spot.x, spot.y) {
            // Escaping from a trap takes precedence over jumping in place.
            if was_trapped {
                let hunger = self.rng.roll(10);
                self.more_hungry(hunger);
                return ECMD_TIME;
            }
            // Jumping in place on a trap will trigger it.
            if let Some(trap) = self.trap_at(spot) {
                let how = if self.flying() { "fly" } else { "come" };
                self.you(&format!("jump up and {how} back down."));
                self.trigger_trap(
                    trap,
                    crate::monster::trap::FORCETRAP | crate::monster::trap::TOOKPLUNGE,
                );
                return ECMD_TIME;
            }
            self.you(if self.hallucination() {
                "hop up and down a bit."
            } else {
                "decide not to jump after all."
            });
            return ECMD_OK;
        }
        let source = self.hero.position;
        let mut range = i32::from((spot.x - source.x).abs().max((spot.y - source.y).abs()));
        if let Some(previous) = walk_path(source, spot, |x, y| {
            self.hurtle_step(&mut range, x, y, true)
        }) {
            spot = previous;
        }
        self.teleport_hero_to(spot.x, spot.y, crate::hero::teleport::MOVE_QUIETLY);
        self.set_multi_turn(-1);
        self.loop_state.multi_reason = Some("jumping around".to_owned());
        self.loop_state.can_move_message = Some(String::new());
        let n = self.rng.roll(25);
        self.more_hungry(n);
        ECMD_TIME
    }

    /// The hero jumps out of the trap they are in; false if it holds.
    /// C: apply.c:jump()
    fn jump_out_of_trap(&mut self) -> bool {
        use crate::dungeon::trap::{
            TT_BEARTRAP, TT_BURIEDBALL, TT_INFLOOR, TT_LAVA, TT_PIT, TT_WEB,
        };
        const LEFT_SIDE: i64 = W_RINGL;
        const RIGHT_SIDE: i64 = W_RINGR;
        let trap_type = self.hero.trap_type;
        match trap_type {
            TT_BEARTRAP => {
                let side = if self.rng.below(3) != 0 {
                    LEFT_SIDE
                } else {
                    RIGHT_SIDE
                };
                self.you("rip yourself free of the bear trap!  Ouch!");
                let damage = self.rng.roll(10);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    crate::end_of_game::Killer::By("jumping out of a bear trap"),
                );
                let turns = self.rng.range(1000, 500);
                self.set_wounded_legs(side, turns);
            }
            TT_PIT => self.you("leap from the pit!"),
            TT_WEB => {
                self.you("tear the web apart as you pull yourself free!");
                if let Some(trap) = self.trap_at(self.hero.position) {
                    self.delete_trap(trap);
                }
            }
            TT_LAVA => {
                let lava = self.hallucination_liquid("lava");
                self.you(&format!("pull yourself above the {lava}!"));
            }
            TT_BURIEDBALL | TT_INFLOOR => {
                let legs = plural(self.body_part(LEG));
                let how = if trap_type == TT_INFLOOR {
                    "stuck in the floor"
                } else {
                    "attached to the buried ball"
                };
                self.you(&format!("strain your {legs}, but you're still {how}."));
                for side in [LEFT_SIDE, RIGHT_SIDE] {
                    let turns = self.rng.range(10, 11);
                    self.set_wounded_legs(side, turns);
                }
                return false;
            }
            _ => {}
        }
        true
    }

    /// The hero's legs, or with `by_steed` those of a steed they ride, are
    /// wounded.
    /// C: do.c:legs_in_no_shape()
    pub(crate) fn legs_in_no_shape(&mut self, what: &str, by_steed: bool) {
        if let Some(steed) = self.hero.steed.filter(|_| by_steed) {
            let name = self.monster_name_upper(steed);
            self.print_message(&format!("{name} is in no shape for {what}."));
            return;
        }
        let wounded_legs = self.hero.properties[WOUNDED_LEGS].extrinsic & (W_RINGL | W_RINGR);
        let leg = self.body_part(LEG);
        let msg = match wounded_legs {
            W_RINGL => format!("left {leg} is"),
            W_RINGR => format!("right {leg} is"),
            0 => format!("{leg} is"), // The player made them so.
            _ => format!("{} are", plural(leg)),
        };
        self.your(&format!("{msg} in no shape for {what}."));
    }

    /// What keeps the hero from jumping to (`x`, `y`).
    /// C: apply.c:is_valid_jump_pos()
    /// C: apply.c:check_jump()
    fn jump_obstacle(&self, x: i16, y: i16, magic: i32) -> Option<&'static str> {
        // C `enum jump_trajectory`.
        const ANY: i32 = 0;
        const HORZ: i32 = 1;
        const VERT: i32 = 2;
        const DIAG: i32 = 3;
        let jumping = self.hero.properties[JUMPING];
        let distance = self.distance_to_hero(x, y);
        if magic == 0
            && jumping.intrinsic & !INTRINSIC == 0
            && jumping.extrinsic == 0
            && distance != 5
        {
            return Some("Illegal move!");
        }
        if distance > if magic != 0 { 6 + magic * 3 } else { 9 } {
            return Some("Too far!");
        }
        if !crate::dungeon::teleport::is_on_map(x, y) {
            return Some("You cannot jump there!");
        }
        if !self.vision.can_see_location(x, y) {
            return Some("You cannot see where to land!");
        }
        let at = self.hero.position;
        let (dx, dy) = (x - at.x, y - at.y);
        let kind = |dx: i16, dy: i16| {
            if magic != 0 || self.has_property(PASSES_WALLS) || (dx == 0 && dy == 0) {
                ANY
            } else if dy == 0 {
                HORZ
            } else if dx == 0 {
                VERT
            } else {
                DIAG
            }
        };
        let line_kind = kind(dx, dy);
        let (mut abs_x, mut abs_y) = (dx.abs(), dy.abs());
        if abs_x >= 2 * abs_y {
            abs_y = 0;
        } else if abs_y >= 2 * abs_x {
            abs_x = 0;
        }
        let trajectory = kind(abs_x, abs_y);
        // Whether an open door at `c` is in the way.
        let door_blocks = |c: Coord| {
            let cell = self.level.cell(c).expect("on the map");
            cell.terrain == Terrain::Door
                && cell.door_flags & D_ISOPEN != 0
                && (trajectory == DIAG || (trajectory & HORZ != 0) == cell.horizontal)
        };
        if line_kind == DIAG && door_blocks(at) {
            return Some("You can't jump diagonally out of a doorway.");
        }
        let passes = |x: i16, y: i16| {
            if self.has_property(PASSES_WALLS) {
                return true;
            }
            let terrain = self.terrain_at(x, y);
            terrain > Terrain::DrawbridgeWall
                && !(terrain == Terrain::Door
                    && (self.closed_door(x, y)
                        || (trajectory != ANY && door_blocks(Coord { x, y }))))
                && !(self.object_kind_at(BOULDER, x, y)
                    && !self.monster_types[self.hero.current_species as usize].throws_rocks())
        };
        walk_path(at, Coord { x, y }, passes).map(|_| "There is an obstacle preventing that jump.")
    }

    /// Cures some of the hero's timed troubles with horn `object`, or causes
    /// one if it is cursed.
    /// C: apply.c:use_unicorn_horn()
    pub fn use_unicorn_horn(&mut self, object: Option<ObjectId>) {
        if let Some(object) = object.filter(|&o| self.objects.get(o).cursed) {
            let light_count = i64::from(self.rng.range(90, 10));
            match self.rng.below(13) / 2 {
                0 => {
                    let sick = self.intrinsic_timeout_of(SICK);
                    let n = if sick != 0 {
                        sick / 3 + 1
                    } else {
                        let constitution = i32::from(self.current_attribute(A_CON));
                        i64::from(self.rng.range(constitution, 20))
                    };
                    let name = self.object_name(object);
                    self.make_sick(n, Some(&name), true, SICK_NONVOMITABLE);
                }
                1 => {
                    let n = self.intrinsic_timeout_of(BLINDED) + light_count;
                    self.make_blinded(n, true);
                }
                2 => {
                    if !self.confusion() {
                        let how = if self.hallucination() {
                            "trippy"
                        } else {
                            "confused"
                        };
                        self.you(&format!("suddenly feel {how}."));
                    }
                    let n = self.intrinsic_timeout_of(CONFUSION) + light_count;
                    self.make_confused(n, true);
                }
                3 => {
                    let n = self.intrinsic_timeout_of(STUNNED) + light_count;
                    self.make_stunned(n, true);
                }
                4 => {
                    if self.hero.properties[VOMITING].intrinsic != 0 {
                        self.vomit();
                    } else {
                        self.make_vomiting(14, false);
                    }
                }
                5 => {
                    let n = self.intrinsic_timeout_of(HALLUC) + light_count;
                    self.make_hallucinated(n, true, 0);
                }
                _ => {
                    if self.deaf() {
                        self.print_message("Nothing seems to happen.");
                    }
                    let n = self.intrinsic_timeout_of(DEAF) + light_count;
                    self.make_deaf(n, true);
                }
            }
            return;
        }
        let creamed = i64::from(self.hero.creamed);
        let mut troubles: Vec<i32> = Vec::new();
        for prop in [SICK, BLINDED, HALLUC, VOMITING, CONFUSION, STUNNED, DEAF] {
            let p = self.hero.properties[prop].intrinsic;
            let least = if prop == BLINDED { creamed } else { 0 };
            if p & !TIMEOUT == 0
                && p > least
                && !(prop == BLINDED && self.engulfer_can_blind_hero())
            {
                troubles.push(prop.into());
            }
        }
        if troubles.is_empty() {
            self.print_message("Nothing happens.");
            return;
        }
        if troubles.len() > 1 {
            self.rng.shuffle_int_array(&mut troubles);
        }
        let blessed = object.is_some_and(|o| self.objects.get(o).blessed);
        let n = self.rng.dice(2, if blessed { 4 } else { 2 });
        let limit = (self.rng.below(n) as usize).min(troubles.len());
        for &prop in &troubles[..limit] {
            match prop as u8 {
                SICK => self.make_sick(0, None, true, SICK_ALL),
                BLINDED => self.make_blinded(creamed, true),
                HALLUC => {
                    self.make_hallucinated(0, true, 0);
                }
                VOMITING => self.make_vomiting(0, true),
                CONFUSION => self.make_confused(0, true),
                STUNNED => self.make_stunned(0, true),
                _ => self.make_deaf(0, true),
            }
        }
        if limit > 0 {
            self.display_state.update_status = true;
        } else {
            self.print_message("Nothing seems to happen.");
        }
    }

    /// C: apply.c:use_figurine()
    fn use_figurine(&mut self, object: ObjectId) -> i32 {
        if self.hero.swallowed {
            let hero = self.hero.position;
            if let Some(msg) = self.figurine_obstacle(object, hero.x, hero.y) {
                self.you(msg);
                return ECMD_OK;
            }
        }
        if !self.get_direction(None) {
            self.action_context.hero_moved = false;
            self.multi_turn = 0;
            return ECMD_CANCEL;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let (x, y) = (hero_x + dx, hero_y + dy);
        if let Some(msg) = self.figurine_obstacle(object, x, y) {
            self.you(msg);
            return ECMD_TIME;
        }
        let hero_level = self.hero.level;
        let afloat = self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water")
            || self.is_pool(x, y);
        let how = if dx != 0 || dy != 0 {
            "set the figurine beside you"
        } else if afloat {
            "release the figurine"
        } else if self.hero.dz < 0 {
            "toss the figurine into the air"
        } else {
            "set the figurine on the ground"
        };
        let supposedly = if self.blind() { "supposedly " } else { "" };
        self.you(&format!("{how} and it {supposedly}transforms."));
        self.make_familiar(Some(object), x, y, false);
        self.stop_timer(FIG_TRANSFORM, TimerArg::Object(object));
        self.use_up(object);
        if self.blind() {
            self.map_invisible(x, y);
        }
        ECMD_TIME
    }

    /// Why figurine `object` cannot go at (`x`, `y`).
    /// C: apply.c:figurine_location_checks()
    pub fn figurine_obstacle(&self, object: ObjectId, x: i16, y: i16) -> Option<&'static str> {
        if self.hero.swallowed && self.carried(object) {
            return Some("don't have enough room in here.");
        }
        let monster_type = &self.monster_types[self.objects.get(object).corpse_species as usize];
        if !crate::dungeon::teleport::is_on_map(x, y) {
            return Some("cannot put the figurine there.");
        }
        let terrain = self.terrain_at(x, y);
        if terrain.is_obstructed() && !(monster_type.passes_walls() && self.may_pass_wall(x, y)) {
            return Some(if self.level.is_tree(terrain) {
                "cannot place a figurine in a tree!"
            } else {
                "cannot place a figurine in solid rock!"
            });
        }
        if self.object_kind_at(BOULDER, x, y)
            && !monster_type.passes_walls()
            && !monster_type.throws_rocks()
        {
            return Some("cannot fit the figurine on the boulder.");
        }
        None
    }

    /// Starts setting trap `object`.
    /// C: apply.c:use_trap()
    /// C: shk.c:use_unpaid_trapobj()
    fn use_trap(&mut self, item: ObjectId) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.terrain_at(hero_x, hero_y);
        let hero_level = self.hero.level;
        let planes = self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water");
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let you = self.creature_type(Creature::Hero);
        let what = if you.has_no_hands() {
            Some("without hands")
        } else if self.stunned() {
            Some("while stunned")
        } else if let Some(engulfer) = engulfer {
            Some(if self.monster_type_of(engulfer).digests() {
                "while swallowed"
            } else {
                "while engulfed"
            })
        } else if self.underwater() {
            Some("underwater")
        } else if self.levitation() {
            Some("while levitating")
        } else if self.is_pool(hero_x, hero_y) {
            Some("in water")
        } else if self.is_lava(hero_x, hero_y) {
            Some("in lava")
        } else if let Some(s) = self.stairway_at(hero_x, hero_y) {
            Some(if self.level.stairs[s].is_ladder {
                "on the ladder"
            } else {
                "on the stairs"
            })
        } else if terrain.is_furniture()
            || terrain.is_obstructed()
            || self.closed_door(hero_x, hero_y)
            || self.trap_at(self.hero.position).is_some()
        {
            Some("here")
        } else if planes {
            Some(match terrain {
                Terrain::Air => "in midair",
                Terrain::Cloud => "in a cloud",
                _ => "in this place",
            })
        } else {
            None
        };
        if let Some(what) = what {
            self.you_cant(&format!("set a trap {what}!"));
            self.loop_state.trap_setting.object = None;
            return;
        }
        let trap_type = if self.objects.get(item).kind == LAND_MINE {
            LANDMINE
        } else {
            BEAR_TRAP
        };
        let your = self.shopkeeper_your(item);
        let info = self.loop_state.trap_setting;
        if info.object == Some(item) && self.hero_at(info.x, info.y) {
            let name = self.trap_name(trap_type as u8, false);
            self.you(&format!("resume setting {your}{name}."));
        } else {
            let mut needed = match self.current_attribute(A_DEX) {
                18.. => 2,
                13.. => 3,
                8.. => 4,
                _ => 5,
            };
            if self.blind() {
                needed *= 2;
            }
            if trap_type == BEAR_TRAP {
                // C's strengths over 18 are all 18/xx.
                needed += match self.current_attribute(A_STR) {
                    18.. => 0,
                    13.. => 1,
                    8.. => 2,
                    _ => 4,
                };
            }
            self.loop_state.trap_setting = TrapSetting {
                object: Some(item),
                x: hero_x,
                y: hero_y,
                time_needed: needed,
                bungled: false,
            };
            if let Some(steed) = self.hero.steed
                && self.skill_level(P_RIDING) < P_BASIC
            {
                let clumsy = self.fumbling() || self.objects.get(item).cursed;
                let luck = self.luck();
                let bungles = self.rng.luck_adjusted(10, luck) > if clumsy { 3 } else { 5 };
                let name = self.monster_name(steed);
                self.you(&format!("aren't very skilled at reaching from {name}."));
                let name = self.trap_name(trap_type as u8, false);
                let name = self.the(&name);
                if self.y_n(&format!("Continue your attempt to set {name}?")) != b'y' {
                    self.loop_state.trap_setting.object = None;
                    return;
                }
                if bungles && trap_type == LANDMINE {
                    // Set it off.
                    self.loop_state.trap_setting.time_needed = 0;
                    self.loop_state.trap_setting.bungled = true;
                } else if bungles {
                    // Drop it without arming it.
                    self.loop_state.trap_setting.object = None;
                    self.you(&format!("drop {name}!"));
                    self.drop_carried(item);
                    return;
                }
            }
            let name = self.trap_name(trap_type as u8, false);
            self.you(&format!("begin setting {your}{name}."));
            if self.objects.get(item).unpaid {
                if let Some(shopkeeper) = self.owner_of(item, hero_x, hero_y)
                    && self.hears_shopkeeper(shopkeeper)
                {
                    self.verbalize("You set it, you buy it!");
                }
                self.bill_dummy_object(item);
            }
        }
        self.set_occupation(OccupationAction::SetTrap, "setting the trap", 0);
    }

    /// The hero goes on setting a trap: 0 when done.
    /// C: apply.c:set_trap()
    /// C: apply.c:reset_trapset()
    /// C: trap.c:feeltrap()
    pub fn set_trap(&mut self) -> i32 {
        let info = self.loop_state.trap_setting;
        let object = info
            .object
            .filter(|&o| self.carried(o) && self.hero_at(info.x, info.y));
        let Some(object) = object else {
            self.loop_state.trap_setting.object = None;
            return 0;
        };
        self.loop_state.trap_setting.time_needed -= 1;
        if self.loop_state.trap_setting.time_needed > 0 {
            return 1;
        }
        let o = self.objects.get(object);
        let cursed = o.cursed;
        let trap_type = if o.kind == LAND_MINE {
            LANDMINE
        } else {
            BEAR_TRAP
        };
        let at = self.hero.position;
        if let Some(t) = self.make_trap(at, trap_type) {
            let trap = &mut self.level.traps[t];
            trap.made_by_hero = true;
            trap.seen = true;
            self.map_trap(t, true);
            self.update_location(at.x, at.y);
            if self.shop_room_at(at.x, at.y) != 0 {
                self.add_damage(at.x, at.y, 0); // Schedule removal.
            }
            let name = self.trap_name(trap_type as u8, false);
            let name = self.the(&name);
            if !info.bungled {
                self.you(&format!("finish arming {name}."));
            }
            let luck = self.luck();
            if ((cursed || self.fumbling()) && self.rng.luck_adjusted(10, luck) > 5) || info.bungled
            {
                let flags = if info.bungled {
                    crate::monster::trap::FORCEBUNGLE
                } else {
                    0
                };
                self.trigger_trap(t, flags);
            }
        } else {
            self.your("trap setting attempt fails.");
        }
        self.use_up(object);
        self.loop_state.trap_setting.object = None;
        0
    }

    /// C: apply.c:use_towel()
    fn use_towel(&mut self, object: ObjectId) -> i32 {
        let face = self.body_part(FACE);
        let hands = plural(self.body_part(HAND));
        if !self.freehand() {
            let hand = self.body_part(HAND);
            self.you(&format!("have no free {hand}!"));
            return ECMD_OK;
        }
        if Some(object) == self.worn.blindfold {
            self.you("cannot use it while you're wearing it!");
            return ECMD_OK;
        }
        let dry = |g: &mut Game| {
            if g.objects.get(object).special > 0 {
                let feedback = Some(object) == g.worn.weapon;
                g.dry_a_towel(object, -1, feedback);
            }
            ECMD_TIME
        };
        if self.objects.get(object).cursed {
            match self.rng.below(3) {
                2 => {
                    let old = self.intrinsic_timeout_of(GLIB);
                    let n = self.rng.range(10, 3);
                    self.make_glib(old + i64::from(n));
                    let how = if old != 0 {
                        "are filthier than ever"
                    } else {
                        "get slimy"
                    };
                    self.your(&format!("{hands} {how}!"));
                    return dry(self);
                }
                1 => {
                    match self.worn.blindfold {
                        None => {
                            let old = self.hero.creamed;
                            let n = self.rng.range(10, 3);
                            self.hero.creamed += n as u32;
                            let how = if old != 0 { "has more" } else { "now has" };
                            self.print_message(&format!("Yecch!  Your {face} {how} gunk on it!"));
                            let n = self.intrinsic_timeout_of(BLINDED) + i64::from(n);
                            self.make_blinded(n, true);
                        }
                        Some(worn) => {
                            let w = self.objects.get(worn);
                            let cursed = w.cursed;
                            let what = match w.kind {
                                LENSES => "lenses",
                                TOWEL => "other towel",
                                _ => "blindfold",
                            };
                            if cursed {
                                let how = if self.rng.below(2) != 0 {
                                    "cock-eyed"
                                } else {
                                    "crooked"
                                };
                                self.you(&format!("push your {what} {how}."));
                            } else {
                                self.you(&format!("push your {what} off."));
                                self.blindfold_off(worn);
                                self.drop_carried(worn);
                            }
                        }
                    }
                    return dry(self);
                }
                _ => {}
            }
        }
        if self.glib() {
            self.make_glib(0);
            let what = match self.worn.gloves {
                None => hands,
                Some(gloves) => self.armor_simple_name(gloves),
            };
            self.you(&format!("wipe off your {what}."));
            return dry(self);
        }
        if self.hero.creamed != 0 {
            let n = i64::from(self.hero.creamed);
            self.increment_intrinsic_timeout(BLINDED, -n);
            self.hero.creamed = 0;
            if !self.eyes_blinded() {
                self.glop_off();
            } else {
                self.your(&format!("{face} feels clean now."));
            }
            return dry(self);
        }
        self.your(&format!("{face} and {hands} are already clean."));
        ECMD_OK
    }

    /// The hero's face is clean, and they can see.
    fn glop_off(&mut self) {
        self.print_message("You've got the glop off.");
        if !self.engulfer_blinds_hero_again() {
            self.set_intrinsic_timeout(BLINDED, 1);
            self.make_blinded(0, true);
        }
    }

    /// The `#wipe` command.
    /// C: do.c:dowipe()
    pub fn wipe_command(&mut self) -> i32 {
        let face = self.body_part(FACE);
        if self.hero.creamed != 0 {
            let text = format!("wiping off your {face}");
            self.set_occupation(OccupationAction::WipeOff, &text, 0);
        } else {
            self.your(&format!("{face} is already clean."));
        }
        ECMD_TIME
    }

    /// The hero goes on wiping their face: 0 when done.
    /// C: do.c:wipeoff()
    pub fn wipe_off(&mut self) -> i32 {
        self.hero.creamed -= self.hero.creamed.min(4);
        let n = self.intrinsic_timeout_of(BLINDED).min(4);
        self.increment_intrinsic_timeout(BLINDED, -n);
        if self.hero.properties[BLINDED].intrinsic == 0 {
            self.hero.creamed = 0;
            self.glop_off();
            return 0;
        }
        if self.hero.creamed == 0 {
            let face = self.body_part(FACE);
            self.your(&format!("{face} feels clean now."));
            return 0;
        }
        1
    }
}

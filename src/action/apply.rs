// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from apply.c, do_wear.c and invent.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Using tools (`apply.c`): the `a` command, jumping and rubbing.
//! C: apply.c

use crate::command::CommandResult;
use crate::display::{DISP_BEAM, DISP_END};
use crate::game::{Game, ObjectId};
use crate::monster::body_parts::{HAND, HEAD};
use crate::monster::traits::Creature;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::plural;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::ids::*;

mod jumping;
mod light_sources;
mod tools;
mod tools_on_monsters;
mod weapon_tools;

/// C: c_obj_colors[]
pub(super) const OBJ_COLORS: [&str; 16] = [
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
pub(crate) struct TrapSetting {
    /// The hero, reaching from a steed, sets it off.
    /// C: force_bungle
    pub(crate) bungled: bool,
    /// C: tobj
    pub(crate) object: Option<ObjectId>,
    /// C: tx, ty
    pub(crate) position: Coord,
    pub(crate) time_needed: i32,
}

/// Whether `object_type` is a gray stone.
/// C macro: obj.h:is_graystone()
fn is_gray_stone(object_type: ObjectTypeId) -> bool {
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
        Some(o)
            if game
                .hero_extras
                .inaccessible_equipment(&game.objects, o, false) =>
        {
            ObjectSuitability::ExcludeInaccess
        }
        _ => ObjectSuitability::Suggest,
    }
}

/// C: apply.c:touchstone_ok()
fn touchstone_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    let known = o.description_known && game.catalog.object_types.types[o.kind.index()].name_known;
    if o.class == COIN_CLASS || (o.class == GEM_CLASS && !known) {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Downplay
    }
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
    let glyph = game.topology.map_symbol_glyph(&game.hero, S_goodpos);
    game.temporary_glyph_at(DISP_BEAM, glyph as i16);
    let at = game.hero.position;
    for x in at.x - reach..=at.x + reach {
        for y in at.y - reach..=at.y + reach {
            if valid(game, x, y) && (own || !game.hero.is_at(x, y)) {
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
    let class = &game.catalog.object_types.types[o.kind.index()];
    match o.class {
        TOOL_CLASS | WAND_CLASS | SPBOOK_CLASS => return ObjectSuitability::Suggest,
        COIN_CLASS => return ObjectSuitability::Downplay,
        WEAPON_CLASS
            if i32::from(class.subtype) == i32::from(P_PICK_AXE.0)
                || i32::from(class.subtype) == i32::from(P_AXE.0)
                || i32::from(class.subtype) == i32::from(P_POLEARMS.0)
                || i32::from(class.subtype) == i32::from(P_LANCE.0)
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
        BANANA if game.hero.hallucination() => ObjectSuitability::Downplay,
        // As C's `is_graystone()`; only one known not to be a touchstone is out.
        LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE => {
            if o.description_known
                && o.kind != TOUCHSTONE
                && (game.catalog.object_types.types[TOUCHSTONE.index()].name_known
                    || class.name_known)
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
    /// The `a` command.
    /// C: apply.c:doapply()
    /// C: do_wear.c:cursed()
    /// C macro: obj.h:is_pole()
    pub(crate) fn apply_command(&mut self) -> CommandResult {
        if self.catalog.monster_types[self.hero.current_species.index()].has_no_hands() {
            self.you("aren't able to use or apply tools in your current form.");
            return CommandResult::OK;
        }
        if self.check_capacity(None) {
            return CommandResult::OK;
        }
        let object = match self.get_object("use or apply", apply_ok, false, false) {
            Some(Chosen::Object(object)) => object,
            _ => return CommandResult::CANCEL,
        };
        if !self.retouch_object(object, false) {
            return CommandResult::TIME; // Evading your grasp costs a turn; just be grateful.
        }
        match self.objects.get(object).class {
            WAND_CLASS => return self.do_break_wand(object),
            SPBOOK_CLASS => return self.flip_through_book(object),
            COIN_CLASS => return self.flip_coin(object),
            _ => {}
        }
        let Some(result) = self.apply_tool(object) else {
            self.print_message("Sorry, I don't know how to use that.");
            return CommandResult::FAIL;
        };
        if self.objects.contains(object) && self.objects.get(object).artifact != 0 {
            return result | self.artifact_speaks(object);
        }
        result
    }

    /// Applies `object`, if the hero knows how.
    /// C: apply.c:doapply()
    fn apply_tool(&mut self, object: ObjectId) -> Option<CommandResult> {
        let object_type = self.objects.get(object).kind;
        Some(match object_type {
            BLINDFOLD | LENSES => {
                match self.hero_extras.worn.blindfold {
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
                CommandResult::TIME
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
                CommandResult::TIME
            }
            CAN_OF_GREASE => self.use_grease(object),
            LOCK_PICK | CREDIT_CARD | SKELETON_KEY => {
                if self.pick_lock(Some(object), None, None) {
                    CommandResult::TIME
                } else {
                    CommandResult::OK
                }
            }
            PICK_AXE | DWARVISH_MATTOCK => self.apply_digging_tool(object),
            TINNING_KIT => {
                self.use_tinning_kit(object);
                CommandResult::TIME
            }
            LEASH => self.use_leash(object),
            SADDLE => self.use_saddle(object),
            MAGIC_WHISTLE => {
                self.use_magic_whistle(object);
                CommandResult::TIME
            }
            TIN_WHISTLE => {
                self.use_whistle(object);
                CommandResult::TIME
            }
            EUCALYPTUS_LEAF => {
                if self.objects.get(object).blessed {
                    self.use_magic_whistle(object);
                    if self.rng.below(49) == 0 {
                        if !self.hero.blind() {
                            let glows =
                                self.your_object_with_verb_capitalized(object, Some("glow"));
                            let color = self.hero.hallucination_color(&mut self.rng, Some("brown"));
                            self.print_message(&format!("{glows} {color}."));
                            self.set_buc_known(object, true);
                        }
                        self.unbless(object);
                    }
                } else {
                    self.use_whistle(object);
                }
                CommandResult::TIME
            }
            STETHOSCOPE => self.use_stethoscope(object),
            MIRROR => self.use_mirror(object),
            BELL | BELL_OF_OPENING => {
                self.use_bell(object);
                CommandResult::TIME
            }
            CANDELABRUM_OF_INVOCATION => {
                self.use_candelabrum(object);
                CommandResult::TIME
            }
            WAX_CANDLE | TALLOW_CANDLE => {
                self.use_candle(object);
                CommandResult::TIME
            }
            OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN => {
                self.use_lamp(object);
                CommandResult::TIME
            }
            POT_OIL => {
                self.light_cocktail(object);
                CommandResult::TIME
            }
            EXPENSIVE_CAMERA => self.use_camera(object),
            TOWEL => self.use_towel(object),
            CRYSTAL_BALL => {
                self.use_crystal_ball(object);
                CommandResult::TIME
            }
            MAGIC_MARKER => self.write_command(object),
            TIN_OPENER => self.use_tin_opener(object),
            FIGURINE => self.use_figurine(object),
            UNICORN_HORN => {
                self.use_unicorn_horn(Some(object));
                CommandResult::TIME
            }
            WOODEN_FLUTE | MAGIC_FLUTE | TOOLED_HORN | FROST_HORN | FIRE_HORN | WOODEN_HARP
            | MAGIC_HARP | BUGLE | LEATHER_DRUM | DRUM_OF_EARTHQUAKE => {
                self.play_instrument(object)
            }
            HORN_OF_PLENTY => {
                self.use_horn_of_plenty(object, false, None);
                CommandResult::TIME
            }
            LAND_MINE | BEARTRAP => {
                self.use_trap(object);
                CommandResult::TIME
            }
            FLINT | LUCKSTONE | LOADSTONE | TOUCHSTONE => self.use_stone(object),
            BANANA if self.hero.hallucination() => {
                self.print_message("It rings! ... But no-one answers.");
                CommandResult::TIME
            }
            _ => {
                let skill = if self.objects.get(object).class == WEAPON_CLASS {
                    SkillKind(self.catalog.object_types.types[object_type.index()].subtype)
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

    /// Uses a charge of `object`, for a fee if it is a shop's.
    /// C: invent.c:consume_obj_charge()
    pub(crate) fn consume_object_charge(&mut self, object: ObjectId) {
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
    fn do_break_wand(&mut self, object: ObjectId) -> CommandResult {
        let object_type = self.objects.get(object).kind;
        let fragile = matches!(
            self.catalog.object_types.description(object_type.index()),
            Some("balsa" | "glass")
        );
        if self.creature_type(Creature::Hero).has_no_hands() {
            let name = self.your_object_name(object);
            self.you_cant(&format!("break {name} without hands!"));
            return CommandResult::OK;
        }
        if !self.freehand() {
            let hands = plural(self.hero.body_part(&self.catalog, HAND));
            self.your(&format!("{hands} are occupied!"));
            return CommandResult::OK;
        }
        if self.current_attribute(A_STR) < if fragile { 5 } else { 10 } {
            let name = self.your_object_name(object);
            self.you(&format!("don't have the strength to break {name}!"));
            return CommandResult::OK;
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
            return CommandResult::OK;
        }
        let name = self.your_object_name(object);
        let head = self.hero.body_part(&self.catalog, HEAD);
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
                return CommandResult::TIME;
            }
        }
        self.print_message("But nothing else happens...");
        self.discard_broken_wand(object);
        CommandResult::TIME
    }

    /// C: apply.c:discard_broken_wand()
    fn discard_broken_wand(&mut self, wand: ObjectId) {
        self.context.loop_state.current_wand = None;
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
        self.context.loop_state.current_wand = Some(wand);
        let o = self.objects.get_mut(wand);
        o.position = Coord {
            x: hero.x,
            y: hero.y,
        };
        let kind = o.kind;
        let charges = i32::from(o.special);
        let mut damage = charges * 4;
        let mut affects_objects = false;
        let blast = |g: &mut Game, damage, look| {
            let source = BlastSource::Wand(kind);
            g.explode(
                hero.x,
                hero.y,
                -i32::from(kind.0),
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
        self.context.loop_state.object_zapped = false;
        let (mut shop_damage, mut filled) = (false, false);
        // This makes it hit us last, so that we can see the action first.
        for direction in 0..=8 {
            let x = hero.x + i16::from(crate::command::XDIR[direction]);
            let y = hero.y + i16::from(crate::command::YDIR[direction]);
            self.context.projectile_position = Coord { x, y };
            if !crate::dungeon::level::is_on_map(x, y) {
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
                self.make_monster(None, hero, NO_MM_FLAGS);
                continue;
            }
            let at_hero = self.hero.is_at(x, y);
            if !at_hero && let Some(monster) = self.level.monster_at_position(x, y) {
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
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    let story = format!("killed {him}self by breaking a wand");
                    self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
                }
                self.update_status_if_needed(); // Blindness.
            }
        }
        // Potentially give post zap/break feedback.
        if std::mem::take(&mut self.context.loop_state.object_zapped) {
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
        if self.display.state.update_status {
            self.update_status_lines();
        }
    }
}

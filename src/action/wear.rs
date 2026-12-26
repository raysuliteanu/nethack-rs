// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do_wear.c, worn.c, attrib.c, steal.c,
// invent.c and pickup.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Wearing things (`do_wear.c`): the `W`, `T`, `P`, `R` and `A` commands,
//! and what armor, rings and amulets do as they go on and come off.
//!
//! C: do_wear.c

use crate::command::{CommandResult, QueuedCommand};
use crate::flags::{MENU_COMBINATION, MENU_FULL, MENU_PARTIAL, MENU_TRADITIONAL};
use crate::game::Catalog;
use crate::game::{Context, Game, Hero, HeroExtras, ObjectId};
use crate::game_loop::{AfterMove, OccupationAction};
use crate::interface::menu_styles::{ClassChoice, Task};
use crate::interface::window_helpers::PICK_ANY;
use crate::monster::body_parts::{FINGER, HAND};
use crate::object::ObjectStore;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::an;
use crate::object::names::grammar::plural;
use crate::object::pickup::{ALL_TYPES_SELECTED, CategoryFlags, ObjectListFlags};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

use crate::hero::attributes::TIMEOUT;

/// An armor slot, in the order C's `set_wear()` puts armor on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ArmorSlot {
    Shirt,
    Suit,
    Cloak,
    Boots,
    Gloves,
    Helmet,
    Shield,
}

impl ArmorSlot {
    const ALL: [Self; 7] = [
        Self::Shirt,
        Self::Suit,
        Self::Cloak,
        Self::Boots,
        Self::Gloves,
        Self::Helmet,
        Self::Shield,
    ];

    fn mask(self) -> WornSlots {
        match self {
            Self::Shirt => W_ARMU,
            Self::Suit => W_ARM,
            Self::Cloak => W_ARMC,
            Self::Boots => W_ARMF,
            Self::Gloves => W_ARMG,
            Self::Helmet => W_ARMH,
            Self::Shield => W_ARMS,
        }
    }

    /// The slot for armor category `armor_category`, if it is one: only a
    /// damaged file gives armor another category, or an armor's class to
    /// an object of another type.
    /// C: worn.c:armcat_to_wornmask()
    /// C macro: objclass.h:oc_armcat
    fn of_armor_category(armor_category: i8) -> Option<Self> {
        match armor_category {
            ARM_SUIT => Some(Self::Suit),
            ARM_SHIELD => Some(Self::Shield),
            ARM_HELM => Some(Self::Helmet),
            ARM_GLOVES => Some(Self::Gloves),
            ARM_BOOTS => Some(Self::Boots),
            ARM_CLOAK => Some(Self::Cloak),
            ARM_SHIRT => Some(Self::Shirt),
            _ => None,
        }
    }
}

/// C: do_wear.c:puton_ok()
fn put_on_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    game.equip_ok(object, false, true)
}

/// C: do_wear.c:remove_ok()
fn remove_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    game.equip_ok(object, true, true)
}

/// C: do_wear.c:wear_ok()
fn wear_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    game.equip_ok(object, false, false)
}

/// C: do_wear.c:takeoff_ok()
fn take_off_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    game.equip_ok(object, true, false)
}

impl Game {
    /// The fingers of the hero's form, or with `check_gloves` what gloves they
    /// wear.
    /// C: do_wear.c:fingers_or_gloves()
    pub(crate) fn fingers_or_gloves(&mut self, check_gloves: bool) -> String {
        match self.hero_extras.worn.gloves {
            Some(gloves) if check_gloves => self.armor_simple_name(gloves),
            _ => crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, FINGER)),
        }
    }

    /// C: do_wear.c:off_msg()
    pub(crate) fn off_message(&mut self, object: ObjectId) {
        if self.flags.verbose {
            let name = self.full_object_name(object);
            self.you(&format!("were wearing {name}."));
        }
    }

    /// C: do_wear.c:on_msg()
    fn on_message(&mut self, object: ObjectId) {
        let mask = self.objects.get(object).worn_mask;
        if mask.intersects(W_RING | W_AMUL) || (mask.contains(W_TOOL) && !self.flags.verbose) {
            self.print_inventory_item("", object, 0);
        } else if self.flags.verbose {
            let name = self.object_name(object);
            let how = if self.objects.get(object).kind == TOWEL {
                format!(
                    " around your {}",
                    self.hero
                        .body_part(&self.catalog, crate::monster::body_parts::HEAD)
                )
            } else {
                String::new()
            };
            let name = if self.object_is_proper_name(object) {
                self.catalog.the(&mut self.program, &name)
            } else {
                an(&name)
            };
            self.you(&format!("are now wearing {name}{how}."));
        }
    }

    /// Notes the hero becoming stealthy (`on`) or not by `object`, unless
    /// something else already makes the hero so (`old_property`).
    /// C: do_wear.c:toggle_stealth()
    fn toggle_stealth(&mut self, object: ObjectId, old_property: WornSlots, on: bool) {
        let p = self.hero.properties[STEALTH];
        if self.hero_extras.quiet_change(&self.context, on)
            || !old_property.is_empty()
            || p.intrinsic != 0
            || !p.blocked.is_empty()
        {
            return;
        }
        let object_type = self.objects.get(object).kind;
        if object_type == RIN_STEALTH {
            self.learn_ring(object, true);
        } else {
            self.make_known(object_type);
        }
        if on {
            let boots = self.catalog.object_types.types[object_type.index()].class == ARMOR_CLASS
                && self.catalog.object_types.types[object_type.index()].subtype == ARM_BOOTS;
            self.you(if !boots {
                "move very quietly."
            } else if self.hero.levitation() || self.flying() {
                "float imperceptibly."
            } else {
                "walk very quietly."
            });
        } else {
            let who = match self.hero.steed {
                Some(steed) => {
                    let name = self.monster_name_with(
                        steed,
                        crate::monster::names::Article::Your,
                        None,
                        crate::monster::names::SUPPRESS_SADDLE
                            | crate::monster::names::SUPPRESS_HALLUCINATION,
                        false,
                    );
                    format!("and {name}")
                }
                None => "sure".to_owned(),
            };
            self.you(&format!("{who} are noisy."));
        }
    }

    /// Notes the hero becoming displaced (`on`) or not, by `object` or a
    /// timeout.
    /// C: do_wear.c:toggle_displacement()
    pub(crate) fn toggle_displacement(
        &mut self,
        object: Option<ObjectId>,
        old_property: WornSlots,
        on: bool,
    ) {
        let p = self.hero.properties[DISPLACED];
        if self.hero_extras.quiet_change(&self.context, on)
            || !old_property.is_empty()
            || p.intrinsic != 0
            || !p.blocked.is_empty()
        {
            return;
        }
        let blind = self.hero.blind();
        let invisible = self.hero.invisible() && !self.hero.see_invisible();
        let telepathy = self.hero.properties[TELEPAT];
        let detect = self.hero.properties[DETECT_MONSTERS];
        let sees_self = !blind && !self.hero.swallowed && !invisible;
        let senses_self = !telepathy.extrinsic.is_empty()
            || (telepathy.intrinsic != 0 && blind)
            || detect.intrinsic != 0
            || !detect.extrinsic.is_empty();
        if !sees_self && !senses_self {
            return;
        }
        if let Some(object) = object {
            self.make_known(self.objects.get(object).kind);
        }
        let no_longer = if on { "" } else { " no longer" };
        self.you_feel(&format!(
            "that monsters{no_longer} have difficulty pinpointing your location."
        ));
    }

    /// Adds the enchantment `delta` of gauntlets of dexterity or a helm
    /// of brilliance to the hero's attributes.
    /// C: do_wear.c:adj_abon()
    pub(super) fn adjust_attribute_bonus(&mut self, object: ObjectId, delta: i8) {
        let object_type = self.objects.get(object).kind;
        let attributes: &[usize] = if Some(object) == self.hero_extras.worn.gloves
            && object_type == GAUNTLETS_OF_DEXTERITY
        {
            &[A_DEX]
        } else if Some(object) == self.hero_extras.worn.helmet && object_type == HELM_OF_BRILLIANCE
        {
            &[A_INT, A_WIS]
        } else {
            return;
        };
        if delta != 0 {
            self.make_known(object_type);
            for &a in attributes {
                self.hero.attribute_bonus.values[a] += delta;
            }
        }
        self.display.state.update_status = true;
    }

    /// Finishes putting on the armor in `slot`, which is already worn.
    /// C: do_wear.c:Shirt_on()
    /// C: do_wear.c:Armor_on()
    /// C: do_wear.c:Cloak_on()
    /// C: do_wear.c:Boots_on()
    /// C: do_wear.c:Gloves_on()
    /// C: do_wear.c:Helmet_on()
    /// C: do_wear.c:Shield_on()
    pub(crate) fn armor_on(&mut self, slot: ArmorSlot) {
        let Some(object) = self.hero_extras.armor_in(slot) else {
            return;
        };
        let o = self.objects.get(object);
        let (object_type, special) = (o.kind, o.special);
        let old_property = self
            .hero
            .old_property(&self.catalog, object_type, slot.mask());
        match object_type {
            CLOAK_OF_PROTECTION => self.make_known(object_type),
            ELVEN_CLOAK | ELVEN_BOOTS => self.toggle_stealth(object, old_property, true),
            CLOAK_OF_DISPLACEMENT => self.toggle_displacement(Some(object), old_property, true),
            MUMMY_WRAPPING => {
                let p = self.hero.properties[INVIS];
                if (p.intrinsic != 0 || !p.extrinsic.is_empty()) && !self.hero.blind() {
                    self.update_location(self.hero.position.x, self.hero.position.y);
                    self.you(if self.hero.see_invisible() {
                        "can no longer see through yourself!"
                    } else {
                        "can see yourself!"
                    });
                }
            }
            CLOAK_OF_INVISIBILITY => {
                if old_property.is_empty()
                    && self.hero.properties[INVIS].intrinsic == 0
                    && !self.hero.blind()
                {
                    self.make_known(object_type);
                    self.update_location(self.hero.position.x, self.hero.position.y);
                    let how = if self.hero.see_invisible() {
                        " see through"
                    } else {
                        "not see"
                    };
                    self.print_message(&format!("Suddenly you can{how} yourself."));
                }
            }
            OILSKIN_CLOAK => {
                let fits = self.the_object_with_verb(object, Some("fit"));
                self.print_message(&format!("{fits} very tightly."));
            }
            ALCHEMY_SMOCK => self.hero.properties[ACID_RES].extrinsic |= W_ARMC,
            WATER_WALKING_BOOTS => {
                if self.hero.underwater {
                    self.spot_effects(true);
                }
                if std::mem::take(&mut self.context.loop_state.was_in_water)
                    && !self.hero.underwater
                {
                    self.make_known(WATER_WALKING_BOOTS);
                }
            }
            SPEED_BOOTS => {
                let fast = self.hero.properties[FAST].intrinsic;
                if old_property.is_empty() && fast & TIMEOUT == 0 {
                    self.make_known(object_type);
                    let more = if fast != 0 { " a bit more" } else { "" };
                    self.you_feel(&format!("yourself speed up{more}."));
                }
            }
            FUMBLE_BOOTS | GAUNTLETS_OF_FUMBLING => {
                if old_property.is_empty()
                    && self.hero.properties[FUMBLING].intrinsic & !TIMEOUT == 0
                {
                    let n = self.rng.roll(20);
                    self.hero
                        .increment_intrinsic_timeout(FUMBLING, i64::from(n));
                }
            }
            LEVITATION_BOOTS => {
                let p = self.hero.properties[LEVITATION];
                if old_property.is_empty()
                    && p.intrinsic == 0
                    && !p.blocked.contains(WornSlots::FROM_OUTSIDE)
                {
                    self.objects.get_mut(object).known = true;
                    self.display.state.update_status = true;
                    self.make_known(object_type);
                    self.float_up();
                    if self.hero.levitation() {
                        self.spot_effects(false);
                    }
                } else {
                    self.float_vs_flight();
                }
            }
            GAUNTLETS_OF_POWER => {
                self.make_known(object_type);
                self.display.state.update_status = true;
            }
            GAUNTLETS_OF_DEXTERITY | HELM_OF_BRILLIANCE => {
                self.adjust_attribute_bonus(object, special)
            }
            FEDORA => {
                if self.hero_extras.role.species == PM_ARCHEOLOGIST {
                    self.hero.change_luck(1);
                }
            }
            HELM_OF_CAUTION => self.see_monsters(),
            CORNUTHAUM => {
                let wizard = self.hero_extras.role.species == PM_WIZARD;
                self.hero.attribute_bonus.values[A_CHA] += if wizard { 1 } else { -1 };
                self.display.state.update_status = true;
                self.make_known(object_type);
            }
            HELM_OF_OPPOSITE_ALIGNMENT | DUNCE_CAP => self.cursing_helm_on(object),
            _ => {}
        }
        // Its enchantment shows on the status line.
        if self.hero_extras.armor_in(slot) == Some(object) && !self.objects.get(object).known {
            self.objects.get_mut(object).known = true;
            self.update_inventory();
        }
        if slot == ArmorSlot::Suit {
            self.dragon_armor_handling(object, true, true);
        }
    }

    /// A dunce cap or a helm of opposite alignment going on.
    /// C: do_wear.c:Helmet_on()
    fn cursing_helm_on(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let object_type = o.kind;
        if object_type == HELM_OF_OPPOSITE_ALIGNMENT {
            let odd = !o.id.is_multiple_of(2);
            self.objects.get_mut(object).known = true;
            let align = self.hero.alignment.kind;
            let new = if align != 0 {
                -align
            } else if odd {
                -1
            } else {
                1
            };
            self.hero_change_alignment(new, true);
        }
        if !self.objects.get(object).cursed {
            if self.hero.blind() {
                let name = self.the_object_with_verb(object, Some("vibrate"));
                self.print_message(&format!("{name} for a moment."));
            } else {
                let name = self.the_object_with_verb(object, Some("glow"));
                let black = self.hero.hallucination_color(&mut self.rng, Some("black"));
                self.print_message(&format!("{name} {black} for a moment."));
            }
            self.curse(object);
            if self.hero.blind() {
                self.set_buc_known(object, false);
            } else if self.hero_extras.role.species == PM_CLERIC {
                self.set_buc_known(object, true);
            } else if self.objects.get(object).buc_known {
                self.update_inventory();
            }
        }
        self.display.state.update_status = true;
        if self.hero.hallucination() {
            self.print_message("My brain hurts!");
        } else if object_type == DUNCE_CAP {
            let h = &self.hero;
            let usual = i32::from(h.attributes.values[A_INT])
                + i32::from(h.attribute_bonus.values[A_INT])
                + i32::from(h.attribute_temporary.values[A_INT]);
            let how = if i32::from(self.current_attribute(A_INT)) <= usual {
                "like sitting in a corner"
            } else {
                "giddy"
            };
            self.you_feel(&format!("{how}."));
        } else {
            self.make_known(HELM_OF_OPPOSITE_ALIGNMENT);
        }
    }

    /// Takes off the armor in `slot`.
    /// C: do_wear.c:Shirt_off()
    /// C: do_wear.c:Armor_off()
    /// C: do_wear.c:Cloak_off()
    /// C: do_wear.c:Boots_off()
    /// C: do_wear.c:Gloves_off()
    /// C: do_wear.c:Helmet_off()
    /// C: do_wear.c:Shield_off()
    /// C: do_wear.c:Armor_gone()
    pub(crate) fn armor_off(&mut self, slot: ArmorSlot) {
        let object = self
            .hero_extras
            .armor_in(slot)
            .expect("armor_off() is called for a filled slot");
        let mask = slot.mask();
        let o = self.objects.get(object);
        let (object_type, special, in_use) = (o.kind, o.special, o.in_use);
        let old_property = self.hero.old_property(&self.catalog, object_type, mask);
        self.context.action.takeoff.mask &= !mask;
        let cancelled = self.context.action.takeoff.cancelled_donning;
        match slot {
            ArmorSlot::Helmet => {
                match object_type {
                    FEDORA => {
                        if self.hero_extras.role.species == PM_ARCHEOLOGIST {
                            self.hero.change_luck(-1);
                        }
                    }
                    DUNCE_CAP => self.display.state.update_status = true,
                    CORNUTHAUM if !cancelled => {
                        let wizard = self.hero_extras.role.species == PM_WIZARD;
                        self.hero.attribute_bonus.values[A_CHA] += if wizard { -1 } else { 1 };
                        self.display.state.update_status = true;
                    }
                    HELM_OF_TELEPATHY | HELM_OF_CAUTION => {
                        self.set_worn(None, mask);
                        self.see_monsters();
                        return;
                    }
                    HELM_OF_BRILLIANCE if !cancelled => {
                        self.adjust_attribute_bonus(object, -special)
                    }
                    HELM_OF_OPPOSITE_ALIGNMENT => {
                        let base = self.hero.base_alignments[0];
                        self.hero_change_alignment(base, false);
                    }
                    _ => {}
                }
                self.set_worn(None, mask);
                self.context.action.takeoff.cancelled_donning = false;
            }
            ArmorSlot::Gloves => {
                let on_purpose = !self.context.action.monster_moving && !in_use;
                match object_type {
                    GAUNTLETS_OF_FUMBLING => self.hero.stop_fumbling(old_property),
                    GAUNTLETS_OF_POWER => {
                        self.make_known(object_type);
                        self.display.state.update_status = true;
                    }
                    GAUNTLETS_OF_DEXTERITY if !cancelled => {
                        self.adjust_attribute_bonus(object, -special)
                    }
                    _ => {}
                }
                self.set_worn(None, mask);
                self.context.action.takeoff.cancelled_donning = false;
                self.encumbrance_message();
                if self.hero.glib() {
                    self.make_glib(0);
                }
                let weapon = self.hero_extras.worn.weapon;
                self.wielded_corpse_petrifies(weapon, Some(object), on_purpose);
            }
            ArmorSlot::Boots => {
                self.set_worn(None, mask);
                match object_type {
                    SPEED_BOOTS if !self.hero.very_fast() && !cancelled => {
                        self.make_known(object_type);
                        let bit = if self.hero.fast() { " a bit" } else { "" };
                        self.you_feel(&format!("yourself slow down{bit}."));
                    }
                    WATER_WALKING_BOOTS => {
                        // Check for lava since fireproofed boots make it
                        // viable.
                        let (x, y) = (self.hero.position.x, self.hero.position.y);
                        let clings = self
                            .creature_type(crate::monster::traits::Creature::Hero)
                            .is_clinger()
                            && self.topology.has_ceiling(self.hero.level);
                        if (self.is_pool(x, y) || self.level.is_lava(x, y))
                            && !self.hero.levitation()
                            && !self.flying()
                            && !clings
                            && !cancelled
                            && self.options.instance_flags.in_lava_effects == 0
                        {
                            // Make boots known in case you survive the drowning.
                            self.make_known(object_type);
                            self.spot_effects(true);
                        }
                    }
                    ELVEN_BOOTS => self.toggle_stealth(object, old_property, false),
                    FUMBLE_BOOTS => self.hero.stop_fumbling(old_property),
                    LEVITATION_BOOTS => {
                        let p = self.hero.properties[LEVITATION];
                        if old_property.is_empty()
                            && p.intrinsic == 0
                            && !p.blocked.contains(WornSlots::FROM_OUTSIDE)
                            && !cancelled
                        {
                            self.float_down(0, WornSlots::empty());
                            self.make_known(object_type);
                        } else {
                            self.float_vs_flight();
                        }
                    }
                    _ => {}
                }
                self.context.action.takeoff.cancelled_donning = false;
            }
            ArmorSlot::Cloak => {
                self.set_worn(None, mask);
                let (x, y) = (self.hero.position.x, self.hero.position.y);
                match object_type {
                    ELVEN_CLOAK => self.toggle_stealth(object, old_property, false),
                    CLOAK_OF_DISPLACEMENT => {
                        self.toggle_displacement(Some(object), old_property, false)
                    }
                    MUMMY_WRAPPING => {
                        if self.hero.invisible() && !self.hero.blind() {
                            self.update_location(x, y);
                            self.you(if self.hero.see_invisible() {
                                "can see through yourself."
                            } else {
                                "can no longer see yourself."
                            });
                        }
                    }
                    CLOAK_OF_INVISIBILITY => {
                        if old_property.is_empty()
                            && self.hero.properties[INVIS].intrinsic == 0
                            && !self.hero.blind()
                        {
                            self.make_known(object_type);
                            self.update_location(x, y);
                            let what = if self.hero.see_invisible() {
                                "no longer see through yourself"
                            } else {
                                "see yourself"
                            };
                            self.print_message(&format!("Suddenly you can {what}."));
                        }
                    }
                    ALCHEMY_SMOCK => self.hero.properties[ACID_RES].extrinsic &= !W_ARMC,
                    _ => {}
                }
            }
            ArmorSlot::Suit => {
                let shone = self.objects.get(object).lit && self.objects.artifact_light(object);
                self.set_worn(None, mask);
                self.context.action.takeoff.cancelled_donning = false;
                if shone && !self.objects.artifact_light(object) {
                    self.report_end_of_light(object);
                }
                let on_purpose =
                    !self.context.action.monster_moving && !self.objects.get(object).in_use;
                self.dragon_armor_handling(object, false, on_purpose);
            }
            ArmorSlot::Shield | ArmorSlot::Shirt => self.set_worn(None, mask),
        }
    }

    /// The second property of dragon armor `object`, going on or off.
    /// C: do_wear.c:dragon_armor_handling()
    fn dragon_armor_handling(&mut self, object: ObjectId, putting_on: bool, on_purpose: bool) {
        let object_type = self.objects.get(object).kind;
        let prop = match object_type {
            BLACK_DRAGON_SCALES | BLACK_DRAGON_SCALE_MAIL => DRAIN_RES,
            BLUE_DRAGON_SCALES | BLUE_DRAGON_SCALE_MAIL => FAST,
            GREEN_DRAGON_SCALES | GREEN_DRAGON_SCALE_MAIL => SICK_RES,
            RED_DRAGON_SCALES | RED_DRAGON_SCALE_MAIL => INFRAVISION,
            ORANGE_DRAGON_SCALES | ORANGE_DRAGON_SCALE_MAIL => FREE_ACTION,
            YELLOW_DRAGON_SCALES | YELLOW_DRAGON_SCALE_MAIL => STONE_RES,
            WHITE_DRAGON_SCALES | WHITE_DRAGON_SCALE_MAIL => SLOW_DIGESTION,
            _ => return,
        };
        if putting_on {
            if prop == FAST && !self.hero.very_fast() {
                let more = if self.hero.fast() { " a bit more" } else { "" };
                self.you(&format!("speed up{more}."));
            }
            self.hero.properties[prop].extrinsic |= W_ARM;
        } else {
            self.hero.properties[prop].extrinsic &= !W_ARM;
            if prop == FAST
                && !self.hero.very_fast()
                && !self.context.action.takeoff.cancelled_donning
            {
                self.you("slow down.");
            }
            if prop == STONE_RES {
                let weapon = self.hero_extras.worn.weapon;
                self.wielded_corpse_petrifies(weapon, Some(object), on_purpose);
            }
        }
        if prop == INFRAVISION {
            self.see_monsters();
        }
    }

    /// Puts on amulet `object`.
    /// C: do_wear.c:Amulet_on()
    fn amulet_on(&mut self, object: ObjectId) {
        self.remove_worn_item(object);
        self.set_worn(Some(object), W_AMUL);
        let mut on_msg_done = false;
        let object_type = self.objects.get(object).kind;
        match object_type {
            AMULET_OF_MAGICAL_BREATHING => {
                // Whether the hero was in danger with it off.
                self.hero.properties[MAGICAL_BREATHING].extrinsic &= !W_AMUL;
                let danger = self.region_danger();
                self.hero.properties[MAGICAL_BREATHING].extrinsic |= W_AMUL;
                if danger {
                    self.make_known(object_type);
                    self.on_message(object);
                    on_msg_done = true;
                    self.you("are no longer bothered by the poison gas.");
                }
            }
            AMULET_OF_UNCHANGING => {
                if self.hero.properties[SLIMED].intrinsic != 0 {
                    self.make_slimed(0, None);
                }
            }
            AMULET_OF_CHANGE => {
                let sex = self.hero_form_gender();
                if !self.hero.has_property(UNCHANGING) {
                    self.change_sex();
                }
                let changed = self.hero_form_gender() != sex;
                if changed {
                    self.make_known(object_type);
                }
                self.on_message(object); // Show "amulet of change (being worn)".
                on_msg_done = true;
                // Don't use same message as polymorph.
                if changed {
                    self.update_location(self.hero.position.x, self.hero.position.y);
                    self.display.state.update_status = true;
                    let sex = if self.flags.female {
                        "feminine"
                    } else {
                        "masculine"
                    };
                    self.you(&format!("are suddenly very {sex}!"));
                } else {
                    // Already polymorphed into single-gender monster; only
                    // changed the character's base sex.
                    self.you("don't feel like yourself.");
                }
                let new_sex = self.hero_form_gender();
                self.log_new_form(false, sex, new_sex);
                self.print_message_the("amulet disintegrates!");
                if !changed && self.objects.get(object).description_known {
                    self.try_call(object);
                }
                self.use_up(object);
            }
            AMULET_OF_STRANGULATION => {
                if self.can_be_strangled(crate::monster::traits::Creature::Hero)
                    && self.hero.properties[STRANGLED].intrinsic == 0
                {
                    self.make_known(object_type);
                    self.hero.properties[STRANGLED].intrinsic = 6;
                    self.display.state.update_status = true;
                    self.on_message(object);
                    on_msg_done = true;
                    self.print_message("It constricts your throat!");
                }
            }
            AMULET_OF_RESTFUL_SLEEP => {
                let new_sleep = i64::from(self.rng.roll(98)) + 2;
                let p = &mut self.hero.properties[SLEEPY].intrinsic;
                let old_sleep = *p & TIMEOUT;
                if new_sleep < old_sleep || old_sleep == 0 {
                    *p = (*p & !TIMEOUT) | new_sleep;
                }
            }
            AMULET_OF_FLYING => {
                self.float_vs_flight();
                if self.flying() {
                    self.hero.properties[FLYING].extrinsic &= !W_AMUL;
                    let already = self.flying();
                    self.hero.properties[FLYING].extrinsic |= W_AMUL;
                    if !already {
                        self.make_known(object_type);
                        self.on_message(object);
                        on_msg_done = true;
                        self.display.state.update_status = true;
                        self.you("are now in flight.");
                    }
                }
            }
            AMULET_OF_GUARDING => {
                self.make_known(object_type);
                self.find_armor_class();
            }
            _ => {}
        }
        if !on_msg_done && let Some(amulet) = self.hero_extras.worn.amulet {
            self.on_message(amulet);
        }
    }

    /// Takes off the hero's amulet.
    /// C: do_wear.c:Amulet_off()
    pub(crate) fn amulet_off(&mut self) {
        let object = self
            .hero_extras
            .worn
            .amulet
            .expect("amulet_off() is called while an amulet is worn");
        let object_type = self.objects.get(object).kind;
        self.context.action.takeoff.mask &= !W_AMUL;
        let mut learn_it = false;
        // Those that say so before their effect ends.
        let early = matches!(
            object_type,
            AMULET_OF_ESP
                | AMULET_OF_MAGICAL_BREATHING
                | AMULET_OF_STRANGULATION
                | AMULET_OF_FLYING
        );
        let was_flying = self.flying();
        if early {
            self.set_worn(None, W_AMUL);
            self.off_message(object);
        }
        match object_type {
            AMULET_OF_ESP => self.see_monsters(),
            AMULET_OF_MAGICAL_BREATHING => {
                if self.underwater()
                    && !self
                        .creature_type(crate::monster::traits::Creature::Hero)
                        .cant_drown()
                    && !self.swimming()
                {
                    let water =
                        self.hero
                            .hallucination_liquid(&self.program, &mut self.rng, "water");
                    self.you(&format!("suddenly inhale an unhealthy amount of {water}!"));
                    learn_it = true; // In case of life-saving.
                    self.hero_enters_water();
                }
                if self.region_danger() {
                    self.you("are breathing poison gas!");
                    learn_it = true;
                }
            }
            AMULET_OF_STRANGULATION => {
                if self.hero.properties[STRANGLED].intrinsic != 0 {
                    self.hero.properties[STRANGLED].intrinsic = 0;
                    self.display.state.update_status = true;
                    if self.hero.breathless(&self.catalog) {
                        let neck = self
                            .hero
                            .body_part(&self.catalog, crate::monster::body_parts::NECK);
                        self.your(&format!("{neck} is no longer constricted!"));
                    } else {
                        self.you("can breathe more easily!");
                    }
                    learn_it = true;
                }
            }
            AMULET_OF_RESTFUL_SLEEP => {
                self.set_worn(None, W_AMUL);
                let p = &mut self.hero.properties[SLEEPY];
                if p.extrinsic.is_empty() && p.intrinsic & !TIMEOUT == 0 {
                    p.intrinsic &= !TIMEOUT;
                }
            }
            AMULET_OF_FLYING => {
                self.float_vs_flight();
                if was_flying && !self.flying() {
                    self.display.state.update_status = true;
                    let at = self.hero.position;
                    let level = self.hero.level;
                    let over_liquid = self.is_pool(at.x, at.y)
                        || self.level.is_lava(at.x, at.y)
                        || self.topology.is_named(level, "water")
                        || self.topology.is_named(level, "air");
                    self.you(if over_liquid { "stop flying." } else { "land." });
                    learn_it = true;
                    self.spot_effects(true);
                }
            }
            AMULET_OF_GUARDING => self.find_armor_class(),
            _ => {}
        }
        self.set_worn(None, W_AMUL);
        if !early {
            self.off_message(object);
        }
        if learn_it {
            self.make_known(object_type);
        }
    }

    /// Learns about ring `object`, its effect having been `observed`.
    /// C: do_wear.c:learnring()
    fn learn_ring(&mut self, object: ObjectId, observed: bool) {
        let object_type = self.objects.get(object).kind;
        if observed {
            if self.catalog.object_types.types[object_type.index()].name_known {
                self.observe_object(object);
            } else if self.objects.get(object).description_known {
                self.make_known(object_type);
            }
        }
        let object_class = self.catalog.object_types.types[object_type.index()];
        if self.objects.get(object).description_known && object_class.name_known {
            if object_class.charged {
                self.objects.get_mut(object).known = true;
            }
            self.update_inventory();
        }
    }

    /// Adds `value` to the hero's attribute `which`, from ring `object`.
    /// C: do_wear.c:adjust_attrib()
    fn adjust_attribute_from_ring(&mut self, object: ObjectId, which: usize, value: i8) {
        let old = self.current_attribute(which);
        self.hero.attribute_bonus.values[which] += value;
        let observable = old != self.current_attribute(which);
        if observable || !self.extreme_attribute(which) {
            self.learn_ring(object, observable);
        }
        self.display.state.update_status = true;
    }

    /// Whether attribute `which` is as low or high as it can be.
    /// C: attrib.c:extremeattr()
    fn extreme_attribute(&self, which: usize) -> bool {
        let wears = |o: Option<ObjectId>, object_type| {
            o.is_some_and(|o| self.objects.get(o).kind == object_type)
        };
        let current = i32::from(self.current_attribute(which));
        let (mut low, mut high) = (3, 25);
        if which == A_STR {
            high = crate::hero::attributes::str19(25);
            if wears(self.hero_extras.worn.gloves, GAUNTLETS_OF_POWER) {
                low = high;
            }
        }
        if which == A_CON
            && self
                .hero_extras
                .wields_artifact(&self.objects, nethack_data::tables::ids::ART_OGRESMASHER)
        {
            low = high;
        }
        if (which == A_INT || which == A_WIS) && wears(self.hero_extras.worn.helmet, DUNCE_CAP) {
            low = 6;
            high = 6;
        }
        current == low || current == high
    }

    /// What ring `object` does, now that it is on.
    /// C: do_wear.c:Ring_on()
    pub(crate) fn ring_on(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, special) = (o.kind, o.special);
        let p = self.catalog.object_types.types[object_type.index()].property;
        let mut old_property = self.hero.properties[p].extrinsic;
        if Some(object) == self.hero_extras.worn.weapon {
            self.set_weapon(None);
        } else if Some(object) == self.hero_extras.worn.swap_weapon {
            self.set_swap_weapon(None);
        } else if Some(object) == self.hero_extras.worn.quiver {
            self.set_quiver(None);
        }
        // Unless the other hand has one like it.
        if old_property & W_RING != W_RING {
            old_property &= !W_RING;
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        match object_type {
            RIN_STEALTH => self.toggle_stealth(object, old_property, true),
            RIN_WARNING => self.see_monsters(),
            RIN_SEE_INVISIBLE => {
                self.set_mimic_blocking();
                self.see_monsters();
                if self.hero.invisible()
                    && old_property.is_empty()
                    && self.hero.properties[SEE_INVIS].intrinsic == 0
                    && !self.hero.blind()
                {
                    self.update_location(x, y);
                    self.print_message("Suddenly you are transparent, but there!");
                    self.learn_ring(object, true);
                }
            }
            RIN_INVISIBILITY => {
                let i = self.hero.properties[INVIS];
                if old_property.is_empty()
                    && i.intrinsic == 0
                    && i.blocked.is_empty()
                    && !self.hero.blind()
                {
                    self.learn_ring(object, true);
                    self.update_location(x, y);
                    self.self_invisibility_message();
                }
            }
            RIN_LEVITATION => {
                let l = self.hero.properties[LEVITATION];
                if old_property.is_empty()
                    && l.intrinsic == 0
                    && !l.blocked.contains(WornSlots::FROM_OUTSIDE)
                {
                    self.float_up();
                    self.learn_ring(object, true);
                    if self.hero.levitation() {
                        self.spot_effects(false);
                    }
                } else {
                    self.float_vs_flight();
                }
            }
            RIN_GAIN_STRENGTH => self.adjust_attribute_from_ring(object, A_STR, special),
            RIN_GAIN_CONSTITUTION => self.adjust_attribute_from_ring(object, A_CON, special),
            RIN_ADORNMENT => self.adjust_attribute_from_ring(object, A_CHA, special),
            RIN_INCREASE_ACCURACY => self.hero.to_hit_bonus += special,
            RIN_INCREASE_DAMAGE => self.hero.damage_bonus += special,
            RIN_PROTECTION_FROM_SHAPE_CHAN => self.freeze_shape_changers(),
            RIN_PROTECTION => {
                self.learn_ring(object, special != 0);
                if special != 0 {
                    self.find_armor_class();
                }
            }
            _ => {}
        }
    }

    /// What slips from the hero's slippery hands.
    /// C: do_wear.c:glibr()
    pub(crate) fn slippery_fingers(&mut self) {
        // `welded_hand` is the one a welded weapon is really in.
        let slips = |g: &mut Game, ring: Option<ObjectId>, welded_hand: bool| {
            ring.filter(|&r| {
                !g.objects.get(r).cursed
                    && g.hero_extras.worn.weapon.is_none_or(|w| {
                        !(g.welded(w) && welded_hand) || !g.objects.bimanual(&g.catalog, w)
                    })
            })
        };
        let righty = self.hero.is_right_handed();
        let left = slips(self, self.hero_extras.worn.left_ring, !righty);
        let right = slips(self, self.hero_extras.worn.right_ring, righty);
        let mut also = "";
        let no_limbs = self.catalog.monster_types[self.hero.current_species.index()].has_no_limbs();
        if self.hero_extras.worn.gloves.is_none()
            && (left.is_some() || right.is_some())
            && !no_limbs
        {
            let msg = if left.is_some() && right.is_some() {
                let fingers = self.fingers_or_gloves(false);
                format!("rings slip off your {fingers}.")
            } else {
                format!(
                    "ring slips off your {}.",
                    self.hero.body_part(&self.catalog, FINGER)
                )
            };
            self.your(&msg);
            also = "also ";
            for ring in [left, right].into_iter().flatten() {
                self.ring_off(ring, false);
                self.drop_carried(ring);
                self.context.loop_state.canned_queue.clear();
            }
        }
        let hand = self.hero.body_part(&self.catalog, HAND);
        let off_hand = if self.hero.is_right_handed() {
            "left "
        } else {
            "right "
        };
        let main_hand = if self.hero.is_right_handed() {
            "right "
        } else {
            "left "
        };
        let mut other_weapon = None;
        let was_two_weapon = self.hero.two_weapon && self.hero_extras.worn.swap_weapon.is_some();
        if let Some(object) = self.hero_extras.worn.swap_weapon.filter(|_| was_two_weapon) {
            let mut what = self.objects.slipping_name(&self.catalog, object);
            if self.objects.get(object).quantity > 1 {
                what = plural(&what);
            }
            let slip = self.objects.object_tense(&self.catalog, object, "slip");
            self.your(&format!("{what} {also}{slip} from your {off_hand}{hand}."));
            also = "also ";
            other_weapon = Some(what);
            self.set_swap_weapon(None);
            self.hero.two_weapon = false;
            self.context.loop_state.canned_queue.clear();
            if self.can_let_go(object, "") {
                self.drop_carried(object);
            }
        }
        let Some(object) = self.hero_extras.worn.weapon else {
            return;
        };
        if self.objects.get(object).kind == AKLYS || self.welded(object) {
            return;
        }
        let mut what = self.objects.slipping_name(&self.catalog, object);
        let other = if other_weapon.is_some_and(|o| {
            crate::object::names::grammar::make_singular(o.as_bytes()) == what.as_bytes()
        }) {
            "other "
        } else {
            ""
        };
        let quantity = self.objects.get(object).quantity;
        if quantity > 1 {
            if what == "food" {
                self.objects.get_mut(object).quantity = 1;
            } else {
                what = plural(&what);
            }
        }
        let hand = if self.objects.bimanual(&self.catalog, object) {
            plural(hand)
        } else if was_two_weapon {
            format!("{main_hand}{hand}")
        } else {
            hand.to_owned()
        };
        let whose = if what.starts_with("corpse") {
            "The"
        } else {
            "Your"
        };
        let slip = self.objects.object_tense(&self.catalog, object, "slip");
        self.print_message(&format!(
            "{whose} {other}{what} {also}{slip} from your {hand}."
        ));
        self.objects.get_mut(object).quantity = quantity;
        self.set_weapon(None);
        self.context.loop_state.canned_queue.clear();
        if self.can_let_go(object, "") {
            self.drop_carried(object);
        }
    }

    /// Takes off ring `object`.
    /// C: do_wear.c:Ring_off()
    /// C: do_wear.c:Ring_gone()
    /// C: do_wear.c:Ring_off_or_gone()
    pub(crate) fn ring_off(&mut self, object: ObjectId, gone: bool) {
        let o = self.objects.get(object);
        let (object_type, special, mask) = (o.kind, o.special, o.worn_mask & W_RING);
        self.context.action.takeoff.mask &= !mask;
        if gone {
            self.set_not_worn(Some(object));
        } else {
            self.set_worn(None, mask);
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        match object_type {
            RIN_STEALTH => {
                let other = self.hero.properties[STEALTH].extrinsic & !mask;
                self.toggle_stealth(object, other, false);
            }
            RIN_WARNING => self.see_monsters(),
            RIN_SEE_INVISIBLE => {
                if !self.hero.see_invisible() {
                    self.set_mimic_blocking();
                    self.see_monsters();
                }
                if self.hero.invisible() && !self.hero.see_invisible() && !self.hero.blind() {
                    self.update_location(x, y);
                    self.print_message("Suddenly you cannot see yourself.");
                    self.learn_ring(object, true);
                }
            }
            RIN_INVISIBILITY => {
                if !self.hero.invisible()
                    && self.hero.properties[INVIS].blocked.is_empty()
                    && !self.hero.blind()
                {
                    self.update_location(x, y);
                    let how = if self.hero.see_invisible() {
                        " completely"
                    } else {
                        ".."
                    };
                    self.your(&format!("body seems to unfade{how}."));
                    self.learn_ring(object, true);
                }
            }
            RIN_LEVITATION => {
                if !self.hero.properties[LEVITATION]
                    .blocked
                    .contains(WornSlots::FROM_OUTSIDE)
                {
                    self.float_down(0, WornSlots::empty());
                    if !self.hero.levitation() {
                        self.learn_ring(object, true);
                    }
                } else {
                    self.float_vs_flight();
                }
            }
            RIN_GAIN_STRENGTH => self.adjust_attribute_from_ring(object, A_STR, -special),
            RIN_GAIN_CONSTITUTION => self.adjust_attribute_from_ring(object, A_CON, -special),
            RIN_ADORNMENT => self.adjust_attribute_from_ring(object, A_CHA, -special),
            RIN_INCREASE_ACCURACY => self.hero.to_hit_bonus -= special,
            RIN_INCREASE_DAMAGE => self.hero.damage_bonus -= special,
            RIN_PROTECTION => {
                self.learn_ring(object, special != 0);
                if special != 0 {
                    self.find_armor_class();
                }
            }
            // Let the chameleons change again.
            RIN_PROTECTION_FROM_SHAPE_CHAN if !self.hero.protected_from_shape_changers() => {
                self.release_shape_changers();
            }
            _ => {}
        }
    }

    /// Puts on eyewear `object`.
    /// C: do_wear.c:Blindf_on()
    pub(super) fn blindfold_on(&mut self, object: ObjectId) {
        let already_blind = self.hero.blind();
        self.remove_worn_item(object);
        self.set_worn(Some(object), W_TOOL);
        self.on_message(object);
        let blind = self.hero.blind();
        if blind && !already_blind {
            if self.flags.verbose {
                self.you_cant("see any more.");
            }
            // Note what is under the ball & chain before the hero goes blind.
            if self.hero_extras.worn.ball.is_some() {
                self.remember_under_ball_and_chain(false);
            }
        } else if already_blind && !blind {
            if self.hero.roleplay.blind {
                self.print_message("For the first time in your life, you can see!");
                self.hero.roleplay.blind = false;
            } else {
                self.you("can see!");
            }
        }
        if blind != already_blind {
            self.toggle_blindness();
        }
    }

    /// Takes off eyewear `object`.
    /// C: do_wear.c:Blindf_off()
    pub(super) fn blindfold_off(&mut self, object: ObjectId) {
        let was_blind = self.hero.blind();
        self.context.action.takeoff.mask &= !W_TOOL;
        self.set_worn(None, W_TOOL);
        self.off_message(object);
        let lenses = self.objects.get(object).kind == LENSES;
        self.report_sight_after_blindfold(was_blind, lenses);
    }

    /// C: do_wear.c:Blindf_off()
    fn report_sight_after_blindfold(&mut self, was_blind: bool, lenses: bool) {
        let blind = self.hero.blind();
        if blind && was_blind {
            if !lenses {
                self.you("still cannot see.");
            }
        } else if blind {
            self.you_cant("see anything now!");
            if self.hero_extras.worn.ball.is_some() {
                self.remember_under_ball_and_chain(false);
            }
        } else if was_blind {
            if self.engulfer_blinds_hero_again() {
                return;
            }
            self.you("can see again.");
        }
        if blind != was_blind {
            self.toggle_blindness();
        }
    }

    /// The hero's blindfold, lenses or towel slip off, with no word but of
    /// what that does to their sight.
    /// C: do_wear.c:Blindf_off()
    pub(crate) fn blindfold_off_quietly(&mut self) {
        let was_blind = self.hero.blind();
        let lenses = self
            .hero_extras
            .worn
            .blindfold
            .is_some_and(|b| self.objects.get(b).kind == LENSES);
        self.context.action.takeoff.mask &= !W_TOOL;
        self.set_worn(None, W_TOOL);
        self.report_sight_after_blindfold(was_blind, lenses);
    }

    /// Runs the put-on effects of every worn item, as for the starting
    /// gear (C passes a null object), in C's order.
    /// C: do_wear.c:set_wear()
    pub(crate) fn set_wear_all(&mut self) {
        self.hero_extras.donning_initial_gear = true;
        let w = self.hero_extras.worn;
        assert!(
            w.blindfold.is_none()
                && w.right_ring.is_none()
                && w.left_ring.is_none()
                && w.amulet.is_none(),
            "the starting gear has no accessories to put on"
        );
        for slot in ArmorSlot::ALL {
            self.armor_on(slot);
        }
        self.hero_extras.donning_initial_gear = false;
    }

    /// Runs the put-on effects of worn `object`.
    /// C: do_wear.c:set_wear()
    pub(super) fn set_wear(&mut self, object: ObjectId) {
        let w = self.hero_extras.worn;
        if w.blindfold == Some(object) {
            self.blindfold_on(object);
        } else if w.right_ring == Some(object) || w.left_ring == Some(object) {
            self.ring_on(object);
        } else if w.amulet == Some(object) {
            self.amulet_on(object);
        } else if let Some(slot) = ArmorSlot::ALL
            .into_iter()
            .find(|&s| self.hero_extras.armor_in(s) == Some(object))
        {
            self.armor_on(slot);
        }
    }

    /// Takes off or unwields `object`; the hero stays chained to the ball.
    pub(crate) fn remove_worn_item(&mut self, object: ObjectId) {
        self.remove_worn_item_or_chain(object, false);
    }

    /// Takes off or unwields `object`, and with `unchain` frees the hero if it
    /// is the iron ball or its chain.
    /// C: steal.c:remove_worn_item()
    pub(crate) fn remove_worn_item_or_chain(&mut self, object: ObjectId, unchain: bool) {
        if self.hero_extras.donning(&self.context, object) {
            self.context.cancel_don();
        }
        let mask = self.objects.get(object).worn_mask;
        if mask.is_empty() {
            return;
        }
        let in_use = std::mem::replace(&mut self.objects.get_mut(object).in_use, true);
        if mask.intersects(W_ARMOR) {
            let slot = ArmorSlot::ALL
                .into_iter()
                .find(|&slot| self.hero_extras.armor_in(slot) == Some(object))
                .expect("W_ARMOR in its mask means an armor slot holds it");
            self.armor_off(slot);
        } else if mask.contains(W_AMUL) {
            self.amulet_off();
        } else if mask.intersects(W_RING) {
            self.ring_off(object, true);
        } else if mask.contains(W_TOOL) {
            self.blindfold_off(object);
        } else if mask.intersects(W_WEAPONS) {
            for slot in [W_WEP, W_SWAPWEP, W_QUIVER] {
                if mask.contains(slot) {
                    self.weapon_slot_gone(slot);
                }
            }
        }
        if self
            .objects
            .get(object)
            .worn_mask
            .intersects(W_BALL | W_CHAIN)
        {
            if unchain {
                self.unpunish();
            }
            if !self.objects.contains(object) {
                return; // That was the chain.
            }
        } else if !self.objects.get(object).worn_mask.is_empty() {
            self.set_not_worn(Some(object));
        }
        self.objects.get_mut(object).in_use = in_use;
    }

    /// Takes off one worn thing.
    /// C: do_wear.c:armor_or_accessory_off()
    fn armor_or_accessory_off(&mut self, object: ObjectId) -> CommandResult {
        let mask = self.objects.get(object).worn_mask;
        if !mask.intersects(W_ARMOR | W_ACCESSORY) {
            self.you("are not wearing that.");
            return CommandResult::OK;
        }
        let w = self.hero_extras.worn;
        let is = |slot: Option<ObjectId>| slot == Some(object);
        if is(w.skin) {
            self.you_cant("take that off; it's embedded.");
            return CommandResult::OK;
        }
        if (is(w.body_armor) && w.cloak.is_some())
            || (is(w.shirt) && (w.cloak.is_some() || w.body_armor.is_some()))
        {
            let mut what = String::new();
            if let Some(cloak) = w.cloak {
                what.push_str(&self.armor_simple_name(cloak));
            }
            if is(w.shirt)
                && let Some(suit) = w.body_armor
            {
                if w.cloak.is_some() {
                    what.push_str(" and ");
                }
                what.push_str(&self.armor_simple_name(suit));
            }
            self.you_cant(&format!(
                "take that off without taking off your {what} first."
            ));
            return CommandResult::OK;
        }
        self.context.reset_take_off();
        self.select_off(object);
        if self.context.action.takeoff.mask.is_empty() {
            return CommandResult::OK;
        }
        self.context.reset_take_off();
        if mask.intersects(W_ARMOR) {
            self.take_off_armor(object);
        } else if is(w.right_ring) || is(w.left_ring) {
            self.off_message(object);
            self.ring_off(object, false);
        } else if is(w.amulet) {
            self.amulet_off();
        } else {
            self.blindfold_off(object);
        }
        CommandResult::TIME
    }

    /// The `T` command.
    /// C: do_wear.c:dotakeoff()
    pub(crate) fn take_off_command(&mut self) -> CommandResult {
        let (armor, accessories, only) = self.hero_extras.count_worn_stuff(false);
        if armor == 0 && accessories == 0 {
            if let Some(skin) = self.hero_extras.worn.skin {
                let merged = if self.objects.get(skin).kind >= GRAY_DRAGON_SCALES {
                    "scales are"
                } else {
                    "scale mail is"
                };
                self.print_message_the(&format!("dragon {merged} merged with your skin!"));
                return CommandResult::OK;
            }
            self.print_message("Not wearing any armor or accessories.");
            return CommandResult::OK;
        }
        let object = if armor != 1
            || self.flags.is_careful(crate::flags::PARANOID_REMOVE)
            || self.context.loop_state.item_action_in_progress
        {
            match self.get_object("take off", take_off_ok, false, false) {
                Some(Chosen::Object(object)) => object,
                _ => return CommandResult::CANCEL,
            }
        } else {
            only.expect("with one piece worn, only holds it")
        };
        self.armor_or_accessory_off(object)
    }

    /// The item action for taking something off.
    /// C: do_wear.c:ia_dotakeoff()
    pub(crate) fn item_action_take_off(&mut self) -> CommandResult {
        self.context.loop_state.item_action_in_progress = true;
        let result = self.take_off_command();
        self.context.loop_state.item_action_in_progress = false;
        result
    }

    /// The `R` command.
    /// C: do_wear.c:doremring()
    pub(crate) fn remove_command(&mut self) -> CommandResult {
        let (armor, accessories, only) = self.hero_extras.count_worn_stuff(true);
        if armor == 0 && accessories == 0 {
            self.print_message("Not wearing any accessories or armor.");
            return CommandResult::OK;
        }
        let object = if accessories != 1
            || self.flags.is_careful(crate::flags::PARANOID_REMOVE)
            || !self.context.loop_state.canned_queue.is_empty()
        {
            match self.get_object("remove", remove_ok, false, false) {
                Some(Chosen::Object(object)) => object,
                _ => return CommandResult::CANCEL,
            }
        } else {
            only.expect("with one accessory worn, only holds it")
        };
        self.armor_or_accessory_off(object)
    }

    /// Whether worn `object` is stuck by a curse, saying so.
    /// C: do_wear.c:cursed()
    pub(crate) fn cursed(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (buc_known, worn, quantity, is_cursed) =
            (o.buc_known, o.worn_mask, o.quantity, o.cursed);
        let stuck = if Some(object) == self.hero_extras.worn.weapon {
            self.welded(object)
        } else {
            is_cursed
        };
        if !stuck {
            return false;
        }
        let o = self.objects.get(object);
        let subtype = self.catalog.object_types.types[o.kind.index()].subtype;
        let plural = (o.class == ARMOR_CLASS && (subtype == ARM_BOOTS || subtype == ARM_GLOVES))
            || o.kind == LENSES
            || quantity > 1;
        let slips = match self.hero_extras.worn.gloves {
            Some(_) => Some(object) == self.hero_extras.worn.weapon,
            None => worn.intersects(W_WEP | W_RING),
        };
        if self.hero.glib() && buc_known && slips {
            let what = self.fingers_or_gloves(true);
            self.print_message(&format!("Despite your slippery {what}, you can't."));
        } else {
            let they = if plural { "They are" } else { "It is" };
            self.you(&format!("can't.  {they} cursed."));
        }
        self.set_buc_known(object, true);
        true
    }

    /// Takes off armor `object`, which can take several turns.
    /// C: do_wear.c:armoroff()
    fn take_off_armor(&mut self, object: ObjectId) {
        if self.cursed(object) {
            return;
        }
        let object_type = self.objects.get(object).kind;
        let object_class = self.catalog.object_types.types[object_type.index()];
        let slot = ArmorSlot::of_armor_category(object_class.subtype);
        let unknown = format!(
            "Taking off unknown armor ({}: {})",
            object_type.0, object_class.subtype
        );
        if object_class.delay != 0 {
            let delay = -i32::from(object_class.delay);
            self.set_multi_turn(delay);
            self.context.loop_state.multi_reason = Some("disrobing".to_owned());
            if let Some(slot) = slot {
                let what = self.armor_simple_name(object);
                self.context.loop_state.after_move = Some(AfterMove::ArmorOff(slot));
                self.context.loop_state.can_move_message =
                    Some(format!("You finish taking off your {what}."));
            } else {
                self.impossible(&format!("{unknown}, delay {delay}"));
            }
        } else {
            if let Some(slot) = slot {
                self.armor_off(slot);
            } else {
                self.impossible(&format!("{unknown}, no delay"));
            }
            self.off_message(object);
        }
        self.context.action.takeoff.mask = WornSlots::empty();
        self.context.action.takeoff.what = WornSlots::empty();
    }

    /// Where the hero could wear armor `object` (C's `W_*` mask), if at
    /// all. With `noisy`, says why not.
    /// C: do_wear.c:canwearobj()
    /// C: do_wear.c:already_wearing()
    fn can_wear_object_noisy(&mut self, object: ObjectId) -> Option<WornSlots> {
        if let Some(weapon) = self.hero_extras.worn.weapon {
            // Asking whether it is welded tells the hero so.
            self.welded(weapon);
        }
        match self.can_wear_object(object) {
            Ok(mask) => Some(mask),
            Err(WearProblem::You(msg)) => {
                self.you(&msg);
                None
            }
            Err(WearProblem::Horns) => {
                let name = self.armor_simple_name(object);
                let form = &self.catalog.monster_types[self.hero.current_species.index()];
                let s = if form.horn_count() == 1 { "" } else { "s" };
                self.print_message_the(&format!("{name} won't fit over your horn{s}."));
                None
            }
            Err(WearProblem::StuckFeet) => {
                let feet = crate::object::names::grammar::plural(
                    self.hero
                        .body_part(&self.catalog, crate::monster::body_parts::FOOT),
                );
                let hero = self.hero.position;
                let surface = self.surface(hero.x, hero.y);
                self.your(&format!("{feet} are stuck in the {surface}!"));
                None
            }
            Err(WearProblem::Message(msg)) => {
                self.print_message(&msg);
                None
            }
            Err(WearProblem::Wearing(piece, article)) => {
                let name = self.armor_simple_name(piece);
                let name = if article { an(&name) } else { name };
                self.you(&format!("are already wearing {name}."));
                None
            }
            Err(WearProblem::Over(piece, before, after)) => {
                let name = self.armor_simple_name(piece);
                self.you(&format!("{before} {name}{after}"));
                None
            }
            Err(WearProblem::Slippery) => {
                let gloves = self.armor_simple_name(object);
                let fingers = self.fingers_or_gloves(false);
                self.your(&format!("{fingers} are too slippery to pull on {gloves}."));
                None
            }
        }
    }

    /// [`Game::can_wear_object_noisy`] without the messages.
    fn can_wear_object(&self, object: ObjectId) -> Result<WornSlots, WearProblem> {
        let polymorphed = self.hero.is_polymorphed();
        let form = self.catalog.monster_types[self.hero.current_species.index()];
        let o = self.objects.get(object);
        let object_class = &self.catalog.object_types.types[o.kind.index()];
        let w = &self.hero_extras.worn;
        let you = |s: &str| Err(WearProblem::You(s.to_owned()));
        if form.is_very_small() || form.has_no_hands() {
            return you("can't wear any armor in your current form.");
        }
        let slot = ArmorSlot::of_armor_category(object_class.subtype);
        let which = match slot {
            Some(ArmorSlot::Cloak) => "cloak",
            Some(ArmorSlot::Shirt) => "shirt",
            Some(ArmorSlot::Suit) => "suit",
            _ => "",
        };
        // Cloaks fit small forms, and mummy wrappings more.
        let fits = match slot {
            Some(ArmorSlot::Cloak) if o.kind == MUMMY_WRAPPING => form.wrapping_allowed(),
            Some(ArmorSlot::Cloak) => form.size == MZ_SMALL,
            _ => false,
        };
        if !which.is_empty()
            && form.cant_wear_armor()
            && !fits
            && self.racial_exception(crate::monster::traits::Creature::Hero, object) < 1
        {
            return Err(WearProblem::Message(format!(
                "The {which} will not fit on your body."
            )));
        }
        if o.worn_mask.intersects(W_ARMOR) {
            return you("are already wearing that!");
        }
        let welded = w
            .weapon
            .filter(|&u| self.objects.will_weld(&self.catalog, u));
        let sword = |u: ObjectId| {
            if self.objects.is_sword(&self.catalog, u) {
                "sword"
            } else {
                "weapon"
            }
        };
        if let Some(u) = welded
            && self.objects.bimanual(&self.catalog, u)
            && matches!(slot, Some(ArmorSlot::Suit | ArmorSlot::Shirt))
        {
            return you(&format!("cannot do that while holding your {}.", sword(u)));
        }
        let Some(slot) = slot else {
            return Err(WearProblem::Message(
                "That is a silly thing to wear.".to_owned(),
            ));
        };
        match slot {
            ArmorSlot::Helmet => {
                if let Some(h) = w.helmet {
                    return Err(WearProblem::Wearing(h, true));
                }
                // Flimsy exception matches polymorph handling.
                if polymorphed && form.has_horns() && !self.objects.is_flimsy(&self.catalog, object)
                {
                    return Err(WearProblem::Horns);
                }
            }
            ArmorSlot::Shield => {
                if w.shield.is_some() {
                    return you("are already wearing a shield.");
                }
                if let Some(u) = w
                    .weapon
                    .filter(|&u| self.objects.bimanual(&self.catalog, u))
                {
                    return you(&format!(
                        "cannot wear a shield while wielding a two-handed {}.",
                        self.objects.two_handed_kind(&self.catalog, u)
                    ));
                }
                if self.hero.two_weapon {
                    return you("cannot wear a shield while wielding two weapons.");
                }
            }
            ArmorSlot::Boots => {
                if w.boots.is_some() {
                    return you("are already wearing boots.");
                }
                if polymorphed && form.slithy() {
                    return you("have no feet...");
                }
                if polymorphed && form.symbol == S_CENTAUR {
                    // "Rear hooves" would sound odd here.
                    return you("have too many hooves to wear boots.");
                }
                if self.hero.trap_turns != 0 {
                    let foot = self
                        .hero
                        .body_part(&self.catalog, crate::monster::body_parts::FOOT);
                    let message = match self.hero.trap_type {
                        crate::dungeon::trap::HOLD_BEAR_TRAP => format!("Your {foot} is trapped!"),
                        crate::dungeon::trap::HOLD_IN_FLOOR | crate::dungeon::trap::HOLD_LAVA => {
                            return Err(WearProblem::StuckFeet);
                        }
                        crate::dungeon::trap::HOLD_BURIED_BALL => {
                            let leg = self
                                .hero
                                .body_part(&self.catalog, crate::monster::body_parts::LEG);
                            format!("Your {leg} is attached to the buried ball!")
                        }
                        _ => String::new(),
                    };
                    if !message.is_empty() {
                        return Err(WearProblem::Message(message));
                    }
                }
            }
            ArmorSlot::Gloves => {
                if w.gloves.is_some() {
                    return you("are already wearing gloves.");
                }
                if let Some(u) = welded {
                    return you(&format!("cannot wear gloves over your {}.", sword(u)));
                }
                if self.hero.glib() {
                    return Err(WearProblem::Slippery);
                }
            }
            ArmorSlot::Shirt => {
                if w.shirt.is_some() {
                    return you("are already wearing a shirt.");
                }
                if let Some(cloak) = w.cloak {
                    return Err(WearProblem::Over(cloak, "can't wear that over your", "."));
                }
                if w.body_armor.is_some() {
                    return you("can't wear that over your armor.");
                }
            }
            ArmorSlot::Cloak => {
                if let Some(c) = w.cloak {
                    return Err(WearProblem::Wearing(c, true));
                }
            }
            ArmorSlot::Suit => {
                if let Some(cloak) = w.cloak {
                    return Err(WearProblem::Over(cloak, "cannot wear armor over a", "."));
                }
                if w.body_armor.is_some() {
                    return you("are already wearing some armor.");
                }
            }
        }
        Ok(slot.mask())
    }

    /// Puts on armor or an accessory.
    /// C: do_wear.c:accessory_or_armor_on()
    /// C: do_wear.c:already_wearing2()
    fn accessory_or_armor_on(&mut self, object: ObjectId) -> CommandResult {
        let o = self.objects.get(object);
        let (object_type, class, worn) = (o.kind, o.class, o.worn_mask);
        if worn.intersects(W_ACCESSORY | W_ARMOR) {
            self.you("are already wearing that!");
            return CommandResult::OK;
        }
        let armor = class == ARMOR_CLASS;
        let ring = class == RING_CLASS || object_type == MEAT_RING;
        let amulet = class == AMULET_CLASS;
        let eyewear = matches!(object_type, BLINDFOLD | TOWEL | LENSES);
        let mut mask = WornSlots::empty();
        if armor {
            let Some(m) = self.can_wear_object_noisy(object) else {
                return CommandResult::OK;
            };
            mask = m;
            if object_type == HELM_OF_OPPOSITE_ALIGNMENT
                && self.hero.level.dungeon == self.topology.special_dungeons.quest
            {
                let [current, original] = self.hero.base_alignments;
                self.you(if current == original {
                    "narrowly avoid losing all chance at your goal."
                } else {
                    "are suddenly overcome with shame and change your mind."
                });
                self.hero.divine_protection = 0; // Lose your god's protection.
                self.make_known(object_type);
                self.display.state.update_status = true;
                return CommandResult::TIME;
            }
        } else if ring {
            match self.ring_finger() {
                Ok(m) => mask = m,
                Err(result) => return result,
            }
        } else if amulet {
            if self.hero_extras.worn.amulet.is_some() {
                self.you("are already wearing an amulet.");
                return CommandResult::OK;
            }
        } else if eyewear {
            let form = &self.catalog.monster_types[self.hero.current_species.index()];
            if !form.has_head() {
                let what = self.a_simple_object_name(object);
                self.you(&format!("have no head to wear {what} on."));
                return CommandResult::OK;
            }
            if let Some(b) = self.hero_extras.worn.blindfold {
                match (self.objects.get(b).kind, object_type) {
                    (TOWEL, _) => {
                        let face = self
                            .hero
                            .body_part(&self.catalog, crate::monster::body_parts::FACE);
                        self.your(&format!("{face} is already covered by a towel."));
                    }
                    (BLINDFOLD, LENSES) => self
                        .you_cant("wear lenses because you're wearing a blindfold there already."),
                    (BLINDFOLD, _) => self.you("are already wearing a blindfold."),
                    (_, BLINDFOLD) => self.you_cant(
                        "wear a blindfold because you're wearing some lenses there already.",
                    ),
                    _ => self.you("are already wearing some lenses."),
                }
                return CommandResult::OK;
            }
        } else {
            self.you_cant("wear that!");
            return CommandResult::OK;
        }
        if !self.retouch_object(object, false) {
            return CommandResult::TIME; // Costs a turn even though it didn't get worn.
        }
        if armor {
            if worn.intersects(W_WEAPONS) {
                self.remove_worn_item(object);
            }
            self.context.loop_state.was_in_water = self.hero.underwater;
            self.set_worn(Some(object), mask);
            let slot = ArmorSlot::ALL
                .into_iter()
                .find(|s| s.mask() == mask)
                .expect("can_wear_object() gives armor one armor slot's mask");
            self.context.loop_state.after_move = Some(AfterMove::ArmorOn(slot));
            let delay = i32::from(self.catalog.object_types.types[object_type.index()].delay);
            if delay != 0 {
                self.set_multi_turn(-delay);
                self.context.loop_state.multi_reason = Some("dressing up".to_owned());
                self.context.loop_state.can_move_message =
                    Some("You finish your dressing maneuver.".to_owned());
            } else {
                self.end_multi_turn(Some(""));
                self.on_message(object);
            }
            self.context.action.takeoff.mask = WornSlots::empty();
            self.context.action.takeoff.what = WornSlots::empty();
        } else if ring {
            self.set_worn(Some(object), mask);
            self.ring_on(object);
            if self.objects.get(object).worn_mask.intersects(W_RING) {
                self.on_message(object);
            }
        } else if amulet {
            self.amulet_on(object);
        } else {
            self.blindfold_on(object);
        }
        CommandResult::TIME
    }

    /// Asks which hand a ring goes on: its mask, or what the command did
    /// if it cannot go on.
    fn ring_finger(&mut self) -> Result<WornSlots, CommandResult> {
        let w = self.hero_extras.worn;
        let form = self.catalog.monster_types[self.hero.current_species.index()];
        if form.has_no_limbs() {
            self.you("cannot make the ring stick to your body.");
            return Err(CommandResult::OK);
        }
        let ring = if form.humanoid() { "ring-" } else { "" };
        let mask = match (w.left_ring, w.right_ring) {
            (Some(_), Some(_)) => {
                let fingers = self.fingers_or_gloves(false);
                self.there(&format!("are no more {ring}{fingers} to fill."));
                return Err(CommandResult::OK);
            }
            (Some(_), None) => W_RINGR,
            (None, Some(_)) => W_RINGL,
            (None, None) => loop {
                let finger = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::FINGER);
                let query = format!("Which {ring}{finger}, Right or Left?");
                match self.ask_yes_no(&query, "rl", 0, true) {
                    0 | 0x1b => return Err(CommandResult::OK),
                    b'l' | b'L' => break W_RINGL,
                    b'r' | b'R' => break W_RINGR,
                    _ => {}
                }
            },
        };
        if let Some(gloves) = w.gloves {
            if self.hero.glib() {
                let name = self.armor_simple_name(gloves);
                self.your(&format!(
                    "{name} are too slippery to remove, so you cannot put on the ring."
                ));
                return Err(CommandResult::TIME);
            }
            if self.objects.get(gloves).cursed {
                let learned = !self.objects.get(gloves).buc_known;
                self.set_buc_known(gloves, true);
                self.you("cannot remove your gloves to put on the ring.");
                return Err(if learned {
                    CommandResult::TIME
                } else {
                    CommandResult::OK
                });
            }
        }
        if let Some(weapon) = w.weapon {
            let learned = !self.objects.get(weapon).buc_known;
            let main = if self.hero.is_right_handed() {
                W_RINGR
            } else {
                W_RINGL
            };
            let two = self.objects.bimanual(&self.catalog, weapon);
            if (mask == main || two) && self.welded(weapon) {
                let hand = self.hero.hands(&self.catalog, two);
                self.you(&format!(
                    "cannot free your weapon {hand} to put on the ring."
                ));
                return Err(if learned {
                    CommandResult::TIME
                } else {
                    CommandResult::OK
                });
            }
        }
        Ok(mask)
    }

    /// getobj()'s callback asks of each piece of armor carried whether it
    /// can be worn, which tells the hero if their weapon is welded.
    fn learn_weld(&mut self) {
        let armor = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .any(|o| {
                let o = self.objects.get(o);
                o.class == ARMOR_CLASS && !o.worn_mask.intersects(W_ARMOR)
            });
        if let Some(weapon) = self.hero_extras.worn.weapon
            && armor
        {
            self.welded(weapon);
        }
    }

    /// The `W` command.
    /// C: do_wear.c:dowear()
    pub(crate) fn wear_command(&mut self) -> CommandResult {
        let form = &self.catalog.monster_types[self.hero.current_species.index()];
        if form.is_very_small() || form.has_no_hands() {
            self.print_message("Don't even bother.");
            return CommandResult::OK;
        }
        if self.hero_extras.fully_dressed() {
            self.you("are already wearing a full complement of armor.");
            return CommandResult::OK;
        }
        self.learn_weld();
        match self.get_object("wear", wear_ok, false, false) {
            Some(Chosen::Object(object)) => self.accessory_or_armor_on(object),
            _ => CommandResult::CANCEL,
        }
    }

    /// The `P` command.
    /// C: do_wear.c:doputon()
    pub(crate) fn put_on_command(&mut self) -> CommandResult {
        if self.hero_extras.fully_dressed() {
            let lenses = self
                .hero_extras
                .worn
                .blindfold
                .is_some_and(|b| self.objects.get(b).kind == LENSES);
            let eyewear = if lenses { "some lenses" } else { "a blindfold" };
            let form = &self.catalog.monster_types[self.hero.current_species.index()];
            let ring = if form.humanoid() { "ring-" } else { "" };
            let fingers = self.fingers_or_gloves(false);
            self.your(&format!(
                "{ring}{fingers} are full, and you're already wearing an amulet and {eyewear}."
            ));
            return CommandResult::OK;
        }
        self.learn_weld();
        match self.get_object("put on", put_on_ok, false, false) {
            Some(Chosen::Object(object)) => self.accessory_or_armor_on(object),
            _ => CommandResult::CANCEL,
        }
    }

    /// Marks worn `object` to be taken off, or says why it can't be.
    /// C: do_wear.c:select_off()
    /// C: do_wear.c:better_not_take_that_off()
    /// C: invent.c:carrying_stoning_corpse()
    pub(crate) fn select_off(&mut self, object: ObjectId) {
        let w = self.hero_extras.worn;
        let is = |slot: Option<ObjectId>| slot == Some(object);
        if is(w.right_ring) || is(w.left_ring) {
            if self.catalog.monster_types[self.hero.current_species.index()].has_no_limbs() {
                self.print_message_the("ring is stuck.");
                return;
            }
            let main = if self.hero.is_right_handed() {
                w.right_ring
            } else {
                w.left_ring
            };
            if let Some(weapon) = w.weapon
                && self.welded(weapon)
                && (is(main) || self.objects.bimanual(&self.catalog, weapon))
            {
                let hand = self.hero.hands(&self.catalog, false);
                self.you(&format!("cannot free a weapon {hand} to remove the ring."));
                self.set_buc_known(weapon, true);
                return;
            }
            if let Some(gloves) = w.gloves
                && (self.objects.get(gloves).cursed || self.hero.glib())
            {
                let slippery = if self.hero.glib() { "slippery " } else { "" };
                let name = self.armor_simple_name(gloves);
                self.you(&format!(
                    "cannot take off your {slippery}{name} to remove the ring."
                ));
                if !self.hero.glib() {
                    self.set_buc_known(gloves, true);
                }
                return;
            }
        }
        if is(w.gloves) {
            if let Some(weapon) = w.weapon
                && self.welded(weapon)
            {
                let what = if self.objects.is_sword(&self.catalog, weapon) {
                    "sword"
                } else {
                    "weapon"
                };
                self.you(&format!(
                    "are unable to take off your gloves while wielding that {what}."
                ));
                self.set_buc_known(weapon, true);
                return;
            }
            if self.hero.glib() {
                let name = self.armor_simple_name(object);
                let your = if self.objects.get(object).unpaid {
                    "The"
                } else {
                    "Your"
                };
                self.print_message(&format!("{your} {name} are too slippery to take off."));
                return;
            }
            let corpse = self
                .objects
                .object_chain(self.hero_extras.inventory)
                .into_iter()
                .find(|&o| self.objects.is_petrifying_corpse(&self.catalog, o));
            if let Some(corpse) = corpse {
                let gloves = self.armor_simple_name(object);
                let dead = self.objects.object_monster_name(&self.catalog, corpse);
                let query = format!("Take off your {gloves} despite carrying a dead {dead}?");
                if !self.ask_carefully(true, &query) {
                    return;
                }
            }
        }
        if is(w.boots) && self.hero.trap_turns != 0 {
            let foot = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::FOOT);
            if self.hero.trap_type == crate::dungeon::trap::HOLD_BEAR_TRAP {
                self.print_message_the(&format!(
                    "bear trap prevents you from pulling your {foot} out."
                ));
                return;
            }
            if self.hero.trap_type == crate::dungeon::trap::HOLD_IN_FLOOR {
                let feet = plural(foot);
                let hero = self.hero.position;
                let surface = self.surface(hero.x, hero.y);
                self.you(&format!(
                    "are stuck in the {surface}, and cannot pull your {feet} out."
                ));
                return;
            }
        }
        if is(w.body_armor) || is(w.shirt) {
            let cursed = |o: Option<ObjectId>| o.filter(|&o| self.objects.get(o).cursed);
            let mut why = None;
            if let Some(cloak) = cursed(w.cloak) {
                let name = self.armor_simple_name(cloak);
                why = Some((cloak, format!("remove your {name}")));
            } else if let Some(suit) = cursed(w.body_armor).filter(|_| is(w.shirt)) {
                why = Some((suit, "remove your suit".to_owned()));
            } else if let Some(weapon) = w.weapon
                && self.welded(weapon)
                && self.objects.bimanual(&self.catalog, weapon)
            {
                let what = self.objects.two_handed_kind(&self.catalog, weapon);
                why = Some((weapon, format!("release your {what}")));
            }
            if let Some((why, what)) = why {
                let name = self.object_name(object);
                let name = self.catalog.the(&mut self.program, &name);
                self.you(&format!("cannot {what} to take off {name}."));
                self.set_buc_known(why, true);
                return;
            }
        }
        let loose = is(w.quiver) || (is(w.swap_weapon) && !self.hero.two_weapon);
        if !loose && self.cursed(object) {
            return;
        }
        let slots = [
            (w.body_armor, W_ARM),
            (w.cloak, W_ARMC),
            (w.boots, W_ARMF),
            (w.gloves, W_ARMG),
            (w.helmet, W_ARMH),
            (w.shield, W_ARMS),
            (w.shirt, W_ARMU),
            (w.left_ring, W_RINGL),
            (w.right_ring, W_RINGR),
            (w.amulet, W_AMUL),
            (w.blindfold, W_TOOL),
            (w.weapon, W_WEP),
            (w.swap_weapon, W_SWAPWEP),
            (w.quiver, W_QUIVER),
        ];
        let (_, mask) = slots
            .into_iter()
            .find(|&(slot, _)| is(slot))
            .expect("select_off() is called for a worn object");
        self.context.action.takeoff.mask |= mask;
    }

    /// Takes off the next thing of the `A` command; returns it, if armor
    /// or an accessory that says so afterwards.
    /// C: do_wear.c:do_takeoff()
    fn take_off_item(&mut self) -> Option<ObjectId> {
        let was_two_weapon = self.hero.two_weapon;
        let what = self.context.action.takeoff.what;
        self.context.action.takeoff.mask |= WornSlots::SPECIAL;
        let mut taken = None;
        let w = self.hero_extras.worn;
        match what {
            W_WEP => {
                let weapon = w
                    .weapon
                    .expect("take_off() picks W_WEP only while wielding");
                if !self.cursed(weapon) {
                    self.set_weapon(None);
                    if was_two_weapon {
                        self.you("are no longer wielding either weapon.");
                    } else {
                        let how = self.empty_handed();
                        self.you(&format!("are {how}."));
                    }
                }
            }
            W_SWAPWEP => {
                self.set_swap_weapon(None);
                self.you(if was_two_weapon {
                    "are no longer wielding two weapons at once."
                } else {
                    "no longer have a second weapon readied."
                });
            }
            W_QUIVER => {
                self.set_quiver(None);
                self.you("no longer have ammunition readied.");
            }
            W_TOOL => {
                let object = w
                    .blindfold
                    .expect("take_off() picks W_TOOL only while eyewear is worn");
                if !self.cursed(object) {
                    self.blindfold_off(object);
                }
            }
            W_AMUL | W_RINGL | W_RINGR => {
                let object = match what {
                    W_AMUL => w.amulet,
                    W_RINGL => w.left_ring,
                    _ => w.right_ring,
                }
                .expect("take_off() picks only a filled accessory slot");
                taken = Some(object);
                if !self.cursed(object) {
                    if what == W_AMUL {
                        self.amulet_off();
                    } else {
                        self.ring_off(object, false);
                    }
                }
            }
            _ => {
                let slot = ArmorSlot::ALL
                    .into_iter()
                    .find(|s| s.mask() == what)
                    .expect("the masks left are those of armor slots");
                let object = self
                    .hero_extras
                    .armor_in(slot)
                    .expect("take_off() picks only a filled armor slot");
                taken = Some(object);
                if !self.cursed(object) {
                    self.armor_off(slot);
                }
            }
        }
        self.context.action.takeoff.mask &= !WornSlots::SPECIAL;
        taken
    }

    /// Goes on taking things off for the `A` command, as an occupation.
    /// C: do_wear.c:take_off()
    pub(crate) fn take_off(&mut self) -> i32 {
        const TAKEOFF_ORDER: [WornSlots; 14] = [
            W_TOOL, W_WEP, W_ARMS, W_ARMG, W_RINGL, W_RINGR, W_ARMC, W_ARMH, W_AMUL, W_ARM, W_ARMU,
            W_ARMF, W_SWAPWEP, W_QUIVER,
        ];
        if !self.context.action.takeoff.what.is_empty() {
            if self.context.action.takeoff.delay > 0 {
                self.context.action.takeoff.delay -= 1;
                return 1;
            }
            if let Some(object) = self.take_off_item() {
                self.off_message(object);
            }
            let what = self.context.action.takeoff.what;
            self.context.action.takeoff.mask &= !what;
            self.context.action.takeoff.what = WornSlots::empty();
        }
        let mask = self.context.action.takeoff.mask;
        if let Some(&next) = TAKEOFF_ORDER.iter().find(|&&m| mask.intersects(m)) {
            self.context.action.takeoff.what = next;
        }
        let what = self.context.action.takeoff.what;
        let disrobing = self.context.action.takeoff.activity();
        if what.is_empty() {
            self.context.action.takeoff.delay = 0;
            self.you(&format!("finish {disrobing}."));
            return 0;
        }
        let w = self.hero_extras.worn;
        let delay_of = |g: &Self, o: Option<ObjectId>| {
            o.map_or(0, |o| {
                i32::from(g.catalog.object_types.types[g.objects.get(o).kind.index()].delay)
            })
        };
        let mut delay = 0;
        // Outer clothes come off and go back on again.
        if what == W_ARMU && w.body_armor.is_some() {
            delay += 2 * delay_of(self, w.body_armor);
        }
        if (what == W_ARMU || what == W_ARM) && w.cloak.is_some() {
            delay += 2 * delay_of(self, w.cloak) + 1;
        }
        match ArmorSlot::ALL.into_iter().find(|s| s.mask() == what) {
            Some(slot) => delay += delay_of(self, self.hero_extras.armor_in(slot)),
            None => delay = 1,
        }
        // Starting the occupation adds one.
        if delay > 0 {
            delay -= 1;
        }
        self.context.action.takeoff.delay = delay;
        self.context
            .set_occupation(OccupationAction::TakeOff, &disrobing, 0);
        1
    }

    /// The `A` command: takes off several things.
    /// C: do_wear.c:doddoremarm()
    pub(crate) fn multi_take_off_command(&mut self) -> CommandResult {
        if !self.context.action.takeoff.what.is_empty()
            || !self.context.action.takeoff.mask.is_empty()
        {
            let disrobing = self.context.action.takeoff.activity();
            self.you(&format!("continue {disrobing}."));
            self.context
                .set_occupation(OccupationAction::TakeOff, &disrobing, 0);
            return CommandResult::OK;
        }
        let w = self.hero_extras.worn;
        let nothing = [
            w.weapon,
            w.swap_weapon,
            w.quiver,
            w.amulet,
            w.blindfold,
            w.left_ring,
            w.right_ring,
        ]
        .iter()
        .all(Option::is_none)
            && !self.hero_extras.wears_armor();
        if nothing {
            self.you("are not wearing anything.");
            return CommandResult::OK;
        }
        self.context.loop_state.menu_classes.add(0);
        if self.flags.menu_style == MENU_TRADITIONAL {
            if let ClassChoice::Menu { everything } = self.act_on_classes(Task::TakeOff, 0, false) {
                self.menu_take_off_armor(Some(everything));
            }
        } else {
            self.menu_take_off_armor(None);
        }
        let mask = self.context.action.takeoff.mask;
        if !mask.is_empty() {
            let activity: &[u8] = if mask.intersects(!W_WEAPONS) {
                b"disrobing"
            } else {
                b"disarming"
            };
            let disrobing = &mut self.context.action.takeoff.disrobing;
            for (to, &from) in disrobing.iter_mut().zip(activity) {
                *to = from as i8;
            }
            self.take_off();
        }
        CommandResult::OK
    }

    /// The item action for unwielding the alternate weapon.
    /// C: do_wear.c:remarm_swapwep()
    pub(crate) fn take_off_swap_weapon(&mut self) -> CommandResult {
        let hands = matches!(
            self.context.pop_queued_command(),
            Some(QueuedCommand::Key(b'-'))
        );
        let Some(swap) = self.hero_extras.worn.swap_weapon.filter(|_| hands) else {
            return CommandResult::FAIL;
        };
        let old_buc_known = self.objects.get(swap).buc_known;
        self.context.reset_take_off();
        self.context.action.takeoff.what = W_SWAPWEP;
        self.context.action.takeoff.mask = W_SWAPWEP;
        self.take_off_item();
        match self.hero_extras.worn.swap_weapon {
            Some(s) if self.objects.get(s).buc_known == old_buc_known => CommandResult::OK,
            _ => CommandResult::TIME,
        }
    }

    /// Asks with menus what the `A` command is to take off, for an `earlier`
    /// choice of everything or of classes, or else one asked for here.
    /// C: do_wear.c:menu_remarm()
    /// C: pickup.c:is_worn_by_type()
    fn menu_take_off_armor(&mut self, earlier: Option<bool>) {
        let style = self.flags.menu_style;
        let mut all = earlier.unwrap_or(style == MENU_PARTIAL);
        if earlier.is_none() && style == MENU_COMBINATION {
            match self.act_on_classes(Task::TakeOff, 0, true) {
                ClassChoice::Finished(_) => return,
                ClassChoice::Menu { everything } => all = everything,
                ClassChoice::Done(_) => {}
            }
        }
        let flags = CategoryFlags {
            all_types: true,
            buc_types: true,
            worn: true,
            ..CategoryFlags::default()
        };
        if earlier.is_none() && style == MENU_FULL {
            let picks = self.query_category(
                "What type of things do you want to take off?",
                self.hero_extras.inventory,
                flags,
                PICK_ANY,
            );
            if picks.is_empty() {
                return;
            }
            for (id, _) in picks {
                if id == ALL_TYPES_SELECTED {
                    all = true;
                } else {
                    self.context.loop_state.menu_classes.add(id);
                }
            }
        }
        let classes = &self.context.loop_state.menu_classes;
        all &= !b"uBUCX".iter().any(|&letter| classes.has(letter));
        let mut worn = Vec::new();
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.is_worn(object) && (all || self.allow_category(object)) {
                worn.push(object);
            }
        }
        if worn.is_empty() {
            if style != MENU_COMBINATION {
                self.there("is nothing else you can remove or unwield.");
            }
            return;
        }
        let flags = ObjectListFlags {
            use_inventory_letters: true,
            in_inventory_order: true,
            ..ObjectListFlags::default()
        };
        let picks = self.query_object_list("What do you want to take off?", &worn, flags, PICK_ANY);
        for (object, _) in picks.unwrap_or_default() {
            self.select_off(object);
        }
    }

    /// How suitable `object` is to wear or (`removing`) take off.
    /// C: do_wear.c:equip_ok()
    fn equip_ok(
        &self,
        object: Option<ObjectId>,
        removing: bool,
        accessory: bool,
    ) -> ObjectSuitability {
        let Some(object) = object else {
            return ObjectSuitability::Exclude;
        };
        let o = self.objects.get(object);
        let worn = o.worn_mask.intersects(W_ARMOR | W_ACCESSORY);
        if removing != worn {
            return ObjectSuitability::ExcludeInaccess;
        }
        if !matches!(o.class, ARMOR_CLASS | RING_CLASS | AMULET_CLASS)
            && !matches!(o.kind, MEAT_RING | BLINDFOLD | TOWEL | LENSES)
        {
            return ObjectSuitability::Exclude;
        }
        if accessory != (o.class != ARMOR_CLASS) {
            return ObjectSuitability::Downplay;
        }
        if o.class == ARMOR_CLASS && !removing && self.can_wear_object(object).is_err() {
            return ObjectSuitability::Downplay;
        }
        if removing
            && !self.context.loop_state.item_action_in_progress
            && self
                .hero_extras
                .inaccessible_equipment(&self.objects, object, o.class == RING_CLASS)
        {
            return ObjectSuitability::ExcludeInaccess;
        }
        ObjectSuitability::Suggest
    }

    /// Recomputes the hero's armor class.
    /// C: do_wear.c:find_ac()
    pub(crate) fn find_armor_class(&mut self) {
        let mut armor_class =
            i32::from(self.catalog.monster_types[self.hero.current_species.index()].armor_class);
        let w = self.hero_extras.worn;
        for o in [
            w.body_armor,
            w.cloak,
            w.helmet,
            w.boots,
            w.shield,
            w.gloves,
            w.shirt,
        ]
        .into_iter()
        .flatten()
        {
            armor_class -= self.objects.armor_bonus(&self.catalog, o);
        }
        for ring in [w.left_ring, w.right_ring].into_iter().flatten() {
            let r = self.objects.get(ring);
            if r.kind == RIN_PROTECTION {
                armor_class -= i32::from(r.special);
            }
        }
        if w.amulet
            .is_some_and(|a| self.objects.get(a).kind == AMULET_OF_GUARDING)
        {
            armor_class -= 2;
        }
        if self.hero.properties[PROTECTION].intrinsic & INTRINSIC != 0 {
            armor_class -= self.hero.divine_protection;
        }
        armor_class -= i32::from(self.hero.spell_protection);
        if armor_class.abs() > AC_MAX {
            armor_class = armor_class.signum() * AC_MAX;
        }
        if armor_class != i32::from(self.hero.armor_class) {
            self.hero.armor_class = armor_class as i8;
            self.display.state.update_status = true;
        }
    }
}

impl Context {
    /// Stops putting on or taking off `object`, which is leaving its slot,
    /// unless the `A` command is taking it off.
    /// C: do_wear.c:cancel_doff()
    pub(crate) fn cancel_doff(
        &mut self,
        hero_extras: &HeroExtras,
        object: ObjectId,
        slot_mask: WornSlots,
    ) {
        if !self.action.takeoff.mask.contains(WornSlots::SPECIAL)
            && hero_extras.donning(self, object)
        {
            self.cancel_don();
        }
        self.action.takeoff.mask &= !slot_mask;
    }
}

impl HeroExtras {
    /// Whether messages and discoveries are held back: for starting gear,
    /// or when what was going on never finished.
    fn quiet_change(&self, context: &Context, on: bool) -> bool {
        if on {
            self.donning_initial_gear
        } else {
            context.action.takeoff.cancelled_donning
        }
    }

    /// Whether armor `object` is being put on or taken off.
    /// C: do_wear.c:donning()
    pub(crate) fn donning(&self, context: &Context, object: ObjectId) -> bool {
        self.doffing(context, object)
            || ArmorSlot::ALL.into_iter().any(|slot| {
                self.armor_in(slot) == Some(object)
                    && context.loop_state.after_move == Some(AfterMove::ArmorOn(slot))
            })
    }

    /// Whether worn `object` is being taken off.
    /// C: do_wear.c:doffing()
    pub(crate) fn doffing(&self, context: &Context, object: ObjectId) -> bool {
        let what = context.action.takeoff.what;
        let w = &self.worn;
        let armor = ArmorSlot::ALL
            .into_iter()
            .find(|&slot| self.armor_in(slot) == Some(object));
        if let Some(slot) = armor {
            return context.loop_state.after_move == Some(AfterMove::ArmorOff(slot))
                || what == slot.mask();
        }
        [
            (w.amulet, W_AMUL),
            (w.left_ring, W_RINGL),
            (w.right_ring, W_RINGR),
            (w.blindfold, W_TOOL),
            (w.weapon, W_WEP),
            (w.swap_weapon, W_SWAPWEP),
            (w.quiver, W_QUIVER),
        ]
        .into_iter()
        .find(|&(worn, _)| worn == Some(object))
        .is_some_and(|(_, mask)| what == mask)
    }
}

impl Hero {
    /// The worn item `object`'s property from other sources than `mask`.
    fn old_property(
        &self,
        catalog: &Catalog,
        object_type: ObjectTypeId,
        mask: WornSlots,
    ) -> WornSlots {
        let p = catalog.object_types.types[object_type.index()].property;
        self.properties[p].extrinsic & !mask
    }
}

impl HeroExtras {
    /// Whether worn `object` is covered by something else worn (known to be
    /// cursed, if `only_if_known_cursed`).
    /// C: do_wear.c:inaccessible_equipment()
    pub(super) fn inaccessible_equipment(
        &self,
        objects: &ObjectStore,
        object: ObjectId,
        only_if_known_cursed: bool,
    ) -> bool {
        let w = &self.worn;
        let blocks = |cover: Option<ObjectId>| {
            cover.is_some_and(|c| {
                let c = objects.get(c);
                !only_if_known_cursed || (c.cursed && c.buc_known)
            })
        };
        let is = |slot: Option<ObjectId>| slot == Some(object);
        (is(w.body_armor) && blocks(w.cloak))
            || (is(w.shirt) && (blocks(w.body_armor) || blocks(w.cloak)))
            || ((is(w.left_ring) || is(w.right_ring)) && blocks(w.gloves))
    }
}

impl ObjectStore {
    /// The kind of thing `object` is, as it slips away.
    /// C: do_wear.c:glibr()
    fn slipping_name(&self, catalog: &Catalog, object: ObjectId) -> String {
        if self.is_sword(catalog, object) {
            "sword".to_owned()
        } else {
            self.weapon_description(catalog, object)
        }
    }

    /// C: do_wear.c:hard_helmet()
    pub(crate) fn hard_helmet(
        &self,
        catalog: &Catalog,
        object: Option<crate::game::ObjectId>,
    ) -> bool {
        let Some(object) = object else { return false };
        let o = self.get(object);
        let class = &catalog.object_types.types[o.kind.index()];
        let is_helmet = o.class == ARMOR_CLASS && class.subtype == ARM_HELM;
        is_helmet
            && ((IRON..=MITHRIL).contains(&class.material) || self.is_crackable(catalog, object))
    }
}

impl Hero {
    /// Fumbling from worn armor stops, unless `old_property` or a curse keeps
    /// it.
    fn stop_fumbling(&mut self, old_property: WornSlots) {
        let p = &mut self.properties[FUMBLING];
        if old_property.is_empty() && p.intrinsic & !TIMEOUT == 0 {
            p.intrinsic = 0;
            p.extrinsic = WornSlots::empty();
        }
    }
}

impl HeroExtras {
    /// What the hero wears in `slot`.
    fn armor_in(&self, slot: ArmorSlot) -> Option<ObjectId> {
        let w = &self.worn;
        match slot {
            ArmorSlot::Shirt => w.shirt,
            ArmorSlot::Suit => w.body_armor,
            ArmorSlot::Cloak => w.cloak,
            ArmorSlot::Boots => w.boots,
            ArmorSlot::Gloves => w.gloves,
            ArmorSlot::Helmet => w.helmet,
            ArmorSlot::Shield => w.shield,
        }
    }

    /// How many pieces of armor (counting only the outermost of cloak,
    /// suit and shirt) and accessories the hero wears, and the last
    /// counted of armor, or of accessories if `accessorizing`.
    /// C: do_wear.c:count_worn_stuff()
    fn count_worn_stuff(&self, accessorizing: bool) -> (usize, usize, Option<ObjectId>) {
        let w = &self.worn;
        let armor: Vec<_> = [
            w.helmet,
            w.shield,
            w.gloves,
            w.boots,
            w.cloak.or(w.body_armor).or(w.shirt),
        ]
        .into_iter()
        .flatten()
        .collect();
        let accessories: Vec<_> = [w.left_ring, w.right_ring, w.amulet, w.blindfold]
            .into_iter()
            .flatten()
            .collect();
        let last = if accessorizing {
            accessories.last()
        } else {
            armor.last()
        };
        (armor.len(), accessories.len(), last.copied())
    }

    /// Whether every armor slot and accessory place is in use.
    fn fully_dressed(&self) -> bool {
        let w = &self.worn;
        ArmorSlot::ALL
            .into_iter()
            .all(|s| self.armor_in(s).is_some())
            && [w.left_ring, w.right_ring, w.amulet, w.blindfold]
                .iter()
                .all(Option::is_some)
    }

    /// C: invent.c:wearing_armor()
    pub(crate) fn wears_armor(&self) -> bool {
        let mut slots = ArmorSlot::ALL.into_iter();
        slots.any(|slot| self.armor_in(slot).is_some())
    }
}

impl Context {
    /// Stops putting on or taking off armor.
    /// C: do_wear.c:cancel_don()
    pub(crate) fn cancel_don(&mut self) {
        self.action.takeoff.cancelled_donning =
            matches!(self.loop_state.after_move, Some(AfterMove::ArmorOn(_)));
        self.loop_state.after_move = None;
        self.loop_state.can_move_message = None;
        self.multi_turn = 0;
        self.action.takeoff.delay = 0;
        self.action.takeoff.what = WornSlots::empty();
    }

    /// Forgets an interrupted `A` command.
    /// C: do_wear.c:reset_remarm()
    pub(crate) fn reset_take_off(&mut self) {
        self.action.takeoff.what = WornSlots::empty();
        self.action.takeoff.mask = WornSlots::empty();
        self.action.takeoff.disrobing[0] = 0;
    }
}

/// Why the hero cannot wear a piece of armor.
#[derive(Debug)]
enum WearProblem {
    /// "You ...".
    You(String),
    /// The whole message.
    Message(String),
    /// Something is already worn there, named with an article or not.
    Wearing(ObjectId, bool),
    /// "You ... <armor>...".
    Over(ObjectId, &'static str, &'static str),
    /// The hero's fingers are slippery.
    Slippery,
    /// The hero's feet are stuck in the floor or lava.
    StuckFeet,
    /// The hero's horns are in the way.
    Horns,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;
    use crate::object::worn::HeroWorn;

    /// C's armcat_to_wornmask() in worn.c: each armor category's slot,
    /// and none (0) for any other number.
    #[test]
    fn armor_categories_have_their_slots() {
        for (category, slot) in [
            (ARM_SUIT, Some(W_ARM)),
            (ARM_SHIELD, Some(W_ARMS)),
            (ARM_HELM, Some(W_ARMH)),
            (ARM_GLOVES, Some(W_ARMG)),
            (ARM_BOOTS, Some(W_ARMF)),
            (ARM_CLOAK, Some(W_ARMC)),
            (ARM_SHIRT, Some(W_ARMU)),
            (7, None),
            (-1, None),
        ] {
            assert_eq!(
                ArmorSlot::of_armor_category(category).map(ArmorSlot::mask),
                slot,
                "{category}"
            );
        }
    }

    /// C's hard_helmet() in do_wear.c: a helmet of metal (iron to
    /// mithril) or of glass, which can crack; no other object.
    #[test]
    fn metal_and_glass_helmets_are_hard() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        assert!(!store.hard_helmet(&catalog, None));
        for (i, (kind, hard)) in [
            (HELMET, true),
            (ORCISH_HELM, true),
            (DWARVISH_IRON_HELM, true),
            (DENTED_POT, true),
            (HELM_OF_TELEPATHY, true),
            (HELM_OF_BRILLIANCE, true),
            (ELVEN_LEATHER_HELM, false),
            (FEDORA, false),
            (CORNUTHAUM, false),
            (DUNCE_CAP, false),
            (GAUNTLETS_OF_POWER, false),
            (LONG_SWORD, false),
        ]
        .into_iter()
        .enumerate()
        {
            let object = store.insert(Object {
                id: i as u32 + 1,
                kind,
                class: catalog.object_types.types[kind.index()].class,
                quantity: 1,
                ..Object::default()
            });
            assert_eq!(store.hard_helmet(&catalog, Some(object)), hard, "{kind:?}");
        }
    }

    const CLOAK: ObjectId = ObjectId(1);
    const SUIT: ObjectId = ObjectId(2);
    const SHIRT: ObjectId = ObjectId(3);
    const GLOVES: ObjectId = ObjectId(4);
    const LEFT_RING: ObjectId = ObjectId(5);
    const RIGHT_RING: ObjectId = ObjectId(6);
    const HELMET_WORN: ObjectId = ObjectId(7);

    /// Seven objects standing for worn things, with ids from 1; those in
    /// `known_cursed` are cursed and known to be.
    fn worn_things(known_cursed: &[ObjectId]) -> ObjectStore {
        let mut store = ObjectStore::default();
        for id in 1..=7 {
            let cursed = known_cursed.contains(&ObjectId(id));
            store.insert(Object {
                id,
                cursed,
                buc_known: cursed,
                worn_mask: W_ARMOR,
                quantity: 1,
                ..Object::default()
            });
        }
        store
    }

    /// The hero wears what `worn` says.
    fn wearing(worn: HeroWorn) -> HeroExtras {
        HeroExtras {
            worn,
            ..HeroExtras::default()
        }
    }

    /// C's inaccessible_equipment() in do_wear.c: a cloak covers the suit,
    /// a suit or a cloak covers the shirt, and gloves cover the rings;
    /// when only known curses count, only a cover known to be cursed does.
    #[test]
    fn worn_things_can_be_covered_by_others() {
        let everything = HeroWorn {
            cloak: Some(CLOAK),
            body_armor: Some(SUIT),
            shirt: Some(SHIRT),
            gloves: Some(GLOVES),
            left_ring: Some(LEFT_RING),
            right_ring: Some(RIGHT_RING),
            helmet: Some(HELMET_WORN),
            ..HeroWorn::default()
        };
        let no_cloak = HeroWorn {
            cloak: None,
            ..everything
        };
        let shirt_and_cloak = HeroWorn {
            body_armor: None,
            ..everything
        };
        let bare = HeroWorn {
            cloak: None,
            body_armor: None,
            gloves: None,
            ..everything
        };
        // (worn, known cursed, object, only if known cursed, covered)
        let cases = [
            (everything, &[][..], SUIT, false, true),
            (no_cloak, &[], SUIT, false, false),
            (everything, &[], SHIRT, false, true),
            (no_cloak, &[], SHIRT, false, true),
            (shirt_and_cloak, &[], SHIRT, false, true),
            (bare, &[], SHIRT, false, false),
            (everything, &[], LEFT_RING, false, true),
            (everything, &[], RIGHT_RING, false, true),
            (bare, &[], LEFT_RING, false, false),
            (everything, &[], HELMET_WORN, false, false),
            (everything, &[], CLOAK, false, false),
            (everything, &[], SUIT, true, false),
            (everything, &[CLOAK], SUIT, true, true),
            (everything, &[SUIT], SHIRT, true, true),
            (everything, &[CLOAK], SHIRT, true, true),
            (everything, &[SHIRT], SHIRT, true, false),
            (everything, &[GLOVES], LEFT_RING, true, true),
            (everything, &[], RIGHT_RING, true, false),
        ];
        for (worn, known_cursed, object, only_known, covered) in cases {
            let objects = worn_things(known_cursed);
            assert_eq!(
                wearing(worn).inaccessible_equipment(&objects, object, only_known),
                covered,
                "{object:?} known cursed {known_cursed:?} only those {only_known}, {worn:?}"
            );
        }
        // C checks that the cover is known to be cursed, not just cursed.
        let mut objects = worn_things(&[]);
        objects.get_mut(CLOAK).cursed = true;
        assert!(!wearing(everything).inaccessible_equipment(&objects, SUIT, true));
    }

    /// C's count_worn_stuff() in do_wear.c: helmet, shield, gloves, boots
    /// and only the outermost of cloak, suit and shirt count as armor,
    /// rings, amulet and blindfold as accessories; the last of each counted
    /// is the one taken off when it is the only one.
    #[test]
    fn worn_stuff_counts_only_the_outermost_body_armor() {
        let (helmet, shield, boots) = (Some(ObjectId(11)), Some(ObjectId(12)), Some(ObjectId(13)));
        let (amulet, blindfold) = (Some(ObjectId(14)), Some(ObjectId(15)));
        let cases = [
            (HeroWorn::default(), (0, 0, None), None),
            (
                HeroWorn {
                    shirt: Some(SHIRT),
                    ..HeroWorn::default()
                },
                (1, 0, Some(SHIRT)),
                None,
            ),
            (
                HeroWorn {
                    shirt: Some(SHIRT),
                    body_armor: Some(SUIT),
                    ..HeroWorn::default()
                },
                (1, 0, Some(SUIT)),
                None,
            ),
            (
                HeroWorn {
                    helmet,
                    gloves: Some(GLOVES),
                    cloak: Some(CLOAK),
                    body_armor: Some(SUIT),
                    shirt: Some(SHIRT),
                    left_ring: Some(LEFT_RING),
                    amulet,
                    ..HeroWorn::default()
                },
                (3, 2, Some(CLOAK)),
                amulet,
            ),
            (
                HeroWorn {
                    helmet,
                    boots,
                    shield,
                    right_ring: Some(RIGHT_RING),
                    blindfold,
                    ..HeroWorn::default()
                },
                (3, 2, boots),
                blindfold,
            ),
        ];
        for (worn, (armor, accessories, last_armor), last_accessory) in cases {
            let extras = wearing(worn);
            assert_eq!(
                extras.count_worn_stuff(false),
                (armor, accessories, last_armor),
                "{worn:?}"
            );
            assert_eq!(
                extras.count_worn_stuff(true),
                (armor, accessories, last_accessory),
                "{worn:?}"
            );
        }
    }

    /// C's wearing_armor() in invent.c: any of the seven armor slots in
    /// use; accessories do not count.
    #[test]
    fn wearing_armor_means_any_armor_slot() {
        let some = Some(ObjectId(1));
        for (worn, armored) in [
            (HeroWorn::default(), false),
            (
                HeroWorn {
                    amulet: some,
                    left_ring: some,
                    blindfold: some,
                    weapon: some,
                    ..HeroWorn::default()
                },
                false,
            ),
            (
                HeroWorn {
                    shirt: some,
                    ..HeroWorn::default()
                },
                true,
            ),
            (
                HeroWorn {
                    shield: some,
                    ..HeroWorn::default()
                },
                true,
            ),
            (
                HeroWorn {
                    boots: some,
                    ..HeroWorn::default()
                },
                true,
            ),
        ] {
            assert_eq!(wearing(worn).wears_armor(), armored, "{worn:?}");
        }
    }
}

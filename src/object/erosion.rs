// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c, zap.c, apply.c and weapon.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Things getting wet, rusting and corroding (from `trap.c`).
//!
//! C: trap.c

use crate::game::Catalog;
use crate::game::{Game, ObjectId};
use crate::object::ObjectStore;
use crate::object::creation::is_container;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::verb_tense;
use crate::shop::goods::Alteration;
use nethack_data::support::coord::Coord;
use nethack_data::tables::DamageType;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// How `erode_object()` behaves. With `EF_PAY`, the hero pays for damage to
/// a shop's goods.
/// C: EF_*
const EF_NONE: u32 = 0;
pub(crate) const EF_GREASE: u32 = 0x1;
pub(crate) const EF_DESTROY: u32 = 0x2;
pub(crate) const EF_VERBOSE: u32 = 0x4;
pub(crate) const EF_PAY: u32 = 0x8;

/// C: MAX_ERODE
const MAX_ERODE: u8 = 3;

/// C: ERODE_*
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ErosionType {
    Burn,
    Rust,
    Rot,
    Corrode,
    Crack,
}

/// What became of an object; C `ER_*`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ErosionOutcome {
    Nothing,
    Greased,
    Damaged,
    Destroyed,
}

impl Game {
    /// Erodes `object`, called `object_text` in messages. One that nothing carries
    /// is at C's `gb.bhitpos`, here `spot`.
    /// C: trap.c:erode_obj()
    pub(crate) fn erode_object(
        &mut self,
        object: ObjectId,
        object_text: Option<&str>,
        kind: ErosionType,
        flags: u32,
    ) -> ErosionOutcome {
        let at = self.context.projectile_position;
        let spot = self
            .context
            .loop_state
            .erode_spot
            .unwrap_or(Coord { x: at.x, y: at.y });
        let o = self.objects.get(object);
        let carrier = o
            .carrier
            .filter(|_| o.location == crate::object::OBJ_MINVENT);
        let hero_is_victim = self.objects.carried(object);
        let monster_visible = carrier.is_some_and(|m| self.can_see_monster(m));
        let object_visible = !hero_is_victim
            && carrier.is_none()
            && self.display.vision.can_see_location(spot.x, spot.y)
            && (!self.is_pool(spot.x, spot.y)
                || (self.underwater() && self.hero.distance_to(spot.x, spot.y) <= 2));
        let print = flags & EF_VERBOSE != 0;
        let (action, msg, by_the) = match kind {
            ErosionType::Burn => ("smoulder", "burnt", "heat"),
            ErosionType::Rust => ("rust", "rusted", "oxidation"),
            ErosionType::Rot => ("rot", "rotten", "decay"),
            ErosionType::Corrode => ("corrode", "corroded", "corrosion"),
            ErosionType::Crack => ("crack", "cracked", "impact"),
        };
        let mut check_grease = flags & EF_GREASE != 0;
        let vulnerable = match kind {
            ErosionType::Burn => {
                if hero_is_victim && self.inventory_resistance_check(AD_FIRE) {
                    return ErosionOutcome::Nothing;
                }
                check_grease = false;
                self.objects.is_flammable(&self.catalog, object)
            }
            ErosionType::Rust => self.objects.is_rust_prone(&self.catalog, object),
            ErosionType::Rot => {
                check_grease = false;
                self.objects.is_rottable(&self.catalog, object)
            }
            ErosionType::Corrode => {
                if hero_is_victim && self.inventory_resistance_check(AD_ACID) {
                    return ErosionOutcome::Nothing;
                }
                self.objects.is_corrodeable(&self.catalog, object)
            }
            ErosionType::Crack => self.objects.is_crackable(&self.catalog, object),
        };
        let primary = !matches!(kind, ErosionType::Rot | ErosionType::Corrode);
        let o = self.objects.get(object);
        let erosion = if primary { o.erosion } else { o.corrosion };
        let object_text = match object_text {
            Some(s) => s.to_owned(),
            None => self.object_name_with_corpse(object),
        };
        let mut object_text = object_text.as_str();
        if object_visible
            && nethack_data::support::util::compare_ignore_case_n(
                object_text.as_bytes(),
                b"the ",
                4,
            ) == 0
        {
            object_text = &object_text[4..];
        }
        // "Your", "The", or whose it is, starting a sentence or within one.
        let whose = |g: &mut Game, starts: bool| match carrier {
            Some(monster) if monster_visible => {
                let name = if starts {
                    g.monster_name_upper(monster)
                } else {
                    g.monster_name(monster)
                };
                possessive(&name)
            }
            _ => match (hero_is_victim, starts) {
                (true, true) => "Your",
                (true, false) => "your",
                (false, true) => "The",
                (false, false) => "the",
            }
            .to_owned(),
        };
        let seen = hero_is_victim || monster_visible || object_visible;
        let pays = flags & EF_PAY != 0;
        let cost = match kind {
            ErosionType::Burn => Alteration::Burn,
            ErosionType::Rust => Alteration::Rust,
            ErosionType::Rot => Alteration::Rot,
            ErosionType::Corrode => Alteration::Corrode,
            ErosionType::Crack => Alteration::Crack,
        };
        let o = self.objects.get(object);
        if check_grease && o.greased {
            self.grease_protect(object, Some(object_text));
            return ErosionOutcome::Greased;
        }
        if !self.objects.erosion_matters(&self.catalog, object) {
            return ErosionOutcome::Nothing;
        }
        let o = self.objects.get(object);
        if !vulnerable || (o.erosion_proof && o.erosion_proof_known) {
            if self.flags.verbose && print && (hero_is_victim || monster_visible) {
                let are = verb_tense(Some(object_text), "are");
                let whose = whose(self, true);
                self.print_message(&format!(
                    "{whose} {object_text} {are} not affected by {by_the}."
                ));
            }
            return ErosionOutcome::Nothing;
        }
        let proof = o.erosion_proof;
        let luck = self.luck();
        if proof || (o.blessed && self.rng.luck_adjusted(4, luck) == 0) {
            if self.flags.verbose && (print || proof) && seen {
                let whose = whose(self, false);
                let are = verb_tense(Some(object_text), "are");
                self.print_message(&format!(
                    "Somehow, {whose} {object_text} {are} not affected by the {by_the}."
                ));
            }
            if proof {
                self.objects.get_mut(object).erosion_proof_known = true;
                if hero_is_victim {
                    self.update_inventory();
                }
            }
            return ErosionOutcome::Nothing;
        }
        if erosion < MAX_ERODE {
            let adverb = if erosion + 1 == MAX_ERODE {
                " completely"
            } else if erosion != 0 {
                " further"
            } else {
                ""
            };
            if seen {
                let action = verb_tense(Some(object_text), action);
                let whose = whose(self, true);
                self.print_message(&format!("{whose} {object_text} {action}{adverb}!"));
            }
            if pays {
                self.pay_for_alteration(object, cost);
            }
            let o = self.objects.get_mut(object);
            if primary {
                o.erosion += 1;
            } else {
                o.corrosion += 1;
            }
            if hero_is_victim {
                self.update_inventory();
            }
            return ErosionOutcome::Damaged;
        }
        if flags & EF_DESTROY != 0 {
            self.objects.get_mut(object).in_use = true;
            if seen {
                let act = if kind == ErosionType::Crack {
                    "shatters".to_owned()
                } else {
                    format!("{} away", verb_tense(Some(object_text), action))
                };
                let whose = whose(self, true);
                self.print_message(&format!("{whose} {object_text} {act}!"));
            }
            if pays {
                self.pay_for_alteration(object, cost);
            }
            if !self.objects.get(object).worn_mask.is_empty() {
                if let Some(monster) = carrier {
                    self.extract_from_monster_inventory(monster, object, true);
                } else {
                    self.remove_worn_item_or_chain(object, true);
                }
            }
            self.destroy_object(object);
            return ErosionOutcome::Destroyed;
        }
        if self.flags.verbose && print && seen {
            let verb = if hero_is_victim && self.hero.blind() {
                "feel"
            } else {
                "look"
            };
            let whose = whose(self, true);
            let look = verb_tense(Some(object_text), verb);
            self.print_message(&format!("{whose} {object_text} {look} completely {msg}."));
        }
        ErosionOutcome::Nothing
    }

    /// The grease on someone's `object`, called `object_text`, protects it, and
    /// may come off: whether it did.
    /// C: trap.c:grease_protect()
    pub(crate) fn grease_protect(&mut self, object: ObjectId, object_text: Option<&str>) -> bool {
        const PROTECTED: &str = "protected by the layer of grease!";
        let o = self.objects.get(object);
        let carrier = o
            .carrier
            .filter(|_| o.location == crate::object::OBJ_MINVENT)
            .filter(|&m| self.can_see_monster(m));
        if self.objects.carried(object) || carrier.is_some() {
            let what = match (object_text, carrier) {
                (Some(s), Some(monster)) => {
                    let name = self.monster_name_upper(monster);
                    format!("{name}'s {s} {}", verb_tense(Some(s), "are"))
                }
                (Some(s), None) => format!("Your {s} {}", verb_tense(Some(s), "are")),
                (None, _) => self.your_object_with_verb_capitalized(object, Some("are")),
            };
            self.print_message(&format!("{what} {PROTECTED}"));
        }
        if self.rng.below(2) != 0 {
            return false;
        }
        self.objects.get_mut(object).greased = false;
        if self.objects.carried(object) {
            self.print_message_the("grease dissolves.");
            self.update_inventory();
        }
        true
    }

    /// Whether what the hero wears keeps their things from damage of kind
    /// `damage_type` (C `AD_*`) this time.
    /// C: zap.c:inventory_resistance_check()
    pub(crate) fn inventory_resistance_check(&mut self, damage_type: DamageType) -> bool {
        self.item_protection(damage_type)
            .is_some_and(|chance| self.rng.below(100) < chance)
    }

    /// The chance in a hundred that what the hero wears keeps their things
    /// from damage of kind `damage_type`, if it can.
    /// C: zap.c:u_adtyp_resistance_obj()
    /// C: zap.c:adtyp_to_prop()
    pub(crate) fn item_protection(&self, damage_type: DamageType) -> Option<i32> {
        let prop = match damage_type {
            AD_COLD => COLD_RES,
            AD_FIRE => FIRE_RES,
            AD_ELEC => SHOCK_RES,
            AD_ACID => ACID_RES,
            AD_DISN => DISINT_RES,
            _ => return None,
        };
        let worn = W_ARMOR | W_ACCESSORY | W_WEP | W_ART;
        let dwarvish_cloak = || {
            self.hero_extras
                .worn
                .cloak
                .is_some_and(|c| self.objects.get(c).kind == DWARVISH_CLOAK)
        };
        if self.hero.properties[prop].extrinsic.intersects(worn) {
            Some(99)
        } else if matches!(damage_type, AD_COLD | AD_FIRE) && dwarvish_cloak() {
            Some(90)
        } else {
            None
        }
    }

    /// In wizard mode, what protects the hero's things from damage of kind
    /// `damage_type`: " by your ...".
    /// C: zap.c:item_what()
    pub(crate) fn source_of_item_protection(&mut self, damage_type: DamageType) -> String {
        let prop = match damage_type {
            AD_COLD => COLD_RES,
            AD_FIRE => FIRE_RES,
            AD_ELEC => SHOCK_RES,
            AD_ACID => ACID_RES,
            AD_DISN => DISINT_RES,
            _ => return String::new(),
        };
        let from = self.hero.properties[prop].extrinsic;
        if !self.options.wizard_mode || from.is_empty() {
            return String::new();
        }
        let w = self.hero_extras.worn;
        let armor = [
            (W_ARMC, w.cloak),
            (W_ARM, w.body_armor),
            (W_ARMU, w.shirt),
            (W_ARMH, w.helmet),
            (W_ARMG, w.gloves),
            (W_ARMF, w.boots),
            (W_ARMS, w.shield),
        ];
        let others = [
            (W_AMUL, w.amulet),
            (W_TOOL, w.blindfold),
            (W_RINGL, w.left_ring),
            (W_RINGR, w.right_ring),
            (W_WEP, w.weapon),
        ];
        let gives = |&(mask, object): &(WornSlots, Option<ObjectId>)| {
            object.filter(|_| from.contains(mask))
        };
        let what = if let Some(piece) = armor.iter().find_map(gives) {
            self.armor_simple_name(piece)
        } else if !from.intersects(W_AMUL | W_TOOL) && from.contains(W_RING) {
            "rings".to_owned()
        } else if let Some(object) = others.iter().find_map(gives) {
            self.simple_object_names(object)
        } else {
            return String::new();
        };
        let what: String = what.chars().take(40).collect();
        format!(" by your {what}")
    }

    /// `object` gets wet; `force` if luck does not help.
    /// C: trap.c:water_damage()
    pub(crate) fn water_damage(&mut self, object: ObjectId, force: bool) -> ErosionOutcome {
        self.water_damage_called(object, None, force)
    }

    /// Like [`Game::water_damage`], with messages that call `object` `name`.
    pub(crate) fn water_damage_called(
        &mut self,
        object: ObjectId,
        name: Option<&str>,
        force: bool,
    ) -> ErosionOutcome {
        let in_invent = self.objects.carried(object);
        if self.splash_lit(object) {
            return ErosionOutcome::Damaged;
        }
        let object_text = match name {
            Some(name) => name.to_owned(),
            None => self.object_name_with_corpse(object),
        };
        let o = self.objects.get(object);
        let (object_type, class, special, cursed) = (o.kind, o.class, o.special, o.cursed);
        let waterproof = matches!(object_type, OILSKIN_SACK | ICE_BOX | LARGE_BOX | CHEST);
        if object_type == CAN_OF_GREASE && special > 0 {
            return ErosionOutcome::Nothing;
        }
        if object_type == TOWEL && special < 7 {
            let n = self.rng.roll(7 - i32::from(special)) as i8;
            self.wet_a_towel(object, -n, true);
            return ErosionOutcome::Nothing;
        }
        if o.greased {
            if self.rng.below(2) == 0 {
                self.objects.get_mut(object).greased = false;
                if in_invent {
                    let name = self.your_object_name(object);
                    self.print_message_the(&format!("grease on {name} washes off."));
                    self.update_inventory();
                }
                if object_type == POT_ACID {
                    self.pot_acid_damage(object, in_invent, in_invent);
                    return ErosionOutcome::Destroyed;
                }
            }
            return ErosionOutcome::Greased;
        }
        if is_container(object_type) && (!waterproof || (cursed && self.rng.below(3) == 0)) {
            if in_invent {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.print_message(&format!("Some {water} gets into your {object_text}!"));
                self.context.loop_state.mentioned_water = !self.hero.hallucination();
            }
            let contents = self.objects.get(object).contents;
            self.water_damage_chain(contents, false);
            return ErosionOutcome::Damaged;
        }
        if waterproof {
            if in_invent && !self.hero.blind() && !self.underwater() {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.print_message_the(&format!("{water} cannot get into your {object_text}."));
                self.context.loop_state.mentioned_water = !self.hero.hallucination();
                self.make_known(object_type);
            }
            return ErosionOutcome::Damaged;
        }
        if !force && self.luck() + 5 > self.rng.below(20) {
            return ErosionOutcome::Nothing;
        }
        let fade = |g: &mut Game| {
            if in_invent {
                let fade = verb_tense(Some(&object_text), "fade");
                g.your(&format!("{object_text} {fade}."));
            }
        };
        match class {
            SCROLL_CLASS => {
                if object_type == SCR_BLANK_PAPER || object_type == SCR_MAIL {
                    return ErosionOutcome::Nothing;
                }
                fade(self);
                let o = self.objects.get_mut(object);
                o.kind = SCR_BLANK_PAPER;
                o.description_known = false;
                o.special = 0;
            }
            SPBOOK_CLASS => {
                if object_type == SPE_BOOK_OF_THE_DEAD {
                    if let Some((x, y)) = self.object_location(object)
                        && self.display.vision.can_see_location(x, y)
                    {
                        let name = self.object_name(object);
                        let name = self.catalog.the(&mut self.program, &name);
                        self.print_message(&format!("Steam rises from {name}."));
                    }
                    return ErosionOutcome::Nothing;
                }
                if object_type == SPE_BLANK_PAPER {
                    return ErosionOutcome::Nothing;
                }
                fade(self);
                self.objects.get_mut(object).kind = SPE_BLANK_PAPER;
                // C `spestudied`
                let studied = self.objects.get(object).use_count;
                if studied != 0 {
                    let n = self.rng.below(studied);
                    self.objects.get_mut(object).use_count = n;
                }
                self.objects.get_mut(object).description_known = false;
                if object_type == SPE_NOVEL {
                    self.objects.blank_novel(&self.catalog, object);
                }
            }
            POTION_CLASS => {
                // C `odiluted`
                let diluted = self.objects.get(object).erosion != 0;
                if object_type == POT_ACID {
                    self.pot_acid_damage(object, in_invent, false);
                    return ErosionOutcome::Destroyed;
                } else if !diluted && object_type == POT_WATER {
                    return ErosionOutcome::Nothing;
                }
                if in_invent {
                    let dilute = verb_tense(Some(&object_text), "dilute");
                    let further = if diluted { " further" } else { "" };
                    self.your(&format!("{object_text} {dilute}{further}."));
                }
                let o = self.objects.get_mut(object);
                if diluted {
                    o.kind = POT_WATER;
                    o.description_known = false;
                    o.blessed = false;
                    o.cursed = false;
                    o.erosion = 0;
                } else {
                    o.erosion = 1;
                }
            }
            _ => return self.erode_object(object, Some(&object_text), ErosionType::Rust, EF_NONE),
        }
        if in_invent {
            self.update_inventory();
        }
        ErosionOutcome::Damaged
    }

    /// Objects from `head` on get wet: those lying together, if `here`,
    /// or else a list of contents.
    /// C: trap.c:water_damage_chain()
    pub(crate) fn water_damage_chain(&mut self, head: Option<ObjectId>, here: bool) {
        let Some(first) = head else { return };
        self.context.loop_state.acid_booms = Some((0, 0));
        let mut holder = first;
        while let Some(box_) = self.objects.get(holder).container {
            holder = box_;
        }
        let save_spot = self.context.loop_state.erode_spot;
        if let Some((x, y)) = self.object_location(holder) {
            self.context.loop_state.erode_spot = Some(Coord { x, y });
        }
        let list = if here {
            self.objects.next_here_chain(head)
        } else {
            self.objects.object_chain(head)
        };
        for object in list {
            self.water_damage(object, false);
        }
        self.context.loop_state.acid_booms = None;
        self.context.loop_state.erode_spot = save_spot;
    }

    /// Fire burns up `object`, or erodes it, at (`x`, `y`); `force` skips the
    /// protection that luck gives. True if it is gone.
    /// C: trap.c:fire_damage()
    pub(crate) fn fire_damage(&mut self, object: ObjectId, force: bool, x: i16, y: i16) -> bool {
        // Don't care if it's lit.
        let in_sight = !self.hero.blind() && self.display.vision.could_see(x, y);
        // Object might light in a controlled manner.
        if self.catch_lit(object) {
            return false;
        }
        let luck = self.luck() + 5;
        let o = self.objects.get(object);
        let (kind, class, quantity) = (o.kind, o.class, o.quantity);
        if is_container(kind) || kind == STATUE {
            let chance = match kind {
                STATUE | ICE_BOX => return false, // Immune.
                CHEST => 40,
                LARGE_BOX => 30,
                _ => 20,
            };
            if !force && luck > self.rng.below(chance) {
                return false;
            }
            // Container is burnt up: dump contents out.
            if in_sight {
                let name = self.your_object_name_capitalized(object);
                self.print_message(&format!("{name} catches fire and burns."));
            }
            let contents = self.objects.get(object).contents;
            if contents.is_some() {
                if in_sight {
                    self.print_message("Its contents fall out.");
                }
                for content in self.objects.object_chain(contents) {
                    self.extract_object(content);
                    if !self.floor_effects_with(content, x, y, "") {
                        self.place_object(content, x, y);
                    }
                }
            }
            self.burn_up(object);
            return true;
        }
        if !force && luck > self.rng.below(20) {
            return false;
        }
        let what = match class {
            SCROLL_CLASS | SPBOOK_CLASS => match kind {
                SCR_FIRE | SPE_FIREBALL => return false,
                SPE_BOOK_OF_THE_DEAD => {
                    if in_sight {
                        let name = self.the_object_name(object);
                        self.print_message(&format!("Smoke rises from {name}."));
                    }
                    return false;
                }
                _ if class == SCROLL_CLASS => 3,
                _ => 4,
            },
            POTION_CLASS if kind == POT_OIL => 2,
            POTION_CLASS => 1,
            _ => {
                return self.erode_object(object, None, ErosionType::Burn, EF_DESTROY)
                    == ErosionOutcome::Destroyed;
            }
        };
        if in_sight {
            let name = self.your_object_name_capitalized(object);
            let how = crate::action::zap::item_destruction::DESTROY_STRINGS[what]
                [usize::from(quantity > 1)];
            self.print_message(&format!("{name} {how}."));
        }
        self.burn_up(object);
        true
    }

    /// `object` has fallen into lava at (`x`, `y`). True if it is gone.
    /// C: trap.c:lava_damage()
    pub(crate) fn lava_damage(&mut self, object: ObjectId, x: i16, y: i16) -> bool {
        let kind = self.objects.get(object).kind;
        // The Amulet, invocation items, and Rider corpses are never destroyed.
        if self
            .objects
            .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
            && kind != SPE_BOOK_OF_THE_DEAD
        {
            return false;
        }
        let o = self.objects.get(object);
        let t = self.catalog.object_types.types[kind.index()];
        // Destroy liquid (venom), wax, veggy, flesh, paper (except for scrolls
        // and spellbooks, which have special feedback), cloth and leather.
        let burns = t.material < DRAGON_HIDE
            && !matches!(o.class, SCROLL_CLASS | SPBOOK_CLASS)
            && t.property != FIRE_RES
            && !matches!(kind, WAN_FIRE | FIRE_HORN)
            && !o.erosion_proof
            && o.contents.is_none();
        if !burns {
            return self.fire_damage(object, true, x, y);
        }
        if self.display.vision.can_see_location(x, y) {
            // This feedback is pretty clunky and can become very verbose when
            // former contents of a burned container get here.
            if self.context.loop_state.thrown_object == Some(object)
                || self.context.loop_state.kicked_object == Some(object)
            {
                let which = if self.objects.is_plural(&self.catalog, object) {
                    "They"
                } else {
                    "It"
                };
                let burn = self.objects.object_tense(&self.catalog, object, "burn");
                self.print_message(&format!("{which} {burn} up!"));
            } else {
                let name = self.full_object_name(object);
                self.you_see(&format!("{name} hit lava and burn up!"));
            }
        }
        self.destroy_object(object);
        true
    }

    /// `object` is gone.
    fn burn_up(&mut self, object: ObjectId) {
        self.set_not_worn(Some(object));
        self.destroy_object(object);
    }

    /// Fire burns the objects from `head` on: those lying together, if `here`,
    /// or else a list. How many are gone.
    /// C: trap.c:fire_damage_chain()
    pub(crate) fn fire_damage_chain(
        &mut self,
        head: Option<ObjectId>,
        force: bool,
        here: bool,
        at: Coord,
    ) -> i32 {
        let Coord { x, y } = at;
        // Eroding relies on this if the objects aren't carried.
        self.context.projectile_position = Coord { x, y };
        let save_spot = self.context.loop_state.erode_spot.replace(Coord { x, y });
        let list = if here {
            self.objects.next_here_chain(head)
        } else {
            self.objects.object_chain(head)
        };
        let mut gone = 0;
        for object in list {
            gone += i32::from(self.fire_damage(object, force, x, y));
        }
        self.context.loop_state.erode_spot = save_spot;
        if gone != 0 && self.hero.blind() && !self.display.vision.could_see(x, y) {
            self.you("smell smoke.");
        }
        gone
    }

    /// Wet potion of acid `object` explodes; `described` if just named.
    /// C: trap.c:pot_acid_damage()
    fn pot_acid_damage(&mut self, object: ObjectId, in_invent: bool, described: bool) {
        if self.hero.blind() && !in_invent {
            self.objects.get_mut(object).description_known = false;
        }
        let o = self.objects.get(object);
        let (one, description_known) = (o.quantity == 1, o.description_known);
        let before = self
            .context
            .loop_state
            .acid_booms
            .is_some_and(|(seen, unseen)| if description_known { seen } else { unseen } > 0);
        if described {
            let s = if one { "" } else { "s" };
            let explode = self.objects.object_tense(&self.catalog, object, "explode");
            self.print_message_the(&format!("potion{s} {explode}!"));
        } else {
            let name = self.simple_object_names(object);
            let which = match (before, one) {
                (false, true) => "A",
                (false, false) => "Some",
                (true, true) => "Another",
                (true, false) => "More",
            };
            let explode = verb_tense(Some(&name), "explode");
            self.print_message(&format!("{which} {name} {explode}!"));
        }
        if let Some((seen, unseen)) = &mut self.context.loop_state.acid_booms {
            if description_known {
                *seen += 1;
            } else {
                *unseen += 1;
            }
        }
        self.set_not_worn(Some(object));
        self.destroy_object(object);
        if in_invent {
            self.update_inventory();
        }
    }

    /// Water splashes `object`: whether it was lit and went out.
    /// C: apply.c:splash_lit()
    pub(crate) fn splash_lit(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.lit && o.kind == BRASS_LANTERN && self.objects.carried(object) {
            let hero = self.hero.position;
            let dunked = self.is_pool(hero.x, hero.y)
                && (!(self.hero.levitation()
                    || self.flying()
                    || self.hero.water_walking(&self.topology))
                    || self.topology.is_water_plane(self.hero.level));
            let (see, hear) = (!self.hero.blind(), !self.hero.deaf());
            if see || hear {
                let name = self.your_object_name_capitalized(object);
                let how = match (hear, see) {
                    (true, true) => "crackles and flickers",
                    (true, false) => "crackles",
                    _ => "flickers",
                };
                self.print_message(&format!("{name} {how}."));
            }
            if !dunked {
                return false;
            }
            let snuffed = self.snuff_lit(object);
            // Drain some of the battery but don't short it out entirely.
            let o = self.objects.get_mut(object);
            o.age -= if o.age > 200 { 100 } else { o.age / 2 };
            return snuffed;
        }
        self.snuff_lit(object)
    }

    /// Wets towel `object`: to wetness `amount`, or by `-amount`.
    /// C: weapon.c:wet_a_towel()
    fn wet_a_towel(&mut self, object: ObjectId, amount: i8, verbose: bool) {
        let special = self.objects.get(object).special;
        let new_special = if amount <= 0 {
            special - amount
        } else {
            amount
        };
        if new_special > special && verbose && self.objects.carried(object) {
            let wetness = match (new_special < 3, special == 0) {
                (true, true) => "damp",
                (true, false) => "damper",
                (false, true) => "wet",
                (false, false) => "wetter",
            };
            let name = self.your_object_with_verb_capitalized(object, None);
            self.print_message(&format!("{name} gets {wetness}."));
        }
        if new_special != special {
            self.finish_towel_change(object, new_special);
        }
    }
}

impl ObjectStore {
    /// Novel `object` has become a blank spellbook.
    /// C: zap.c:blank_novel()
    pub(crate) fn blank_novel(&mut self, catalog: &Catalog, object: ObjectId) {
        let o = self.get_mut(object);
        // C `novelidx`
        o.corpse_species = 0;
        if let Some(extra) = &mut o.extensions {
            extra.name = None;
        }
        self.container_weight(catalog, object);
    }
}

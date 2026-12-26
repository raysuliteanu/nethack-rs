// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from artifact.c, do_wear.c, wield.c, mkobj.c
// and light.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Dean Luick, 1994
// NetHack may be freely redistributed.  See license for details.

//! What artifacts do to the hero who wields, wears or carries them.
//!
//! C: artifact.c

use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::end_of_game::Killer;
use crate::game::{Game, ObjectId};
use crate::object::ObjectStore;
use crate::object::artifact::ArtifactTouch;
use crate::object::creation::is_container;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::DamageType;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// What `retouch_equipment()` makes the hero drop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DropUntouchable {
    Nothing,
    Everything,
    Weapons,
}

impl Game {
    /// Artifact `object` starts (`on`) or stops giving the hero its powers, for
    /// being used in slot `mask`, or carried (`W_ART`).
    /// C: artifact.c:set_artifact_intrinsic()
    /// C: artifact.c:spec_m2()
    pub(crate) fn set_artifact_powers(&mut self, object: ObjectId, on: bool, mask: WornSlots) {
        if !self.objects.is_artifact(object) {
            return;
        }
        let artifact = *self.objects.artifact_entry(&self.catalog, object);
        let carrying = mask == W_ART;
        // What other artifacts that the hero carries give is left alone.
        let others: Vec<_> = if carrying && !on {
            self.objects
                .object_chain(self.hero_extras.inventory)
                .into_iter()
                .filter(|&o| o != object && self.objects.is_artifact(o))
                .map(|o| *self.objects.artifact_entry(&self.catalog, o))
                .collect()
        } else {
            Vec::new()
        };
        let set = |g: &mut Self, property: u8| {
            let extrinsic = &mut g.hero.properties[property].extrinsic;
            if on {
                *extrinsic |= mask;
            } else {
                *extrinsic &= !mask;
            }
        };

        let defense = if carrying {
            artifact.carried_defense
        } else {
            artifact.defense
        }
        .damage_type;
        let resistance = match defense {
            AD_FIRE => Some(FIRE_RES),
            AD_COLD => Some(COLD_RES),
            AD_ELEC => Some(SHOCK_RES),
            AD_MAGM => Some(ANTIMAGIC),
            AD_DISN => Some(DISINT_RES),
            AD_DRST => Some(POISON_RES),
            AD_DRLI => Some(DRAIN_RES),
            _ => None,
        };
        if let Some(resistance) = resistance
            && !others
                .iter()
                .any(|a| a.carried_defense.damage_type == defense)
        {
            set(self, resistance);
        }

        let mut effects = if carrying {
            artifact.carried_special_effects
        } else {
            artifact.special_effects
        };
        for other in &others {
            effects &= !other.carried_special_effects;
        }
        if effects.contains(SPFX_SEARCH) {
            set(self, SEARCHING);
        }
        if effects.contains(SPFX_HALRES) {
            // It sets the mask itself to get the display right.
            self.make_hallucinated(i64::from(!on), true, mask);
        }
        if effects.contains(SPFX_ESP) {
            set(self, TELEPAT);
            self.recalculate_telepathy_range();
            self.see_monsters();
        }
        if effects.contains(SPFX_STLTH) {
            set(self, STEALTH);
        }
        if effects.contains(SPFX_REGEN) {
            set(self, REGENERATION);
        }
        if effects.contains(SPFX_TCTRL) {
            set(self, TELEPORT_CONTROL);
        }
        if effects.contains(SPFX_WARN) {
            if artifact.target != 0 {
                set(self, WARN_OF_MON);
                let warned = &mut self.context.action.warning_type.object;
                if on {
                    *warned |= MonsterFlags2::from_bits_retain(artifact.target);
                } else {
                    *warned &= !MonsterFlags2::from_bits_retain(artifact.target);
                }
                self.see_monsters();
            } else {
                set(self, WARNING);
            }
        }
        if effects.contains(SPFX_EREGEN) {
            set(self, ENERGY_REGENERATION);
        }
        if effects.contains(SPFX_HSPDAM) {
            set(self, HALF_SPDAM);
        }
        if effects.contains(SPFX_HPHDAM) {
            set(self, HALF_PHDAM);
        }
        if effects.contains(SPFX_XRAY) {
            self.hero.xray_range = if on { 3 } else { -1 };
            self.display.vision.full_recalc = true;
        }
        if effects.contains(SPFX_REFLECT) && mask.contains(W_WEP) {
            set(self, REFLECTING);
        }
        if effects.contains(SPFX_PROTECT) {
            set(self, PROTECTION);
        }
        if carrying && !on {
            // Might have to turn off invoked power too.
            let property = artifact.invoke_property;
            if property != 0
                && property <= LAST_PROP
                && self.hero.properties[property].extrinsic.contains(W_ARTI)
            {
                self.invoke_artifact(object);
            }
        }
        if mask == W_WEP
            && ArtifactNumber(i16::from(self.objects.get(object).artifact)) == ART_SUNSWORD
        {
            set(self, BLND_RES);
        }
    }

    /// Whether the hero can (still) use carried `object`, which may be an
    /// artifact, or silver. If not it is taken off, and dropped with
    /// `lose_it`.
    /// C: artifact.c:retouch_object()
    pub(crate) fn retouch_object(&mut self, object: ObjectId, lose_it: bool) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        // Allow hero in silver-hating form to try to perform invocation ritual.
        if self.objects.get(object).kind == BELL_OF_OPENING
            && self.level.invocation_position
                == Some(Coord {
                    x: hero_x,
                    y: hero_y,
                })
            && !matches!(
                self.level.terrain_at(hero_x, hero_y),
                Terrain::Stairs | Terrain::Ladder
            )
        {
            return true;
        }
        let touch = self.hero_touches_artifact(object);
        if touch != ArtifactTouch::Evaded {
            let silver =
                self.objects.material(&self.catalog, object) == SILVER && self.hero_hates_silver();
            let bane = self.objects.is_artifact(object) && {
                let artifact = *self.objects.artifact_entry(&self.catalog, object);
                self.bane_applies_to_hero(&artifact)
            };
            // Nothing else to do if hero can successfully handle this object.
            if !silver && !bane {
                return true;
            }
            let name = self.your_object_name(object);
            let anymore = if !self.objects.get(object).worn_mask.is_empty() {
                " anymore"
            } else {
                ""
            };
            self.you_cant(&format!("handle {name}{anymore}!"));
            // Also inflict damage unless touching it already did so.
            if touch != ArtifactTouch::Blasted {
                let o = self.objects.get(object);
                let plain = silver && o.artifact == 0 && !bane;
                let what = match o.class {
                    // Showing this game's silver item without stating that it
                    // is silver might confuse.
                    RING_CLASS if plain => "a silver ring".to_owned(),
                    WAND_CLASS if plain => "a silver wand".to_owned(),
                    _ => self.killer_object_name(object),
                };
                // Damage is somewhat arbitrary.
                let mut damage = 0;
                if silver {
                    let physical = self.rng.roll(10);
                    damage += if self.hero.has_property(HALF_PHDAM) {
                        (physical + 1) / 2
                    } else {
                        physical
                    };
                }
                if bane {
                    damage += self.rng.roll(10);
                }
                self.lose_hit_points(damage, Killer::By(&format!("handling {what}")));
                self.exercise(A_CON, false);
            }
        }
        // Removing a worn item might drop the hero into water, and the item
        // with them.
        if !self.objects.get(object).worn_mask.is_empty() {
            self.remove_worn_item(object);
        }
        let carried = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .contains(&object);
        if lose_it && carried {
            if self.hero.levitation() {
                self.remove_from_inventory(object);
                self.hit_floor(object, true);
            } else {
                // Dropping gives a message if the item lands on an altar.
                if self.level.terrain_at(hero_x, hero_y) != Terrain::Altar {
                    let falls = self.the_object_with_verb(object, Some("fall"));
                    let surface = self.surface(hero_x, hero_y);
                    self.print_message(&format!("{falls} to the {surface}."));
                }
                self.drop_carried(object);
            }
        }
        false
    }

    /// Whether the hero can't touch `object`, if it is in use.
    /// C: artifact.c:untouchable()
    fn is_untouchable(&mut self, object: ObjectId, drop: bool) -> bool {
        let spare = if self.hero.two_weapon {
            WornSlots::empty()
        } else {
            W_SWAPWEP
        };
        let o = self.objects.get(object);
        let in_use = o.worn_mask.intersects(!(W_QUIVER | spare | W_BALL))
            || (o.class == TOOL_CLASS
                && (o.lit
                    || (o.kind == LEASH && o.corpse_species != 0)
                    || (is_container(o.kind) && o.contents.is_some())));
        let powers = self.objects.is_artifact(object) && {
            let artifact = self.objects.artifact_entry(&self.catalog, object);
            artifact.carried_defense.damage_type != DamageType(0)
                || !artifact.carried_special_effects.is_empty()
        };
        // It is giving a power that was invoked.
        let invoked = self.objects.is_artifact(object) && {
            let property = self
                .objects
                .artifact_entry(&self.catalog, object)
                .invoke_property;
            property != 0
                && property <= LAST_PROP
                && self.hero.properties[property].extrinsic.contains(W_ARTI)
        };
        if !(in_use || powers || invoked) || self.retouch_object(object, drop) {
            return false;
        }
        if invoked && self.objects.contains(object) {
            self.invoke_artifact(object); // Reverse #invoke.
        }
        true
    }

    /// The hero, changed, finds out what of their equipment they can no longer
    /// touch.
    /// C: artifact.c:retouch_equipment()
    pub(crate) fn retouch_equipment(&mut self, dropping: DropUntouchable) {
        let had_gloves = self.hero_extras.worn.gloves.is_some();
        let rings = |g: &Self| {
            (
                g.hero_extras.worn.left_ring.is_some(),
                g.hero_extras.worn.right_ring.is_some(),
            )
        };
        let had_rings = rings(self);
        let nested = std::mem::replace(&mut self.context.loop_state.retouching_equipment, true);
        if !nested {
            self.clear_bypasses();
        }
        let drop = dropping != DropUntouchable::Nothing;
        // Check secondary weapon first, before possibly unwielding primary.
        if self.hero.two_weapon
            && let Some(weapon) = self.hero_extras.worn.swap_weapon
        {
            self.objects.bypass_object(&mut self.context, weapon);
            self.is_untouchable(weapon, drop);
        }
        if let Some(weapon) = self.hero_extras.worn.weapon {
            self.objects.bypass_object(&mut self.context, weapon);
            self.is_untouchable(weapon, drop);
        }
        // In case someone is daft enough to add artifact or silver saddle.
        if let Some(steed) = self.hero.steed
            && let Some(saddle) = self.monsters.which_armor(&self.objects, steed, W_SADDLE)
            && self.is_untouchable(saddle, false)
        {
            self.dismount(crate::monster::death::DismountReason::Thrown);
        }
        let drop = dropping == DropUntouchable::Everything;
        // The hero might lose inventory items, so rescan it each time.
        while let Some(object) = self
            .objects
            .next_unbypassed_object(&mut self.context, self.hero_extras.inventory)
        {
            self.is_untouchable(object, drop);
        }
        let count = |(left, right): (bool, bool)| i32::from(left) + i32::from(right);
        if count(had_rings) != count(rings(self))
            && let Some(gloves) = self.hero_extras.worn.gloves
            && self.objects.get(gloves).cursed
        {
            // For ring removal's plausibility.
            self.uncurse(gloves);
        }
        if had_gloves && self.hero_extras.worn.gloves.is_none() {
            self.self_touch_as("After losing your gloves, you");
        }
        if !nested {
            self.context.loop_state.retouching_equipment = false;
            self.clear_bypasses();
        }
    }

    /// Wielded `object` speaks, if it is an artifact that does: whether that
    /// took time.
    /// C: artifact.c:arti_speak()
    pub(crate) fn artifact_speaks(&mut self, object: ObjectId) -> CommandResult {
        if !self.objects.is_artifact(object)
            || !self
                .objects
                .artifact_entry(&self.catalog, object)
                .special_effects
                .contains(SPFX_SPEAK)
        {
            return CommandResult::OK;
        }
        let truth = self.objects.blessing_sign(object);
        let rumor = self.get_rumor(truth, true);
        let whispers = self.the_object_with_verb(object, Some("whisper"));
        self.print_message(&format!("{whispers}:"));
        self.verbalize(if rumor.is_empty() {
            "NetHack rumors file closed for renovation."
        } else {
            &rumor
        });
        CommandResult::TIME
    }

    /// Worn or wielded `object` starts to give light, if it is one that does.
    /// C: do_wear.c:Armor_on()
    /// C: wield.c:ready_weapon()
    pub(crate) fn artifact_starts_shining(&mut self, object: ObjectId) {
        if !self.objects.artifact_light(object) || self.objects.get(object).lit {
            return;
        }
        self.begin_burn(object, false);
        if !self.hero.blind() {
            let begins = if self.objects.get(object).class == ARMOR_CLASS {
                self.your_object_with_verb_capitalized(object, Some("begin"))
            } else {
                self.the_object_with_verb(object, Some("begin"))
            };
            let how = self
                .objects
                .artifact_light_description(&self.hero_extras, object);
            self.print_message(&format!("{begins} to shine {how}!"));
        }
    }

    /// Wielded `object`, if a lit artifact, goes dark.
    /// C: wield.c:setuwep()
    /// C: wield.c:uwepgone()
    pub(crate) fn artifact_stops_shining(&mut self, object: ObjectId) {
        if !self.objects.artifact_light(object) || !self.objects.get(object).lit {
            return;
        }
        self.report_end_of_light(object);
    }

    /// Lit `object` goes dark.
    pub(crate) fn report_end_of_light(&mut self, object: ObjectId) {
        self.end_burn(object, false);
        if !self.hero.blind() {
            let stops = self.the_object_with_verb(object, Some("stop"));
            self.print_message(&format!("{stops} shining."));
        }
    }

    /// Adjusts how far lit artifact `object`, whose radius was `old`, shines
    /// after a change.
    /// C: mkobj.c:maybe_adjust_light()
    /// C: light.c:obj_adjust_light_radius()
    pub(crate) fn adjust_artifact_light(&mut self, object: ObjectId, old: i16) {
        let new = self
            .objects
            .artifact_light_radius(&self.hero_extras, object);
        let delta = new - old;
        if delta == 0 {
            return;
        }
        match self
            .level_extras
            .lights
            .iter_mut()
            .find(|l| l.id == crate::display::light::LightId::Object(object))
        {
            Some(light) => {
                if light.range != new {
                    light.range = new;
                    self.display.vision.full_recalc = true;
                }
            }
            None => {
                let name = self.object_name(object);
                self.impossible(&format!("obj_adjust_light_radius: can't find {name}"));
            }
        }
        if !self.hero.blind()
            && let Some((x, y)) = self.object_location(object)
        {
            let o = self.objects.get(object);
            let what = if self.options.instance_flags.last_msg
                == crate::interface::message::PLNMSG_OBJ_GLOWS
            {
                if o.quantity == 1 { "It" } else { "They" }.to_owned()
            } else if self.objects.carried(object) || self.display.vision.can_see_location(x, y) {
                self.your_object_name_capitalized(object)
            } else {
                return;
            };
            let shine = self.objects.object_tense(&self.catalog, object, "shine");
            let much = if delta.abs() > 1 { "much " } else { "" };
            let how = if delta > 0 {
                "brighter"
            } else {
                "less brightly"
            };
            self.print_message(&format!("{what} {shine} {much}{how}."));
        }
    }
}

impl ObjectStore {
    /// Whether `object` is an artifact.
    pub(crate) fn is_artifact(&self, object: ObjectId) -> bool {
        let number = i16::from(self.get(object).artifact);
        number > 0 && number < AFTER_LAST_ARTIFACT
    }
}

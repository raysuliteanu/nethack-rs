// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wield.c, invent.c and mkobj.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Wielding things (`wield.c`): the `w`, `x`, `Q` and `X` commands.
//! C: wield.c

use crate::command::CommandResult;
use crate::game::Catalog;
use crate::game::{Context, Game, ObjectId};
use crate::object::ObjectStore;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::{make_plural, verb_tense};
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

const ARE_NO_LONGER_TWOWEAP: &str = "are no longer using two weapons at once";
const CAN_NO_LONGER_TWOWEAP: &str = "can no longer wield two weapons at once";

/// C: invlet_basic
const INVLET_BASIC: usize = 52;

/// How suitable `object` is to wield.
/// C: wield.c:wield_ok()
fn wield_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Suggest;
    };
    match game.objects.get(object).class {
        COIN_CLASS => ObjectSuitability::Exclude,
        WEAPON_CLASS => ObjectSuitability::Suggest,
        _ if game.objects.is_weapon_tool(&game.catalog, object) => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Downplay,
    }
}

/// How suitable `object` is to ready for throwing or shooting.
/// C: wield.c:ready_ok()
fn ready_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let suggest = |yes| {
        if yes {
            ObjectSuitability::Suggest
        } else {
            ObjectSuitability::Downplay
        }
    };
    let w = &game.hero_extras.worn;
    let Some(o) = object else {
        return suggest(w.quiver.is_some());
    };
    if object == w.weapon || (object == w.swap_weapon && game.hero.two_weapon) {
        return suggest(game.objects.get(o).quantity != 1);
    }
    if game.objects.is_ammo(&game.catalog, o) {
        return suggest(
            game.objects.ammo_and_launcher(&game.catalog, o, w.weapon)
                || game
                    .objects
                    .ammo_and_launcher(&game.catalog, o, w.swap_weapon),
        );
    }
    suggest(
        !game.objects.is_launcher(&game.catalog, o)
            && matches!(game.objects.get(o).class, WEAPON_CLASS | COIN_CLASS),
    )
}

impl Game {
    /// Wields `new_weapon`, or nothing.
    /// C: wield.c:ready_weapon()
    fn ready_weapon(&mut self, new_weapon: Option<ObjectId>) -> CommandResult {
        let had_weapon = self.hero_extras.worn.weapon.is_some();
        let result = self.ready_weapon_in_hand(new_weapon);
        let bare_handed = crate::interface::status_line::conditions::BARE_HANDED;
        if had_weapon != self.hero_extras.worn.weapon.is_some()
            && self.interface.status_lines.conditions.enabled[bare_handed]
        {
            self.display.state.redraw_status = true;
        }
        result
    }

    /// Wields `new_weapon`, or nothing.
    /// C: wield.c:ready_weapon()
    fn ready_weapon_in_hand(&mut self, new_weapon: Option<ObjectId>) -> CommandResult {
        let was_two_weapon = self.hero.two_weapon;
        let Some(new_weapon) = new_weapon else {
            let how = self.empty_handed();
            if self.hero_extras.worn.weapon.is_none() {
                self.you(&format!("are already {how}."));
                return CommandResult::OK;
            }
            self.you(&format!("are {how}."));
            self.set_weapon(None);
            return CommandResult::TIME;
        };
        self.wield_corpse_bare_handed(new_weapon);
        if self.hero_extras.worn.shield.is_some()
            && self.objects.bimanual(&self.catalog, new_weapon)
        {
            let what = self.objects.two_handed_kind(&self.catalog, new_weapon);
            self.you(&format!(
                "cannot wield a two-handed {what} while wearing a shield."
            ));
            return CommandResult::FAIL;
        }
        if !self.retouch_object(new_weapon, false) {
            return CommandResult::TIME; // Takes a turn even though it doesn't get wielded.
        }
        if self.objects.will_weld(&self.catalog, new_weapon) {
            let name = self.object_name(new_weapon);
            let the = if !name.starts_with("The ")
                && self
                    .catalog
                    .the_upper(&mut self.program, &name)
                    .starts_with("The ")
            {
                "The "
            } else {
                ""
            };
            let welds = self.object_name_with_verb(new_weapon, Some("weld"));
            let itself = if self.objects.get(new_weapon).quantity == 1 {
                "itself"
            } else {
                "themselves"
            };
            let both = self.objects.bimanual(&self.catalog, new_weapon);
            let hand = self.hero.hands(&self.catalog, both);
            let which = if both {
                ""
            } else if self.hero.is_right_handed() {
                "dominant right "
            } else {
                "dominant left "
            };
            self.print_message(&format!("{the}{welds} {itself} to your {which}{hand}!"));
            self.set_buc_known(new_weapon, true);
        } else {
            // Named as if already wielded.
            let save = self.objects.get(new_weapon).worn_mask;
            self.objects.get_mut(new_weapon).worn_mask |= W_WEP;
            if self.objects.get(new_weapon).kind == AKLYS {
                self.you("secure the tether.");
            }
            self.print_inventory_item("", new_weapon, 0);
            self.objects.get_mut(new_weapon).worn_mask = save;
        }
        self.set_weapon(Some(new_weapon));
        if was_two_weapon
            && !self.hero.two_weapon
            && self.flags.verbose
            && let Some(weapon) = self.hero_extras.worn.weapon
        {
            self.you(&format!(
                "{}.",
                if self.objects.two_weapon_ok(&self.catalog, weapon)
                    && !self.objects.bimanual(&self.catalog, weapon)
                {
                    ARE_NO_LONGER_TWOWEAP
                } else {
                    CAN_NO_LONGER_TWOWEAP
                }
            ));
        }
        self.artifact_speaks(new_weapon);
        self.artifact_starts_shining(new_weapon);
        if self.objects.get(new_weapon).unpaid {
            let hero = self.hero.position;
            let room = self.level.shop_room_at(hero.x, hero.y);
            if let Some(shopkeeper) = self.shopkeeper_of(room) {
                let name = self.shopkeeper_name(shopkeeper);
                let what = self.object_name(new_weapon);
                // A shopkeeper who could not say it looks it.
                if !self.hero.deaf()
                    && self
                        .monsters
                        .monster_type_of(&self.catalog, shopkeeper)
                        .sound
                        > MS_ANIMAL
                {
                    self.print_message(&format!("{name} says \"You be careful with my {what}!\""));
                } else {
                    let his = self.monster_his(shopkeeper);
                    self.print_message(&format!(
                        "{name} looks apprehensive about your wielding {his} {what}."
                    ));
                }
            }
        }
        CommandResult::TIME
    }

    /// Gives `object`, just split off a stack, its own inventory letter.
    /// C: wield.c:finish_splitting()
    /// C: invent.c:addinv_nomerge()
    pub(super) fn finish_splitting(&mut self, object: ObjectId) {
        self.remove_from_inventory(object);
        let save = std::mem::replace(&mut self.objects.get_mut(object).no_merge, true);
        self.add_to_inventory(object);
        self.objects.get_mut(object).no_merge = save;
    }

    /// Whether a stack of `object` can be split, with a letter free.
    fn can_split_off(&mut self, object: ObjectId) -> bool {
        self.objects.get(object).quantity > 1
            && self.hero_extras.inventory_count(&self.objects, false) < INVLET_BASIC
            && self.splittable(object)
    }

    /// C macro: hack.h:ynq()
    pub(super) fn yes_no_quit(&mut self, query: &str) -> u8 {
        self.ask_yes_no(query, "ynq", b'q', true)
    }

    /// The `w` command.
    /// C: wield.c:dowield()
    pub(crate) fn wield_command(&mut self) -> CommandResult {
        self.context.multi_turn = 0;
        if self.catalog.monster_types[self.hero.current_species.index()].cant_wield() {
            self.print_message("Don't be ridiculous!");
            return CommandResult::FAIL;
        }
        self.context.clear_split_objects();
        let new_weapon = match self.get_object("wield", wield_ok, true, true) {
            None => return CommandResult::CANCEL,
            Some(Chosen::Hands) => None,
            Some(Chosen::Object(new_weapon)) => Some(new_weapon),
        };
        let weapon = self.hero_extras.worn.weapon;
        if let Some(w) = new_weapon
            && new_weapon == weapon
        {
            return self.already_wielding(w);
        }
        if let Some(u) = weapon
            && self.welded(u)
        {
            self.weld_message(u);
            self.context.reset_take_off();
            if let Some(w) = new_weapon.filter(|&w| self.objects.just_split(&self.context, w)) {
                self.unsplit_object(w);
            }
            return CommandResult::FAIL;
        }
        if let Some(w) = new_weapon
            && self.objects.just_split(&self.context, w)
        {
            if self.objects.split_from(&self.context, weapon) {
                self.unsplit_object(w);
                return self
                    .already_wielding(weapon.expect("split_from() is true only for an object"));
            }
            self.finish_splitting(w);
            return self.wield_it(new_weapon);
        }
        let Some(w) = new_weapon else {
            return self.wield_it(None);
        };
        if new_weapon == self.hero_extras.worn.swap_weapon {
            return self.swap_weapon_command();
        }
        if new_weapon == self.hero_extras.worn.quiver {
            let query = if self.can_split_off(w) {
                let quantity = self.objects.get(w).quantity;
                let name = self.simple_object_names(w);
                match self.yes_no_quit(&format!("You have {quantity} {name} readied.  Wield one?"))
                {
                    b'q' => return CommandResult::OK,
                    b'y' => {
                        let one = self.split_object(w, 1);
                        self.finish_splitting(one);
                        return self.wield_it(Some(one));
                    }
                    _ => {}
                }
                "Wield all of them instead?".to_owned()
            } else {
                let (that, it) = self.objects.that_it(&self.catalog, w);
                format!("You have {that} readied.  Wield {it} instead?")
            };
            if self.yes_no_quit(&query) != b'y' {
                self.remains(w, "readied");
                return CommandResult::OK;
            }
            self.set_quiver(None);
        } else if self
            .objects
            .get(w)
            .worn_mask
            .intersects(W_ARMOR | W_ACCESSORY | W_SADDLE)
        {
            self.you("cannot wield that!");
            return CommandResult::FAIL;
        }
        self.wield_it(new_weapon)
    }

    /// "Your darts remain `how`."
    fn remains(&mut self, object: ObjectId, how: &str) {
        let your = crate::object::names::grammar::capitalized(self.shopkeeper_your(object));
        let name = self.simple_object_names(object);
        let remain = self.objects.object_tense(&self.catalog, object, "remain");
        self.print_message(&format!("{your}{name} {remain} {how}."));
    }

    /// The end of [`Game::wield_command`] for what is wielded already.
    fn already_wielding(&mut self, new_weapon: ObjectId) -> CommandResult {
        self.you("are already wielding that!");
        let o = self.objects.get(new_weapon);
        if self.objects.is_weapon_tool(&self.catalog, new_weapon)
            || (o.kind == TOWEL && o.special > 0)
        {
            self.hero_extras.wielding_non_weapon = false;
        }
        CommandResult::FAIL
    }

    /// The end of [`Game::wield_command`]: wields `new_weapon`.
    fn wield_it(&mut self, new_weapon: Option<ObjectId>) -> CommandResult {
        let old_weapon = self.hero_extras.worn.weapon;
        let result = self.ready_weapon(new_weapon);
        if self.flags.pushweapon
            && old_weapon.is_some()
            && self.hero_extras.worn.weapon != old_weapon
        {
            self.set_swap_weapon(old_weapon);
        }
        self.stop_two_weapon();
        result
    }

    /// The `x` command: swaps the primary and alternate weapons.
    /// C: wield.c:doswapweapon()
    pub(crate) fn swap_weapon_command(&mut self) -> CommandResult {
        self.context.multi_turn = 0;
        if self.catalog.monster_types[self.hero.current_species.index()].cant_wield() {
            self.print_message("Don't be ridiculous!");
            return CommandResult::FAIL;
        }
        if let Some(u) = self.hero_extras.worn.weapon
            && self.welded(u)
        {
            self.weld_message(u);
            return CommandResult::FAIL;
        }
        let old_weapon = self.hero_extras.worn.weapon;
        let old_swap = self.hero_extras.worn.swap_weapon;
        self.set_swap_weapon(None);
        let result = self.ready_weapon(old_swap);
        if self.hero_extras.worn.weapon == old_weapon {
            // It could not be wielded.
            self.set_swap_weapon(old_swap);
        } else {
            self.set_swap_weapon(old_weapon);
            match self.hero_extras.worn.swap_weapon {
                Some(swap) => self.print_inventory_item("", swap, 0),
                None => self.you("have no secondary weapon readied."),
            }
        }
        if self.hero.two_weapon && !self.can_two_weapon() {
            self.stop_two_weapon();
        }
        result
    }

    /// The `Q` command.
    /// C: wield.c:dowieldquiver()
    pub(crate) fn quiver_command(&mut self) -> CommandResult {
        self.quiver_core("ready")
    }

    /// Puts something in the quiver, to `verb` ("ready" or "fire") it.
    /// C: wield.c:doquiver_core()
    pub(crate) fn quiver_core(&mut self, verb: &str) -> CommandResult {
        let was_two_weapon = self.hero.two_weapon;
        self.context.multi_turn = 0;
        if self.hero_extras.inventory.is_none() {
            self.you("have nothing to ready for firing.");
            return CommandResult::OK;
        }
        self.context.clear_split_objects();
        let mut new = match self.get_object(verb, ready_ok, true, true) {
            None => return CommandResult::CANCEL,
            Some(Chosen::Hands) => {
                if self.hero_extras.worn.quiver.is_some() {
                    self.you("now have no ammunition readied.");
                    self.set_quiver(None);
                } else {
                    self.you("already have no ammunition readied!");
                }
                return CommandResult::OK;
            }
            Some(Chosen::Object(new)) => new,
        };
        let mut was_wielded = false;
        let w = self.hero_extras.worn;
        if self.objects.just_split(&self.context, new) {
            if self.objects.split_from(&self.context, w.quiver) {
                self.unsplit_object(new);
                self.print_message("That ammunition is already readied!");
                return CommandResult::OK;
            } else if self.objects.get(new).class == COIN_CLASS {
                self.you("can't ready only part of your gold.");
                self.unsplit_object(new);
                return CommandResult::OK;
            }
            self.finish_splitting(new);
        } else if Some(new) == w.quiver {
            self.print_message("That ammunition is already readied!");
            return CommandResult::OK;
        } else if self
            .objects
            .get(new)
            .worn_mask
            .intersects(W_ARMOR | W_ACCESSORY | W_SADDLE)
        {
            self.you(&format!("cannot {verb} that!"));
            return CommandResult::OK;
        } else if Some(new) == w.weapon || Some(new) == w.swap_weapon {
            let primary = Some(new) == w.weapon;
            if primary {
                let learned_weld = !self.objects.get(new).buc_known;
                if self.welded(new) {
                    self.weld_message(new);
                    self.context.reset_take_off();
                    return if learned_weld {
                        CommandResult::TIME
                    } else {
                        CommandResult::OK
                    };
                }
            }
            let two_weapon = self.hero.two_weapon;
            let mut split = false;
            let query = if self.can_split_off(new) {
                let quantity = self.objects.get(new).quantity;
                let name = self.simple_object_names(new);
                let what = if primary {
                    "You are wielding"
                } else if two_weapon {
                    "You are dual wielding"
                } else {
                    "Your alternate weapon is"
                };
                let rest = quantity - 1;
                match self.yes_no_quit(&format!("{what} {quantity} {name}.  Ready {rest} of them?"))
                {
                    b'q' => return CommandResult::OK,
                    b'y' => {
                        new = self.split_object(new, rest);
                        self.finish_splitting(new);
                        split = true;
                    }
                    _ => {}
                }
                "Ready all of them instead?".to_owned()
            } else {
                let (that, it) = self.objects.that_it(&self.catalog, new);
                if primary {
                    format!("You are wielding {that}.  Ready {it} instead?")
                } else {
                    let that = if it == "it" { "That is" } else { "Those are" };
                    let which = if two_weapon { "second" } else { "alternate" };
                    format!("{that} your {which} weapon.  Ready {it} instead?")
                }
            };
            if !split {
                if self.yes_no_quit(&query) != b'y' {
                    let how = if primary || two_weapon {
                        "wielded"
                    } else {
                        "as secondary weapon"
                    };
                    self.remains(new, how);
                    return CommandResult::OK;
                }
                if primary {
                    self.set_weapon(None);
                    was_wielded = true;
                } else {
                    self.set_swap_weapon(None);
                }
                self.stop_two_weapon();
            }
        }
        if verb == "ready" {
            self.set_quiver(Some(new));
            self.print_inventory_item("", new, 0);
        } else {
            self.print_inventory_item("You ready:", new, 0);
            self.set_quiver(Some(new));
        }
        if was_wielded {
            let how = self.empty_handed();
            self.you(&format!("are now {how}."));
            CommandResult::TIME
        } else if was_two_weapon && !self.hero.two_weapon {
            self.you(&format!("{ARE_NO_LONGER_TWOWEAP}."));
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// Wields `object` to use it: whether the hero now does. `verb` is
    /// "wield", "rub" and so on.
    /// C: wield.c:wield_tool()
    pub(super) fn wield_tool(&mut self, object: ObjectId, verb: &str) -> bool {
        if self.hero_extras.worn.weapon == Some(object) {
            return true;
        }
        let what = self.object_name(object);
        let pair = what.contains("pair of ");
        let mut more = self.objects.get(object).quantity > 1 || pair || what.contains("s of ");
        let them = if more { "them" } else { "it" };
        if self
            .objects
            .get(object)
            .worn_mask
            .intersects(W_ARMOR | W_ACCESSORY)
        {
            let name = self.your_object_name(object);
            self.you_cant(&format!("{verb} {name} while wearing {them}."));
            return false;
        }
        if let Some(weapon) = self.hero_extras.worn.weapon
            && self.welded(weapon)
        {
            if self.flags.verbose {
                let hand = self
                    .hero
                    .hands(&self.catalog, self.objects.bimanual(&self.catalog, weapon));
                if pair {
                    more = false;
                }
                let that = if more { "those" } else { "that" };
                let name = self.object_name(object);
                self.print_message(&format!(
                    "Since your weapon is welded to your {hand}, you cannot {verb} {that} {name}."
                ));
            } else {
                self.you_cant("do that.");
            }
            return false;
        }
        if self.catalog.monster_types[self.hero.current_species.index()].cant_wield() {
            self.you_cant(&format!("hold {them} strongly enough."));
            return false;
        }
        if self.hero_extras.worn.shield.is_some() && self.objects.bimanual(&self.catalog, object) {
            let kind = if self.objects.get(object).class == WEAPON_CLASS {
                "weapon"
            } else {
                "tool"
            };
            self.you(&format!(
                "cannot {verb} a two-handed {kind} while wearing a shield."
            ));
            return false;
        }
        if self.hero_extras.worn.quiver == Some(object) {
            self.set_quiver(None);
        }
        if self.hero_extras.worn.swap_weapon == Some(object) {
            self.swap_weapon_command();
            if self.hero_extras.worn.swap_weapon == Some(object) {
                return false;
            }
        } else {
            let old_weapon = self.hero_extras.worn.weapon;
            if self.objects.will_weld(&self.catalog, object) {
                self.ready_weapon(Some(object));
            } else {
                let name = self.full_object_name(object);
                self.you(&format!("now wield {name}."));
                self.set_weapon(Some(object));
            }
            if self.flags.pushweapon
                && old_weapon.is_some()
                && self.hero_extras.worn.weapon != old_weapon
            {
                self.set_swap_weapon(old_weapon);
            }
        }
        if self.hero.two_weapon {
            self.stop_two_weapon();
        }
        if self.objects.get(object).class != WEAPON_CLASS {
            self.hero_extras.wielding_non_weapon = true;
        }
        true
    }

    /// Whether the hero can fight with two weapons, saying why not.
    /// C: wield.c:can_twoweapon()
    pub(crate) fn can_two_weapon(&mut self) -> bool {
        if !self.catalog.monster_types[self.hero.current_species.index()].could_two_weapon() {
            if self.hero.is_polymorphed() {
                self.you_cant("use two weapons in your current form.");
                return false;
            }
            let role = if self.flags.female {
                self.hero_extras
                    .role
                    .name
                    .female
                    .or(self.hero_extras.role.name.male)
            } else {
                self.hero_extras.role.name.male
            };
            let role = make_plural(role.expect("every role has a male name").as_bytes());
            let role = String::from_utf8_lossy(&role).into_owned();
            self.print_message(&format!("{role} aren't able to use two weapons at once."));
            return false;
        }
        let (weapon, swap_weapon) = match (
            self.hero_extras.worn.weapon,
            self.hero_extras.worn.swap_weapon,
        ) {
            (Some(w), Some(s)) => (w, s),
            (w, s) => {
                let hands = self.hero.hands(&self.catalog, w.is_none() && s.is_none());
                let which = if w.is_some() {
                    "left "
                } else if s.is_some() {
                    "right "
                } else {
                    ""
                };
                let are = verb_tense(Some(&hands), "are");
                self.your(&format!("{which}{hands} {are} empty."));
                return false;
            }
        };
        if let Some(&bad) = [weapon, swap_weapon]
            .iter()
            .find(|&&o| !self.objects.two_weapon_ok(&self.catalog, o))
        {
            let name = self.your_object_name_capitalized(bad);
            let is_not = if self.objects.is_plural(&self.catalog, bad) {
                "aren't"
            } else {
                "isn't a"
            };
            let which = if bad == weapon {
                "primary"
            } else {
                "secondary"
            };
            let s = if self.objects.get(bad).quantity == 1 {
                ""
            } else {
                "s"
            };
            self.print_message(&format!("{name} {is_not} suitable {which} weapon{s}."));
        } else if let Some(&big) = [weapon, swap_weapon]
            .iter()
            .find(|&&o| self.objects.bimanual(&self.catalog, o))
        {
            let name = self.your_object_name_capitalized(big);
            self.print_message(&format!("{name} isn't one-handed."));
        } else if self.hero_extras.worn.shield.is_some() {
            self.you_cant("use two weapons while wearing a shield.");
        } else if self.objects.get(swap_weapon).artifact != 0 {
            let name = self.your_object_with_verb_capitalized(swap_weapon, Some("resist"));
            self.print_message(&format!("{name} being held second to another weapon!"));
        } else if self.hero.glib() || self.objects.get(swap_weapon).cursed {
            if !self.hero.glib() {
                self.set_buc_known(swap_weapon, true);
            }
            self.drop_swap_weapon();
        } else {
            return true;
        }
        false
    }

    /// Drops the alternate weapon, which slipped or is cursed.
    /// C: wield.c:drop_uswapwep()
    pub(crate) fn drop_swap_weapon(&mut self) {
        let object = self
            .hero_extras
            .worn
            .swap_weapon
            .expect("drop_swap_weapon() is called while an alternate weapon is readied");
        let hand = self.hero.hands(&self.catalog, false);
        if !self.objects.get(object).cursed {
            let name = self.your_object_with_verb_capitalized(object, Some("slip"));
            self.print_message(&format!("{name} from your left {hand}!"));
        } else if !self.hero.two_weapon {
            let name = self.your_object_with_verb_capitalized(object, Some("evade"));
            let drop = self.objects.object_tense(&self.catalog, object, "drop");
            self.print_message(&format!(
                "{name} your grasp and {drop} from your left {hand}!"
            ));
        } else {
            let name = self.your_object_with_verb(object, None);
            self.your(&format!("left {hand} spasms and drops {name}!"));
        }
        self.drop_carried(object);
    }

    /// The `X` command: starts or stops fighting with two weapons.
    /// C: wield.c:dotwoweapon()
    pub(crate) fn two_weapon_command(&mut self) -> CommandResult {
        if self.hero.two_weapon {
            self.you("switch to your primary weapon.");
            self.set_two_weapon(false);
            self.update_inventory();
            return CommandResult::OK;
        }
        if self.can_two_weapon() {
            self.you("begin two-weapon combat.");
            self.set_two_weapon(true);
            self.update_inventory();
            if self.rng.roll(20) > i32::from(self.current_attribute(A_DEX)) {
                return CommandResult::TIME;
            }
        }
        CommandResult::OK
    }

    /// Stops fighting with two weapons, if the hero was.
    /// C: wield.c:untwoweapon()
    pub(crate) fn stop_two_weapon(&mut self) {
        if self.hero.two_weapon {
            self.you(&format!("{CAN_NO_LONGER_TWOWEAP}."));
            self.set_two_weapon(false);
            self.update_inventory();
        }
    }

    /// Empties a weapon slot.
    /// C: wield.c:uwepgone()
    /// C: wield.c:uswapwepgone()
    /// C: wield.c:uqwepgone()
    pub(crate) fn weapon_slot_gone(&mut self, mask: WornSlots) {
        if mask == W_WEP
            && let Some(weapon) = self.hero_extras.worn.weapon
        {
            self.artifact_stops_shining(weapon);
        }
        self.set_worn(None, mask);
        if mask == W_WEP {
            self.hero_extras.wielding_non_weapon = true;
        }
        self.update_inventory();
    }

    /// C: wield.c:setuwep()
    pub(crate) fn set_weapon(&mut self, object: Option<ObjectId>) {
        if object == self.hero_extras.worn.weapon {
            return;
        }
        let old_weapon = self.hero_extras.worn.weapon;
        self.set_worn(object, W_WEP);
        let is_ogre = |g: &Game, o: Option<ObjectId>| {
            o.is_some_and(|o| {
                ArtifactNumber(i16::from(g.objects.get(o).artifact)) == ART_OGRESMASHER
            })
        };
        if self.hero_extras.worn.weapon == object
            && (is_ogre(self, self.hero_extras.worn.weapon) || is_ogre(self, old_weapon))
        {
            self.display.state.update_status = true;
        }
        // Not said by the caller because it happens whenever Sunsword is
        // unwielded, from whatever cause.
        if self.hero_extras.worn.weapon == object
            && let Some(old) = old_weapon
        {
            self.artifact_stops_shining(old);
        }
        self.hero_extras.wielding_non_weapon = match object {
            Some(o) => {
                let item = self.objects.get(o);
                if item.class == WEAPON_CLASS {
                    let skill = self.catalog.object_types.types[item.kind.index()].subtype;
                    self.objects.is_launcher(&self.catalog, o)
                        || self.objects.is_ammo(&self.catalog, o)
                        || self.objects.is_missile(&self.catalog, o)
                        || ((skill == P_POLEARMS.0 || skill == P_LANCE.0)
                            && self.hero.steed.is_none()
                            && self.hero.saved_steed.is_none()
                            && ArtifactNumber(i16::from(item.artifact)) != ART_SNICKERSNEE)
                } else {
                    !self.objects.is_weapon_tool(&self.catalog, o)
                        && !(item.kind == TOWEL && item.special > 0)
                }
            }
            None => true,
        };
    }

    /// Whether `object` is welded to the hero's hand, which the hero learns
    /// is a curse.
    /// C: wield.c:welded()
    pub(crate) fn welded(&mut self, object: ObjectId) -> bool {
        if Some(object) != self.hero_extras.worn.weapon {
            return false;
        }
        let welded = self.objects.will_weld(&self.catalog, object);
        if welded {
            self.set_buc_known(object, true);
        }
        welded
    }

    /// C: wield.c:setuqwep()
    pub(crate) fn set_quiver(&mut self, object: Option<ObjectId>) {
        self.set_worn(object, W_QUIVER);
    }

    /// C: wield.c:setuswapwep()
    pub(crate) fn set_swap_weapon(&mut self, object: Option<ObjectId>) {
        self.set_worn(object, W_SWAPWEP);
    }

    /// C: wield.c:set_twoweap()
    pub(crate) fn set_two_weapon(&mut self, on_off: bool) {
        if on_off != self.hero.two_weapon {
            self.hero.two_weapon = on_off;
            if self.flags.weaponstatus {
                self.display.state.update_status = true;
            }
        }
    }

    /// C: wield.c:weldmsg()
    pub(crate) fn weld_message(&mut self, object: ObjectId) {
        let hand = self
            .hero
            .hands(&self.catalog, self.objects.bimanual(&self.catalog, object));
        let saved_worn_mask = std::mem::take(&mut self.objects.get_mut(object).worn_mask);
        let name = self.your_object_with_verb_capitalized(object, Some("are"));
        self.print_message(&format!("{name} welded to your {hand}!"));
        self.objects.get_mut(object).worn_mask = saved_worn_mask;
    }
}

impl ObjectStore {
    /// Whether `object` was just split off a stack.
    fn just_split(&self, context: &Context, object: ObjectId) -> bool {
        let id = self.get(object).id;
        id != 0 && id == context.action.object_split.child_id
    }

    /// Whether stack `slot` is what the last split came from.
    fn split_from(&self, context: &Context, slot: Option<ObjectId>) -> bool {
        slot.is_some_and(|s| self.get(s).id == context.action.object_split.parent_id)
    }

    /// `object` can be one of two weapons.
    /// C macro: wield.c:TWOWEAPOK()
    fn two_weapon_ok(&self, catalog: &Catalog, object: ObjectId) -> bool {
        if self.get(object).class == WEAPON_CLASS {
            !(self.is_launcher(catalog, object)
                || self.is_ammo(catalog, object)
                || self.is_missile(catalog, object))
        } else {
            self.is_weapon_tool(catalog, object)
        }
    }

    /// C macro: obj.h:is_sword()
    pub(crate) fn is_sword(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        o.class == WEAPON_CLASS
            && (P_SHORT_SWORD.0..=P_SABER.0)
                .contains(&catalog.object_types.types[o.kind.index()].subtype)
    }

    /// "sword", "axe" or "weapon".
    pub(super) fn two_handed_kind(&self, catalog: &Catalog, object: ObjectId) -> &'static str {
        if self.is_sword(catalog, object) {
            "sword"
        } else if self.get(object).kind == BATTLE_AXE {
            "axe"
        } else {
            "weapon"
        }
    }

    /// Whether `object` is a pair of something.
    /// C macro: obj.h:pair_of()
    pub(crate) fn pair_of(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        let subtype = catalog.object_types.types[o.kind.index()].subtype;
        o.kind == LENSES
            || (o.class == ARMOR_CLASS && (subtype == ARM_GLOVES || subtype == ARM_BOOTS))
    }

    /// "that" and "it", or "those" and "them", for `object`.
    fn that_it(&self, catalog: &Catalog, object: ObjectId) -> (&'static str, &'static str) {
        if self.is_plural(catalog, object) || self.pair_of(catalog, object) {
            ("those", "them")
        } else {
            ("that", "it")
        }
    }

    /// Whether `object` welds itself to a hand that wields it.
    /// C macro: wield.c:will_weld()
    pub(crate) fn will_weld(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        o.cursed
            && (o.class == WEAPON_CLASS
                || self.is_weapon_tool(catalog, object)
                || matches!(o.kind, HEAVY_IRON_BALL | IRON_CHAIN | TIN_OPENER))
    }
}

impl Context {
    /// Forgets the last stack split.
    /// C: mkobj.c:clear_splitobjs()
    pub(crate) fn clear_split_objects(&mut self) {
        self.action.object_split.parent_id = 0;
        self.action.object_split.child_id = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;
    use nethack_data::tables::ObjectTypeId;

    /// A store with one object of each type in `kinds`, cursed if
    /// `cursed`, with ids from 1.
    fn store_of(catalog: &Catalog, kinds: &[ObjectTypeId], cursed: bool) -> ObjectStore {
        let mut store = ObjectStore::default();
        for (i, &kind) in kinds.iter().enumerate() {
            store.insert(Object {
                id: i as u32 + 1,
                kind,
                class: catalog.object_types.types[kind.index()].class,
                cursed,
                quantity: 1,
                ..Object::default()
            });
        }
        store
    }

    /// Checks `rule` for each type of `cases` against its expectation.
    fn check(
        cases: &[(ObjectTypeId, bool)],
        cursed: bool,
        rule: fn(&ObjectStore, &Catalog, ObjectId) -> bool,
    ) {
        let catalog = Catalog::default();
        let kinds: Vec<_> = cases.iter().map(|c| c.0).collect();
        let store = store_of(&catalog, &kinds, cursed);
        for (i, &(kind, expected)) in cases.iter().enumerate() {
            assert_eq!(
                rule(&store, &catalog, ObjectId(i as u32 + 1)),
                expected,
                "{kind:?}"
            );
        }
    }

    /// C's will_weld() and erodeable_wep() in wield.c: a cursed weapon,
    /// weapon-tool, iron ball, chain or tin opener welds to the hand.
    #[test]
    fn cursed_weapons_weld_to_the_hand() {
        let cases = [
            (DAGGER, true),
            (ARROW, true),
            (PICK_AXE, true),
            (TIN_OPENER, true),
            (HEAVY_IRON_BALL, true),
            (IRON_CHAIN, true),
            (TOWEL, false),
            (LOCK_PICK, false),
            (APPLE, false),
            (BOULDER, false),
        ];
        check(&cases, true, ObjectStore::will_weld);
        let uncursed: Vec<_> = cases.iter().map(|&(kind, _)| (kind, false)).collect();
        check(&uncursed, false, ObjectStore::will_weld);
    }

    /// C's TWOWEAPOK() in wield.c: a weapon that is no launcher, ammunition
    /// or missile, or a weapon-tool, can be one of two weapons; two-handed
    /// ones are refused elsewhere.
    #[test]
    fn some_weapons_can_be_used_two_at_a_time() {
        let cases = [
            (DAGGER, true),
            (LONG_SWORD, true),
            (TWO_HANDED_SWORD, true),
            (BOW, false),
            (SLING, false),
            (ARROW, false),
            (DART, false),
            (BOOMERANG, false),
            (PICK_AXE, true),
            (UNICORN_HORN, true),
            (TOWEL, false),
            (ROCK, false),
            (APPLE, false),
        ];
        check(&cases, false, ObjectStore::two_weapon_ok);
    }

    /// C's is_sword() in obj.h: weapons of the skills from short sword to
    /// saber.
    #[test]
    fn swords_are_short_sword_to_saber() {
        let cases = [
            (SHORT_SWORD, true),
            (BROADSWORD, true),
            (LONG_SWORD, true),
            (KATANA, true),
            (TWO_HANDED_SWORD, true),
            (SCIMITAR, true),
            (SILVER_SABER, true),
            (DAGGER, false),
            (KNIFE, false),
            (AXE, false),
            (CLUB, false),
        ];
        check(&cases, false, ObjectStore::is_sword);
    }

    /// C's pair_of() in obj.h: lenses, gloves and boots come in pairs.
    #[test]
    fn lenses_gloves_and_boots_are_pairs() {
        let cases = [
            (LENSES, true),
            (LEATHER_GLOVES, true),
            (GAUNTLETS_OF_POWER, true),
            (LOW_BOOTS, true),
            (SPEED_BOOTS, true),
            (HELMET, false),
            (BLINDFOLD, false),
            (DAGGER, false),
        ];
        check(&cases, false, ObjectStore::pair_of);
    }
}

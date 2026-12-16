//! Wielding things (`wield.c`): the `w`, `x`, `Q` and `X` commands.
//! C: wield.c

use crate::command::{ECMD_CANCEL, ECMD_FAIL, ECMD_OK, ECMD_TIME};
use crate::game::{Game, ObjectId};
use crate::inventory::{Chosen, ObjectSuitability};
use crate::object_names::{make_plural, verb_tense};
use crate::tables::ids::*;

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
        _ if game.is_weapon_tool(object) => ObjectSuitability::Suggest,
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
    let w = &game.worn;
    let Some(o) = object else {
        return suggest(w.quiver.is_some());
    };
    if object == w.weapon || (object == w.swap_weapon && game.hero.two_weapon) {
        return suggest(game.objects.get(o).quantity != 1);
    }
    if game.is_ammo(o) {
        return suggest(
            game.ammo_and_launcher(o, w.weapon) || game.ammo_and_launcher(o, w.swap_weapon),
        );
    }
    suggest(!game.is_launcher(o) && matches!(game.objects.get(o).class, WEAPON_CLASS | COIN_CLASS))
}

impl Game {
    /// `object` can be one of two weapons.
    /// C macro: wield.c:TWOWEAPOK()
    fn two_weapon_ok(&self, object: ObjectId) -> bool {
        if self.objects.get(object).class == WEAPON_CLASS {
            !(self.is_launcher(object) || self.is_ammo(object) || self.is_missile(object))
        } else {
            self.is_weapon_tool(object)
        }
    }

    /// C macro: obj.h:is_sword()
    pub fn is_sword(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        o.class == WEAPON_CLASS
            && (P_SHORT_SWORD..=P_SABER).contains(&self.object_types.types[o.kind as usize].subtype)
    }

    /// "sword", "axe" or "weapon".
    pub fn two_handed_kind(&self, object: ObjectId) -> &'static str {
        if self.is_sword(object) {
            "sword"
        } else if self.objects.get(object).kind == BATTLE_AXE {
            "axe"
        } else {
            "weapon"
        }
    }

    /// Wields `wep`, or nothing.
    /// C: wield.c:ready_weapon()
    fn ready_weapon(&mut self, wep: Option<ObjectId>) -> i32 {
        let was_twoweap = self.hero.two_weapon;
        let Some(wep) = wep else {
            let how = self.empty_handed();
            if self.worn.weapon.is_none() {
                self.you(&format!("are already {how}."));
                return ECMD_OK;
            }
            self.you(&format!("are {how}."));
            self.set_weapon(None);
            return ECMD_TIME;
        };
        self.wield_corpse_bare_handed(wep);
        if self.worn.shield.is_some() && self.bimanual(wep) {
            let what = self.two_handed_kind(wep);
            self.you(&format!(
                "cannot wield a two-handed {what} while wearing a shield."
            ));
            return ECMD_FAIL;
        }
        if !self.retouch_object(wep, false) {
            return ECMD_TIME; // Takes a turn even though it doesn't get wielded.
        }
        if self.will_weld(wep) {
            let name = self.object_name(wep);
            let the = if !name.starts_with("The ") && self.the_upper(&name).starts_with("The ") {
                "The "
            } else {
                ""
            };
            let welds = self.object_name_with_verb(wep, Some("weld"));
            let itself = if self.objects.get(wep).quantity == 1 {
                "itself"
            } else {
                "themselves"
            };
            let hand = if self.bimanual(wep) {
                "hands"
            } else if self.hero_right_handed() {
                "dominant right hand"
            } else {
                "dominant left hand"
            };
            self.print_message(&format!("{the}{welds} {itself} to your {hand}!"));
            self.set_buc_known(wep, true);
        } else {
            // Named as if already wielded.
            let save = self.objects.get(wep).worn_mask;
            self.objects.get_mut(wep).worn_mask |= W_WEP;
            if self.objects.get(wep).kind == AKLYS {
                self.you("secure the tether.");
            }
            self.print_inventory_item("", wep, 0);
            self.objects.get_mut(wep).worn_mask = save;
        }
        self.set_weapon(Some(wep));
        if was_twoweap
            && !self.hero.two_weapon
            && self.flags.verbose
            && let Some(uwep) = self.worn.weapon
        {
            self.you(&format!(
                "{}.",
                if self.two_weapon_ok(uwep) && !self.bimanual(uwep) {
                    ARE_NO_LONGER_TWOWEAP
                } else {
                    CAN_NO_LONGER_TWOWEAP
                }
            ));
        }
        self.artifact_speaks(wep);
        self.artifact_starts_shining(wep);
        if self.objects.get(wep).unpaid {
            let hero = self.hero.position;
            let room = self.shop_room_at(hero.x, hero.y);
            if let Some(shopkeeper) = self.shopkeeper_of(room) {
                let name = self.shopkeeper_name(shopkeeper);
                let what = self.object_name(wep);
                self.print_message(&format!("{name} says \"You be careful with my {what}!\""));
            }
        }
        // C then updates the opt-in "barehanded" condition (11.2).
        ECMD_TIME
    }

    /// Gives `object`, just split off a stack, its own inventory letter.
    /// C: wield.c:finish_splitting()
    /// C: invent.c:addinv_nomerge()
    pub(crate) fn finish_splitting(&mut self, object: ObjectId) {
        self.remove_from_inventory(object);
        let save = std::mem::replace(&mut self.objects.get_mut(object).no_merge, true);
        self.add_to_inventory(object);
        self.objects.get_mut(object).no_merge = save;
    }

    /// Forgets the last stack split.
    /// C: mkobj.c:clear_splitobjs()
    pub fn clear_split_objects(&mut self) {
        self.action_context.object_split.parent_id = 0;
        self.action_context.object_split.child_id = 0;
    }

    /// Whether `object` was just split off a stack.
    fn just_split(&self, object: ObjectId) -> bool {
        let id = self.objects.get(object).id;
        id != 0 && id == self.action_context.object_split.child_id
    }

    /// Whether stack `slot` is what the last split came from.
    fn split_from(&self, slot: Option<ObjectId>) -> bool {
        slot.is_some_and(|s| self.objects.get(s).id == self.action_context.object_split.parent_id)
    }

    /// Whether a stack of `object` can be split, with a letter free.
    fn can_split_off(&mut self, object: ObjectId) -> bool {
        self.objects.get(object).quantity > 1
            && self.inventory_count(false) < INVLET_BASIC
            && self.splittable(object)
    }

    /// C macro: hack.h:ynq()
    pub fn yes_no_quit(&mut self, query: &str) -> u8 {
        self.yn_function(query, "ynq", b'q', true)
    }

    /// Whether `object` is a pair of something.
    /// C macro: obj.h:pair_of()
    pub(crate) fn pair_of(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let subtyp = self.object_types.types[o.kind as usize].subtype;
        o.kind == LENSES
            || (o.class == ARMOR_CLASS && (subtyp == ARM_GLOVES || subtyp == ARM_BOOTS))
    }

    /// The `w` command.
    /// C: wield.c:dowield()
    pub fn wield_command(&mut self) -> i32 {
        self.multi_turn = 0;
        if self.monster_types[self.hero.current_species as usize].cant_wield() {
            self.print_message("Don't be ridiculous!");
            return ECMD_FAIL;
        }
        self.clear_split_objects();
        let wep = match self.get_object("wield", wield_ok, true, true) {
            None => return ECMD_CANCEL,
            Some(Chosen::Hands) => None,
            Some(Chosen::Object(wep)) => Some(wep),
        };
        let uwep = self.worn.weapon;
        if let Some(w) = wep
            && wep == uwep
        {
            return self.already_wielding(w);
        }
        if let Some(u) = uwep
            && self.welded(u)
        {
            self.weld_message(u);
            self.reset_take_off();
            if let Some(w) = wep.filter(|&w| self.just_split(w)) {
                self.unsplit_object(w);
            }
            return ECMD_FAIL;
        }
        if let Some(w) = wep
            && self.just_split(w)
        {
            if self.split_from(uwep) {
                self.unsplit_object(w);
                return self.already_wielding(uwep.expect("split from"));
            }
            self.finish_splitting(w);
            return self.wield_it(wep);
        }
        let Some(w) = wep else {
            return self.wield_it(None);
        };
        if wep == self.worn.swap_weapon {
            return self.swap_weapon_command();
        }
        if wep == self.worn.quiver {
            let query = if self.can_split_off(w) {
                let quan = self.objects.get(w).quantity;
                let name = self.simple_object_names(w);
                match self.yes_no_quit(&format!("You have {quan} {name} readied.  Wield one?")) {
                    b'q' => return ECMD_OK,
                    b'y' => {
                        let one = self.split_object(w, 1);
                        self.finish_splitting(one);
                        return self.wield_it(Some(one));
                    }
                    _ => {}
                }
                "Wield all of them instead?".to_owned()
            } else {
                let (that, it) = self.that_it(w);
                format!("You have {that} readied.  Wield {it} instead?")
            };
            if self.yes_no_quit(&query) != b'y' {
                self.remains(w, "readied");
                return ECMD_OK;
            }
            self.set_quiver(None);
        } else if self.objects.get(w).worn_mask & (W_ARMOR | W_ACCESSORY | W_SADDLE) != 0 {
            self.you("cannot wield that!");
            return ECMD_FAIL;
        }
        self.wield_it(wep)
    }

    /// "that" and "it", or "those" and "them", for `object`.
    fn that_it(&self, object: ObjectId) -> (&'static str, &'static str) {
        if self.is_plural(object) || self.pair_of(object) {
            ("those", "them")
        } else {
            ("that", "it")
        }
    }

    /// "Your darts remain `how`."
    fn remains(&mut self, object: ObjectId, how: &str) {
        let your = crate::object_names::upstart_string(self.shopkeeper_your(object));
        let name = self.simple_object_names(object);
        let remain = self.object_tense(object, "remain");
        self.print_message(&format!("{your}{name} {remain} {how}."));
    }

    /// The end of [`Game::wield_command`] for what is wielded already.
    fn already_wielding(&mut self, wep: ObjectId) -> i32 {
        self.you("are already wielding that!");
        let o = self.objects.get(wep);
        if self.is_weapon_tool(wep) || (o.kind == TOWEL && o.special > 0) {
            self.wielding_non_weapon = false;
        }
        ECMD_FAIL
    }

    /// The end of [`Game::wield_command`]: wields `wep`.
    fn wield_it(&mut self, wep: Option<ObjectId>) -> i32 {
        let oldwep = self.worn.weapon;
        let result = self.ready_weapon(wep);
        if self.flags.pushweapon && oldwep.is_some() && self.worn.weapon != oldwep {
            self.set_swap_weapon(oldwep);
        }
        self.stop_two_weapon();
        result
    }

    /// The `x` command: swaps the primary and alternate weapons.
    /// C: wield.c:doswapweapon()
    pub fn swap_weapon_command(&mut self) -> i32 {
        self.multi_turn = 0;
        if self.monster_types[self.hero.current_species as usize].cant_wield() {
            self.print_message("Don't be ridiculous!");
            return ECMD_FAIL;
        }
        if let Some(u) = self.worn.weapon
            && self.welded(u)
        {
            self.weld_message(u);
            return ECMD_FAIL;
        }
        let oldwep = self.worn.weapon;
        let oldswap = self.worn.swap_weapon;
        self.set_swap_weapon(None);
        let result = self.ready_weapon(oldswap);
        if self.worn.weapon == oldwep {
            // It could not be wielded.
            self.set_swap_weapon(oldswap);
        } else {
            self.set_swap_weapon(oldwep);
            match self.worn.swap_weapon {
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
    pub fn quiver_command(&mut self) -> i32 {
        self.quiver_core("ready")
    }

    /// Puts something in the quiver, to `verb` ("ready" or "fire") it.
    /// C: wield.c:doquiver_core()
    pub fn quiver_core(&mut self, verb: &str) -> i32 {
        let was_twoweap = self.hero.two_weapon;
        self.multi_turn = 0;
        if self.inventory.is_none() {
            self.you("have nothing to ready for firing.");
            return ECMD_OK;
        }
        self.clear_split_objects();
        let mut new = match self.get_object(verb, ready_ok, true, true) {
            None => return ECMD_CANCEL,
            Some(Chosen::Hands) => {
                if self.worn.quiver.is_some() {
                    self.you("now have no ammunition readied.");
                    self.set_quiver(None);
                } else {
                    self.you("already have no ammunition readied!");
                }
                return ECMD_OK;
            }
            Some(Chosen::Object(new)) => new,
        };
        let mut was_uwep = false;
        let w = self.worn;
        if self.just_split(new) {
            if self.split_from(w.quiver) {
                self.unsplit_object(new);
                self.print_message("That ammunition is already readied!");
                return ECMD_OK;
            } else if self.objects.get(new).class == COIN_CLASS {
                self.you("can't ready only part of your gold.");
                self.unsplit_object(new);
                return ECMD_OK;
            }
            self.finish_splitting(new);
        } else if Some(new) == w.quiver {
            self.print_message("That ammunition is already readied!");
            return ECMD_OK;
        } else if self.objects.get(new).worn_mask & (W_ARMOR | W_ACCESSORY | W_SADDLE) != 0 {
            self.you(&format!("cannot {verb} that!"));
            return ECMD_OK;
        } else if Some(new) == w.weapon || Some(new) == w.swap_weapon {
            let primary = Some(new) == w.weapon;
            if primary {
                let weld_res = !self.objects.get(new).buc_known;
                if self.welded(new) {
                    self.weld_message(new);
                    self.reset_take_off();
                    return if weld_res { ECMD_TIME } else { ECMD_OK };
                }
            }
            let twoweap = self.hero.two_weapon;
            let mut split = false;
            let query = if self.can_split_off(new) {
                let quan = self.objects.get(new).quantity;
                let name = self.simple_object_names(new);
                let what = if primary {
                    "You are wielding"
                } else if twoweap {
                    "You are dual wielding"
                } else {
                    "Your alternate weapon is"
                };
                let rest = quan - 1;
                match self.yes_no_quit(&format!("{what} {quan} {name}.  Ready {rest} of them?")) {
                    b'q' => return ECMD_OK,
                    b'y' => {
                        new = self.split_object(new, rest);
                        self.finish_splitting(new);
                        split = true;
                    }
                    _ => {}
                }
                "Ready all of them instead?".to_owned()
            } else {
                let (that, it) = self.that_it(new);
                if primary {
                    format!("You are wielding {that}.  Ready {it} instead?")
                } else {
                    let that = if it == "it" { "That is" } else { "Those are" };
                    let which = if twoweap { "second" } else { "alternate" };
                    format!("{that} your {which} weapon.  Ready {it} instead?")
                }
            };
            if !split {
                if self.yes_no_quit(&query) != b'y' {
                    let how = if primary || twoweap {
                        "wielded"
                    } else {
                        "as secondary weapon"
                    };
                    self.remains(new, how);
                    return ECMD_OK;
                }
                if primary {
                    self.set_weapon(None);
                    was_uwep = true;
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
        if was_uwep {
            let how = self.empty_handed();
            self.you(&format!("are now {how}."));
            ECMD_TIME
        } else if was_twoweap && !self.hero.two_weapon {
            self.you(&format!("{ARE_NO_LONGER_TWOWEAP}."));
            ECMD_TIME
        } else {
            ECMD_OK
        }
    }

    /// Wields `object` to use it: whether the hero now does. `verb` is
    /// "wield", "rub" and so on.
    /// C: wield.c:wield_tool()
    pub fn wield_tool(&mut self, object: ObjectId, verb: &str) -> bool {
        if self.worn.weapon == Some(object) {
            return true;
        }
        let what = self.object_name(object);
        let pair = what.contains("pair of ");
        let mut more = self.objects.get(object).quantity > 1 || pair || what.contains("s of ");
        let them = if more { "them" } else { "it" };
        if self.objects.get(object).worn_mask & (W_ARMOR | W_ACCESSORY) != 0 {
            let name = self.your_object_name(object);
            self.you_cant(&format!("{verb} {name} while wearing {them}."));
            return false;
        }
        if let Some(uwep) = self.worn.weapon
            && self.welded(uwep)
        {
            if self.flags.verbose {
                let hand = if self.bimanual(uwep) { "hands" } else { "hand" };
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
        if self.monster_types[self.hero.current_species as usize].cant_wield() {
            self.you_cant(&format!("hold {them} strongly enough."));
            return false;
        }
        if self.worn.shield.is_some() && self.bimanual(object) {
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
        if self.worn.quiver == Some(object) {
            self.set_quiver(None);
        }
        if self.worn.swap_weapon == Some(object) {
            self.swap_weapon_command();
            if self.worn.swap_weapon == Some(object) {
                return false;
            }
        } else {
            let oldwep = self.worn.weapon;
            if self.will_weld(object) {
                self.ready_weapon(Some(object));
            } else {
                let name = self.full_object_name(object);
                self.you(&format!("now wield {name}."));
                self.set_weapon(Some(object));
            }
            if self.flags.pushweapon && oldwep.is_some() && self.worn.weapon != oldwep {
                self.set_swap_weapon(oldwep);
            }
        }
        if self.hero.two_weapon {
            self.stop_two_weapon();
        }
        if self.objects.get(object).class != WEAPON_CLASS {
            self.wielding_non_weapon = true;
        }
        true
    }

    /// Whether the hero can fight with two weapons, saying why not.
    /// C: wield.c:can_twoweapon()
    pub(crate) fn can_two_weapon(&mut self) -> bool {
        if !self.monster_types[self.hero.current_species as usize].could_two_weapon() {
            if self.hero_polymorphed() {
                self.you_cant("use two weapons in your current form.");
                return false;
            }
            let role = if self.flags.female {
                self.role.name.female.or(self.role.name.male)
            } else {
                self.role.name.male
            };
            let role = make_plural(role.expect("a role name").as_bytes());
            let role = String::from_utf8_lossy(&role).into_owned();
            self.print_message(&format!("{role} aren't able to use two weapons at once."));
            return false;
        }
        let (uwep, uswapwep) = match (self.worn.weapon, self.worn.swap_weapon) {
            (Some(w), Some(s)) => (w, s),
            (w, s) => {
                let hands = if w.is_none() && s.is_none() {
                    "hands"
                } else {
                    "hand"
                };
                let which = if w.is_some() {
                    "left "
                } else if s.is_some() {
                    "right "
                } else {
                    ""
                };
                let are = verb_tense(Some(hands), "are");
                self.your(&format!("{which}{hands} {are} empty."));
                return false;
            }
        };
        if let Some(&bad) = [uwep, uswapwep].iter().find(|&&o| !self.two_weapon_ok(o)) {
            let name = self.your_object_name_capitalized(bad);
            let isnt = if self.is_plural(bad) {
                "aren't"
            } else {
                "isn't a"
            };
            let which = if bad == uwep { "primary" } else { "secondary" };
            let s = if self.objects.get(bad).quantity == 1 {
                ""
            } else {
                "s"
            };
            self.print_message(&format!("{name} {isnt} suitable {which} weapon{s}."));
        } else if let Some(&big) = [uwep, uswapwep].iter().find(|&&o| self.bimanual(o)) {
            let name = self.your_object_name_capitalized(big);
            self.print_message(&format!("{name} isn't one-handed."));
        } else if self.worn.shield.is_some() {
            self.you_cant("use two weapons while wearing a shield.");
        } else if self.objects.get(uswapwep).artifact != 0 {
            let name = self.your_object_with_verb_capitalized(uswapwep, Some("resist"));
            self.print_message(&format!("{name} being held second to another weapon!"));
        } else if self.glib() || self.objects.get(uswapwep).cursed {
            if !self.glib() {
                self.set_buc_known(uswapwep, true);
            }
            self.drop_swap_weapon();
        } else {
            return true;
        }
        false
    }

    /// Drops the alternate weapon, which slipped or is cursed.
    /// C: wield.c:drop_uswapwep()
    pub fn drop_swap_weapon(&mut self) {
        let object = self.worn.swap_weapon.expect("an alternate weapon");
        if !self.objects.get(object).cursed {
            let name = self.your_object_with_verb_capitalized(object, Some("slip"));
            self.print_message(&format!("{name} from your left hand!"));
        } else if !self.hero.two_weapon {
            let name = self.your_object_with_verb_capitalized(object, Some("evade"));
            let drop = self.object_tense(object, "drop");
            self.print_message(&format!(
                "{name} your grasp and {drop} from your left hand!"
            ));
        } else {
            let name = self.your_object_with_verb(object, None);
            self.your(&format!("left hand spasms and drops {name}!"));
        }
        self.drop_carried(object);
    }

    /// The `X` command: starts or stops fighting with two weapons.
    /// C: wield.c:dotwoweapon()
    pub fn two_weapon_command(&mut self) -> i32 {
        if self.hero.two_weapon {
            self.you("switch to your primary weapon.");
            self.set_two_weapon(false);
            self.update_inventory();
            return ECMD_OK;
        }
        if self.can_two_weapon() {
            self.you("begin two-weapon combat.");
            self.set_two_weapon(true);
            self.update_inventory();
            if self.rng.roll(20) > i32::from(self.current_attribute(A_DEX)) {
                return ECMD_TIME;
            }
        }
        ECMD_OK
    }

    /// Stops fighting with two weapons, if the hero was.
    /// C: wield.c:untwoweapon()
    pub fn stop_two_weapon(&mut self) {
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
    pub fn weapon_slot_gone(&mut self, mask: i64) {
        if mask == W_WEP
            && let Some(weapon) = self.worn.weapon
        {
            self.artifact_stops_shining(weapon);
        }
        self.set_worn(None, mask);
        if mask == W_WEP {
            self.wielding_non_weapon = true;
        }
        self.update_inventory();
    }
}

//! Wielding things (`wield.c`): the `w`, `x`, `Q` and `X` commands.

use crate::command::{ECMD_CANCEL, ECMD_FAIL, ECMD_OK, ECMD_TIME};
use crate::game::{Game, ObjectId};
use crate::inventory::{Chosen, ObjectSuitability};
use crate::object_names::{makeplural, vtense};
use crate::tables::ids::*;

const ARE_NO_LONGER_TWOWEAP: &str = "are no longer using two weapons at once";
const CAN_NO_LONGER_TWOWEAP: &str = "can no longer wield two weapons at once";

/// C `invlet_basic`.
const INVLET_BASIC: usize = 52;

/// How suitable `obj` is to wield.
/// C: wield.c:wield_ok()
fn wield_ok(game: &Game, obj: Option<ObjectId>) -> ObjectSuitability {
    let Some(obj) = obj else {
        return ObjectSuitability::Suggest;
    };
    match game.objects.get(obj).class {
        COIN_CLASS => ObjectSuitability::Exclude,
        WEAPON_CLASS => ObjectSuitability::Suggest,
        _ if game.is_weptool(obj) => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Downplay,
    }
}

/// How suitable `obj` is to ready for throwing or shooting.
/// C: wield.c:ready_ok()
fn ready_ok(game: &Game, obj: Option<ObjectId>) -> ObjectSuitability {
    let suggest = |yes| {
        if yes {
            ObjectSuitability::Suggest
        } else {
            ObjectSuitability::Downplay
        }
    };
    let w = &game.worn;
    let Some(o) = obj else {
        return suggest(w.quiver.is_some());
    };
    if obj == w.weapon || (obj == w.swap_weapon && game.hero.two_weapon) {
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
    /// C `TWOWEAPOK()`: `obj` can be one of two weapons.
    fn twoweapok(&self, obj: ObjectId) -> bool {
        if self.objects.get(obj).class == WEAPON_CLASS {
            !(self.is_launcher(obj) || self.is_ammo(obj) || self.is_missile(obj))
        } else {
            self.is_weptool(obj)
        }
    }

    /// C `is_sword()`.
    pub fn is_sword(&self, obj: ObjectId) -> bool {
        let o = self.objects.get(obj);
        o.class == WEAPON_CLASS
            && (P_SHORT_SWORD..=P_SABER).contains(&self.object_types.types[o.kind as usize].subtype)
    }

    /// "sword", "axe" or "weapon".
    pub fn two_handed_kind(&self, obj: ObjectId) -> &'static str {
        if self.is_sword(obj) {
            "sword"
        } else if self.objects.get(obj).kind == BATTLE_AXE {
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
            self.setuwep(None);
            return ECMD_TIME;
        };
        // C: cant_wield_corpse()
        self.check_not_fatal_corpse(wep);
        if self.worn.shield.is_some() && self.bimanual(wep) {
            let what = self.two_handed_kind(wep);
            self.you(&format!(
                "cannot wield a two-handed {what} while wearing a shield."
            ));
            return ECMD_FAIL;
        }
        // C: retouch_object(), arti_speak(), artifact_light()
        assert!(
            self.objects.get(wep).artifact == 0,
            "wielding artifacts is Phase 9.3"
        );
        if self.will_weld(wep) {
            let name = self.xname(wep);
            let the = if !name.starts_with("The ") && self.the_upper(&name).starts_with("The ") {
                "The "
            } else {
                ""
            };
            let welds = self.aobjnam(wep, Some("weld"));
            let itself = if self.objects.get(wep).quantity == 1 {
                "itself"
            } else {
                "themselves"
            };
            let hand = if self.bimanual(wep) {
                "hands"
            } else if self.urighty() {
                "dominant right hand"
            } else {
                "dominant left hand"
            };
            self.pline(&format!("{the}{welds} {itself} to your {hand}!"));
            self.set_bknown(wep, true);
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
        self.setuwep(Some(wep));
        if was_twoweap
            && !self.hero.two_weapon
            && self.flags.verbose
            && let Some(uwep) = self.worn.weapon
        {
            self.you(&format!(
                "{}.",
                if self.twoweapok(uwep) && !self.bimanual(uwep) {
                    ARE_NO_LONGER_TWOWEAP
                } else {
                    CAN_NO_LONGER_TWOWEAP
                }
            ));
        }
        // C then warns of a shop's goods (Phase 8.6), and updates the
        // opt-in "barehanded" condition (11.2).
        ECMD_TIME
    }

    /// Gives `obj`, just split off a stack, its own inventory letter.
    /// C: wield.c:finish_splitting()
    /// C: invent.c:addinv_nomerge()
    pub(crate) fn finish_splitting(&mut self, obj: ObjectId) {
        self.remove_from_inventory(obj);
        let save = std::mem::replace(&mut self.objects.get_mut(obj).no_merge, true);
        self.addinv(obj);
        self.objects.get_mut(obj).no_merge = save;
    }

    /// Forgets the last stack split.
    /// C: mkobj.c:clear_splitobjs()
    pub fn clear_splitobjs(&mut self) {
        self.action_context.object_split.parent_id = 0;
        self.action_context.object_split.child_id = 0;
    }

    /// Whether `obj` was just split off a stack.
    fn just_split(&self, obj: ObjectId) -> bool {
        let id = self.objects.get(obj).id;
        id != 0 && id == self.action_context.object_split.child_id
    }

    /// Whether stack `slot` is what the last split came from.
    fn split_from(&self, slot: Option<ObjectId>) -> bool {
        slot.is_some_and(|s| self.objects.get(s).id == self.action_context.object_split.parent_id)
    }

    /// Whether a stack of `obj` can be split, with a letter free.
    fn can_split_off(&mut self, obj: ObjectId) -> bool {
        self.objects.get(obj).quantity > 1
            && self.inv_cnt(false) < INVLET_BASIC
            && self.splittable(obj)
    }

    /// C `ynq()`.
    pub fn ynq(&mut self, query: &str) -> u8 {
        self.yn_function(query, "ynq", b'q', true)
    }

    /// Whether `obj` is a pair of something.
    /// C macro: objclass.h:pair_of()
    pub(crate) fn pair_of(&self, obj: ObjectId) -> bool {
        let o = self.objects.get(obj);
        let subtyp = self.object_types.types[o.kind as usize].subtype;
        o.kind == LENSES
            || (o.class == ARMOR_CLASS && (subtyp == ARM_GLOVES || subtyp == ARM_BOOTS))
    }

    /// The `w` command.
    /// C: wield.c:dowield()
    pub fn dowield(&mut self) -> i32 {
        self.multi_turn = 0;
        if self.monster_types[self.hero.current_species as usize].cantwield() {
            self.pline("Don't be ridiculous!");
            return ECMD_FAIL;
        }
        self.clear_splitobjs();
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
            self.weldmsg(u);
            self.reset_remarm();
            if let Some(w) = wep.filter(|&w| self.just_split(w)) {
                self.unsplitobj(w);
            }
            return ECMD_FAIL;
        }
        if let Some(w) = wep
            && self.just_split(w)
        {
            if self.split_from(uwep) {
                self.unsplitobj(w);
                return self.already_wielding(uwep.expect("split from"));
            }
            self.finish_splitting(w);
            return self.wield_it(wep);
        }
        let Some(w) = wep else {
            return self.wield_it(None);
        };
        if wep == self.worn.swap_weapon {
            return self.doswapweapon();
        }
        if wep == self.worn.quiver {
            let query = if self.can_split_off(w) {
                let quan = self.objects.get(w).quantity;
                let name = self.simpleonames(w);
                match self.ynq(&format!("You have {quan} {name} readied.  Wield one?")) {
                    b'q' => return ECMD_OK,
                    b'y' => {
                        let one = self.splitobj(w, 1);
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
            if self.ynq(&query) != b'y' {
                self.remains(w, "readied");
                return ECMD_OK;
            }
            self.setuqwep(None);
        } else if self.objects.get(w).worn_mask & (W_ARMOR | W_ACCESSORY | W_SADDLE) != 0 {
            self.you("cannot wield that!");
            return ECMD_FAIL;
        }
        self.wield_it(wep)
    }

    /// "that" and "it", or "those" and "them", for `obj`.
    fn that_it(&self, obj: ObjectId) -> (&'static str, &'static str) {
        if self.is_plural(obj) || self.pair_of(obj) {
            ("those", "them")
        } else {
            ("that", "it")
        }
    }

    /// "Your darts remain `how`."
    fn remains(&mut self, obj: ObjectId, how: &str) {
        let your = crate::object_names::upstart_string(self.shk_your(obj));
        let name = self.simpleonames(obj);
        let remain = self.otense(obj, "remain");
        self.pline(&format!("{your}{name} {remain} {how}."));
    }

    /// The end of [`Game::dowield`] for what is wielded already.
    fn already_wielding(&mut self, wep: ObjectId) -> i32 {
        self.you("are already wielding that!");
        let o = self.objects.get(wep);
        if self.is_weptool(wep) || (o.kind == TOWEL && o.special > 0) {
            self.wielding_non_weapon = false;
        }
        ECMD_FAIL
    }

    /// The end of [`Game::dowield`]: wields `wep`.
    fn wield_it(&mut self, wep: Option<ObjectId>) -> i32 {
        let oldwep = self.worn.weapon;
        let result = self.ready_weapon(wep);
        if self.flags.pushweapon && oldwep.is_some() && self.worn.weapon != oldwep {
            self.setuswapwep(oldwep);
        }
        self.untwoweapon();
        result
    }

    /// The `x` command: swaps the primary and alternate weapons.
    /// C: wield.c:doswapweapon()
    pub fn doswapweapon(&mut self) -> i32 {
        self.multi_turn = 0;
        if self.monster_types[self.hero.current_species as usize].cantwield() {
            self.pline("Don't be ridiculous!");
            return ECMD_FAIL;
        }
        if let Some(u) = self.worn.weapon
            && self.welded(u)
        {
            self.weldmsg(u);
            return ECMD_FAIL;
        }
        let oldwep = self.worn.weapon;
        let oldswap = self.worn.swap_weapon;
        self.setuswapwep(None);
        let result = self.ready_weapon(oldswap);
        if self.worn.weapon == oldwep {
            // It could not be wielded.
            self.setuswapwep(oldswap);
        } else {
            self.setuswapwep(oldwep);
            match self.worn.swap_weapon {
                Some(swap) => self.print_inventory_item("", swap, 0),
                None => self.you("have no secondary weapon readied."),
            }
        }
        if self.hero.two_weapon && !self.can_twoweapon() {
            self.untwoweapon();
        }
        result
    }

    /// The `Q` command.
    /// C: wield.c:dowieldquiver()
    pub fn dowieldquiver(&mut self) -> i32 {
        self.doquiver_core("ready")
    }

    /// Puts something in the quiver, to `verb` ("ready" or "fire") it.
    /// C: wield.c:doquiver_core()
    pub fn doquiver_core(&mut self, verb: &str) -> i32 {
        let was_twoweap = self.hero.two_weapon;
        self.multi_turn = 0;
        if self.inventory.is_none() {
            self.you("have nothing to ready for firing.");
            return ECMD_OK;
        }
        self.clear_splitobjs();
        let mut new = match self.get_object(verb, ready_ok, true, true) {
            None => return ECMD_CANCEL,
            Some(Chosen::Hands) => {
                if self.worn.quiver.is_some() {
                    self.you("now have no ammunition readied.");
                    self.setuqwep(None);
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
                self.unsplitobj(new);
                self.pline("That ammunition is already readied!");
                return ECMD_OK;
            } else if self.objects.get(new).class == COIN_CLASS {
                self.you("can't ready only part of your gold.");
                self.unsplitobj(new);
                return ECMD_OK;
            }
            self.finish_splitting(new);
        } else if Some(new) == w.quiver {
            self.pline("That ammunition is already readied!");
            return ECMD_OK;
        } else if self.objects.get(new).worn_mask & (W_ARMOR | W_ACCESSORY | W_SADDLE) != 0 {
            self.you(&format!("cannot {verb} that!"));
            return ECMD_OK;
        } else if Some(new) == w.weapon || Some(new) == w.swap_weapon {
            let primary = Some(new) == w.weapon;
            if primary {
                let weld_res = !self.objects.get(new).buc_known;
                if self.welded(new) {
                    self.weldmsg(new);
                    self.reset_remarm();
                    return if weld_res { ECMD_TIME } else { ECMD_OK };
                }
            }
            let twoweap = self.hero.two_weapon;
            let mut split = false;
            let query = if self.can_split_off(new) {
                let quan = self.objects.get(new).quantity;
                let name = self.simpleonames(new);
                let what = if primary {
                    "You are wielding"
                } else if twoweap {
                    "You are dual wielding"
                } else {
                    "Your alternate weapon is"
                };
                let rest = quan - 1;
                match self.ynq(&format!("{what} {quan} {name}.  Ready {rest} of them?")) {
                    b'q' => return ECMD_OK,
                    b'y' => {
                        new = self.splitobj(new, rest);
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
                if self.ynq(&query) != b'y' {
                    let how = if primary || twoweap {
                        "wielded"
                    } else {
                        "as secondary weapon"
                    };
                    self.remains(new, how);
                    return ECMD_OK;
                }
                if primary {
                    self.setuwep(None);
                    was_uwep = true;
                } else {
                    self.setuswapwep(None);
                }
                self.untwoweapon();
            }
        }
        if verb == "ready" {
            self.setuqwep(Some(new));
            self.print_inventory_item("", new, 0);
        } else {
            self.print_inventory_item("You ready:", new, 0);
            self.setuqwep(Some(new));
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

    /// Wields `obj` to use it: whether the hero now does. `verb` is
    /// "wield", "rub" and so on.
    /// C: wield.c:wield_tool()
    pub fn wield_tool(&mut self, obj: ObjectId, verb: &str) -> bool {
        if self.worn.weapon == Some(obj) {
            return true;
        }
        let what = self.xname(obj);
        let pair = what.contains("pair of ");
        let mut more = self.objects.get(obj).quantity > 1 || pair || what.contains("s of ");
        let them = if more { "them" } else { "it" };
        if self.objects.get(obj).worn_mask & (W_ARMOR | W_ACCESSORY) != 0 {
            let name = self.yname(obj);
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
                let name = self.xname(obj);
                self.pline(&format!(
                    "Since your weapon is welded to your {hand}, you cannot {verb} {that} {name}."
                ));
            } else {
                self.you_cant("do that.");
            }
            return false;
        }
        if self.monster_types[self.hero.current_species as usize].cantwield() {
            self.you_cant(&format!("hold {them} strongly enough."));
            return false;
        }
        if self.worn.shield.is_some() && self.bimanual(obj) {
            let kind = if self.objects.get(obj).class == WEAPON_CLASS {
                "weapon"
            } else {
                "tool"
            };
            self.you(&format!(
                "cannot {verb} a two-handed {kind} while wearing a shield."
            ));
            return false;
        }
        if self.worn.quiver == Some(obj) {
            self.setuqwep(None);
        }
        if self.worn.swap_weapon == Some(obj) {
            self.doswapweapon();
            if self.worn.swap_weapon == Some(obj) {
                return false;
            }
        } else {
            let oldwep = self.worn.weapon;
            if self.will_weld(obj) {
                self.ready_weapon(Some(obj));
            } else {
                let name = self.doname(obj);
                self.you(&format!("now wield {name}."));
                self.setuwep(Some(obj));
            }
            if self.flags.pushweapon && oldwep.is_some() && self.worn.weapon != oldwep {
                self.setuswapwep(oldwep);
            }
        }
        if self.hero.two_weapon {
            self.untwoweapon();
        }
        if self.objects.get(obj).class != WEAPON_CLASS {
            self.wielding_non_weapon = true;
        }
        true
    }

    /// Whether the hero can fight with two weapons, saying why not.
    /// C: wield.c:can_twoweapon()
    fn can_twoweapon(&mut self) -> bool {
        if !self.monster_types[self.hero.current_species as usize].could_twoweap() {
            assert!(!self.upolyd(), "a form's weapons are Phase 9.3");
            let role = if self.flags.female {
                self.role.name.female.or(self.role.name.male)
            } else {
                self.role.name.male
            };
            let role = makeplural(role.expect("a role name").as_bytes());
            let role = String::from_utf8_lossy(&role).into_owned();
            self.pline(&format!("{role} aren't able to use two weapons at once."));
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
                let are = vtense(Some(hands), "are");
                self.your(&format!("{which}{hands} {are} empty."));
                return false;
            }
        };
        if let Some(&bad) = [uwep, uswapwep].iter().find(|&&o| !self.twoweapok(o)) {
            let name = self.yname2(bad);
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
            self.pline(&format!("{name} {isnt} suitable {which} weapon{s}."));
        } else if let Some(&big) = [uwep, uswapwep].iter().find(|&&o| self.bimanual(o)) {
            let name = self.yname2(big);
            self.pline(&format!("{name} isn't one-handed."));
        } else if self.worn.shield.is_some() {
            self.you_cant("use two weapons while wearing a shield.");
        } else if self.objects.get(uswapwep).artifact != 0 {
            let name = self.yobjnam2(uswapwep, Some("resist"));
            self.pline(&format!("{name} being held second to another weapon!"));
        } else if self.glib() || self.objects.get(uswapwep).cursed {
            if !self.glib() {
                self.set_bknown(uswapwep, true);
            }
            self.drop_uswapwep();
        } else {
            return true;
        }
        false
    }

    /// Drops the alternate weapon, which slipped or is cursed.
    /// C: wield.c:drop_uswapwep()
    pub fn drop_uswapwep(&mut self) {
        let obj = self.worn.swap_weapon.expect("an alternate weapon");
        if !self.objects.get(obj).cursed {
            let name = self.yobjnam2(obj, Some("slip"));
            self.pline(&format!("{name} from your left hand!"));
        } else if !self.hero.two_weapon {
            let name = self.yobjnam2(obj, Some("evade"));
            let drop = self.otense(obj, "drop");
            self.pline(&format!(
                "{name} your grasp and {drop} from your left hand!"
            ));
        } else {
            let name = self.yobjnam(obj, None);
            self.your(&format!("left hand spasms and drops {name}!"));
        }
        self.dropx(obj);
    }

    /// The `X` command: starts or stops fighting with two weapons.
    /// C: wield.c:dotwoweapon()
    pub fn dotwoweapon(&mut self) -> i32 {
        if self.hero.two_weapon {
            self.you("switch to your primary weapon.");
            self.set_twoweap(false);
            self.update_inventory();
            return ECMD_OK;
        }
        if self.can_twoweapon() {
            self.you("begin two-weapon combat.");
            self.set_twoweap(true);
            self.update_inventory();
            if self.rng.rnd(20) > i32::from(self.current_attribute(A_DEX)) {
                return ECMD_TIME;
            }
        }
        ECMD_OK
    }

    /// Stops fighting with two weapons, if the hero was.
    /// C: wield.c:untwoweapon()
    pub fn untwoweapon(&mut self) {
        if self.hero.two_weapon {
            self.you(&format!("{CAN_NO_LONGER_TWOWEAP}."));
            self.set_twoweap(false);
            self.update_inventory();
        }
    }

    /// Empties a weapon slot.
    /// C: wield.c:uwepgone()
    /// C: wield.c:uswapwepgone()
    /// C: wield.c:uqwepgone()
    pub fn weapon_slot_gone(&mut self, mask: i64) {
        // C: an artifact stops shining (Phase 9.3).
        self.setworn(None, mask);
        if mask == W_WEP {
            self.wielding_non_weapon = true;
        }
        self.update_inventory();
    }
}

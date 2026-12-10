//! Using tools (`apply.c`): the `a` command, as far as lamps and candles
//! (which Phase 7.2's timers need). The rest is Phase 7.4.5.

use crate::cmd::{ECMD_CANCEL, ECMD_FAIL, ECMD_OK, ECMD_TIME};
use crate::game::{Game, ObjectId};
use crate::invent::{Chosen, GetobjOk};
use crate::tables::ids::*;

/// How suitable `obj` is to apply.
/// C: apply.c:apply_ok()
fn apply_ok(game: &Game, obj: Option<ObjectId>) -> GetobjOk {
    let Some(obj) = obj else {
        return GetobjOk::Exclude;
    };
    let o = game.objs.get(obj);
    let class = &game.objects.classes[o.otyp as usize];
    match o.oclass {
        TOOL_CLASS | WAND_CLASS | SPBOOK_CLASS => return GetobjOk::Suggest,
        COIN_CLASS => return GetobjOk::Downplay,
        // C: is_pick(), is_axe(), is_pole()
        WEAPON_CLASS
            if i32::from(class.subtyp) == i32::from(P_PICK_AXE)
                || i32::from(class.subtyp) == i32::from(P_AXE)
                || i32::from(class.subtyp) == i32::from(P_POLEARMS)
                || i32::from(class.subtyp) == i32::from(P_LANCE)
                || o.otyp == BULLWHIP =>
        {
            return GetobjOk::Suggest;
        }
        POTION_CLASS => {
            if !o.dknown || !class.name_known {
                return GetobjOk::Downplay;
            }
            if o.otyp == POT_OIL {
                return GetobjOk::Suggest;
            }
        }
        _ => {}
    }
    match o.otyp {
        CREAM_PIE | EUCALYPTUS_LEAF | LUMP_OF_ROYAL_JELLY => GetobjOk::Suggest,
        BANANA if game.hallucination() => GetobjOk::Downplay,
        // C: is_graystone(); only one known not to be a touchstone is out.
        LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE => {
            if o.dknown
                && o.otyp != TOUCHSTONE
                && (game.objects.classes[TOUCHSTONE as usize].name_known || class.name_known)
            {
                GetobjOk::ExcludeSelectable
            } else {
                GetobjOk::Suggest
            }
        }
        _ => GetobjOk::ExcludeSelectable,
    }
}

impl Game {
    /// Whether the hero carries too much to do something.
    /// C: hack.c:check_capacity()
    pub fn check_capacity(&mut self, msg: Option<&str>) -> bool {
        if self.near_capacity() < crate::hack::EXT_ENCUMBER {
            return false;
        }
        match msg {
            Some(msg) => self.pline(msg),
            None => self.you_cant("do that while carrying so much stuff."),
        }
        true
    }

    /// The `a` command.
    /// C: apply.c:doapply()
    pub fn doapply(&mut self) -> i32 {
        if self.monsters[self.hero.umonnum as usize].nohands() {
            self.you("aren't able to use or apply tools in your current form.");
            return ECMD_OK;
        }
        if self.check_capacity(None) {
            return ECMD_OK;
        }
        let obj = match self.getobj("use or apply", apply_ok, false, false) {
            Some(Chosen::Object(obj)) => obj,
            _ => return ECMD_CANCEL,
        };
        let o = self.objs.get(obj);
        // C: retouch_object()
        assert!(o.oartifact == 0, "touching artifacts is Phase 9.3");
        match o.otyp {
            OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN => {
                self.use_lamp(obj);
                ECMD_TIME
            }
            MAGIC_MARKER => self.dowrite(obj),
            TIN_OPENER => self.use_tin_opener(obj),
            LARGE_BOX | CHEST | ICE_BOX | SACK | BAG_OF_HOLDING | OILSKIN_SACK => {
                self.use_container(obj, true, false)
            }
            _ if apply_ok(self, Some(obj)) == GetobjOk::ExcludeSelectable => {
                self.pline("Sorry, I don't know how to use that.");
                ECMD_FAIL
            }
            otyp => panic!("applying object type {otyp} is Phase 7.4.5"),
        }
    }

    /// Lights lamp or candles `obj`, or puts them out.
    /// C: apply.c:use_lamp()
    fn use_lamp(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj);
        let otyp = o.otyp;
        let candle = otyp == TALLOW_CANDLE || otyp == WAX_CANDLE;
        let lamp = match otyp {
            OIL_LAMP | MAGIC_LAMP => Some("lamp"),
            BRASS_LANTERN => Some("lantern"),
            _ => None,
        };
        if o.lamplit {
            if let Some(lamp) = lamp {
                self.your(&format!("{lamp} is now off."));
            } else {
                let name = self.yname(obj);
                self.you(&format!("snuff out {name}."));
            }
            self.end_burn(obj, true);
            return;
        }
        if self.underwater() {
            self.pline(if candle {
                "Sorry, fire and water don't mix."
            } else {
                "This is not a diving lamp."
            });
            return;
        }
        if (!candle && o.age == 0) || (otyp == MAGIC_LAMP && o.spe == 0) {
            if otyp == BRASS_LANTERN {
                if self.blind() {
                    self.pline("Nothing seems to happen.");
                } else {
                    self.your("lantern is out of power.");
                }
            } else {
                let name = self.xname(obj);
                self.pline(&format!("This {name} has no oil."));
            }
            return;
        }
        if o.cursed && self.rng.rn2(2) == 0 {
            if otyp != BRASS_LANTERN && lamp.is_some() && self.rng.rn2(3) == 0 {
                let what = self.fingers_or_gloves(true);
                self.pline_the(&format!("lamp spills and covers your {what} with oil."));
                let n = self.itimeout_of(GLIB) + i64::from(self.rng.d(2, 10));
                self.make_glib(n);
            } else if self.blind() {
                self.pline("Nothing seems to happen.");
            } else {
                let flickers = self.tobjnam(obj, Some("flicker"));
                let dies = self.otense(obj, "die");
                self.pline(&format!("{flickers} for a moment, then {dies}."));
            }
            return;
        }
        // C: check_unpaid() and the shopkeeper's charge for candles.
        assert!(!self.objs.get(obj).unpaid, "unpaid objects are Phase 8.6");
        match lamp {
            Some(lamp) => self.your(&format!("{lamp} is now on.")),
            None => panic!("candles are Phase 7.4.5"),
        }
        self.begin_burn(obj, false);
    }
}

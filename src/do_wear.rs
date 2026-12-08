//! Putting on worn items (`do_wear.c`), as far as starting a game needs:
//! `set_wear()` for the starting gear. Putting things on and taking them
//! off in play are Phase 7.4.1; an item type no starting hero wears
//! panics until then.

use crate::game::Game;
use crate::tables::ids::*;

/// C `LUCKMIN`, `LUCKMAX` (`you.h`): the bounds of `u.uluck`.
const LUCKMIN: i8 = -10;
const LUCKMAX: i8 = 10;

impl Game {
    /// Runs the put-on effects of every worn item, as for the starting
    /// gear (C passes a null object), in C's order.
    /// C: do_wear.c:set_wear()
    pub fn set_wear_all(&mut self) {
        self.initial_don = true;
        let w = self.uworn;
        assert!(
            w.ublindf.is_none() && w.uright.is_none() && w.uleft.is_none() && w.uamul.is_none(),
            "wearing accessories is not ported yet"
        );
        if w.uarmu.is_some() {
            self.shirt_on();
        }
        if w.uarm.is_some() {
            self.armor_on();
        }
        if w.uarmc.is_some() {
            self.cloak_on();
        }
        assert!(w.uarmf.is_none(), "Boots_on() is not ported yet");
        if w.uarmg.is_some() {
            self.gloves_on();
        }
        if w.uarmh.is_some() {
            self.helmet_on();
        }
        if w.uarms.is_some() {
            self.shield_on();
        }
        self.initial_don = false;
    }

    /// Marks worn item `obj` known: its enchantment shows on the status
    /// line's armor class.
    fn wear_known(&mut self, obj: crate::game::ObjectId) {
        self.objs.get_mut(obj).known = true;
    }

    /// C: do_wear.c:Shirt_on()
    fn shirt_on(&mut self) {
        let obj = self.uworn.uarmu.expect("set_wear_all() checked");
        let otyp = self.objs.get(obj).otyp;
        assert!(
            matches!(otyp, HAWAIIAN_SHIRT | T_SHIRT),
            "Shirt_on: unknown type {otyp}"
        );
        self.wear_known(obj);
    }

    /// C: do_wear.c:Armor_on()
    /// C: do_wear.c:dragon_armor_handling()
    fn armor_on(&mut self) {
        let obj = self.uworn.uarm.expect("set_wear_all() checked");
        self.wear_known(obj);
        let otyp = self.objs.get(obj).otyp;
        assert!(
            !(GRAY_DRAGON_SCALE_MAIL..=YELLOW_DRAGON_SCALE_MAIL).contains(&otyp)
                && !(GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&otyp),
            "dragon armor is not ported yet"
        );
    }

    /// The cloaks a starting hero can wear; the toggles for elven cloaks
    /// and cloaks of displacement do nothing for starting gear.
    /// C: do_wear.c:Cloak_on()
    /// C: do_wear.c:toggle_stealth()
    /// C: do_wear.c:toggle_displacement()
    fn cloak_on(&mut self) {
        let obj = self.uworn.uarmc.expect("set_wear_all() checked");
        let otyp = self.objs.get(obj).otyp;
        match otyp {
            ORCISH_CLOAK | DWARVISH_CLOAK | CLOAK_OF_MAGIC_RESISTANCE | ROBE | LEATHER_CLOAK => {}
            ELVEN_CLOAK | CLOAK_OF_DISPLACEMENT => {
                assert!(
                    self.initial_don,
                    "stealth and displacement toggles are not ported yet"
                );
            }
            _ => panic!("Cloak_on() for type {otyp} is not ported yet"),
        }
        self.wear_known(obj);
    }

    /// C: do_wear.c:Gloves_on()
    fn gloves_on(&mut self) {
        let obj = self.uworn.uarmg.expect("set_wear_all() checked");
        let otyp = self.objs.get(obj).otyp;
        assert!(
            otyp == LEATHER_GLOVES,
            "Gloves_on() for type {otyp} is not ported yet"
        );
        self.wear_known(obj);
    }

    /// C: do_wear.c:Helmet_on()
    fn helmet_on(&mut self) {
        let obj = self.uworn.uarmh.expect("set_wear_all() checked");
        let otyp = self.objs.get(obj).otyp;
        match otyp {
            FEDORA => {
                if self.urole.mnum == PM_ARCHEOLOGIST {
                    self.change_luck(1);
                }
            }
            HELMET | DENTED_POT | ELVEN_LEATHER_HELM | DWARVISH_IRON_HELM | ORCISH_HELM
            | HELM_OF_TELEPATHY => {}
            _ => panic!("Helmet_on() for type {otyp} is not ported yet"),
        }
        self.wear_known(obj);
    }

    /// C: do_wear.c:Shield_on()
    fn shield_on(&mut self) {
        let obj = self.uworn.uarms.expect("set_wear_all() checked");
        let otyp = self.objs.get(obj).otyp;
        assert!(
            matches!(
                otyp,
                SMALL_SHIELD
                    | SHIELD_OF_DRAIN_RESISTANCE
                    | SHIELD_OF_SHOCK_RESISTANCE
                    | ELVEN_SHIELD
                    | URUK_HAI_SHIELD
                    | ORCISH_SHIELD
                    | DWARVISH_ROUNDSHIELD
                    | LARGE_SHIELD
                    | SHIELD_OF_REFLECTION
            ),
            "Shield_on: unknown type {otyp}"
        );
        self.wear_known(obj);
    }

    /// Changes the hero's luck by `n`, within its bounds.
    /// C: attrib.c:change_luck()
    pub fn change_luck(&mut self, n: i8) {
        let luck = self.hero.uluck.wrapping_add(n);
        self.hero.uluck = luck.clamp(LUCKMIN, LUCKMAX);
    }
}

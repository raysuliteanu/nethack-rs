//! Things getting wet, rusting and corroding (from `trap.c`).
//!
//! C: trap.c

use crate::game::{Game, ObjectId};
use crate::level::Coord;
use crate::monster_death::possessive;
use crate::object_names::verb_tense;
use crate::shop_goods::Alteration;
use crate::tables::ids::*;

/// C `EF_*`: how `erode_object()` behaves. With `EF_PAY`, the hero pays for
/// damage to a shop's goods.
pub const EF_NONE: u32 = 0;
pub const EF_GREASE: u32 = 0x1;
pub const EF_DESTROY: u32 = 0x2;
pub const EF_VERBOSE: u32 = 0x4;
pub const EF_PAY: u32 = 0x8;

/// C `MAX_ERODE`.
const MAX_ERODE: u8 = 3;

/// C `ERODE_*`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErosionType {
    Burn,
    Rust,
    Rot,
    Corrode,
    Crack,
}

/// What became of an object; C `ER_*`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErosionOutcome {
    Nothing,
    Greased,
    Damaged,
    Destroyed,
}

impl Game {
    /// Erodes `object`, called `ostr` in messages. One that nothing carries
    /// is at C's `gb.bhitpos`, here `spot`.
    /// C: trap.c:erode_obj()
    pub fn erode_object(
        &mut self,
        object: ObjectId,
        ostr: Option<&str>,
        kind: ErosionType,
        flags: u32,
    ) -> ErosionOutcome {
        let at = self.projectile_position;
        let spot = self
            .loop_state
            .erode_spot
            .unwrap_or(Coord { x: at.x, y: at.y });
        let o = self.objects.get(object);
        let carrier = o
            .carrier
            .filter(|_| o.location == crate::object::OBJ_MINVENT);
        let uvictim = self.carried(object);
        let vismon = carrier.is_some_and(|m| self.can_see_monster(m));
        let visobj = !uvictim
            && carrier.is_none()
            && self.vision.can_see_location(spot.x, spot.y)
            && (!self.is_pool(spot.x, spot.y)
                || (self.underwater() && self.distance_to_hero(spot.x, spot.y) <= 2));
        let print = flags & EF_VERBOSE != 0;
        let (action, msg, bythe) = match kind {
            ErosionType::Burn => ("smoulder", "burnt", "heat"),
            ErosionType::Rust => ("rust", "rusted", "oxidation"),
            ErosionType::Rot => ("rot", "rotten", "decay"),
            ErosionType::Corrode => ("corrode", "corroded", "corrosion"),
            ErosionType::Crack => ("crack", "cracked", "impact"),
        };
        let mut check_grease = flags & EF_GREASE != 0;
        let vulnerable = match kind {
            ErosionType::Burn => {
                if uvictim && self.inventory_resistance_check(AD_FIRE) {
                    return ErosionOutcome::Nothing;
                }
                check_grease = false;
                self.is_flammable(object)
            }
            ErosionType::Rust => self.is_rust_prone(object),
            ErosionType::Rot => {
                check_grease = false;
                self.is_rottable(object)
            }
            ErosionType::Corrode => {
                if uvictim && self.inventory_resistance_check(AD_ACID) {
                    return ErosionOutcome::Nothing;
                }
                self.is_corrodeable(object)
            }
            ErosionType::Crack => self.is_crackable(object),
        };
        let primary = !matches!(kind, ErosionType::Rot | ErosionType::Corrode);
        let o = self.objects.get(object);
        let erosion = if primary { o.erosion } else { o.corrosion };
        let ostr = match ostr {
            Some(s) => s.to_owned(),
            None => self.object_name_with_corpse(object),
        };
        let mut ostr = ostr.as_str();
        if visobj && crate::util::compare_ignore_case_n(ostr.as_bytes(), b"the ", 4) == 0 {
            ostr = &ostr[4..];
        }
        // "Your", "The", or whose it is, starting a sentence or within one.
        let whose = |g: &mut Game, starts: bool| match carrier {
            Some(monster) if vismon => {
                let name = if starts {
                    g.monster_name_upper(monster)
                } else {
                    g.monster_name(monster)
                };
                possessive(&name)
            }
            _ => match (uvictim, starts) {
                (true, true) => "Your",
                (true, false) => "your",
                (false, true) => "The",
                (false, false) => "the",
            }
            .to_owned(),
        };
        let seen = uvictim || vismon || visobj;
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
            self.grease_protect(object, Some(ostr));
            return ErosionOutcome::Greased;
        }
        if !self.erosion_matters(object) {
            return ErosionOutcome::Nothing;
        }
        let o = self.objects.get(object);
        if !vulnerable || (o.erodeproof && o.erodeproof_known) {
            if self.flags.verbose && print && (uvictim || vismon) {
                let are = verb_tense(Some(ostr), "are");
                let whose = whose(self, true);
                self.print_message(&format!("{whose} {ostr} {are} not affected by {bythe}."));
            }
            return ErosionOutcome::Nothing;
        }
        let proof = o.erodeproof;
        let luck = self.luck();
        if proof || (o.blessed && self.rng.luck_adjusted(4, luck) == 0) {
            if self.flags.verbose && (print || proof) && seen {
                let whose = whose(self, false);
                let are = verb_tense(Some(ostr), "are");
                self.print_message(&format!(
                    "Somehow, {whose} {ostr} {are} not affected by the {bythe}."
                ));
            }
            if proof {
                self.objects.get_mut(object).erodeproof_known = true;
                if uvictim {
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
                let action = verb_tense(Some(ostr), action);
                let whose = whose(self, true);
                self.print_message(&format!("{whose} {ostr} {action}{adverb}!"));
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
            if uvictim {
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
                    format!("{} away", verb_tense(Some(ostr), action))
                };
                let whose = whose(self, true);
                self.print_message(&format!("{whose} {ostr} {act}!"));
            }
            if pays {
                self.pay_for_alteration(object, cost);
            }
            if self.objects.get(object).worn_mask != 0 {
                if let Some(monster) = carrier {
                    self.extract_from_monster_inventory(monster, object, true);
                } else {
                    self.remove_worn_item(object);
                }
            }
            self.destroy_object(object);
            return ErosionOutcome::Destroyed;
        }
        if self.flags.verbose && print && seen {
            let verb = if uvictim && self.blind() {
                "feel"
            } else {
                "look"
            };
            let whose = whose(self, true);
            let look = verb_tense(Some(ostr), verb);
            self.print_message(&format!("{whose} {ostr} {look} completely {msg}."));
        }
        ErosionOutcome::Nothing
    }

    /// The grease on someone's `object`, called `ostr`, protects it, and
    /// may come off: whether it did.
    /// C: trap.c:grease_protect()
    pub fn grease_protect(&mut self, object: ObjectId, ostr: Option<&str>) -> bool {
        const PROTECTED: &str = "protected by the layer of grease!";
        let o = self.objects.get(object);
        let carrier = o
            .carrier
            .filter(|_| o.location == crate::object::OBJ_MINVENT)
            .filter(|&m| self.can_see_monster(m));
        if self.carried(object) || carrier.is_some() {
            let what = match (ostr, carrier) {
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
        if self.carried(object) {
            self.print_message_the("grease dissolves.");
            self.update_inventory();
        }
        true
    }

    /// Whether what the hero wears keeps their things from damage of kind
    /// `damage_type` (C `AD_*`) this time.
    /// C: zap.c:inventory_resistance_check()
    pub fn inventory_resistance_check(&mut self, damage_type: i32) -> bool {
        self.item_protection(damage_type)
            .is_some_and(|chance| self.rng.below(100) < chance)
    }

    /// The chance in a hundred that what the hero wears keeps their things
    /// from damage of kind `damage_type`, if it can.
    /// C: zap.c:u_adtyp_resistance_obj()
    /// C: zap.c:adtyp_to_prop()
    pub fn item_protection(&self, damage_type: i32) -> Option<i32> {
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
            self.worn
                .cloak
                .is_some_and(|c| self.objects.get(c).kind == DWARVISH_CLOAK)
        };
        if self.hero.properties[prop].extrinsic & worn != 0 {
            Some(99)
        } else if matches!(damage_type, AD_COLD | AD_FIRE) && dwarvish_cloak() {
            Some(90)
        } else {
            None
        }
    }

    /// `object` gets wet; `force` if luck does not help.
    /// C: trap.c:water_damage()
    pub fn water_damage(&mut self, object: ObjectId, force: bool) -> ErosionOutcome {
        self.water_damage_called(object, None, force)
    }

    /// Like [`Game::water_damage`], with messages that call `object` `name`.
    pub fn water_damage_called(
        &mut self,
        object: ObjectId,
        name: Option<&str>,
        force: bool,
    ) -> ErosionOutcome {
        let in_invent = self.carried(object);
        if self.splash_lit(object) {
            return ErosionOutcome::Damaged;
        }
        let ostr = match name {
            Some(name) => name.to_owned(),
            None => self.object_name_with_corpse(object),
        };
        let o = self.objects.get(object);
        let (object_type, class, spe, cursed) = (o.kind, o.class, o.special, o.cursed);
        let waterproof = matches!(object_type, OILSKIN_SACK | ICE_BOX | LARGE_BOX | CHEST);
        if object_type == CAN_OF_GREASE && spe > 0 {
            return ErosionOutcome::Nothing;
        }
        if object_type == TOWEL && spe < 7 {
            let n = self.rng.roll(7 - i32::from(spe)) as i8;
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
        if Self::is_container(object_type) && (!waterproof || (cursed && self.rng.below(3) == 0)) {
            if in_invent {
                let water = self.hallucination_liquid("water");
                self.print_message(&format!("Some {water} gets into your {ostr}!"));
                self.loop_state.mentioned_water = !self.hallucination();
            }
            let contents = self.objects.get(object).contents;
            self.water_damage_chain(contents, false);
            return ErosionOutcome::Damaged;
        }
        if waterproof {
            if in_invent && !self.blind() && !self.underwater() {
                let water = self.hallucination_liquid("water");
                self.print_message_the(&format!("{water} cannot get into your {ostr}."));
                self.loop_state.mentioned_water = !self.hallucination();
                self.make_known(object_type);
            }
            return ErosionOutcome::Damaged;
        }
        if !force && self.luck() + 5 > self.rng.below(20) {
            return ErosionOutcome::Nothing;
        }
        let fade = |g: &mut Game| {
            if in_invent {
                let fade = verb_tense(Some(&ostr), "fade");
                g.your(&format!("{ostr} {fade}."));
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
                        && self.vision.can_see_location(x, y)
                    {
                        let name = self.object_name(object);
                        let name = self.the(&name);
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
                    self.blank_novel(object);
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
                    let dilute = verb_tense(Some(&ostr), "dilute");
                    let further = if diluted { " further" } else { "" };
                    self.your(&format!("{ostr} {dilute}{further}."));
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
            _ => return self.erode_object(object, Some(&ostr), ErosionType::Rust, EF_NONE),
        }
        if in_invent {
            self.update_inventory();
        }
        ErosionOutcome::Damaged
    }

    /// Objects from `head` on get wet: those lying together, if `here`,
    /// or else a list of contents.
    /// C: trap.c:water_damage_chain()
    pub fn water_damage_chain(&mut self, head: Option<ObjectId>, here: bool) {
        let Some(first) = head else { return };
        self.loop_state.acid_booms = Some((0, 0));
        let mut holder = first;
        while let Some(box_) = self.objects.get(holder).container {
            holder = box_;
        }
        let save_spot = self.loop_state.erode_spot;
        if let Some((x, y)) = self.object_location(holder) {
            self.loop_state.erode_spot = Some(Coord { x, y });
        }
        let list = if here {
            self.objects.next_here_chain(head)
        } else {
            self.objects.object_chain(head)
        };
        for object in list {
            self.water_damage(object, false);
        }
        self.loop_state.acid_booms = None;
        self.loop_state.erode_spot = save_spot;
    }

    /// Fire burns up `object`, or erodes it, at (`x`, `y`); `force` skips the
    /// protection that luck gives. True if it is gone.
    /// C: trap.c:fire_damage()
    pub fn fire_damage(&mut self, object: ObjectId, force: bool, x: i16, y: i16) -> bool {
        // Don't care if it's lit.
        let in_sight = !self.blind() && self.vision.could_see(x, y);
        // Object might light in a controlled manner.
        if self.catch_lit(object) {
            return false;
        }
        let luck = self.luck() + 5;
        let o = self.objects.get(object);
        let (kind, class, quantity) = (o.kind, o.class, o.quantity);
        if Self::is_container(kind) || kind == STATUE {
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
            let how = crate::zap::DESTROY_STRINGS[what][usize::from(quantity > 1)];
            self.print_message(&format!("{name} {how}."));
        }
        self.burn_up(object);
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
    pub fn fire_damage_chain(
        &mut self,
        head: Option<ObjectId>,
        force: bool,
        here: bool,
        x: i16,
        y: i16,
    ) -> i32 {
        // Eroding relies on this if the objects aren't carried.
        self.projectile_position = Coord { x, y };
        let save_spot = self.loop_state.erode_spot.replace(Coord { x, y });
        let list = if here {
            self.objects.next_here_chain(head)
        } else {
            self.objects.object_chain(head)
        };
        let mut gone = 0;
        for object in list {
            gone += i32::from(self.fire_damage(object, force, x, y));
        }
        self.loop_state.erode_spot = save_spot;
        if gone != 0 && self.blind() && !self.vision.could_see(x, y) {
            self.you("smell smoke.");
        }
        gone
    }

    /// Wet potion of acid `object` explodes; `described` if just named.
    /// C: trap.c:pot_acid_damage()
    fn pot_acid_damage(&mut self, object: ObjectId, in_invent: bool, described: bool) {
        if self.blind() && !in_invent {
            self.objects.get_mut(object).description_known = false;
        }
        let o = self.objects.get(object);
        let (one, dknown) = (o.quantity == 1, o.description_known);
        let before = self
            .loop_state
            .acid_booms
            .is_some_and(|(seen, unseen)| if dknown { seen } else { unseen } > 0);
        if described {
            let s = if one { "" } else { "s" };
            let explode = self.object_tense(object, "explode");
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
        if let Some((seen, unseen)) = &mut self.loop_state.acid_booms {
            if dknown {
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
        if o.lit && o.kind == BRASS_LANTERN && self.carried(object) {
            assert!(
                !self.is_pool(self.hero.position.x, self.hero.position.y),
                "dunking a lantern is Phase 9.1"
            );
            let (see, hear) = (!self.blind(), !self.deaf());
            if see || hear {
                let name = self.your_object_name_capitalized(object);
                let how = match (hear, see) {
                    (true, true) => "crackles and flickers",
                    (true, false) => "crackles",
                    _ => "flickers",
                };
                self.print_message(&format!("{name} {how}."));
            }
            return false;
        }
        self.snuff_lit(object)
    }

    /// Wets towel `object`: to wetness `amt`, or by `-amt`.
    /// C: weapon.c:wet_a_towel()
    pub fn wet_a_towel(&mut self, object: ObjectId, amt: i8, verbose: bool) {
        let spe = self.objects.get(object).special;
        let newspe = if amt <= 0 { spe - amt } else { amt };
        if newspe > spe && verbose && self.carried(object) {
            let wetness = match (newspe < 3, spe == 0) {
                (true, true) => "damp",
                (true, false) => "damper",
                (false, true) => "wet",
                (false, false) => "wetter",
            };
            let name = self.your_object_with_verb_capitalized(object, None);
            self.print_message(&format!("{name} gets {wetness}."));
        }
        if newspe != spe {
            self.finish_towel_change(object, newspe);
        }
    }

    /// Novel `object` has become a blank spellbook.
    /// C: zap.c:blank_novel()
    pub fn blank_novel(&mut self, object: ObjectId) {
        let o = self.objects.get_mut(object);
        // C `novelidx`
        o.corpse_species = 0;
        if let Some(extra) = &mut o.extensions {
            extra.name = None;
        }
        self.container_weight(object);
    }
}

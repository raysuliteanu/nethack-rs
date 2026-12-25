// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mhitu.c, invent.c and sit.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! An amorous demon seduces the hero.
//!
//! C: mhitu.c

use crate::dungeon::teleport::RLOC_MSG;
use crate::end_of_game::Killer;
use crate::game::Hero;
use crate::game::{Game, HeroExtras, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::{HAIR, HAND};
use crate::monster::traits::Creature;
use nethack_data::tables::ids::*;

/// The armor slots that a seducer empties, from the outside.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Garment {
    Cloak,
    Suit,
    Boots,
    Gloves,
    Shield,
    Helmet,
    Shirt,
}

impl Game {
    /// Whether the hero's charisma makes a seducer ask first.
    fn charms_seducer(&mut self) -> bool {
        self.rng.below(20) < i32::from(self.current_attribute(A_CHA))
    }

    /// `monster` seduces the hero; false if it doesn't feel like it.
    /// C: mhitu.c:doseduce()
    pub(crate) fn monster_seduces_hero(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (cancelled, tired) = (m.cancelled, m.special_attack_timeout != 0);
        // Otherwise an incubus.
        let female = m.species == PM_AMOROUS_DEMON && m.female;
        if cancelled || tired {
            let name = self.monster_name_upper(monster);
            let he = self.monster_he(monster);
            let severe = if cancelled { "severe " } else { "" };
            self.print_monster_message(
                Some(monster),
                &format!("{name} acts as though {he} has got a {severe}headache."),
            );
            return false;
        }
        if self.hero.hero_is_unresponsive(&self.context) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} seems dismayed at your lack of response."),
            );
            return false;
        }
        let seen = self.can_see_monster(monster);
        let who = if seen {
            let name = self.monster_name(monster);
            self.you_feel(&format!("very attracted to {name}."));
            self.monster_name_upper(monster)
        } else {
            self.print_message("Someone caresses you...");
            if female { "She" } else { "He" }.to_owned()
        };
        // Interrupt putting armor on or taking it off.
        self.stop_dressing(None);
        // Don't try to take off gloves if cursed weapon blocks them.
        let mut tried_gloves = self.hero_extras.worn.weapon.is_some_and(|w| self.welded(w));
        let done = if female {
            self.seducer_takes_rings(monster, &who, &mut tried_gloves);
            false
        } else {
            self.seducer_gives_rings(monster, &who, &mut tried_gloves)
        };
        if done {
            return true;
        }
        self.seducer_undresses_hero(monster, &who, tried_gloves);
        // Removing armor might result in the hero falling through a trap door
        // or landing on a teleport trap and changing location.
        if self.monsters.seduction_interrupted(&self.hero, monster) {
            return true;
        }
        if self.hero_extras.worn.body_armor.is_some() || self.hero_extras.worn.cloak.is_some() {
            self.seducer_gives_up(monster, seen);
            return true;
        }
        if self.hero.alignment.kind == -1 {
            self.adjust_alignment(1);
        }
        // By this point you have discovered its identity, blind or not...
        let name = self.monster_name_never_it(monster);
        self.urgent_message(&format!(
            "Time stands still while you and {name} lie in each other's arms..."
        ));
        let charm =
            i32::from(self.current_attribute(A_CHA)) + i32::from(self.current_attribute(A_INT));
        if self.rng.below(35) > charm.min(32) {
            self.seduction_harms_hero(monster);
        } else {
            self.seduction_helps_hero(monster);
        }
        self.seducer_charges_hero(monster);
        if self.rng.below(25) == 0 {
            self.monsters.get_mut(monster).cancelled = true; // Worn out.
        }
        if !self.teleport_restricted(monster) {
            self.relocate_monster_with(monster, RLOC_MSG);
        }
        true
    }

    /// Asks whether seducer may have ring `ring`, or have it worn: true to do
    /// it. `question` follows its name.
    /// C: mhitu.c:doseduce()
    fn seducer_asks_for_ring(&mut self, ring: ObjectId, question: &str) -> bool {
        let prefix = "\"That ";
        let name = self
            .fit_name(
                ring,
                prefix.len() + question.len(),
                Game::object_name,
                Game::simple_object_names,
            )
            .unwrap_or_else(|| "ring".to_owned());
        self.make_known(RIN_ADORNMENT);
        self.ask_yes_or_no(&format!("{prefix}{name}{question}")) != b'n'
    }

    /// Succubus `monster`, called `who`, takes rings of adornment.
    /// C: mhitu.c:doseduce()
    fn seducer_takes_rings(&mut self, monster: MonsterId, who: &str, tried_gloves: &mut bool) {
        for ring in self.objects.object_chain(self.hero_extras.inventory) {
            if !self.objects.contains(ring) || self.objects.get(ring).kind != RIN_ADORNMENT {
                continue;
            }
            if !self.objects.get(ring).worn_mask.is_empty()
                && self.hero_extras.worn.gloves.is_some()
            {
                // Don't take off a worn ring if gloves are in the way.
                if !*tried_gloves {
                    *tried_gloves = true;
                    self.maybe_remove_garment(monster, who, Garment::Gloves, "gloves");
                }
                if self.hero_extras.worn.gloves.is_some() {
                    continue; // Next ring might not be worn.
                }
            }
            // Being deaf bypasses the question.
            if !self.hero.deaf() && self.charms_seducer() {
                if !self.seducer_asks_for_ring(ring, " looks pretty.  May I have it?\"") {
                    continue;
                }
            } else {
                let what = self.your_object_name(ring);
                self.print_message(&format!("{who} decides she'd like {what}, and takes it."));
            }
            self.make_known(RIN_ADORNMENT);
            // Might be in left or right ring slot or weapon/alt-wep/quiver.
            if !self.objects.get(ring).worn_mask.is_empty() {
                self.remove_worn_item(ring);
            }
            self.remove_from_inventory(ring);
            self.monster_pick_up(monster, ring);
        }
    }

    /// Incubus `monster`, called `who`, puts rings of adornment on the hero's
    /// fingers; true if that ends the encounter.
    /// C: mhitu.c:doseduce()
    fn seducer_gives_rings(
        &mut self,
        monster: MonsterId,
        who: &str,
        tried_gloves: &mut bool,
    ) -> bool {
        for ring in self.objects.object_chain(self.hero_extras.inventory) {
            if !self.objects.contains(ring) || self.objects.get(ring).kind != RIN_ADORNMENT {
                continue;
            }
            let adorns = |g: &Self, slot: Option<ObjectId>| {
                slot.is_some_and(|r| g.objects.get(r).kind == RIN_ADORNMENT)
            };
            let (left, right) = (
                self.hero_extras.worn.left_ring,
                self.hero_extras.worn.right_ring,
            );
            if adorns(self, left) && adorns(self, right) {
                break;
            }
            if left == Some(ring) || right == Some(ring) {
                continue;
            }
            if self.hero_extras.worn.gloves.is_some() {
                // Don't put on ring if gloves are in the way.
                if !*tried_gloves {
                    *tried_gloves = true;
                    self.maybe_remove_garment(monster, who, Garment::Gloves, "gloves");
                }
                if self.hero_extras.worn.gloves.is_some() {
                    break; // No point trying further rings.
                }
            }
            if !self.hero.deaf() && self.charms_seducer() {
                let question = " looks pretty.  Would you wear it for me?\"";
                if !self.seducer_asks_for_ring(ring, question) {
                    continue;
                }
            } else {
                let what = self.your_object_name(ring);
                self.print_message(&format!(
                    "{who} decides you'd look prettier wearing {what},"
                ));
                self.print_message("and puts it on your finger.");
            }
            self.make_known(RIN_ADORNMENT);
            let (left, right) = (
                self.hero_extras.worn.left_ring,
                self.hero_extras.worn.right_ring,
            );
            let hand = self.hero.body_part(&self.catalog, HAND);
            let slot = match (right, left) {
                (None, _) | (_, None) => {
                    let (side, slot) = if right.is_none() {
                        ("right", W_RINGR)
                    } else {
                        ("left", W_RINGL)
                    };
                    let name = self.object_name(ring);
                    let what = self.catalog.the(&mut self.program, &name);
                    self.print_message(&format!("{who} puts {what} on your {side} {hand}."));
                    slot
                }
                (Some(right), Some(left)) => {
                    let (worn, slot) = if self.objects.get(right).kind != RIN_ADORNMENT {
                        (right, W_RINGR)
                    } else {
                        (left, W_RINGL)
                    };
                    let old = self.your_object_name(worn);
                    let new = self.your_object_name(ring);
                    self.print_message(&format!("{who} replaces {old} with {new}."));
                    self.ring_off(worn, true);
                    // Ring removal might cause loss of levitation which could
                    // drop the hero onto a trap that moves them.
                    if self.monsters.seduction_interrupted(&self.hero, monster) {
                        return true;
                    }
                    slot
                }
            };
            self.set_worn(Some(ring), slot);
            self.ring_on(ring);
            self.print_inventory_item("", ring, 0);
        }
        false
    }

    /// `monster`, called `who`, helps the hero out of their clothes.
    /// C: mhitu.c:doseduce()
    fn seducer_undresses_hero(&mut self, monster: MonsterId, who: &str, tried_gloves: bool) {
        // C leaves body armor out of this.
        let naked = [
            Garment::Cloak,
            Garment::Boots,
            Garment::Gloves,
            Garment::Shield,
            Garment::Helmet,
            Garment::Shirt,
        ]
        .iter()
        .all(|&g| self.hero_extras.garment(g).is_none());
        let how = if self.hero.deaf() {
            "seems to murmur into your ear"
        } else if naked {
            "murmurs sweet nothings into your ear"
        } else {
            "murmurs in your ear"
        };
        let helping = if naked {
            ""
        } else {
            ", while helping you undress"
        };
        self.urgent_message(&format!("{who} {how}{helping}."));
        let named = |g: &mut Self, garment: Garment| {
            g.hero_extras
                .garment(garment)
                .map(|armor| g.armor_simple_name(armor))
                .unwrap_or_default()
        };
        let cloak = named(self, Garment::Cloak);
        self.maybe_remove_garment(monster, who, Garment::Cloak, &cloak);
        if self.hero_extras.worn.cloak.is_none() {
            let suit = named(self, Garment::Suit);
            self.maybe_remove_garment(monster, who, Garment::Suit, &suit);
        }
        self.maybe_remove_garment(monster, who, Garment::Boots, "boots");
        if !tried_gloves {
            self.maybe_remove_garment(monster, who, Garment::Gloves, "gloves");
        }
        self.maybe_remove_garment(monster, who, Garment::Shield, "shield");
        let helmet = named(self, Garment::Helmet);
        self.maybe_remove_garment(monster, who, Garment::Helmet, &helmet);
        if self.hero_extras.worn.cloak.is_none() && self.hero_extras.worn.body_armor.is_none() {
            self.maybe_remove_garment(monster, who, Garment::Shirt, "shirt");
        }
    }

    /// `monster`, called `seducer`, removes the hero's `garment`, which is
    /// called `name`, perhaps asking first.
    /// C: mhitu.c:mayberem()
    fn maybe_remove_garment(
        &mut self,
        monster: MonsterId,
        seducer: &str,
        garment: Garment,
        name: &str,
    ) {
        let Some(armor) = self.hero_extras.garment(garment) else {
            return;
        };
        // Removal of a previous item might have sent the hero elsewhere.
        if self.monsters.seduction_interrupted(&self.hero, monster) {
            return;
        }
        if self.hero.deaf() {
            self.print_message(&format!("{seducer} takes off your {name}."));
        } else if self.charms_seducer() {
            let dear = if self.rng.below(2) == 0 {
                "lover"
            } else if self.rng.below(2) == 0 {
                "dear"
            } else {
                "sweetheart"
            };
            if self.ask_yes_or_no(&format!("\"Shall I remove your {name}, {dear}?\"")) == b'n' {
                return;
            }
        } else {
            let hair = self.hero.body_part(&self.catalog, HAIR);
            let why = match garment {
                Garment::Suit => "let's get a little closer".to_owned(),
                Garment::Cloak | Garment::Shield => "it's in the way".to_owned(),
                Garment::Boots => "let me rub your feet".to_owned(),
                Garment::Gloves => "they're too clumsy".to_owned(),
                Garment::Shirt => "let me massage you".to_owned(),
                Garment::Helmet => format!("let me run my fingers through your {hair}"),
            };
            self.verbalize(&format!("Take off your {name}; {why}."));
        }
        self.remove_worn_item_or_chain(armor, true);
    }

    /// `monster` regrets that the hero stays dressed, and leaves.
    /// C: mhitu.c:doseduce()
    /// C: invent.c:u_carried_gloves()
    fn seducer_gives_up(&mut self, monster: MonsterId, seen: bool) {
        if !self.hero.deaf() {
            let today = nethack_data::support::calendar::yyyymmdd(
                &nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now),
            );
            let leap_day = today % 10_000 == 229;
            if leap_day && self.monsters.get(monster).female {
                let gloves = self
                    .objects
                    .object_chain(self.hero_extras.inventory)
                    .into_iter()
                    .find(|&o| {
                        let t = &self.catalog.object_types.types[self.objects.get(o).kind.index()];
                        t.class == ARMOR_CLASS && t.subtype == ARM_GLOVES
                    });
                let owed = if let Some(gloves) = gloves {
                    // Call the gloves by their correct name, possibly revealing
                    // them.
                    self.observe_object(gloves);
                    let name = self.your_object_name(gloves);
                    format!("{name} and eleven more pairs of gloves")
                } else {
                    "twelve pairs of gloves".to_owned()
                };
                self.verbalize(&format!("Well, then you owe me {owed}!"));
            } else {
                let what = if self.flags.female {
                    "sweet lady"
                } else {
                    "nice guy"
                };
                self.verbalize(&format!("You're such a {what}; I wish..."));
            }
        } else if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} appears to sigh."));
        }
        if !self.teleport_restricted(monster) {
            self.relocate_monster_with(monster, RLOC_MSG);
        }
    }

    /// C: mhitu.c:doseduce()
    fn seduction_harms_hero(&mut self, monster: MonsterId) {
        let name = self.monster_name_never_it_upper(monster);
        self.print_message(&format!("{name} seems to have enjoyed it more than you..."));
        match self.rng.below(5) {
            0 => {
                self.you_feel("drained of energy.");
                self.hero.energy = 0;
                let sides = if self.hero.has_property(HALF_PHDAM) {
                    5
                } else {
                    10
                };
                self.hero.max_energy -= self.rng.roll(sides);
                self.exercise(A_CON, false);
                self.hero.max_energy = self.hero.max_energy.max(0);
            }
            1 => {
                self.you("are down in the dumps.");
                self.adjust_attribute(A_CON, -1, 1);
                self.exercise(A_CON, false);
                self.display.state.update_status = true;
            }
            2 => {
                self.your("senses are dulled.");
                self.adjust_attribute(A_WIS, -1, 1);
                self.exercise(A_WIS, false);
                self.display.state.update_status = true;
            }
            3 => {
                if self.resists_level_drain(Creature::Hero) {
                    self.you("have a curious feeling...");
                } else {
                    self.you_feel("out of shape.");
                    self.lose_experience_level(Some("overexertion"));
                }
                self.exercise(A_CON, false);
                self.exercise(A_DEX, false);
                self.exercise(A_WIS, false);
            }
            _ => {
                self.you_feel("exhausted.");
                self.exercise(A_STR, false);
                let damage = self.rng.range(10, 6);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, Killer::By("exhaustion"));
            }
        }
    }

    /// C: mhitu.c:doseduce()
    fn seduction_helps_hero(&mut self, monster: MonsterId) {
        // The monster is worn out.
        let wait = self.rng.roll(100);
        self.monsters.get_mut(monster).special_attack_timeout = wait;
        let name = self.monster_name_never_it(monster);
        self.you(&format!("seem to have enjoyed it more than {name}..."));
        match self.rng.below(5) {
            0 => {
                self.you_feel("raised to your full potential.");
                self.exercise(A_CON, true);
                let more = self.rng.roll(5);
                let hero = &mut self.hero;
                hero.max_energy += more;
                hero.energy = hero.max_energy;
                hero.peak_energy = hero.peak_energy.max(hero.max_energy);
            }
            1 => {
                self.you_feel("good enough to do it again.");
                self.adjust_attribute(A_CON, 1, 1);
                self.exercise(A_CON, true);
                self.display.state.update_status = true;
            }
            2 => {
                let name = self.monster_name_never_it(monster);
                self.you(&format!("will always remember {name}..."));
                self.adjust_attribute(A_WIS, 1, 1);
                self.exercise(A_WIS, true);
                self.display.state.update_status = true;
            }
            3 => {
                self.print_message("That was a very educational experience.");
                self.gain_experience_level(false);
                self.exercise(A_WIS, true);
            }
            _ => {
                self.you_feel("restored to health!");
                self.hero.hit_points = self.hero.max_hit_points;
                if self.hero.hero_polymorphed() {
                    self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
                }
                self.exercise(A_STR, true);
                self.display.state.update_status = true;
            }
        }
    }

    /// `monster` wants to be paid, unless it is tame.
    /// C: mhitu.c:doseduce()
    fn seducer_charges_hero(&mut self, monster: MonsterId) {
        const LARGEST_INT: i64 = 32767;
        if self.monsters.get(monster).tameness != 0 {
            return;
        }
        if self.charms_seducer() {
            let name = self.monster_name_never_it_upper(monster);
            let him = self.monster_him_never_it(monster);
            self.print_message(&format!(
                "{name} demands that you pay {him}, but you refuse..."
            ));
            return;
        }
        if self.hero.current_species == PM_LEPRECHAUN {
            let name = self.monster_name_never_it_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} tries to take your gold, but fails..."),
            );
            return;
        }
        let money = self.hero_extras.money_count(&self.objects);
        let most = if money > LARGEST_INT - 10 {
            i32::MAX
        } else {
            money as i32 + 10
        };
        let mut cost = i64::from(self.rng.roll(most)) + 500;
        if self.monsters.get(monster).peaceful {
            cost = (cost / 5).max(1);
        }
        cost = cost.min(money);
        if cost == 0 {
            if self.hero.deaf() {
                self.print_message("No charge.");
            } else {
                self.verbalize("It's on the house!");
            }
            return;
        }
        let name = self.monster_name_never_it_upper(monster);
        let currency = self.hero.currency(&mut self.rng, cost);
        self.print_monster_message(
            Some(monster),
            &format!("{name} takes {cost} {currency} for services rendered!"),
        );
        self.pay_monster(monster, cost);
        self.display.state.update_status = true;
    }

    /// The hero loses an ability that they had by themselves, if they have one
    /// of those tried: which, or 0.
    /// C: sit.c:attrcurse()
    pub(crate) fn lose_random_intrinsic(&mut self) -> u8 {
        /// C: INTRINSIC
        const INTRINSIC: i64 = 0x0700_0000;
        const ABILITIES: [u8; 11] = [
            FIRE_RES,
            TELEPORT,
            POISON_RES,
            TELEPAT,
            COLD_RES,
            INVIS,
            SEE_INVIS,
            FAST,
            STEALTH,
            PROTECTION,
            AGGRAVATE_MONSTER,
        ];
        let first = self.rng.roll(11) as usize - 1;
        let Some(&lost) = ABILITIES[first..]
            .iter()
            .find(|&&p| self.hero.properties[p].intrinsic & INTRINSIC != 0)
        else {
            return 0;
        };
        self.hero.properties[lost].intrinsic &= !INTRINSIC;
        match lost {
            FIRE_RES => self.you_feel("warmer."),
            TELEPORT => self.you_feel("less jumpy."),
            POISON_RES => self.you_feel("a little sick!"),
            TELEPAT => {
                if self.hero.blind() && !self.hero.has_property(TELEPAT) {
                    self.see_monsters(); // Can't sense monsters anymore!
                }
                self.your("senses fail!");
            }
            COLD_RES => self.you_feel("cooler."),
            INVIS => self.you_feel("paranoid."),
            SEE_INVIS => {
                if !self.hero.see_invisible() {
                    self.set_mimic_blocking();
                    self.see_monsters();
                    // Might not be able to see self anymore.
                    let hero = self.hero.position;
                    self.update_location(hero.x, hero.y);
                }
                self.you(if self.hero.hallucination() {
                    "tawt you taw a puttie tat!"
                } else {
                    "thought you saw something!"
                });
            }
            FAST => self.you_feel("slower."),
            STEALTH => self.you_feel("clumsy."),
            PROTECTION => self.you_feel("vulnerable."),
            _ => self.you_feel("less attractive."),
        }
        lost
    }
}

impl MonsterStore {
    /// The hero is somewhere else than `monster` now, or will be.
    fn seduction_interrupted(&self, hero: &Hero, monster: MonsterId) -> bool {
        let m = self.get(monster);
        hero.level_change_flags != 0 || hero.distance_to_hero(m.position.x, m.position.y) > 2
    }
}

impl HeroExtras {
    /// What the hero wears as `garment`.
    fn garment(&self, garment: Garment) -> Option<ObjectId> {
        let w = &self.worn;
        match garment {
            Garment::Cloak => w.cloak,
            Garment::Suit => w.body_armor,
            Garment::Boots => w.boots,
            Garment::Gloves => w.gloves,
            Garment::Shield => w.shield,
            Garment::Helmet => w.helmet,
            Garment::Shirt => w.shirt,
        }
    }
}

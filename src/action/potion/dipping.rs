// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from potion.c, do_wear.c, makemon.c and
// mkobj.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Dipping objects into potions, fountains and pools.
//! C: potion.c
//! C: do_wear.c
//! C: makemon.c
//! C: mkobj.c

use super::drink_ok;
use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::{EF_GREASE, ErosionOutcome, ErosionType};
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::an;
use nethack_data::rng::GameRng;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// What to dip.
/// C: potion.c:dip_ok()
fn dip_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None => ObjectSuitability::Downplay,
        Some(o) if game.objects.get(o).class == COIN_CLASS => ObjectSuitability::Exclude,
        Some(o)
            if game
                .hero_extras
                .inaccessible_equipment(&game.objects, o, false) =>
        {
            ObjectSuitability::ExcludeInaccess
        }
        Some(_) => ObjectSuitability::Suggest,
    }
}

/// What to dip where there is water to wash hands in.
/// C: potion.c:dip_hands_ok()
fn dip_hands_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    if object.is_none() && game.hero.glib() && game.can_reach_floor(false) {
        return ObjectSuitability::Suggest;
    }
    dip_ok(game, object)
}

// Dipping.
impl Game {
    /// The `#dip` command.
    /// C: potion.c:dodip()
    pub(crate) fn dip_command(&mut self) -> CommandResult {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let here = self.level.terrain_at(x, y);
        let at_pool = self.is_pool(x, y);
        let into = match here {
            Terrain::Fountain => "fountain",
            Terrain::Sink => "sink",
            _ if at_pool => "pool",
            _ => "",
        };
        let at_here = !self.options.instance_flags.menu_requested && !into.is_empty();
        let what_ok = if at_here { dip_hands_ok } else { dip_ok };
        let Some(chosen) = self.get_object("dip", what_ok, false, true) else {
            return CommandResult::CANCEL;
        };
        if let Chosen::Object(object) = chosen
            && self.refuse_inaccessible(object, "dip")
        {
            return CommandResult::OK;
        }
        self.context.loop_state.allow_other_choice = false;
        let (name, short) = match chosen {
            Chosen::Hands => {
                let hands = crate::object::names::grammar::plural(
                    self.hero
                        .body_part(&self.catalog, crate::monster::body_parts::HAND),
                );
                (format!("your {hands}"), "them")
            }
            Chosen::Object(object) => {
                // What fits in the longest prompt there could be.
                const LIMIT: usize = 50;
                let name = self.short_object_name(
                    object,
                    Game::full_object_name,
                    Some(Game::the_simple_object_name),
                    LIMIT,
                );
                let many = self.objects.is_plural(&self.catalog, object)
                    || self.objects.pair_of(&self.catalog, object);
                (name, if many { "them" } else { "it" })
            }
        };
        let name = if self.flags.verbose {
            name
        } else {
            short.to_owned()
        };
        if at_here && self.can_reach_floor(false) {
            let into = if into == "pool" {
                self.water_body_name(x, y)
            } else {
                into.to_owned()
            };
            if self.ask_yes_or_no(&format!("Dip {name} into the {into}?")) == b'y' {
                self.dip_here(chosen, &into);
                return CommandResult::TIME;
            }
            self.context.loop_state.allow_other_choice = true;
        }
        let potion = self.get_object(&format!("dip {name} into"), drink_ok, false, false);
        self.context.loop_state.allow_other_choice = false;
        match potion {
            Some(Chosen::Object(potion)) => self.potion_dip(chosen, potion),
            _ => CommandResult::CANCEL,
        }
    }

    /// The hero dips `chosen` into the fountain, sink or water (`into`) where
    /// they are.
    /// C: potion.c:dodip()
    fn dip_here(&mut self, chosen: Chosen, into: &str) {
        use crate::action::fountain::Dipped;
        let object = match chosen {
            Chosen::Object(object) => Some(object),
            Chosen::Hands => None,
        };
        let dipped = object.map_or(Dipped::Hands, Dipped::Object);
        let forgets_pickup = |g: &mut Self| {
            if let Some(object) = object {
                g.objects.get_mut(object).previously_picked_up = false;
            }
        };
        let hero = self.hero.position;
        match self.level.terrain_at(hero.x, hero.y) {
            Terrain::Fountain => {
                forgets_pickup(self);
                self.dip_into_fountain(dipped);
            }
            Terrain::Sink => {
                forgets_pickup(self);
                self.dip_into_sink(dipped);
            }
            _ if self.hero.levitation() => self.report_floating_above(into),
            _ if self.hero.steed.is_some_and(|steed| {
                !self
                    .monsters
                    .monster_type_of(&self.catalog, steed)
                    .is_swimmer()
                    && self.hero.rides_unskilled()
            }) =>
            {
                self.rider_cant_reach(); // Not skilled enough to reach.
            }
            _ => {
                forgets_pickup(self);
                let Some(object) = object.filter(|&o| Some(o) != self.hero_extras.worn.gloves)
                else {
                    self.wash_hands();
                    return;
                };
                if self.objects.get(object).kind == POT_ACID {
                    self.objects.get_mut(object).in_use = true;
                }
                if self.water_damage(object, true)
                    != crate::object::erosion::ErosionOutcome::Destroyed
                    && self.objects.get(object).in_use
                {
                    self.use_up(object);
                }
            }
        }
    }

    /// Dips something into a potion picked from the inventory menu.
    /// C: potion.c:dip_into()
    pub(crate) fn dip_into(&mut self) -> CommandResult {
        self.context.loop_state.allow_other_choice = false;
        let Some(Chosen::Object(potion)) = self.get_object("dip", drink_ok, false, false) else {
            return CommandResult::CANCEL;
        };
        let one_of = if self.objects.is_plural(&self.catalog, potion) {
            "one of "
        } else {
            ""
        };
        let name = self.the_simple_object_name(potion);
        let word = format!("dip into {one_of}{name}");
        let Some(chosen) = self.get_object(&word, dip_ok, false, true) else {
            return CommandResult::CANCEL;
        };
        if let Chosen::Object(object) = chosen
            && self.refuse_inaccessible(object, "dip")
        {
            return CommandResult::OK;
        }
        self.potion_dip(chosen, potion)
    }

    /// Whether worn `object` is covered by something else worn, saying that
    /// keeps the hero from doing `verb` to it.
    /// C: do_wear.c:inaccessible_equipment()
    pub(in crate::action) fn refuse_inaccessible(&mut self, object: ObjectId, verb: &str) -> bool {
        if !self
            .hero_extras
            .inaccessible_equipment(&self.objects, object, false)
        {
            return false;
        }
        let w = &self.hero_extras.worn;
        let (body_armor, hero_cloak, gloves) = (w.body_armor, w.cloak, w.gloves);
        let cover = if w.body_armor == Some(object) {
            self.your_object_name(
                hero_cloak.expect("inaccessible_equipment() found a cloak over the suit"),
            )
        } else if w.shirt == Some(object) {
            match (hero_cloak, body_armor) {
                (Some(cloak), Some(suit)) => {
                    let cloak = self.your_object_name(cloak);
                    format!("{cloak} and {}", self.object_name(suit))
                }
                (cloak, suit) => self.your_object_name(
                    cloak
                        .or(suit)
                        .expect("inaccessible_equipment() found a suit or cloak over the shirt"),
                ),
            }
        } else {
            self.your_object_name(
                gloves.expect("inaccessible_equipment() found gloves over the ring"),
            )
        };
        let name = self.your_object_name(object);
        self.you(&format!("need to take off {cover} to {verb} {name}."));
        true
    }

    /// The hero names the potion if it is not known, and uses it up.
    /// C: potion.c:poof()
    fn poof(&mut self, potion: ObjectId) {
        if self.objects.get(potion).description_known {
            self.try_call(potion);
        }
        self.use_up(potion);
    }

    /// Dips `dipped` into potion `potion`.
    /// C: potion.c:potion_dip()
    fn potion_dip(&mut self, dipped: Chosen, potion: ObjectId) -> CommandResult {
        if dipped == Chosen::Object(potion) && self.objects.get(potion).quantity == 1 {
            self.print_message("That is a potion bottle, not a Klein bottle!");
            return CommandResult::OK;
        }
        let Chosen::Object(object) = dipped else {
            let hand = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::HAND);
            self.you(&format!(
                "can't fit your {hand} into the mouth of the bottle!"
            ));
            return CommandResult::OK;
        };
        self.objects.get_mut(object).previously_picked_up = false;
        self.objects.get_mut(potion).in_use = true;
        let p = self.objects.get(potion);
        let (potion_type, potion_quantity, potion_looks_known, potion_cursed) =
            (p.kind, p.quantity, p.description_known, p.cursed);
        let potion_diluted = p.erosion != 0;
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        if potion_type == POT_WATER {
            let glows = self.your_object_with_verb_capitalized(object, Some("glow"));
            let seen = self.hero.sees_own_object_glow(&self.hero_extras, object);
            if self.water_potion_dip(potion, object, seen, &glows) {
                self.poof(potion);
                return CommandResult::TIME;
            }
        } else if object_type == POT_POLYMORPH || potion_type == POT_POLYMORPH {
            return self.dip_polymorph(object, potion);
        } else if class == POTION_CLASS && object_type != potion_type {
            self.mix_potions(object, potion);
            return CommandResult::TIME;
        }
        if potion_type == POT_ACID
            && object_type == CORPSE
            && self.objects.get(object).corpse_species == i32::from(PM_LICHEN.0)
        {
            let name = self.object_name_with_corpse(object);
            let name = self.catalog.the_upper(&mut self.program, &name);
            let turn = self.objects.object_tense(&self.catalog, object, "turn");
            let color = if self.hero.blind() {
                "wrinkled"
            } else {
                self.hero.hallucination_color(
                    &mut self.rng,
                    Some(if potion_diluted { "orange" } else { "red" }),
                )
            };
            self.print_message(&format!("{name} {turn} {color} around the edges."));
            self.objects.get_mut(potion).in_use = false;
            if potion_looks_known {
                self.try_call(potion);
            }
            return CommandResult::TIME;
        }
        if potion_type == POT_WATER && object_type == TOWEL {
            self.print_message_the("towel soaks it up!");
            self.poof(potion);
            return CommandResult::TIME;
        }
        if self.objects.is_poisonable(&self.catalog, object) {
            // C `opoisoned`
            let poisoned = self.objects.get(object).trapped;
            if potion_type == POT_SICKNESS && !poisoned {
                let name = self.object_name(potion);
                let buf = if potion_quantity > 1 {
                    format!("One of {}", self.catalog.the(&mut self.program, &name))
                } else {
                    self.catalog.the_upper(&mut self.program, &name)
                };
                let name = self.object_name(object);
                let name = self.catalog.the(&mut self.program, &name);
                self.print_message(&format!("{buf} forms a coating on {name}."));
                self.objects.get_mut(object).trapped = true;
                self.poof(potion);
                return CommandResult::TIME;
            }
            if poisoned
                && !self.objects.is_permanently_poisoned(object)
                && matches!(
                    potion_type,
                    POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING
                )
            {
                let name = self.object_name(object);
                let name = self.catalog.the(&mut self.program, &name);
                self.print_message(&format!("A coating wears off {name}."));
                self.objects.get_mut(object).trapped = false;
                self.poof(potion);
                return CommandResult::TIME;
            }
        }
        if potion_type == POT_ACID
            && self.erode_object(object, None, ErosionType::Corrode, EF_GREASE)
                != ErosionOutcome::Nothing
        {
            self.poof(potion);
            return CommandResult::TIME;
        }
        let weapon = class == WEAPON_CLASS || self.objects.is_weapon_tool(&self.catalog, object);
        if potion_type == POT_OIL && self.objects.get(potion).lit {
            let hero = self.hero.position;
            self.fire_damage(object, true, hero.x, hero.y);
            self.exercise(A_WIS, false);
            if potion_looks_known {
                self.make_known(potion_type);
            }
            self.use_up(potion);
            return CommandResult::TIME;
        }
        if potion_type == POT_OIL && (weapon || potion_cursed) {
            let mut exercise_wisdom = false;
            let o = self.objects.get(object);
            let (rust, corrosion) = (o.erosion, o.corrosion);
            if potion_cursed {
                let what = self.fingers_or_gloves(true);
                self.print_message_the(&format!("potion spills and covers your {what} with oil."));
                let n = self.hero.intrinsic_timeout_of(GLIB) + i64::from(self.rng.dice(2, 10));
                self.make_glib(n);
            } else if (!self.objects.is_rust_prone(&self.catalog, object)
                && !self.objects.is_corrodeable(&self.catalog, object))
                || self.objects.is_ammo(&self.catalog, object)
                || (rust == 0 && corrosion == 0)
            {
                let name = self.your_object_name_capitalized(object);
                self.print_message(&if self.hero.blind() {
                    format!(
                        "{name} {} oily.",
                        self.objects.object_tense(&self.catalog, object, "feel")
                    )
                } else {
                    format!(
                        "{name} {} with an oily sheen.",
                        self.objects.object_tense(&self.catalog, object, "gleam")
                    )
                });
            } else {
                let name = self.your_object_name_capitalized(object);
                let are = self.objects.object_tense(
                    &self.catalog,
                    object,
                    if self.hero.blind() { "feel" } else { "are" },
                );
                let what = match (rust, corrosion) {
                    (1.., 1..) => "corroded and rusty",
                    (1.., _) => "rusty",
                    _ => "corroded",
                };
                self.print_message(&format!("{name} {are} less {what}."));
                let o = self.objects.get_mut(object);
                o.erosion = rust.saturating_sub(1);
                o.corrosion = corrosion.saturating_sub(1);
                exercise_wisdom = true;
            }
            self.exercise(A_WIS, exercise_wisdom);
            if potion_looks_known {
                self.make_known(potion_type);
            }
            self.use_up(potion);
            return CommandResult::TIME;
        }
        if (object_type == OIL_LAMP || object_type == MAGIC_LAMP) && potion_type == POT_OIL {
            self.fill_lamp(object, potion);
            return CommandResult::TIME;
        }
        self.objects.get_mut(potion).in_use = false;
        if (object_type == UNICORN_HORN || object_type == AMETHYST)
            && let Some(mixture) = self.objects.mix_type(&mut self.rng, object, potion)
        {
            self.neutralize_potion(object, potion, mixture);
            return CommandResult::TIME;
        }
        self.print_message("Interesting...");
        CommandResult::TIME
    }

    /// Dips `object` in potion `potion`, one of which is of polymorph.
    /// C: potion.c:potion_dip()
    fn dip_polymorph(&mut self, object: ObjectId, potion: ObjectId) -> CommandResult {
        let object_type = self.objects.get(object).kind;
        let other = if object_type == POT_POLYMORPH {
            potion
        } else {
            object
        };
        if self.object_unpolymorphable(other) {
            self.print_message("Nothing happens.");
            self.objects.get_mut(potion).in_use = false;
            return CommandResult::TIME;
        }
        if self.hero.first_breach(|c| &mut c.polymorphed_objects) {
            let text = format!("polymorphed {} first item", self.flags.hero_his());
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        match self.polymorph_object(object, STRANGE_OBJECT) {
            None => self.make_known(POT_POLYMORPH),
            Some(new) if self.objects.get(new).kind != object_type => {
                self.make_known(POT_POLYMORPH);
                self.use_up(potion);
                self.print_inventory_item("", new, 0);
            }
            Some(_) => {
                self.print_message("Nothing seems to happen.");
                self.poof(potion);
            }
        }
        CommandResult::TIME
    }

    /// A ghost comes out of a bottle.
    /// C: potion.c:ghost_from_bottle()
    pub(super) fn ghost_appears(&mut self) {
        let at = self.hero.position;
        if self.make_monster(Some(PM_GHOST), at, MM_NOMSG).is_none() {
            self.print_message("This bottle turns out to be empty.");
            return;
        }
        if self.hero.blind() {
            self.print_message("As you open the bottle, something emerges.");
            return;
        }
        let what = if self.hero.hallucination() {
            self.program
                .random_monster_name(&self.catalog, &mut self.rng)
        } else {
            "ghost".to_owned()
        };
        self.print_message(&format!(
            "As you open the bottle, an enormous {what} emerges!"
        ));
        if self.flags.verbose {
            self.you("are frightened to death, and unable to move.");
        }
        self.set_multi_turn(-3);
        self.context.loop_state.multi_reason = Some("being frightened to death".to_owned());
        self.context.loop_state.can_move_message = Some("You regain your composure.".to_owned());
    }

    /// A djinni comes out of bottle or lamp `object`.
    /// C: potion.c:djinni_from_bottle()
    pub(in crate::action) fn djinni_appears(&mut self, object: ObjectId) {
        let at = self.hero.position;
        let Some(djinni) = self.make_monster(Some(PM_DJINNI), at, MM_NOMSG) else {
            self.print_message("It turns out to be empty.");
            return;
        };
        if self.hero.blind() {
            self.you("smell acrid fumes.");
            self.print_message("Something speaks.");
        } else {
            let name = self.a_monster_name(djinni);
            self.print_message(&format!("In a cloud of smoke, {name} emerges!"));
            let name = self.monster_name_upper(djinni);
            self.print_message(&format!("{name} speaks."));
        }
        let mut chance = self.rng.below(5);
        let o = self.objects.get(object);
        if o.blessed {
            chance = if chance == 4 { self.rng.roll(4) } else { 0 };
        } else if o.cursed {
            chance = if chance == 0 { self.rng.below(4) } else { 4 };
        }
        match chance {
            0 => {
                self.verbalize("I am in your debt.  I will grant one wish!");
                // Give a wish and discard the monster.
                self.monster_grants_wish(djinni);
            }
            1 => {
                self.verbalize("Thank you for freeing me!");
                self.tame_monster(djinni, None, false);
            }
            2 => {
                self.verbalize("You freed me!");
                self.monsters.get_mut(djinni).peaceful = true;
                self.set_malign(djinni);
            }
            3 => {
                self.verbalize("It is about time!");
                if self.can_spot_monster(djinni) {
                    let name = self.monster_name_upper(djinni);
                    self.print_message(&format!("{name} vanishes."));
                }
                self.remove_monster(djinni);
            }
            _ => {
                self.verbalize("You disturbed me, fool!");
                self.monsters.get_mut(djinni).peaceful = false;
                self.set_malign(djinni);
            }
        }
    }

    /// Makes `limit` Furies, or with 0 as many as there can be.
    /// C: makemon.c:summon_furies()
    pub(super) fn summon_furies(&mut self, limit: i32) {
        let at = self.hero.position;
        let mut made = 0;
        while (limit == 0 || made < limit)
            && !self.catalog.monster_vitals[PM_ERINYS.index()]
                .flags
                .intersects(G_GENOD | G_EXTINCT)
        {
            self.make_monster(Some(PM_ERINYS), at, MM_ADJACENTOK | MM_NOWAIT);
            made += 1;
        }
    }

    /// Fills lamp `object` from potion of oil `potion`.
    /// C: potion.c:potion_dip()
    fn fill_lamp(&mut self, object: ObjectId, potion: ObjectId) {
        let p = self.objects.get(potion);
        let (page, potion_diluted, potion_looks_known) =
            (p.age, p.erosion != 0, p.description_known);
        let potion_lit = p.lit;
        if potion_lit || self.objects.get(object).lit {
            self.use_up(potion);
            let hero = self.hero.position;
            let damage = self.rng.dice(6, 6);
            self.explode(
                hero.x,
                hero.y,
                11,
                damage,
                crate::combat::explosions::BlastSource::Magic,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
            self.exercise(A_WIS, false);
            return;
        }
        let o = self.objects.get_mut(object);
        if o.kind == MAGIC_LAMP && o.special == 0 {
            o.kind = OIL_LAMP;
            o.age = 0;
        }
        if o.age > 1000 {
            let name = self.your_object_name_capitalized(object);
            let are = self.objects.object_tense(&self.catalog, object, "are");
            self.print_message(&format!("{name} {are} full."));
            self.objects.get_mut(potion).in_use = false;
        } else {
            let name = self.your_object_name(object);
            self.you(&format!("fill {name} with oil."));
            self.charge_for_use(potion, false); // Yendorian Fuel Tax.
            let o = self.objects.get_mut(object);
            o.age = (o.age + if potion_diluted { 3 } else { 4 } * page / 2).min(1500);
            self.use_up(potion);
            self.exercise(A_WIS, true);
        }
        if potion_looks_known {
            self.make_known(POT_OIL);
        }
        self.objects.get_mut(object).special = 1;
        self.update_inventory();
    }

    /// Neutralizes a potion of `potion` into a `mixture` with `object`, a
    /// unicorn horn or an amethyst.
    /// C: potion.c:potion_dip()
    fn neutralize_potion(&mut self, object: ObjectId, potion: ObjectId, mixture: ObjectTypeId) {
        let p = self.objects.get(potion);
        let (old_type, old_looks_known, many) = (p.kind, p.description_known, p.quantity > 1);
        let mut old_text = String::new();
        if old_looks_known {
            let description = self.catalog.object_types.description(old_type.index());
            old_text = format!(
                "{} ",
                self.hero.hallucination_color(&mut self.rng, description)
            );
        }
        let single = if many {
            self.split_object(potion, 1)
        } else {
            potion
        };
        self.pay_for_alteration(single, crate::shop::goods::Alteration::Neutralize);
        let cursed = self.objects.get(object).cursed;
        let s = self.objects.get_mut(single);
        s.kind = mixture;
        s.blessed = false;
        if mixture == POT_WATER {
            s.cursed = false;
            s.erosion = 0;
        } else {
            s.cursed = cursed;
        }
        s.buc_known = false;
        s.description_known = false;
        if !self.hero.blind() {
            if !self.hero.hallucination() {
                self.observe_object(single);
            }
            let how = if mixture == POT_WATER && self.objects.get(single).description_known {
                "clears".to_owned()
            } else {
                let description = self.catalog.object_types.description(mixture.index());
                format!(
                    "turns {}",
                    self.hero.hallucination_color(&mut self.rng, description)
                )
            };
            let dipped = if many { " that you dipped into" } else { "" };
            self.print_message_the(&format!("{old_text}potion{dipped} {how}."));
            if old_looks_known
                && !self.catalog.object_types.types[old_type.index()].name_known
                && self.catalog.object_types.called_names[old_type.index()].is_none()
            {
                self.call_object_type_by_kind(old_type);
            }
        }
        let name = self.full_object_name(single);
        self.hold_potion(single, &format!("You juggle and drop {name}!"));
    }

    /// Dips potions `object` into potion `potion`.
    /// C: potion.c:potion_dip()
    /// C: mkobj.c:fixup_oil()
    fn mix_potions(&mut self, object: ObjectId, potion: ObjectId) {
        let mut object = object;
        let o = self.objects.get(object);
        let (quantity, diluted, object_type) = (o.quantity, o.erosion != 0, o.kind);
        let mut amount = quantity as i32;
        let mixture = self.objects.mix_type(&mut self.rng, object, potion);
        let is_magic = |g: &Game, t: ObjectTypeId| g.catalog.object_types.types[t.index()].magic;
        let magic = if let Some(mixture) = mixture {
            is_magic(self, mixture)
        } else {
            is_magic(self, object_type) || is_magic(self, self.objects.get(potion).kind)
        };
        let mut what = "The".to_owned();
        let most = if diluted {
            2
        } else if magic {
            3
        } else {
            7
        };
        if amount > most {
            amount = if diluted {
                2
            } else if magic {
                self.rng.roll(amount.min(8) - 2) + 2
            } else {
                self.rng.roll(amount - 6) + 6
            };
            if i64::from(amount) < quantity {
                object = self.split_object(object, i64::from(amount));
                what = format!("{} of the", self.objects.get(object).quantity);
            }
        }
        // C evaluates these arguments before it prints any of them.
        let names = self.simple_object_names(object);
        let mix = self.objects.object_tense(&self.catalog, object, "mix");
        let one_of = if self.objects.get(potion).quantity > 1 {
            "one of "
        } else {
            ""
        };
        let into = self.the_simple_object_name(potion);
        self.print_message(&format!("{what} {names} {mix} with {one_of}{into}..."));
        self.use_up(potion);
        let damage = amount + self.rng.roll(9);
        if self.dip_potion_explosion(object, damage) {
            return;
        }
        let unseen = self.hero.blind() || self.hero.hallucination();
        let o = self.objects.get_mut(object);
        o.blessed = false;
        o.cursed = false;
        o.buc_known = false;
        if unseen {
            o.description_known = false;
        }
        if let Some(mixture) = mixture {
            o.kind = mixture;
        } else {
            match if diluted { 1 } else { self.rng.roll(8) } {
                1 => self.objects.get_mut(object).kind = POT_WATER,
                2 | 3 => self.objects.get_mut(object).kind = POT_SICKNESS,
                4 => {
                    let other = self.make_random_object(POTION_CLASS, false);
                    let new_terrain = self.objects.get(other).kind;
                    self.objects.get_mut(object).kind = new_terrain;
                    if new_terrain == POT_OIL {
                        let age = self.objects.get(other).age;
                        self.objects.get_mut(object).age = age;
                    }
                    self.delete_object(other, None);
                }
                _ => {
                    self.use_up_all(object);
                    let glows = if self.hero.blind() {
                        ""
                    } else {
                        "glows brightly and "
                    };
                    self.print_message_the(&format!("mixture {glows}evaporates."));
                    return;
                }
            }
        }
        let object_type = self.objects.get(object).kind;
        self.objects.get_mut(object).erosion = u8::from(object_type != POT_WATER);
        if object_type == POT_WATER && !self.hero.hallucination() {
            let clears = if self.hero.blind() {
                ""
            } else {
                ", then clears"
            };
            self.print_message_the(&format!("mixture bubbles{clears}."));
        } else if !self.hero.blind() {
            let description = self.catalog.object_types.description(object_type.index());
            let color = self.hero.hallucination_color(&mut self.rng, description);
            self.print_message_the(&format!("mixture looks {color}."));
        }
        self.remove_from_inventory(object);
        let name = self.full_object_name(object);
        self.hold_potion(object, &format!("You drop {name}!"));
    }

    /// Whether mixing potions `object` makes them explode.
    /// C: potion.c:dip_potion_explosion()
    fn dip_potion_explosion(&mut self, object: ObjectId, damage: i32) -> bool {
        let o = self.objects.get(object);
        let smock = self
            .hero_extras
            .worn
            .cloak
            .is_some_and(|c| self.objects.get(c).kind == ALCHEMY_SMOCK);
        if !(o.cursed
            || o.kind == POT_ACID
            || (o.kind == POT_OIL && o.lit)
            || self.rng.below(if smock { 30 } else { 10 }) == 0)
        {
            return false;
        }
        self.objects.get_mut(object).in_use = true;
        let boom = if self.hero.deaf() { "" } else { "BOOM!  " };
        self.print_message(&format!("{boom}They explode!"));
        let hero = self.hero.position;
        self.wake_monsters_near(hero.x, hero.y, (BOLT_LIM + 1) * (BOLT_LIM + 1));
        self.exercise(A_STR, false);
        let you = self.creature_type(Creature::Hero);
        if !you.breathless() || you.has_eyes() {
            self.potion_vapors(object);
        }
        self.use_up_all(object);
        self.lose_hit_points(damage, "alchemic blast");
        true
    }

    /// Puts potion `object` in the inventory, saying `drop_msg` if it will
    /// not go.
    /// C: potion.c:hold_potion()
    fn hold_potion(&mut self, object: ObjectId, drop_msg: &str) {
        let cap = self.near_capacity();
        let save = self.flags.pickup_burden;
        self.flags.pickup_burden = save.max(cap);
        // C's obj_extract_self(), which unlike freeinv() does nothing
        // else about what is carried.
        self.extract_object(object);
        self.hold_another_object(object, Some(drop_msg), None);
        self.flags.pickup_burden = save;
        self.update_inventory();
    }

    /// Dips `object` into potion of water `potion`, which glows if it is
    /// `seen`: whether it did anything.
    /// C: potion.c:H2Opotion_dip()
    pub(in crate::action) fn water_potion_dip(
        &mut self,
        potion: ObjectId,
        object: ObjectId,
        seen: bool,
        object_phrase: &str,
    ) -> bool {
        let p = self.objects.get(potion);
        let (blessed, cursed, known) = (p.blessed, p.cursed, p.buc_known && p.description_known);
        let o = self.objects.get(object);
        // What to do, how it looks, and what a shop charges for it: adding a
        // blessing or a curse only raises the price.
        type Change = (
            fn(&mut Game, ObjectId),
            &'static str,
            Option<crate::shop::goods::Alteration>,
        );
        use crate::shop::goods::Alteration;
        let (function, color, cost): Change = match (blessed, cursed) {
            (true, _) if o.cursed => (Game::uncurse, "amber", Some(Alteration::Uncurse)),
            (true, _) if !o.blessed => (Game::bless, "light blue", None),
            (_, true) if o.blessed => (Game::unbless, "brown", Some(Alteration::Unbless)),
            (_, true) if !o.cursed => (Game::curse, "black", None),
            (false, false) => {
                self.context.loop_state.mentioned_water = false;
                let damaged = self.objects.carried(object)
                    && self.water_damage(object, true) != ErosionOutcome::Nothing;
                if self.context.loop_state.mentioned_water {
                    self.make_known(POT_WATER);
                }
                return damaged;
            }
            _ => return false,
        };
        if seen {
            let color = self.hero.hallucination_color(&mut self.rng, Some(color));
            self.print_message(&if cost.is_none() {
                format!("{object_phrase} with {} aura.", an(color))
            } else {
                format!("{object_phrase} {color}.")
            });
            self.objects.get_mut(object).buc_known = !self.hero.hallucination();
        } else if !known {
            self.objects.get_mut(object).buc_known = false;
        }
        // Potions of water are the only shop goods whose price depends on
        // their curse/bless state.
        let o = self.objects.get(object);
        if o.unpaid && o.kind == POT_WATER {
            match cost {
                Some(cost) => self.pay_for_alteration(object, cost),
                None => self.bill_higher_price(object),
            }
        }
        function(self, object);
        true
    }
}

impl Hero {
    /// Whether the hero sees `object`, which they have, glow: also their own
    /// blindfold, which they see around.
    pub(crate) fn sees_own_object_glow(&self, hero_extras: &HeroExtras, object: ObjectId) -> bool {
        !self.blind()
            || (hero_extras.worn.blindfold == Some(object)
                && !self.properties[BLINDED].extrinsic.is_empty()
                && !self.eyes_blinded())
    }
}

impl ObjectStore {
    /// What dipping `o1` into potion `o2` makes, if anything (C's
    /// `STRANGE_OBJECT` is `None`).
    /// C: potion.c:mixtype()
    fn mix_type(&self, rng: &mut GameRng, o1: ObjectId, o2: ObjectId) -> Option<ObjectTypeId> {
        let (a, b) = (self.get(o1), self.get(o2));
        let (mut first_type, mut second_type) = (a.kind, b.kind);
        if a.class == POTION_CLASS
            && matches!(
                second_type,
                POT_GAIN_LEVEL
                    | POT_GAIN_ENERGY
                    | POT_HEALING
                    | POT_EXTRA_HEALING
                    | POT_FULL_HEALING
                    | POT_ENLIGHTENMENT
                    | POT_FRUIT_JUICE
            )
        {
            std::mem::swap(&mut first_type, &mut second_type);
        }
        let mixture = match (first_type, second_type) {
            (POT_HEALING, POT_SPEED | POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_EXTRA_HEALING,
            (POT_EXTRA_HEALING, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_FULL_HEALING,
            (POT_FULL_HEALING, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_GAIN_ABILITY,
            (POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING | UNICORN_HORN, POT_SICKNESS) => {
                POT_FRUIT_JUICE
            }
            (
                POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING | UNICORN_HORN,
                POT_HALLUCINATION | POT_BLINDNESS | POT_CONFUSION,
            ) => POT_WATER,
            (AMETHYST, POT_BOOZE) => POT_FRUIT_JUICE,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_CONFUSION) => {
                if rng.below(3) != 0 {
                    POT_BOOZE
                } else {
                    POT_ENLIGHTENMENT
                }
            }
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_HEALING) => POT_EXTRA_HEALING,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_EXTRA_HEALING) => POT_FULL_HEALING,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_FULL_HEALING) => POT_GAIN_ABILITY,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_FRUIT_JUICE) => POT_SEE_INVISIBLE,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_BOOZE) => POT_HALLUCINATION,
            (POT_FRUIT_JUICE, POT_SICKNESS) => POT_SICKNESS,
            (POT_FRUIT_JUICE, POT_ENLIGHTENMENT | POT_SPEED) => POT_BOOZE,
            (POT_FRUIT_JUICE, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_SEE_INVISIBLE,
            (POT_ENLIGHTENMENT, POT_LEVITATION) if rng.below(3) != 0 => POT_GAIN_LEVEL,
            (POT_ENLIGHTENMENT, POT_FRUIT_JUICE) => POT_BOOZE,
            (POT_ENLIGHTENMENT, POT_BOOZE) => POT_CONFUSION,
            _ => return None,
        };
        Some(mixture)
    }
}

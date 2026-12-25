// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from apply.c, mondata.c, invent.c,
// timeout.c, makemon.c, mkobj.c, shk.c, trap.c and do.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The other tools: books flipped through, coins, cream pies, royal jelly,
//! bags of tricks, horns of plenty, grease, stones, tinning kits, whistles,
//! stethoscopes, mirrors, cameras, bells, unicorn horns, figurines, traps,
//! towels; and rubbing.
//! C: apply.c
//! C: mondata.c
//! C: invent.c
//! C: timeout.c
//! C: makemon.c
//! C: mkobj.c
//! C: shk.c
//! C: trap.c
//! C: do.c

use super::{OBJ_COLORS, TrapSetting, grease_ok, is_gray_stone, jelly_ok, rub_ok, touchstone_ok};
use crate::action::eat::{SICK_ALL, SICK_NONVOMITABLE};
use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::game::{Game, ObjectId};
use crate::game_loop::OccupationAction;
use crate::hero::attributes::TIMEOUT;
use crate::monster::body_parts::{FACE, HAND, NOSE};
use crate::monster::traits::Creature;
use crate::object::inventory::Chosen;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::{an, plural_suffix, verb_tense};
use crate::timer::{FIG_TRANSFORM, HATCH_EGG, REVIVE_MON, TimerArg};
use nethack_data::support::coord::Coord;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

impl Game {
    /// C: apply.c:flip_through_book()
    pub(super) fn flip_through_book(&mut self, object: ObjectId) -> CommandResult {
        if self.underwater() {
            self.you("don't want to get the pages even more soggy, do you?");
            return CommandResult::OK;
        }
        let name = self.the_simple_object_name(object);
        self.you(&format!("flip through the pages of {name}."));
        let o = self.objects.get(object);
        let (object_type, studied) = (o.kind, o.use_count);
        let hallucinating = self.hero.hallucination();
        if object_type == SPE_BOOK_OF_THE_DEAD {
            if !self.hero.deaf() {
                let sound = if hallucinating {
                    "chuckling"
                } else {
                    "rustling"
                };
                self.you_hear(&format!("the pages make an unpleasant {sound} sound."));
            } else if !self.hero.blind() {
                let red = self.hero.hallucination_color(&mut self.rng, Some("red"));
                self.you_see(&format!("the pages glow faintly {red}."));
            } else {
                self.you_feel("the pages tremble.");
            }
        } else if self.hero.blind() {
            let how = if hallucinating {
                "freshly picked"
            } else {
                "rough and dry"
            };
            self.print_message(&format!("The pages feel {how}."));
        } else if object_type == SPE_BLANK_PAPER {
            let how = if hallucinating {
                "doesn't have much of a plot"
            } else {
                "has nothing written in it"
            };
            self.print_message(&format!("This spellbook {how}."));
            self.make_known(object_type);
        } else if hallucinating {
            self.you("enjoy the animated initials.");
        } else if object_type == SPE_NOVEL {
            self.print_message("This looks like it might be interesting to read.");
        } else {
            const FADENESS: [&str; 5] = [
                "fresh",
                "slightly faded",
                "very faded",
                "extremely faded",
                "barely visible",
            ];
            const MAX_SPELL_STUDY: i32 = 3;
            let fade = FADENESS[studied.min(MAX_SPELL_STUDY) as usize];
            let magical = if self.catalog.object_types.types[object_type.index()].magic {
                " magical"
            } else {
                ""
            };
            self.print_message(&format!("The{magical} ink in this spellbook is {fade}."));
        }
        CommandResult::TIME
    }

    /// C: apply.c:flip_coin()
    pub(super) fn flip_coin(&mut self, object: ObjectId) -> CommandResult {
        let name = an(&self.singular(object, Game::object_name));
        self.you(&format!("flip {name}."));
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let lose = if self.underwater() {
            self.print_message("It tumbles away.");
            true
        } else if self.hero.glib()
            || self.hero.fumbling()
            || (dexterity < 10 && self.rng.below(dexterity) == 0)
        {
            let what = self.fingers_or_gloves(false);
            self.print_message(&format!("It slips between your {what}."));
            true
        } else {
            false
        };
        if lose {
            let coin = if self.objects.get(object).quantity > 1 {
                self.split_object(object, 1)
            } else {
                object
            };
            self.drop_carried(coin);
        } else if self.hero.hallucination() {
            let msg = if self.rng.below(100) != 0 {
                "Wow, a double header!"
            } else {
                "The coin miraculously lands on its edge!"
            };
            self.print_message(msg);
        } else {
            let side = if self.rng.below(2) != 0 {
                "heads"
            } else {
                "tails"
            };
            self.print_message(&format!("It comes up {side}."));
        }
        CommandResult::TIME
    }

    /// C: apply.c:use_cream_pie()
    /// C: mondata.c:can_blnd()
    pub(super) fn use_cream_pie(&mut self, object: ObjectId) -> CommandResult {
        let was_blind = self.hero.blind();
        let was_creamed = self.hero.creamed != 0;
        let several = self.objects.get(object).quantity > 1;
        let object = if several {
            self.split_object(object, 1)
        } else {
            object
        };
        let face = self.hero.body_part(&self.catalog, FACE);
        if self.hero.hallucination() {
            self.you("give yourself a facial.");
        } else {
            let name = self.object_name(object);
            let name = self.catalog.the(&mut self.program, &name);
            let what = if several {
                format!("one of {}", plural(&name))
            } else {
                name
            };
            self.you(&format!("immerse your {face} in {what}."));
        }
        if self.hero.properties[BLINDED].extrinsic.is_empty() {
            let increase = self.rng.roll(25);
            self.hero.creamed += increase as u32;
            let n = self.hero.intrinsic_timeout_of(BLINDED) + i64::from(increase);
            self.make_blinded(n, false);
            if !self.hero.blind() || was_blind {
                let more = if was_creamed { "more " } else { "" };
                self.print_message(&format!("There's {more}sticky goop all over your {face}."));
            } else {
                self.you_cant(&format!("see through all the sticky goop on your {face}."));
            }
        }
        self.set_not_worn(Some(object));
        self.pay_for_alteration(object, crate::shop::goods::Alteration::Splatter);
        self.extract_object(object);
        self.destroy_object(object);
        CommandResult::OK
    }

    /// C: apply.c:use_royal_jelly()
    /// C: invent.c:addinv_nomerge()
    /// C: timeout.c:kill_egg()
    pub(super) fn use_royal_jelly(&mut self, object: ObjectId) -> CommandResult {
        let split = self.objects.get(object).quantity > 1;
        let object = if split {
            self.split_object(object, 1)
        } else {
            object
        };
        // So that it is not offered to rub on itself.
        self.remove_from_inventory(object);
        let egg = match self.get_object("rub the royal jelly on", jelly_ok, false, true) {
            Some(Chosen::Object(o)) => o,
            _ => {
                if split {
                    self.unsplit_object(object);
                    self.update_inventory();
                } else {
                    self.objects.get_mut(object).no_merge = true;
                    let object = self.add_to_inventory(object);
                    self.objects.get_mut(object).no_merge = false;
                }
                return CommandResult::CANCEL;
            }
        };
        let name = self.your_object_name(egg);
        self.you(&format!("smear royal jelly all over {name}."));
        let jelly = self.objects.get(object);
        let (cursed, blessed) = (jelly.cursed, jelly.blessed);
        if self.objects.get(egg).kind != EGG {
            self.print_message("Nothing happens.");
        } else {
            let o = self.objects.get_mut(egg);
            let (old_species, was_timed) = (o.corpse_species, o.timer_count != 0);
            if old_species == i32::from(PM_KILLER_BEE.0) {
                o.corpse_species = i32::from(PM_QUEEN_BEE.0);
            }
            let changed = o.corpse_species != old_species;
            let quivers = if cursed {
                was_timed || changed
            } else {
                if o.corpse_species != i32::from(NON_PM.0) {
                    if !was_timed {
                        self.attach_egg_hatch_timeout(egg, 0);
                    }
                    let o = self.objects.get_mut(egg);
                    if blessed && o.special == 0 {
                        // It will take the hero for a parent.
                        o.special = 2;
                    }
                }
                let o = self.objects.get(egg);
                (o.timer_count != 0 && !was_timed) || o.special == 2 || changed
            };
            if quivers {
                let name = self.object_name(egg);
                let quiver = self.objects.object_tense(&self.catalog, egg, "quiver");
                let how = if cursed { "feebly" } else { "briefly" };
                self.print_message(&format!("The {name} {quiver} {how}."));
            } else {
                self.print_message("Nothing seems to happen.");
            }
            if cursed {
                self.stop_timer(HATCH_EGG, TimerArg::Object(egg));
            }
        }
        self.set_not_worn(Some(object));
        self.delete_object(object, None);
        CommandResult::TIME
    }

    /// Makes monsters appear from bag `bag`, perhaps by `tipping` it: how many,
    /// and how many of them the hero sees.
    /// C: makemon.c:bagotricks()
    pub(crate) fn use_bag_of_tricks(&mut self, bag: ObjectId, tipping: bool) -> (i32, i32) {
        let o = self.objects.get(bag);
        if o.special < 1 {
            let empty = tipping && o.contents_known;
            let (description_known, object_type) = (o.description_known, o.kind);
            self.print_message(if empty {
                "It's empty."
            } else {
                "Nothing happens."
            });
            if description_known && self.catalog.object_types.types[object_type.index()].name_known
            {
                self.objects.get_mut(bag).contents_known = true;
                self.update_inventory();
            }
            return (0, 0);
        }
        if tipping {
            // Without a usage fee.
            self.objects.get_mut(bag).special -= 1;
            if self.objects.get(bag).known {
                self.update_inventory();
            }
        } else {
            self.consume_object_charge(bag);
        }
        let mut created_count = 1;
        if self.rng.below(23) == 0 {
            created_count += self.rng.roll(7);
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let (mut made, mut seen) = (0, 0);
        for _ in 0..created_count {
            let Some(monster) = self.make_monster(None, Coord { x, y }, NO_MM_FLAGS) else {
                continue;
            };
            made += 1;
            let undisguised = matches!(
                self.monsters.get(monster).appearance_kind(),
                crate::monster::creation::APPEARANCE_NOTHING
                    | crate::monster::creation::APPEARANCE_MONSTER
            );
            if (undisguised && self.can_see_monster(monster)) || self.senses_monster(monster) {
                seen += 1;
            }
        }
        if seen != 0 {
            if self.objects.get(bag).description_known {
                self.make_known(BAG_OF_TRICKS);
                self.update_inventory();
            }
        } else if !tipping {
            self.print_message(if made == 0 {
                "Nothing happens."
            } else {
                "Nothing seems to happen."
            });
        }
        (made, seen)
    }

    /// Pours something out of horn `horn`, into `target` if `tipping`
    /// into a box: how many things.
    /// C: mkobj.c:hornoplenty()
    /// C: mkobj.c:fixup_oil()
    pub(crate) fn use_horn_of_plenty(
        &mut self,
        horn: ObjectId,
        tipping: bool,
        target: Option<ObjectId>,
    ) -> i32 {
        if self.objects.get(horn).special < 1 {
            self.print_message("Nothing happens.");
            if !self.objects.get(horn).contents_known {
                self.objects.get_mut(horn).contents_known = true;
                self.update_inventory();
            }
            return 0;
        }
        self.consume_object_charge(horn);
        let (object, what) = if self.rng.below(13) == 0 {
            let object = self.make_random_object(POTION_CLASS, false);
            let object_type = self.objects.get(object).kind;
            if self.catalog.object_types.types[object_type.index()].magic {
                let object_type = loop {
                    let object_type =
                        self.catalog
                            .random_type_in_range(&mut self.rng, POT_BOOZE, POT_WATER);
                    if object_type != POT_SICKNESS {
                        break object_type;
                    }
                };
                let o = self.objects.get_mut(object);
                o.kind = object_type;
                if object_type == POT_OIL {
                    const MAX_OIL_IN_FLASK: i64 = 400;
                    o.age = MAX_OIL_IN_FLASK;
                }
            }
            let many = self.objects.get(object).quantity > 1;
            (object, if many { "Some potions" } else { "A potion" })
        } else {
            let object = self.make_random_object(FOOD_CLASS, false);
            if self.objects.get(object).kind == FOOD_RATION && self.rng.below(7) == 0 {
                self.objects.get_mut(object).kind = LUMP_OF_ROYAL_JELLY;
            }
            (object, "Some food")
        };
        let spill = verb_tense(Some(what), "spill");
        self.print_message(&format!("{what} {spill} out."));
        let h = self.objects.get(horn);
        let (blessed, cursed, description_known) = (h.blessed, h.cursed, h.description_known);
        let o = self.objects.get_mut(object);
        o.blessed = blessed;
        o.cursed = cursed;
        let weight = self.objects.weight(&self.catalog, object) as u32;
        self.objects.get_mut(object).weight = weight;
        // Using a shop's horn of plenty entails a usage fee and also confers
        // ownership of the created item to the shopkeeper.
        if self.objects.get(horn).unpaid {
            self.add_to_bill(object, false, false, tipping);
        }
        // Its price is not to be part of its name in the next message.
        self.options.instance_flags.suppress_price += 1;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if !tipping {
            let hero_level = self.hero.level;
            let terrain = self.level.terrain_at(x, y);
            let away = self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water")
                || terrain < Terrain::IronBars
                || terrain >= Terrain::Ice;
            let name = self.object_name_with_verb(object, Some("slip"));
            let name = self.catalog.the_upper(&mut self.program, &name);
            let where_ = if self.hero.swallowed {
                "out of your reach"
            } else if away {
                "away from you"
            } else {
                "to the floor"
            };
            self.hold_another_object(object, Some(&format!("Oops!  {name} {where_}!")), None);
        } else if let Some(target) = target {
            self.add_to_container(target, object);
            let weight = self.objects.weight(&self.catalog, target) as u32;
            self.objects.get_mut(target).weight = weight;
            if self.objects.carried(target) {
                self.encumbrance_message();
                self.update_inventory();
            }
        } else if !self.can_reach_floor(true) {
            self.hit_floor(object, true);
        } else {
            if self.level.terrain_at(x, y) == Terrain::Altar {
                self.altar_object(object);
            } else {
                let name = self.full_object_name_capitalized(object);
                let drop = self.objects.object_tense(&self.catalog, object, "drop");
                let floor = self.surface(x, y);
                self.print_message(&format!("{name} {drop} to the {floor}."));
            }
            self.drop_free(object, false);
        }
        self.options.instance_flags.suppress_price -= 1;
        if description_known {
            self.make_known(HORN_OF_PLENTY);
        }
        1
    }

    /// C: apply.c:use_grease()
    pub(super) fn use_grease(&mut self, object: ObjectId) -> CommandResult {
        let slips = |g: &mut Game| {
            let name = g.the_object_with_verb(object, Some("slip"));
            let what = g.fingers_or_gloves(false);
            g.print_message(&format!("{name} from your {what}."));
            g.drop_carried(object);
            CommandResult::TIME
        };
        if self.hero.glib() {
            return slips(self);
        }
        let o = self.objects.get(object);
        let (special, cursed, known) = (o.special, o.cursed, o.known);
        if special > 0 {
            if (cursed || self.hero.fumbling()) && self.rng.below(2) == 0 {
                self.consume_object_charge(object);
                return slips(self);
            }
            let Some(chosen) = self.get_object("grease", grease_ok, false, true) else {
                return CommandResult::CANCEL;
            };
            if let Chosen::Object(o) = chosen
                && self.refuse_inaccessible(o, "grease")
            {
                return CommandResult::OK;
            }
            self.consume_object_charge(object);
            let old_slippery = self.hero.intrinsic_timeout_of(GLIB);
            match chosen {
                Chosen::Object(o) => {
                    let name = self.your_object_name(o);
                    self.you(&format!("cover {name} with a thick layer of grease."));
                    self.objects.get_mut(o).greased = true;
                    if cursed && !self.creature_type(Creature::Hero).has_no_hands() {
                        let n = self.rng.range(6, 10);
                        self.make_glib(old_slippery + i64::from(n));
                        let what = self.fingers_or_gloves(true);
                        self.print_message(&format!(
                            "Some of the grease gets all over your {what}."
                        ));
                    }
                }
                Chosen::Hands => {
                    let n = self.rng.range(11, 5);
                    self.make_glib(old_slippery + i64::from(n));
                    let what = self.fingers_or_gloves(true);
                    self.you(&format!("coat your {what} with grease."));
                }
            }
        } else if known {
            let name = self.the_object_with_verb(object, Some("are"));
            self.print_message(&format!("{name} empty."));
        } else {
            let name = self.the_object_with_verb(object, Some("seem"));
            self.print_message(&format!("{name} to be empty."));
        }
        self.update_inventory();
        CommandResult::TIME
    }

    /// Rubs something on stone `stone`.
    /// C: apply.c:use_stone()
    /// C macro: obj.h:is_flimsy()
    pub(super) fn use_stone(&mut self, stone: ObjectId) -> CommandResult {
        const SCRITCH: &str = "\"scritch, scritch\"";
        if !self.hero.blind() {
            self.observe_object(stone);
        }
        let t = self.objects.get(stone);
        let touchstone = t.kind == TOUCHSTONE;
        let (blessed, cursed) = (t.blessed, t.cursed);
        let known = touchstone
            && t.description_known
            && self.catalog.object_types.types[TOUCHSTONE.index()].name_known;
        let stones = format!("stone{}", plural_suffix(t.quantity));
        let ok = if known {
            touchstone_ok
        } else {
            crate::action::drop::any_object_ok
        };
        let Some(Chosen::Object(object)) =
            self.get_object(&format!("rub on the {stones}"), ok, false, true)
        else {
            return CommandResult::CANCEL;
        };
        let o = self.objects.get(object);
        let (object_type, class, quantity, object_known) = (o.kind, o.class, o.quantity, o.known);
        if object == stone && quantity == 1 {
            let name = self.object_name(object);
            let name = self.catalog.the(&mut self.program, &name);
            self.you_cant(&format!("rub {name} on itself."));
            return CommandResult::OK;
        }
        if touchstone
            && cursed
            && class == GEM_CLASS
            && !is_gray_stone(object_type)
            && !self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 80, 100)
        {
            if self.hero.blind() {
                self.you_feel("something shatter.");
            } else if self.hero.hallucination() {
                self.print_message("Oh, wow, look at the pretty shards.");
            } else {
                let name = self.object_name(object);
                let name = self.catalog.the(&mut self.program, &name);
                let one = if quantity > 1 { "one of " } else { "" };
                self.print_message(&format!("A sharp crack shatters {one}{name}."));
            }
            self.use_up(object);
            return CommandResult::TIME;
        }
        if self.hero.blind() {
            self.print_message(SCRITCH);
            return CommandResult::TIME;
        } else if self.hero.hallucination() {
            self.print_message("Oh wow, man: Fractals!");
            return CommandResult::TIME;
        }
        let object_class = self.catalog.object_types.types[object_type.index()];
        let color = OBJ_COLORS[object_class.color as usize];
        let gemmy = class == GEM_CLASS
            || (class == RING_CLASS && matches!(object_class.material, GEMSTONE | MINERAL));
        let (scratch, streak) = if gemmy {
            if !touchstone {
                (true, Some(color))
            } else if class == GEM_CLASS
                && (blessed
                    || (!cursed
                        && (self.hero_extras.role.species == PM_ARCHEOLOGIST
                            || self.hero_extras.race.species == PM_GNOME)))
            {
                self.make_known(TOUCHSTONE);
                self.make_known(object_type);
                self.print_inventory_item("", object, 0);
                return CommandResult::TIME;
            } else if object_class.material == GLASS {
                (true, None)
            } else {
                (false, Some(color))
            }
        } else {
            match object_class.material {
                CLOTH => {
                    let name = self.the_object_with_verb(stone, Some("look"));
                    self.print_message(&format!("{name} a little more polished now."));
                    return CommandResult::TIME;
                }
                LIQUID => {
                    if object_known {
                        let name = self.the_object_with_verb(stone, Some("are"));
                        self.print_message(&format!("{name} a little wetter now."));
                    } else {
                        self.you("must think this is a wetstone, do you?");
                    }
                    return CommandResult::TIME;
                }
                WAX => (false, Some("waxy")),
                WOOD => (false, Some("wooden")),
                GOLD => (true, Some("golden")),
                SILVER => (true, Some("silvery")),
                m if m <= LEATHER || object_type == RUBBER_HOSE => (false, Some(color)),
                _ => (!touchstone, None),
            }
        };
        match (scratch, streak) {
            (true, Some(color)) => {
                self.you(&format!("make {color} scratch marks on the {stones}."));
            }
            (true, None) => self.you(&format!("make scratch marks on the {stones}.")),
            (false, Some(color)) => self.you_see(&format!("{color} streaks on the {stones}.")),
            (false, None) => self.print_message(SCRITCH),
        }
        CommandResult::TIME
    }

    /// C: apply.c:use_tinning_kit()
    pub(super) fn use_tinning_kit(&mut self, object: ObjectId) {
        const HOMEMADE_TIN: i32 = 1;
        if self.objects.get(object).special <= 0 {
            self.you("seem to be out of tins.");
            return;
        }
        let Some(corpse) = self.floor_food("tin") else {
            return;
        };
        let c = self.objects.get(corpse);
        let corpse_species = c.corpse_species;
        if c.nutrition_left != 0 {
            self.you("cannot tin something which is partly eaten.");
            return;
        }
        if self.hand_is_petrified_by(corpse) {
            let name = an(&self.object_name_with_corpse(corpse));
            if self.becomes_golem_when_stoned(Creature::Hero) {
                self.you(&format!("tin {name} without wearing gloves."));
            } else {
                self.print_message(&format!(
                    "Tinning {name} without wearing gloves is a fatal mistake..."
                ));
            }
            self.petrify_hero(&format!("trying to tin {name} without gloves"));
        }
        let monster_type = &self.catalog.monster_types[corpse_species as usize];
        if monster_type.is_rider() {
            if self.revive_corpse(corpse) {
                self.verbalize("Yes...  But War does not preserve its enemies...");
            } else {
                self.print_message_the("corpse evades your grasp.");
            }
            return;
        }
        if monster_type.corpse_nutrition == 0 {
            self.print_message("That's too insubstantial to tin.");
            return;
        }
        self.consume_object_charge(object);
        let can = self.make_object(TIN, false, false);
        let kit = self.objects.get(object);
        let (cursed, blessed) = (kit.cursed, kit.blessed);
        let o = self.objects.get_mut(can);
        o.corpse_species = corpse_species;
        o.cursed = cursed;
        o.blessed = blessed;
        let weight = self.objects.weight(&self.catalog, can) as u32;
        let o = self.objects.get_mut(can);
        o.weight = weight;
        o.known = true;
        self.objects
            .set_tin_variety(&self.catalog, &mut self.rng, can, HOMEMADE_TIN);
        let carried = self.objects.carried(corpse);
        let o = self.objects.get(corpse);
        let (unpaid, free, x, y) = (o.unpaid, o.no_charge, o.position.x, o.position.y);
        if if carried {
            unpaid
        } else {
            !free && self.is_costly_spot(x, y)
        } {
            self.verbalize("You tin it, you bought it!");
        }
        if carried {
            self.use_up(corpse);
        } else {
            self.use_up_count(corpse, 1);
        }
        let name = self.full_object_name(can);
        let msg = format!("You make, but cannot pick up, {name}.");
        self.hold_another_object(can, Some(&msg), None);
    }

    /// C: apply.c:use_whistle()
    /// C: mondata.c:can_blow()
    pub(super) fn use_whistle(&mut self, object: ObjectId) {
        let cursed = self.objects.get(object).cursed;
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.you("are incapable of using the whistle.");
        } else if self.underwater() {
            let name = self.your_object_name(object);
            self.you(&format!("blow bubbles through {name}."));
        } else {
            if self.hero.deaf() {
                let nose = self.hero.body_part(&self.catalog, NOSE);
                self.you_feel(&format!("rushing air tickle your {nose}."));
            } else {
                let how = if cursed { "shrill" } else { "high" };
                self.you(&format!("produce a {how} whistling sound."));
            }
            self.wake_nearby_monsters(true);
            if cursed {
                self.summon_vault_guard();
            }
        }
    }

    /// C: apply.c:use_magic_whistle()
    pub(super) fn use_magic_whistle(&mut self, object: ObjectId) {
        let very = self.underwater();
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.you("are incapable of using the whistle.");
        } else if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            let very = if very { "very " } else { "" };
            let what = if self.hero.deaf() {
                "frequency vibration"
            } else {
                "pitched humming noise"
            };
            self.you(&format!("produce a {very}high-{what}."));
            self.wake_nearby_monsters(true);
            if self.rng.below(2) == 0 && !self.no_teleport_level_for_hero() {
                self.teleport_to_random_pet();
            }
        } else {
            let deaf = self.hero.deaf();
            let how = if self.hero.hallucination() {
                "normal"
            } else if very && !deaf {
                "strange, high-pitched"
            } else {
                "strange"
            };
            self.you(&if deaf {
                format!("produce a {how}, sharp vibration.")
            } else {
                format!("produce a {how} whistling sound.")
            });
            self.whistle_brings_pets(object);
        }
    }

    /// C: apply.c:use_stethoscope()
    pub(super) fn use_stethoscope(&mut self, object: ObjectId) -> CommandResult {
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let interferes =
            engulfer.filter(|&m| self.monsters.monster_type_of(&self.catalog, m).is_whirly());
        let odds = if self.hero_extras.role.species == PM_HEALER {
            10
        } else {
            3
        };
        let interferes = interferes.filter(|_| self.rng.below(odds) == 0);
        if self.creature_type(Creature::Hero).has_no_hands() {
            self.you("have no hands!");
            return CommandResult::OK;
        }
        if self.hero.deaf() {
            self.you_cant("hear anything!");
            return CommandResult::OK;
        }
        if !self.freehand() {
            let hand = self.hero.body_part(&self.catalog, HAND);
            self.you(&format!("have no free {hand}."));
            return CommandResult::OK;
        }
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        let mut result =
            if self.context.loop_state.hero_sequence == self.context.action.stethoscope_sequence {
                CommandResult::TIME
            } else {
                CommandResult::OK
            };
        self.context.action.stethoscope_sequence = self.context.loop_state.hero_sequence;
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let dz = self.hero.dz;
        // Tentative, reset below.
        self.context.projectile_position = self.hero.position;
        self.context.not_on_head = engulfer.is_some();
        if let Some(steed) = self.hero.steed.filter(|_| dz > 0) {
            self.report_monster_status(steed);
            return result;
        }
        if let Some(engulfer) = engulfer
            && (self.hero.dx, self.hero.dy, dz) != (0, 0, 0)
        {
            self.report_monster_status(engulfer);
            return result;
        }
        if let Some(engulfer) = interferes {
            let name = self.monster_name_upper(engulfer);
            self.print_message(&format!("{name} interferes."));
            self.report_monster_status(engulfer);
            return result;
        }
        if dz != 0 {
            if self.underwater() {
                self.you_hear("faint splashing.");
            } else if dz < 0 {
                let ceiling = self.ceiling(Coord {
                    x: hero_x,
                    y: hero_y,
                });
                self.you_cant(&format!("reach the {ceiling}."));
            } else if !self.can_reach_floor(true) {
                self.cant_reach_floor(hero_x, hero_y, true, false);
            } else if self.its_dead(hero_x, hero_y, &mut result) {
                // It has said so.
            } else if self.topology.is_named(self.hero.level, "castle") {
                self.you_hear("the crackling of hellfire.");
            } else {
                let floor = self.surface(hero_x, hero_y);
                self.print_message_the(&format!("{floor} seems healthy enough."));
            }
            return result;
        }
        if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            self.you_hear("your heart beat.");
            return result;
        }
        self.hero.confused_direction(&mut self.rng, false);
        if (self.hero.dx, self.hero.dy) == (0, 0) {
            self.report_hero_status();
            return result;
        }
        let (target_x, target_y) = (hero_x + self.hero.dx as i16, hero_y + self.hero.dy as i16);
        if !crate::dungeon::level::is_on_map(target_x, target_y) {
            self.you_hear("a faint typing noise.");
            return CommandResult::OK;
        }
        if let Some(monster) = self.level.monster_at_position(target_x, target_y) {
            self.listen_to_monster(monster, target_x, target_y);
            return result;
        }
        if self.unmap_invisible(target_x, target_y) {
            self.print_message_the("invisible monster must have moved.");
        }
        let at = Coord {
            x: target_x,
            y: target_y,
        };
        match self.level.terrain_at(target_x, target_y) {
            Terrain::SecretDoor => {
                self.you_hear("a hollow sound.  This must be a secret door!");
                self.secret_door_to_door(at);
                self.recalculate_block_point(target_x, target_y);
                self.feel_or_update_location(target_x, target_y);
                return result;
            }
            Terrain::SecretCorridor => {
                self.you_hear("a hollow sound.  This must be a secret passage!");
                let cell = self
                    .level
                    .cell_mut(at)
                    .expect("use_stethoscope() checked the spot with is_on_map()");
                cell.terrain = Terrain::Corridor;
                cell.door_flags = 0;
                self.display.unblock_point(target_x, target_y);
                self.feel_or_update_location(target_x, target_y);
                return result;
            }
            _ => {}
        }
        if !self.its_dead(target_x, target_y, &mut result) {
            self.you("hear nothing special.");
        }
        result
    }

    /// Whether there is a corpse or statue to listen to at (`target_x`, `target_y`),
    /// which the hero does.
    /// C: apply.c:its_dead()
    fn its_dead(&mut self, target_x: i16, target_y: i16, result: &mut CommandResult) -> bool {
        let pile = self.objects.next_here_chain(
            self.level.objects_at[crate::dungeon::level::cell_index(target_x, target_y)],
        );
        let reaches = self.can_reach_floor(true);
        let tiny = |g: &Game, o: ObjectId| {
            g.catalog.monster_types[g.objects.get(o).corpse_species as usize].size == MZ_TINY
        };
        // Whichever is on top.
        let top = pile.iter().position(|&o| match self.objects.get(o).kind {
            CORPSE => reaches,
            STATUE => reaches || !tiny(self, o),
            _ => false,
        });
        let Some(top) = top else {
            return false;
        };
        let object = pile[top];
        let o = self.objects.get(object);
        let (corpse_species, quantity) = (o.corpse_species, o.quantity);
        let is_corpse = o.kind == CORPSE;
        let corpses: Vec<ObjectId> = pile[top..]
            .iter()
            .copied()
            .filter(|&o| self.objects.get(o).kind == CORPSE)
            .collect();
        let one = quantity == 1 && corpses.len() == 1;
        let here = self.hero.is_at(target_x, target_y);
        let monster_type = &self.catalog.monster_types[corpse_species as usize];
        let healer = self.hero_extras.role.species == PM_HEALER;
        if self.hero.hallucination() {
            let who = if !is_corpse {
                "You're both stoned"
            } else if !one {
                "They're dead"
            } else if monster_type.is_female() {
                "She's dead"
            } else if monster_type.is_male() {
                "He's dead"
            } else {
                "It's dead"
            };
            self.you_hear(&format!("a voice say, \"{who}, Jim.\""));
            *result = CommandResult::TIME;
        } else if is_corpse {
            let glyph = self.object_to_glyph(object);
            if self.hero.blind() && self.glyph_at(target_x, target_y) != glyph {
                self.map_object(object, true);
            }
            let reviver = healer
                && corpses.iter().any(|&o| {
                    self.level_extras
                        .peek_timer(REVIVE_MON, TimerArg::Object(o))
                        != 0
                });
            let that = match (one, here) {
                (true, true) => "this",
                (true, false) => "that",
                (false, true) => "these",
                (false, false) => "those",
            };
            let (s, are) = if one { ("", "is") } else { ("s", "are") };
            let mostly = if reviver { " mostly" } else { "" };
            self.you(&format!(
                "determine that {that} unfortunate being{s} {are}{mostly} dead."
            ));
        } else {
            let what = if self.hero.blind() {
                let that = if here { "This" } else { "That" };
                let kind = if monster_type.humanoid() {
                    "person"
                } else {
                    "creature"
                };
                format!("{that} {kind}")
            } else {
                let is_proper_name = monster_type.type_is_proper_name();
                let name = self.objects.object_monster_name(&self.catalog, object);
                if is_proper_name {
                    name.to_owned()
                } else {
                    self.catalog.the_upper(&mut self.program, name)
                }
            };
            let trapped = self
                .level
                .trap_at(Coord {
                    x: target_x,
                    y: target_y,
                })
                .is_some_and(|t| i32::from(self.level.traps[t].kind) == STATUE_TRAP);
            let how = if healer && trapped {
                "extraordinary"
            } else if healer && self.objects.get(object).contents.is_some() {
                "remarkable"
            } else {
                "fine"
            };
            self.print_message(&format!("{what} is in {how} health for a statue."));
        }
        true
    }

    /// C: apply.c:use_mirror()
    pub(super) fn use_mirror(&mut self, object: ObjectId) -> CommandResult {
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        let hero_sees_it =
            !self.hero.blind() && (!self.hero.invisible() || self.hero.see_invisible());
        let visage = self.beautiful();
        let mirror = self.simple_object_names(object);
        if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            if self.hero.blind() {
                self.print_message("Nothing seems to happen.");
            } else {
                self.print_message_the(&format!("{mirror} fogs up and doesn't reflect!"));
            }
            return CommandResult::TIME;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy, dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        if (dx, dy, dz) == (0, 0, 0) {
            if !hero_sees_it {
                let face = self.hero.body_part(&self.catalog, FACE);
                self.you_cant(&format!("see your {visage} {face}."));
            } else if self.hero.current_species == PM_FLOATING_EYE {
                self.gaze_at_own_reflection(&mirror);
            } else if self.catalog.monster_types[self.hero.current_species.index()].is_vampire()
                || self.hero.is_shifted_vampire(&self.catalog)
            {
                self.you("don't have a reflection.");
            } else if self.hero.current_species == PM_UMBER_HULK {
                self.print_message("Huh?  That doesn't look like you!");
                let turns = self.hero.properties[CONFUSION].intrinsic;
                let turns = turns + i64::from(self.rng.dice(3, 4));
                self.make_confused(turns, false);
            } else if self.hero.hallucination() {
                let color = self.hero.hallucination_color(&mut self.rng, None);
                self.you(&format!("look {color}."));
            } else if self.hero.properties[SICK].intrinsic != 0 {
                self.you("look peaked.");
            } else if self.hero.hunger_state >= WEAK {
                self.you("look undernourished.");
            } else if self.hero.is_polymorphed() {
                let form = an(self.hero_form_name());
                self.you(&format!("look like {form}."));
            } else {
                self.you(&format!("look as {visage} as ever."));
            }
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            if hero_sees_it {
                let whose = crate::object::names::grammar::possessive(&self.monster_name(engulfer));
                let stomach = self.monsters.monster_body_part(
                    &self.catalog,
                    engulfer,
                    crate::monster::body_parts::STOMACH,
                );
                self.you(&format!("reflect {whose} {stomach}."));
            }
        } else if self.underwater() {
            if hero_sees_it {
                self.you(if self.hero.hallucination() {
                    "give the fish a chance to fix their makeup."
                } else {
                    "reflect the murky water."
                });
            }
        } else if dz != 0 {
            if hero_sees_it {
                let what = if dz > 0 {
                    self.surface(hero_x, hero_y)
                } else {
                    self.ceiling(Coord {
                        x: hero_x,
                        y: hero_y,
                    })
                };
                self.you(&format!("reflect the {what}."));
            }
        } else {
            self.mirror_faces_monster(object, &mirror);
        }
        CommandResult::TIME
    }

    /// A floating eye hero gazes at itself.
    /// C: apply.c:use_mirror()
    fn gaze_at_own_reflection(&mut self, mirror: &str) {
        if !self.hero.properties[FREE_ACTION].extrinsic.is_empty() {
            self.you("stiffen momentarily under your gaze.");
            return;
        }
        let hallucinating = self.hero.hallucination();
        self.print_message(&if hallucinating {
            format!("Yow!  The {mirror} stares back!")
        } else {
            "Yikes!  You've frozen yourself!".to_owned()
        });
        if !hallucinating || self.rng.below(4) == 0 {
            let turns = self.rng.roll(30 + 6 - self.hero.experience_level);
            self.set_multi_turn(-turns);
            self.context.loop_state.multi_reason = Some("gazing into a mirror".to_owned());
        }
        self.context.loop_state.can_move_message = None; // "You can move again."
    }

    /// C: apply.c:use_camera()
    pub(super) fn use_camera(&mut self, object: ObjectId) -> CommandResult {
        if self.underwater() {
            self.print_message("Using your camera underwater would void the warranty.");
            return CommandResult::OK;
        }
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        if self.objects.get(object).special <= 0 {
            self.print_message("Nothing happens.");
            return CommandResult::TIME;
        }
        self.consume_object_charge(object);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let dz = self.hero.dz;
        if self.objects.get(object).cursed && self.rng.below(2) == 0 {
            self.zap_yourself(object, true);
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let whose = crate::object::names::grammar::possessive(&self.monster_name(engulfer));
            let stomach = self.monsters.monster_body_part(
                &self.catalog,
                engulfer,
                crate::monster::body_parts::STOMACH,
            );
            self.you(&format!("take a picture of {whose} {stomach}."));
        } else if dz != 0 {
            let what = if dz > 0 {
                self.surface(hero_x, hero_y)
            } else {
                self.ceiling(Coord {
                    x: hero_x,
                    y: hero_y,
                })
            };
            self.you(&format!("take a picture of the {what}."));
        } else if (self.hero.dx, self.hero.dy) == (0, 0) {
            self.zap_yourself(object, true);
        } else {
            self.camera_flashes(object);
        }
        CommandResult::TIME
    }

    /// C: apply.c:use_bell()
    pub(super) fn use_bell(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let cursed = o.cursed;
        let is_relic = o.kind == BELL_OF_OPENING;
        let ordinary = !is_relic || o.special == 0;
        let at = self.hero.position;
        let invoking =
            is_relic && self.is_invocation_spot(at) && self.level.stairway_at(at.x, at.y).is_none();
        let name = self.object_name(object);
        let name = self.catalog.the(&mut self.program, &name);
        self.you(&format!("ring {name}."));
        if self.underwater() || (self.hero.swallowed && ordinary) {
            self.print_message("But the sound is muffled.");
            return;
        }
        if invoking && ordinary {
            // Needs to be recharged...
            self.print_message("But it makes no sound.");
            self.learn_bell_of_opening(object); // Help player figure out why.
            return;
        }
        if !ordinary {
            self.ring_bell_of_opening(object);
            return;
        }
        const G_GONE: SpeciesStatus = SpeciesStatus::from_bits_retain(0x03);
        let nymphs = [PM_WOOD_NYMPH, PM_WATER_NYMPH, PM_MOUNTAIN_NYMPH];
        if cursed
            && self.rng.below(4) == 0
            && nymphs.iter().all(|&n| {
                !self.catalog.monster_vitals[n.index()]
                    .flags
                    .intersects(G_GONE)
            })
        {
            let species = self.random_species_of_class(S_NYMPH, GenerationFlags::empty());
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            let nymph = self.make_monster(species, Coord { x, y }, NO_MINVENT | MM_NOMSG);
            if let Some(nymph) = nymph {
                let name = self.a_monster_name(nymph);
                self.you(&format!("summon {name}!"));
                if !self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 93, 100)
                {
                    let what = self.the_object_with_verb(object, Some("have"));
                    self.print_message(&format!("{what} shattered!"));
                    self.use_up(object);
                } else {
                    match self.rng.below(3) {
                        1 => self.monster_changes_speed(nymph, 2, None, false),
                        2 => {
                            // No explanation; it just happens...
                            self.context.loop_state.can_move_message = Some(String::new());
                            self.context.loop_state.multi_reason = None;
                            let turns = self.rng.roll(2);
                            self.set_multi_turn(-turns);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.wake_nearby_monsters(true);
    }

    /// The `#rub` command.
    /// C: apply.c:dorub()
    pub(crate) fn rub_command(&mut self) -> CommandResult {
        if self.creature_type(Creature::Hero).has_no_hands() {
            self.you("aren't able to rub anything without hands.");
            return CommandResult::OK;
        }
        let Some(Chosen::Object(object)) = self.get_object("rub", rub_ok, false, false) else {
            return CommandResult::CANCEL;
        };
        let o = self.objects.get(object);
        let (object_type, special) = (o.kind, o.special);
        if matches!(o.class, GEM_CLASS | FOOD_CLASS) {
            if is_gray_stone(object_type) {
                return self.use_stone(object);
            } else if object_type == LUMP_OF_ROYAL_JELLY {
                return self.use_royal_jelly(object);
            }
            self.print_message("Sorry, I don't know how to use that.");
            return CommandResult::OK;
        }
        if Some(object) != self.hero_extras.worn.weapon {
            if !self.wield_tool(object, "rub") {
                return CommandResult::OK;
            }
            let letter = self.objects.get(object).inventory_letter as u8;
            self.context.queue_extended_command("rub");
            self.context.queue_key(letter);
            return CommandResult::TIME;
        }
        if object_type == MAGIC_LAMP {
            if special > 0 && self.rng.below(3) == 0 {
                self.charge_for_use(object, true);
                let age = self.rng.range(500, 1000);
                let o = self.objects.get_mut(object);
                o.kind = OIL_LAMP;
                o.special = 0;
                o.age = age.into();
                if o.lit {
                    self.begin_burn(object, true);
                }
                self.djinni_appears(object);
                self.make_known(MAGIC_LAMP);
                self.update_inventory();
            } else if self.rng.below(2) != 0 {
                let how = if self.hero.blind() {
                    "smell"
                } else {
                    "see a puff of"
                };
                self.you(&format!("{how} smoke."));
            } else {
                self.print_message("Nothing happens.");
            }
        } else if object_type == BRASS_LANTERN {
            self.print_message("Rubbing the electric lamp is not particularly rewarding.");
            self.print_message("Anyway, nothing exciting happens.");
        } else {
            self.print_message("Nothing happens.");
        }
        CommandResult::TIME
    }

    /// Cures some of the hero's timed troubles with horn `object`, or causes
    /// one if it is cursed.
    /// C: apply.c:use_unicorn_horn()
    pub(crate) fn use_unicorn_horn(&mut self, object: Option<ObjectId>) {
        if let Some(object) = object.filter(|&o| self.objects.get(o).cursed) {
            let light_count = i64::from(self.rng.range(90, 10));
            match self.rng.below(13) / 2 {
                0 => {
                    let sick = self.hero.intrinsic_timeout_of(SICK);
                    let n = if sick != 0 {
                        sick / 3 + 1
                    } else {
                        let constitution = i32::from(self.current_attribute(A_CON));
                        i64::from(self.rng.range(constitution, 20))
                    };
                    let name = self.object_name(object);
                    self.make_sick(n, Some(&name), true, SICK_NONVOMITABLE);
                }
                1 => {
                    let n = self.hero.intrinsic_timeout_of(BLINDED) + light_count;
                    self.make_blinded(n, true);
                }
                2 => {
                    if !self.hero.confusion() {
                        let how = if self.hero.hallucination() {
                            "trippy"
                        } else {
                            "confused"
                        };
                        self.you(&format!("suddenly feel {how}."));
                    }
                    let n = self.hero.intrinsic_timeout_of(CONFUSION) + light_count;
                    self.make_confused(n, true);
                }
                3 => {
                    let n = self.hero.intrinsic_timeout_of(STUNNED) + light_count;
                    self.make_stunned(n, true);
                }
                4 => {
                    if self.hero.properties[VOMITING].intrinsic != 0 {
                        self.vomit();
                    } else {
                        self.make_vomiting(14, false);
                    }
                }
                5 => {
                    let n = self.hero.intrinsic_timeout_of(HALLUC) + light_count;
                    self.make_hallucinated(n, true, WornSlots::empty());
                }
                _ => {
                    if self.hero.deaf() {
                        self.print_message("Nothing seems to happen.");
                    }
                    let n = self.hero.intrinsic_timeout_of(DEAF) + light_count;
                    self.make_deaf(n, true);
                }
            }
            return;
        }
        let creamed = i64::from(self.hero.creamed);
        let mut troubles: Vec<i32> = Vec::new();
        for prop in [SICK, BLINDED, HALLUC, VOMITING, CONFUSION, STUNNED, DEAF] {
            let p = self.hero.properties[prop].intrinsic;
            let least = if prop == BLINDED { creamed } else { 0 };
            if p & !TIMEOUT == 0
                && p > least
                && !(prop == BLINDED && self.engulfer_can_blind_hero())
            {
                troubles.push(prop.into());
            }
        }
        if troubles.is_empty() {
            self.print_message("Nothing happens.");
            return;
        }
        if troubles.len() > 1 {
            self.rng.shuffle_int_array(&mut troubles);
        }
        let blessed = object.is_some_and(|o| self.objects.get(o).blessed);
        let n = self.rng.dice(2, if blessed { 4 } else { 2 });
        let limit = (self.rng.below(n) as usize).min(troubles.len());
        for &prop in &troubles[..limit] {
            match prop as u8 {
                SICK => self.make_sick(0, None, true, SICK_ALL),
                BLINDED => self.make_blinded(creamed, true),
                HALLUC => {
                    self.make_hallucinated(0, true, WornSlots::empty());
                }
                VOMITING => self.make_vomiting(0, true),
                CONFUSION => self.make_confused(0, true),
                STUNNED => self.make_stunned(0, true),
                _ => self.make_deaf(0, true),
            }
        }
        if limit > 0 {
            self.display.state.update_status = true;
        } else {
            self.print_message("Nothing seems to happen.");
        }
    }

    /// C: apply.c:use_figurine()
    pub(super) fn use_figurine(&mut self, object: ObjectId) -> CommandResult {
        if self.hero.swallowed {
            let hero = self.hero.position;
            if let Some(msg) = self.figurine_obstacle(object, hero.x, hero.y) {
                self.you(msg);
                return CommandResult::OK;
            }
        }
        if !self.get_direction(None) {
            self.context.action.hero_moved = false;
            self.context.multi_turn = 0;
            return CommandResult::CANCEL;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let (x, y) = (hero_x + dx, hero_y + dy);
        if let Some(msg) = self.figurine_obstacle(object, x, y) {
            self.you(msg);
            return CommandResult::TIME;
        }
        let hero_level = self.hero.level;
        let afloat = self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water")
            || self.is_pool(x, y);
        let how = if dx != 0 || dy != 0 {
            "set the figurine beside you"
        } else if afloat {
            "release the figurine"
        } else if self.hero.dz < 0 {
            "toss the figurine into the air"
        } else {
            "set the figurine on the ground"
        };
        let supposedly = if self.hero.blind() { "supposedly " } else { "" };
        self.you(&format!("{how} and it {supposedly}transforms."));
        self.make_familiar(Some(object), x, y, false);
        self.stop_timer(FIG_TRANSFORM, TimerArg::Object(object));
        self.use_up(object);
        if self.hero.blind() {
            self.map_invisible(x, y);
        }
        CommandResult::TIME
    }

    /// Why figurine `object` cannot go at (`x`, `y`).
    /// C: apply.c:figurine_location_checks()
    pub(crate) fn figurine_obstacle(
        &self,
        object: ObjectId,
        x: i16,
        y: i16,
    ) -> Option<&'static str> {
        if self.hero.swallowed && self.objects.carried(object) {
            return Some("don't have enough room in here.");
        }
        let monster_type =
            &self.catalog.monster_types[self.objects.get(object).corpse_species as usize];
        if !crate::dungeon::level::is_on_map(x, y) {
            return Some("cannot put the figurine there.");
        }
        let terrain = self.level.terrain_at(x, y);
        if terrain.is_obstructed()
            && !(monster_type.passes_walls() && self.level.may_pass_wall(x, y))
        {
            return Some(if self.level.is_tree(terrain) {
                "cannot place a figurine in a tree!"
            } else {
                "cannot place a figurine in solid rock!"
            });
        }
        if self.level.object_kind_at(&self.objects, BOULDER, x, y)
            && !monster_type.passes_walls()
            && !monster_type.throws_rocks()
        {
            return Some("cannot fit the figurine on the boulder.");
        }
        None
    }

    /// Starts setting trap `object`.
    /// C: apply.c:use_trap()
    /// C: shk.c:use_unpaid_trapobj()
    pub(super) fn use_trap(&mut self, item: ObjectId) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.level.terrain_at(hero_x, hero_y);
        let hero_level = self.hero.level;
        let planes = self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water");
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let you = self.creature_type(Creature::Hero);
        let what = if you.has_no_hands() {
            Some("without hands")
        } else if self.hero.stunned() {
            Some("while stunned")
        } else if let Some(engulfer) = engulfer {
            Some(
                if self
                    .monsters
                    .monster_type_of(&self.catalog, engulfer)
                    .digests()
                {
                    "while swallowed"
                } else {
                    "while engulfed"
                },
            )
        } else if self.underwater() {
            Some("underwater")
        } else if self.hero.levitation() {
            Some("while levitating")
        } else if self.is_pool(hero_x, hero_y) {
            Some("in water")
        } else if self.level.is_lava(hero_x, hero_y) {
            Some("in lava")
        } else if let Some(s) = self.level.stairway_at(hero_x, hero_y) {
            Some(if self.level.stairs[s].is_ladder {
                "on the ladder"
            } else {
                "on the stairs"
            })
        } else if terrain.is_furniture()
            || terrain.is_obstructed()
            || self.level.closed_door(hero_x, hero_y)
            || self.level.trap_at(self.hero.position).is_some()
        {
            Some("here")
        } else if planes {
            Some(match terrain {
                Terrain::Air => "in midair",
                Terrain::Cloud => "in a cloud",
                _ => "in this place",
            })
        } else {
            None
        };
        if let Some(what) = what {
            self.you_cant(&format!("set a trap {what}!"));
            self.context.loop_state.trap_setting.object = None;
            return;
        }
        let trap_type = if self.objects.get(item).kind == LAND_MINE {
            LANDMINE
        } else {
            BEAR_TRAP
        };
        let your = self.shopkeeper_your(item);
        let info = self.context.loop_state.trap_setting;
        if info.object == Some(item) && self.hero.is_at(info.position.x, info.position.y) {
            let name = self.trap_name(trap_type as u8, false);
            self.you(&format!("resume setting {your}{name}."));
        } else {
            let mut needed = match self.current_attribute(A_DEX) {
                18.. => 2,
                13.. => 3,
                8.. => 4,
                _ => 5,
            };
            if self.hero.blind() {
                needed *= 2;
            }
            if trap_type == BEAR_TRAP {
                // C's strengths over 18 are all 18/xx.
                needed += match self.current_attribute(A_STR) {
                    18.. => 0,
                    13.. => 1,
                    8.. => 2,
                    _ => 4,
                };
            }
            self.context.loop_state.trap_setting = TrapSetting {
                object: Some(item),
                position: Coord {
                    x: hero_x,
                    y: hero_y,
                },
                time_needed: needed,
                bungled: false,
            };
            if let Some(steed) = self.hero.steed
                && self.hero.skill_level(P_RIDING) < P_BASIC
            {
                let clumsy = self.hero.fumbling() || self.objects.get(item).cursed;
                let luck = self.luck();
                let bungles = self.rng.luck_adjusted(10, luck) > if clumsy { 3 } else { 5 };
                let name = self.monster_name(steed);
                self.you(&format!("aren't very skilled at reaching from {name}."));
                let name = self.trap_name(trap_type as u8, false);
                let name = self.catalog.the(&mut self.program, &name);
                if self.ask_yes_or_no(&format!("Continue your attempt to set {name}?")) != b'y' {
                    self.context.loop_state.trap_setting.object = None;
                    return;
                }
                if bungles && trap_type == LANDMINE {
                    // Set it off.
                    self.context.loop_state.trap_setting.time_needed = 0;
                    self.context.loop_state.trap_setting.bungled = true;
                } else if bungles {
                    // Drop it without arming it.
                    self.context.loop_state.trap_setting.object = None;
                    self.you(&format!("drop {name}!"));
                    self.drop_carried(item);
                    return;
                }
            }
            let name = self.trap_name(trap_type as u8, false);
            self.you(&format!("begin setting {your}{name}."));
            if self.objects.get(item).unpaid {
                if let Some(shopkeeper) = self.owner_of(item, hero_x, hero_y)
                    && self.hears_shopkeeper(shopkeeper)
                {
                    self.verbalize("You set it, you buy it!");
                }
                self.bill_dummy_object(item);
            }
        }
        self.context
            .set_occupation(OccupationAction::SetTrap, "setting the trap", 0);
    }

    /// The hero goes on setting a trap: 0 when done.
    /// C: apply.c:set_trap()
    /// C: apply.c:reset_trapset()
    /// C: trap.c:feeltrap()
    pub(crate) fn set_trap(&mut self) -> i32 {
        let info = self.context.loop_state.trap_setting;
        let object = info.object.filter(|&o| {
            self.objects.carried(o) && self.hero.is_at(info.position.x, info.position.y)
        });
        let Some(object) = object else {
            self.context.loop_state.trap_setting.object = None;
            return 0;
        };
        self.context.loop_state.trap_setting.time_needed -= 1;
        if self.context.loop_state.trap_setting.time_needed > 0 {
            return 1;
        }
        let o = self.objects.get(object);
        let cursed = o.cursed;
        let trap_type = if o.kind == LAND_MINE {
            LANDMINE
        } else {
            BEAR_TRAP
        };
        let at = self.hero.position;
        if let Some(t) = self.make_trap(at, trap_type) {
            let trap = &mut self.level.traps[t];
            trap.made_by_hero = true;
            trap.seen = true;
            self.map_trap(t, true);
            self.update_location(at.x, at.y);
            if self.level.shop_room_at(at.x, at.y) != 0 {
                self.add_damage(at.x, at.y, 0); // Schedule removal.
            }
            let name = self.trap_name(trap_type as u8, false);
            let name = self.catalog.the(&mut self.program, &name);
            if !info.bungled {
                self.you(&format!("finish arming {name}."));
            }
            let luck = self.luck();
            if ((cursed || self.hero.fumbling()) && self.rng.luck_adjusted(10, luck) > 5)
                || info.bungled
            {
                let flags = if info.bungled {
                    crate::monster::trap_effects::FORCEBUNGLE
                } else {
                    0
                };
                self.trigger_trap(t, flags);
            }
        } else {
            self.your("trap setting attempt fails.");
        }
        self.use_up(object);
        self.context.loop_state.trap_setting.object = None;
        0
    }

    /// C: apply.c:use_towel()
    pub(super) fn use_towel(&mut self, object: ObjectId) -> CommandResult {
        let face = self.hero.body_part(&self.catalog, FACE);
        let hands = plural(self.hero.body_part(&self.catalog, HAND));
        if !self.freehand() {
            let hand = self.hero.body_part(&self.catalog, HAND);
            self.you(&format!("have no free {hand}!"));
            return CommandResult::OK;
        }
        if Some(object) == self.hero_extras.worn.blindfold {
            self.you("cannot use it while you're wearing it!");
            return CommandResult::OK;
        }
        let dry = |g: &mut Game| {
            if g.objects.get(object).special > 0 {
                let feedback = Some(object) == g.hero_extras.worn.weapon;
                g.dry_a_towel(object, -1, feedback);
            }
            CommandResult::TIME
        };
        if self.objects.get(object).cursed {
            match self.rng.below(3) {
                2 => {
                    let old = self.hero.intrinsic_timeout_of(GLIB);
                    let n = self.rng.range(10, 3);
                    self.make_glib(old + i64::from(n));
                    let how = if old != 0 {
                        "are filthier than ever"
                    } else {
                        "get slimy"
                    };
                    self.your(&format!("{hands} {how}!"));
                    return dry(self);
                }
                1 => {
                    match self.hero_extras.worn.blindfold {
                        None => {
                            let old = self.hero.creamed;
                            let n = self.rng.range(10, 3);
                            self.hero.creamed += n as u32;
                            let how = if old != 0 { "has more" } else { "now has" };
                            self.print_message(&format!("Yecch!  Your {face} {how} gunk on it!"));
                            let n = self.hero.intrinsic_timeout_of(BLINDED) + i64::from(n);
                            self.make_blinded(n, true);
                        }
                        Some(worn) => {
                            let w = self.objects.get(worn);
                            let cursed = w.cursed;
                            let what = match w.kind {
                                LENSES => "lenses",
                                TOWEL => "other towel",
                                _ => "blindfold",
                            };
                            if cursed {
                                let how = if self.rng.below(2) != 0 {
                                    "cock-eyed"
                                } else {
                                    "crooked"
                                };
                                self.you(&format!("push your {what} {how}."));
                            } else {
                                self.you(&format!("push your {what} off."));
                                self.blindfold_off(worn);
                                self.drop_carried(worn);
                            }
                        }
                    }
                    return dry(self);
                }
                _ => {}
            }
        }
        if self.hero.glib() {
            self.make_glib(0);
            let what = match self.hero_extras.worn.gloves {
                None => hands,
                Some(gloves) => self.armor_simple_name(gloves),
            };
            self.you(&format!("wipe off your {what}."));
            return dry(self);
        }
        if self.hero.creamed != 0 {
            let n = i64::from(self.hero.creamed);
            self.hero.increment_intrinsic_timeout(BLINDED, -n);
            self.hero.creamed = 0;
            if !self.hero.eyes_blinded() {
                self.glop_off();
            } else {
                self.your(&format!("{face} feels clean now."));
            }
            return dry(self);
        }
        self.your(&format!("{face} and {hands} are already clean."));
        CommandResult::OK
    }

    /// The hero's face is clean, and they can see.
    fn glop_off(&mut self) {
        self.print_message("You've got the glop off.");
        if !self.engulfer_blinds_hero_again() {
            self.hero.set_intrinsic_timeout(BLINDED, 1);
            self.make_blinded(0, true);
        }
    }

    /// The `#wipe` command.
    /// C: do.c:dowipe()
    pub(crate) fn wipe_command(&mut self) -> CommandResult {
        let face = self.hero.body_part(&self.catalog, FACE);
        if self.hero.creamed != 0 {
            let text = format!("wiping off your {face}");
            self.context
                .set_occupation(OccupationAction::WipeOff, &text, 0);
        } else {
            self.your(&format!("{face} is already clean."));
        }
        CommandResult::TIME
    }

    /// The hero goes on wiping their face: 0 when done.
    /// C: do.c:wipeoff()
    pub(crate) fn wipe_off(&mut self) -> i32 {
        self.hero.creamed -= self.hero.creamed.min(4);
        let n = self.hero.intrinsic_timeout_of(BLINDED).min(4);
        self.hero.increment_intrinsic_timeout(BLINDED, -n);
        if self.hero.properties[BLINDED].intrinsic == 0 {
            self.hero.creamed = 0;
            self.glop_off();
            return 0;
        }
        if self.hero.creamed == 0 {
            let face = self.hero.body_part(&self.catalog, FACE);
            self.your(&format!("{face} feels clean now."));
            return 0;
        }
        1
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from artifact.c and do.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Invoking the special powers of artifacts.
//!
//! C: artifact.c

use crate::command::CommandResult;
use crate::dungeon::LevelAddress;
use crate::game::{Game, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::interface::window_helpers::NO_COLOR;
use crate::interface::window_helpers::{MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_ONE};
use crate::object::creation::is_container;
use crate::object::inventory::{Chosen, ObjectSuitability};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// Invoked powers that are not properties of the hero.
/// C: enum invoke_prop_types
const TAMING: u8 = LAST_PROP + 1;
const HEALING: u8 = LAST_PROP + 2;
const ENERGY_BOOST: u8 = LAST_PROP + 3;
const UNTRAP: u8 = LAST_PROP + 4;
const CHARGE_OBJECT: u8 = LAST_PROP + 5;
const LEVEL_TELEPORT: u8 = LAST_PROP + 6;
const CREATE_PORTAL: u8 = LAST_PROP + 7;
const ENLIGHTENING: u8 = LAST_PROP + 8;
const CREATE_AMMUNITION: u8 = LAST_PROP + 9;
const BANISH: u8 = LAST_PROP + 10;
const FLING_POISON: u8 = LAST_PROP + 11;
const FIRESTORM: u8 = LAST_PROP + 12;
const SNOWSTORM: u8 = LAST_PROP + 13;
const BLINDING_RAY: u8 = LAST_PROP + 14;

const NOTHING_HAPPENS: &str = "Nothing happens.";
const NOTHING_SEEMS_TO_HAPPEN: &str = "Nothing seems to happen.";

/// What the hero may invoke: artifacts and other special items, crystal balls.
/// C: artifact.c:invoke_ok()
fn invoke_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    if o.artifact != 0
        || game.catalog.object_types.types[o.kind.index()].unique
        // A fake Amulet, synonymous with the real one.
        || (o.kind == FAKE_AMULET_OF_YENDOR && !o.known)
        // Crystal balls are invoked, not applied, as far as players know.
        || o.kind == CRYSTAL_BALL
    {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Exclude
    }
}

impl Game {
    /// The `#invoke` command.
    /// C: artifact.c:doinvoke()
    pub(crate) fn invoke_command(&mut self) -> CommandResult {
        let Some(Chosen::Object(object)) = self.get_object("invoke", invoke_ok, false, true) else {
            return CommandResult::CANCEL;
        };
        if !self.retouch_object(object, false) {
            return CommandResult::TIME;
        }
        self.invoke_artifact(object)
    }

    /// Tells that invoking `object` did nothing.
    /// C: artifact.c:nothing_special()
    fn report_wasted_power(&mut self, object: ObjectId) {
        if self.objects.carried(object) {
            self.you_feel("a surge of power, but nothing seems to happen.");
        }
    }

    /// Uses the power of `object`, if it has one.
    /// C: artifact.c:arti_invoke()
    /// C: artifact.c:invoke_untrap()
    pub(super) fn invoke_artifact(&mut self, object: ObjectId) -> CommandResult {
        let power = if self.objects.is_artifact(object) {
            self.objects
                .artifact_entry(&self.catalog, object)
                .invoke_property
        } else {
            0
        };
        if power == 0 {
            if self.objects.get(object).kind == CRYSTAL_BALL {
                self.use_crystal_ball(object);
            } else {
                self.print_message(NOTHING_HAPPENS);
            }
            return CommandResult::TIME;
        }
        if power <= LAST_PROP {
            self.toggle_invoked_property(object, power);
            return CommandResult::TIME;
        }
        // It's a special power, not "just" a property.
        if !self.pay_invoke_cost(object, power) {
            return CommandResult::TIME;
        }
        match power {
            TAMING => self.invoke_taming(),
            HEALING => self.invoke_healing(object),
            ENERGY_BOOST => self.invoke_energy_boost(object),
            UNTRAP => {
                if !self.untrap(true) {
                    // Don't charge for changing their mind.
                    self.objects.get_mut(object).age = 0;
                    return CommandResult::CANCEL;
                }
            }
            CHARGE_OBJECT => return self.invoke_charging(object),
            LEVEL_TELEPORT => self.level_teleport_hero(),
            CREATE_PORTAL => self.invoke_portal(object),
            ENLIGHTENING => {
                self.show_enlightenment(
                    false,
                    true,
                    crate::command::enlightenment::LookedAt::Playing,
                );
            }
            CREATE_AMMUNITION => self.invoke_ammunition(object),
            BANISH => self.invoke_banishment(),
            FLING_POISON => return self.invoke_poison(object),
            SNOWSTORM => self.invoke_storm(SPE_CONE_OF_COLD),
            FIRESTORM => self.invoke_storm(SPE_FIREBALL),
            BLINDING_RAY => return self.invoke_blinding_ray(object),
            _ => {
                self.impossible(&format!("Unknown invoke power {power}."));
                return CommandResult::OK;
            }
        }
        CommandResult::TIME
    }

    /// Tells that `object` is tired, and makes it more so; patience is
    /// essential.
    fn artifact_ignores_hero(&mut self, object: ObjectId) {
        let name = self.object_name(object);
        let name = self.catalog.the(&mut self.program, &name);
        let are = self.objects.object_tense(&self.catalog, object, "are");
        self.you_feel(&format!("that {name} {are} ignoring you."));
        let more = self.rng.dice(3, 10);
        self.objects.get_mut(object).age += i64::from(more);
    }

    /// Whether `object` can use its `power` now. If it is tired, the hero may
    /// have the energy to pay for it.
    /// C: artifact.c:arti_invoke_cost()
    /// C: artifact.c:arti_invoke_cost_pw()
    fn pay_invoke_cost(&mut self, object: ObjectId, power: u8) -> bool {
        if self.objects.get(object).age <= self.clock.moves {
            let rest = self.hero.random_around(&mut self.rng, 100);
            self.objects.get_mut(object).age = self.clock.moves + i64::from(rest);
            return true;
        }
        // As for a level 5 spell.
        let cost = matches!(power, FLING_POISON | BLINDING_RAY).then_some(5 * 5);
        let Some(cost) = cost.filter(|&cost| self.hero.energy >= cost) else {
            self.artifact_ignores_hero(object);
            return false;
        };
        self.you_feel("drained...");
        self.hero.energy -= cost;
        self.display.state.update_status = true;
        true
    }

    /// `object` starts or stops giving the hero `property`.
    /// C: artifact.c:arti_invoke()
    fn toggle_invoked_property(&mut self, object: ObjectId, property: u8) {
        self.hero.properties[property].extrinsic ^= W_ARTI;
        let p = self.hero.properties[property];
        let on = p.extrinsic.contains(W_ARTI);
        if on && self.objects.get(object).age > self.clock.moves {
            self.hero.properties[property].extrinsic ^= W_ARTI;
            self.artifact_ignores_hero(object);
            return;
        } else if !on {
            // When turning off property, determine downtime.
            let rest = self.hero.random_around(&mut self.rng, 100);
            self.objects.get_mut(object).age = self.clock.moves + i64::from(rest);
        }
        if p.extrinsic.intersects(!W_ARTI) || p.intrinsic != 0 {
            // The hero had the property from some other source too.
            self.report_wasted_power(object);
            return;
        }
        match property {
            CONFLICT => self.you_feel(if on {
                "like a rabble-rouser."
            } else {
                "the tension decrease around you."
            }),
            LEVITATION => {
                if on {
                    self.float_up();
                    self.spot_effects(false);
                } else {
                    self.float_down(I_SPECIAL | TIMEOUT, W_ARTI);
                }
            }
            INVIS => {
                if !p.blocked.is_empty() || self.hero.blind() {
                    self.report_wasted_power(object);
                    return;
                }
                self.update_location(self.hero.position.x, self.hero.position.y);
                if on {
                    let how = if self.hero.hallucination() {
                        "normal"
                    } else {
                        "strange"
                    };
                    self.your(&format!("body takes on a {how} transparency..."));
                } else {
                    self.your("body seems to unfade...");
                }
            }
            _ => {}
        }
    }

    /// C: artifact.c:invoke_taming()
    fn invoke_taming(&mut self) {
        // Neither cursed nor blessed.
        let scroll = self.objects.insert(crate::object::Object {
            id: u32::MAX, // C's has none, but it must not clash here.
            kind: SCR_TAMING,
            ..Default::default()
        });
        self.scroll_effects(scroll);
        self.objects.remove(scroll);
    }

    /// C: artifact.c:invoke_healing()
    fn invoke_healing(&mut self, object: ObjectId) {
        let polymorphed = self.hero.is_polymorphed();
        let heals = if polymorphed {
            (self.hero.polymorph_max_hit_points + 1 - self.hero.polymorph_hit_points) / 2
        } else {
            (self.hero.max_hit_points + 1 - self.hero.hit_points) / 2
        };
        let creamed = i64::from(self.hero.creamed);
        let p = &self.hero.properties;
        let (sick, slimed) = (p[SICK].intrinsic != 0, p[SLIMED].intrinsic != 0);
        let ill = heals != 0 || sick || slimed;
        let blindness = p[BLINDED];
        let cures_blindness = blindness.intrinsic & TIMEOUT > creamed;
        // The hero is told twice (UB-062, bug-compatible with C).
        if ill || i64::from(self.hero.eyes_blinded()) > creamed {
            self.you_feel("better.");
        }
        if !ill && !cures_blindness {
            self.report_wasted_power(object);
            return;
        }
        // The hero might still be blind for another reason.
        let slightly = if !ill && blindness.intrinsic & !TIMEOUT != 0 {
            "slightly "
        } else {
            ""
        };
        self.you_feel(&format!("{slightly}better."));
        if heals > 0 {
            if polymorphed {
                self.hero.polymorph_hit_points += heals;
            } else {
                self.hero.hit_points += heals;
            }
        }
        if sick {
            self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
        }
        if slimed {
            self.make_slimed(0, None);
        }
        if self.hero.properties[BLINDED].intrinsic & TIMEOUT > creamed {
            self.make_blinded(creamed, false);
        }
        self.display.state.update_status = true;
    }

    /// C: artifact.c:invoke_energy_boost()
    fn invoke_energy_boost(&mut self, object: ObjectId) {
        let missing = self.hero.max_energy - self.hero.energy;
        let boost = match (missing + 1) / 2 {
            121.. => 120,
            ..12 => missing,
            half => half,
        };
        if boost == 0 {
            self.report_wasted_power(object);
            return;
        }
        self.hero.energy += boost;
        self.display.state.update_status = true;
        self.you_feel("re-energized.");
    }

    /// C: artifact.c:invoke_charge_obj()
    fn invoke_charging(&mut self, object: ObjectId) -> CommandResult {
        let role = self.objects.artifact_entry(&self.catalog, object).role;
        let Some(Chosen::Object(charged)) =
            self.get_object("charge", crate::action::read::charge_ok, true, true)
        else {
            self.objects.get_mut(object).age = 0;
            return CommandResult::CANCEL;
        };
        let o = self.objects.get(object);
        let blessed = o.blessed && role.is_none_or(|role| role == self.hero_extras.role.species);
        let curse_bless = if blessed { 1 } else { -i32::from(o.cursed) };
        self.recharge(charged, curse_bless);
        self.update_inventory();
        CommandResult::TIME
    }

    /// Takes the hero to another dungeon that they have been to.
    /// C: artifact.c:invoke_create_portal()
    fn invoke_portal(&mut self, object: ObjectId) {
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let tutorial = self.topology.special_dungeons.tutorial;
        let dungeons: Vec<i16> = (0..self.topology.dungeons.len() as i16)
            .filter(|&d| d != tutorial && self.topology.dungeons[d as usize].deepest_reached != 0)
            .collect();
        for &d in &dungeons {
            let name = self.topology.dungeons[d as usize].definition.name.clone();
            self.add_menu(
                window,
                crate::display::NO_GLYPH,
                0,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                &name,
                MENU_ITEMFLAGS_NONE,
                true,
            );
        }
        self.window
            .end_menu(window, Some("Open a portal to which dungeon?"));
        let chosen = if dungeons.len() > 1 {
            self.select_menu(window, PICK_ONE)
                .and_then(|picks| picks.first().map(|pick| dungeons[pick.line]))
        } else {
            dungeons.last().copied()
        };
        self.destroy_window(window);
        let Some(chosen) = chosen else {
            self.report_wasted_power(object);
            return;
        };
        let here = self.hero.level;
        let dungeon = &self.topology.dungeons[chosen as usize];
        let to = LevelAddress {
            dungeon: chosen,
            level: if dungeon.depth_start.unwrap_or(0) >= self.topology.depth(here) {
                dungeon.entry_level
            } else {
                dungeon.deepest_reached
            },
        };
        if self.hero.special_items.amulet
            || self.topology.in_endgame(here)
            || self.topology.in_endgame(to)
            || to.dungeon == here.dungeon
            || self.leashed_pet_is_away()
        {
            self.you_feel("very disoriented for a moment.");
        } else {
            if self.hero.blind() {
                self.you_feel("weightless for a moment.");
            } else {
                self.you("are surrounded by a shimmering sphere!");
            }
            self.go_to_level(to, false, false, false);
        }
    }

    /// C: artifact.c:invoke_create_ammo()
    fn invoke_ammunition(&mut self, object: ObjectId) {
        let arrows = self.make_object(ARROW, true, false);
        let o = self.objects.get(object);
        let (blessed, cursed, buc_known) = (o.blessed, o.cursed, o.buc_known);
        let a = self.objects.get_mut(arrows);
        a.blessed = blessed;
        a.cursed = cursed;
        a.buc_known = buc_known;
        a.erosion = 0;
        a.corrosion = 0;
        if blessed {
            a.special = a.special.max(0);
            a.quantity += i64::from(self.rng.roll(10));
        } else if cursed {
            a.special = a.special.min(0);
        } else {
            a.quantity += i64::from(self.rng.roll(5));
        }
        self.objects.get_mut(arrows).weight = self.objects.weight(&self.catalog, arrows) as u32;
        let fall = self.object_name_with_verb(arrows, Some("fall"));
        self.hold_another_object(arrows, Some(&format!("Suddenly {fall} out.")), None);
    }

    /// Sends the demons in sight to Gehennom.
    /// C: artifact.c:invoke_banish()
    fn invoke_banishment(&mut self) {
        let (mut vanished, mut stayed) = (0, 0);
        let valley = self.topology.named_levels["valley"];
        let here = self.hero.level;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if m.is_dead()
                || !crate::dungeon::level::is_on_map(x, y)
                || (!t.is_demon() && t.symbol != S_IMP)
                || !self.display.vision.could_see(x, y)
                || t.sound == MS_NEMESIS
            {
                continue;
            }
            let mut chance = 1;
            if self.topology.in_quest(here) && !self.hero_extras.quest_status.killed_nemesis {
                chance += 10;
            }
            if t.is_demon_prince() {
                chance += 2;
            }
            if t.is_demon_lord() {
                chance += 1;
            }
            let m = self.monsters.get_mut(monster);
            m.sleeping = false;
            m.tameness = 0;
            m.peaceful = false;
            if chance > 1 && self.rng.below(chance) != 0 {
                stayed += 1;
            } else if self.hero.is_in_gehennom(&self.topology) {
                self.hero_teleports_monster(monster, false);
            } else {
                vanished += 1;
                // Level 0 of Gehennom is the Castle's, the last level before
                // it (UB-063, bug-compatible with C).
                let count = i32::from(self.topology.dungeon(valley).level_count);
                let level = self.rng.below(count) as _;
                let to = if level == 0 {
                    self.topology.named_levels["castle"]
                } else {
                    LevelAddress {
                        dungeon: valley.dungeon,
                        level,
                    }
                };
                if self.monsters.get(monster).position.x != 0 {
                    self.unstick_monster(monster);
                    self.monster_drop_special_objects(monster);
                }
                self.migrate_to_level(monster, to, crate::monster::items::MIGR_RANDOM);
            }
        }
        if vanished != 0 {
            let which = match stayed {
                0 => "The",
                _ if vanished > stayed => "Most of the",
                _ => "Some of the",
            };
            let who = if vanished == 1 {
                "demon disappears"
            } else {
                "demons disappear"
            };
            self.print_message(&format!("{which} {who} in a cloud of brimstone!"));
        }
    }

    /// No direction was picked for the power of `object`.
    fn invoke_nowhere(&mut self, object: ObjectId) -> CommandResult {
        self.print_message("Never mind.");
        self.objects.get_mut(object).age = self.clock.moves;
        CommandResult::CANCEL
    }

    /// C: artifact.c:invoke_fling_poison()
    fn invoke_poison(&mut self, object: ObjectId) -> CommandResult {
        if !self.get_direction(None) {
            return self.invoke_nowhere(object);
        }
        let kind = if self.rng.below(2) != 0 {
            BLINDING_VENOM
        } else {
            ACID_VENOM
        };
        let venom = self.make_object(kind, true, false);
        self.objects.get_mut(venom).special = 1; // The poison is yours.
        self.throw_new_object(venom);
        CommandResult::TIME
    }

    /// Casts `spell`, as an expert does.
    /// C: artifact.c:invoke_storm_spell()
    fn invoke_storm(&mut self, spell: ObjectTypeId) {
        let skill = self.catalog.spell_skill_type(spell).index();
        let expertise = self.hero.weapon_skills[skill].skill;
        self.hero.weapon_skills[skill].skill = P_EXPERT.into();
        self.perform_spell(spell, false, 0);
        self.hero.weapon_skills[skill].skill = expertise;
    }

    /// C: artifact.c:invoke_blinding_ray()
    fn invoke_blinding_ray(&mut self, object: ObjectId) -> CommandResult {
        if !self.get_direction(None) {
            return self.invoke_nowhere(object);
        }
        if self.hero.dx != 0 || self.hero.dy != 0 {
            self.camera_flashes(object);
        } else if self.hero.dz != 0 {
            // Up or down lights this map spot; litroom() itself gives no
            // feedback for Sunsword's effect.
            self.light_room(true, Some(object));
            let here = self.hero.position;
            let lit = self.level.cell(here).expect("the hero is on the map").lit;
            self.print_message(
                if !self.hero.blind() && lit && !self.level.was_lit_at(here) {
                    "It is lit here now."
                } else {
                    NOTHING_SEEMS_TO_HAPPEN
                },
            );
        } else {
            let vulnerable = self.hero.current_species == PM_GREMLIN;
            let o = self.objects.get(object);
            let damage = match (o.blessed, o.cursed) {
                (true, _) => 15,
                (_, true) => 5,
                _ => 10,
            };
            if vulnerable {
                // Could be fatal if Unchanging.
                self.light_hurts_gremlin_hero(true, 2 * damage);
            }
            let duration = damage + self.rng.roll(damage);
            if !self.flash_burn(duration.into(), false) && !vulnerable {
                self.print_message(NOTHING_SEEMS_TO_HAPPEN);
            }
        }
        CommandResult::TIME
    }

    /// Whether the hero, who floats, would come down if they dropped `object`,
    /// which they invoked.
    /// C: artifact.c:finesse_ahriman()
    /// C: artifact.c:artifact_has_invprop()
    pub(crate) fn object_keeps_hero_afloat(&mut self, object: ObjectId) -> bool {
        if !self.hero.levitation()
            || !self.objects.is_artifact(object)
            || self
                .objects
                .artifact_entry(&self.catalog, object)
                .invoke_property
                != LEVITATION
            || !self.hero.properties[LEVITATION].extrinsic.contains(W_ARTI)
        {
            return false;
        }
        let saved = self.hero.properties[LEVITATION];
        let p = &mut self.hero.properties[LEVITATION];
        p.intrinsic &= !(I_SPECIAL | TIMEOUT);
        p.extrinsic &= !W_ARTI;
        let comes_down = !self.hero.levitation();
        self.hero.properties[LEVITATION] = saved;
        comes_down
    }

    /// The artifacts that the hero carries and that could keep them afloat
    /// need a rest, as they come down on purpose.
    /// C: do.c:dodown()
    /// C: artifact.c:artifact_has_invprop()
    pub(crate) fn tire_floating_artifacts(&mut self) {
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.is_artifact(object)
                && self
                    .objects
                    .artifact_entry(&self.catalog, object)
                    .invoke_property
                    == LEVITATION
            {
                let rest = i64::from(self.hero.random_around(&mut self.rng, 100));
                let moves = self.clock.moves;
                let o = self.objects.get_mut(object);
                o.age = o.age.max(moves) + rest;
            }
        }
    }

    /// The Master Key of Thievery, wielded bare-handed, warns of traps.
    /// C: artifact.c:mkot_trap_warn()
    /// C: artifact.c:count_surround_traps()
    pub(crate) fn master_key_trap_warning(&mut self) {
        const HEAT: [&str; 7] = [
            "cool",
            "slightly warm",
            "warm",
            "very warm",
            "hot",
            "very hot",
            "like fire",
        ];
        let mut traps = 0i32;
        if self.hero_extras.worn.gloves.is_none()
            && self
                .hero_extras
                .wields_artifact(&self.objects, ART_MASTER_KEY_OF_THIEVERY)
        {
            let here = self.hero.position;
            for x in here.x - 1..=here.x + 1 {
                for y in here.y - 1..=here.y + 1 {
                    traps += i32::from(
                        crate::dungeon::level::is_on_map(x, y) && self.hidden_trap_at(x, y),
                    );
                }
            }
            if traps != self.context.loop_state.master_key_trap_warn_count {
                let heat = HEAT[(traps as usize).min(HEAT.len() - 1)];
                let end = if traps > 3 { '!' } else { '.' };
                self.print_message_the(&format!("Key feels {heat}{end}"));
            }
        }
        self.context.loop_state.master_key_trap_warn_count = traps;
    }

    /// Whether there is a trap at (`x`, `y`), or in its door or a box, that the
    /// map does not show.
    /// C: artifact.c:count_surround_traps()
    fn hidden_trap_at(&self, x: i16, y: i16) -> bool {
        use crate::dungeon::level::D_TRAPPED;
        let at = nethack_data::support::coord::Coord { x, y };
        if crate::display::glyph_is_trap(self.glyph_at(x, y)) {
            return false;
        }
        self.level.trap_at(at).is_some()
            || (self.level.terrain_at(x, y) == crate::dungeon::level::Terrain::Door
                && self
                    .level
                    .cell(at)
                    .expect("the caller checks is_on_map()")
                    .door_flags
                    & D_TRAPPED
                    != 0)
            || self
                .objects
                .next_here_chain(self.level.objects_at[crate::dungeon::level::cell_index(x, y)])
                .into_iter()
                .any(|o| {
                    let o = self.objects.get(o);
                    is_container(o.kind) && o.trapped
                })
    }
}

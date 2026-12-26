// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from apply.c, mhitu.c, cmd.c and zap.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! What the hero's tools do to monsters: leashes, magic whistles,
//! stethoscopes, mirrors and cameras.
//!
//! C: apply.c

use crate::command::CommandResult;
use crate::dungeon::level::is_on_map;
use crate::dungeon::teleport::{RLOC_MSG, RLOC_NOMSG, RLOC_NONE};
use crate::game::HeroExtras;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::monster::death::XKILL_NOMSG;
use crate::monster::movement::TrapResult;
use crate::object::ObjectStore;
use crate::object::names::grammar::capitalized;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// The most pets on leashes at a time.
/// C: MAXLEASHED
const MOST_LEASHED: usize = 2;

/// The word for `count` creatures, from two up.
/// C macro: apply.c:HowMany()
fn how_many(count: i32) -> &'static str {
    match count {
        2 => "two",
        3 => "three",
        4 => "four",
        5..=7 => "several",
        _ => "many",
    }
}

impl Game {
    /// Takes leash `leash` off the pet it is on.
    /// C: apply.c:o_unleash()
    pub(crate) fn release_leash(&mut self, leash: ObjectId) {
        let id = self.objects.get(leash).corpse_species as u32;
        let pet = self
            .monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&m| self.monsters.get(m).id == id);
        if let Some(pet) = pet {
            self.monsters.get_mut(pet).leashed = false;
        }
        self.objects.get_mut(leash).corpse_species = 0;
        self.update_inventory();
    }

    /// The hero's leashes come off, with a message, as when swallowed.
    /// C: mhitu.c:gulpmu()
    pub(crate) fn leashes_snap_loose(&mut self) {
        let count = self.hero_extras.leashes_in_use(&self.objects).len();
        if count > 0 {
            self.print_message_the(if count > 1 {
                "leashes snap loose."
            } else {
                "leash snaps loose."
            });
            self.unleash_all();
        }
    }

    /// Whether a pet on a leash keeps the hero from going.
    /// C: apply.c:next_to_u(), negated
    /// C: apply.c:mleashed_next2u()
    pub(crate) fn leashed_pet_is_away(&mut self) -> bool {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead() || !m.leashed {
                continue;
            }
            let (x, y) = (m.position.x, m.position.y);
            if self.hero.distance_to(x, y) > 2 {
                self.move_monster_next_to_with(monster, RLOC_NOMSG);
            }
            let m = self.monsters.get(monster);
            let (x, y, id) = (m.position.x, m.position.y, m.id);
            if self.hero.distance_to(x, y) > 2 {
                let leash = self
                    .hero_extras
                    .leashes_in_use(&self.objects)
                    .into_iter()
                    .find(|&o| self.objects.get(o).corpse_species as u32 == id);
                if leash.is_some_and(|o| self.objects.get(o).cursed) {
                    return true;
                }
                self.monsters.get_mut(monster).leashed = false;
                if let Some(leash) = leash {
                    self.objects.get_mut(leash).corpse_species = 0;
                    self.update_inventory();
                }
                self.you_feel(
                    if self.hero_extras.leashes_in_use(&self.objects).len() > 1 {
                        "a leash go slack."
                    } else {
                        "the leash go slack."
                    },
                );
            }
        }
        // No pack mules for the Amulet.
        self.hero
            .steed
            .is_some_and(|steed| self.monsters.monster_has_amulet(&self.objects, steed))
    }

    /// The hero has moved from `at`, which may pull on leashes.
    /// C: apply.c:check_leash()
    pub(crate) fn pull_on_leashes(&mut self, at: Coord) {
        let Coord { x, y } = at;
        for leash in self.hero_extras.leashes_in_use(&self.objects) {
            let id = self.objects.get(leash).corpse_species as u32;
            let pet = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&m| !self.monsters.get(m).is_dead() && self.monsters.get(m).id == id);
            let Some(pet) = pet else {
                self.impossible("leash in use isn't attached to anything?");
                self.objects.get_mut(leash).corpse_species = 0;
                continue;
            };
            let m = self.monsters.get(pet);
            let at = m.position;
            let before = nethack_data::support::util::distance_squared(Coord { x, y }, at);
            if self.hero.distance_to(at.x, at.y) <= before
                || !self.hero.is_farther_than(at.x, at.y, 3)
            {
                continue; // Still close enough.
            }
            let too_far = self.hero.is_farther_than(at.x, at.y, 5);
            let t = self.monsters.monster_type_of(&self.catalog, pet);
            if self.objects.get(leash).cursed && !t.breathless() {
                let dies = too_far || {
                    let loss = self.rng.roll(2);
                    let m = self.monsters.get_mut(pet);
                    m.hit_points -= loss;
                    m.hit_points <= 0
                };
                if dies {
                    let kills = self.hero.conduct.kills;
                    let name = self.monster_name(pet);
                    self.your(&format!("leash chokes {name} to death!"));
                    // The hero might not have intended to kill the pet, but
                    // that's the result of their actions.
                    self.hero_kills_monster(pet, XKILL_NOMSG);
                    if !self.monsters.get(pet).is_dead() {
                        self.hero.conduct.kills = kills;
                    }
                } else {
                    let name = self.monster_name_upper(pet);
                    self.print_monster_message(
                        Some(pet),
                        &format!("{name} is choked by the leash!"),
                    );
                    // Tameness eventually drops to 1 here (never 0).
                    let tameness = i32::from(self.monsters.get(pet).tameness);
                    if tameness != 0 && self.rng.below(tameness) != 0 {
                        self.monsters.get_mut(pet).tameness -= 1;
                    }
                }
            } else if too_far {
                let name = self.monster_name_upper(pet);
                let whose = crate::object::names::grammar::possessive(&name);
                self.print_message(&format!("{whose} leash snaps loose!"));
                self.unleash_monster(pet, false);
            } else {
                self.you("pull on the leash.");
                if t.sound != MS_SILENT {
                    match self.rng.below(3) {
                        0 => self.monster_growls(pet),
                        1 => self.pet_yelps(pet),
                        _ => self.pet_whimpers(pet),
                    }
                }
            }
        }
    }

    /// The hero applies `leash`.
    /// C: apply.c:use_leash()
    /// C: cmd.c:get_adjacent_loc()
    pub(super) fn use_leash(&mut self, leash: ObjectId) -> CommandResult {
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let name = self.monster_name_never_it(engulfer);
            let id = self.monsters.get(engulfer).id;
            let on = self.objects.get(leash).corpse_species;
            self.you_cant(&if on == 0 {
                format!("leash {name} from inside.")
            } else if on as u32 == id {
                format!("unleash {name} from inside.")
            } else {
                format!("unleash anything from inside {name}.")
            });
            return CommandResult::OK;
        }
        if !self.objects.leash_in_use(leash)
            && self.hero_extras.leashes_in_use(&self.objects).len() >= MOST_LEASHED
        {
            self.you("cannot leash any more pets.");
            return CommandResult::OK;
        }
        if !self.get_direction(None) {
            self.print_message("Never mind.");
            return CommandResult::OK;
        }
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        if !is_on_map(x, y) {
            return CommandResult::OK;
        }
        if self.hero.is_at(x, y) {
            if let Some(steed) = self.hero.steed.filter(|_| self.hero.dz > 0) {
                self.use_leash_on(leash, steed, x, y);
                return CommandResult::TIME;
            }
            self.print_message("Leash yourself?  Very funny...");
            return CommandResult::OK;
        }
        let Some(monster) = self.level.monster_at_position(x, y) else {
            self.print_message("There is no creature there.");
            self.unmap_invisible(x, y);
            return CommandResult::TIME;
        };
        self.use_leash_on(leash, monster, x, y);
        CommandResult::TIME
    }

    /// The hero puts `leash` on `monster` at (`x`, `y`), or takes it off.
    /// C: apply.c:use_leash_core()
    /// C: apply.c:leashable()
    fn use_leash_on(&mut self, leash: ObjectId, monster: MonsterId, x: i16, y: i16) {
        let spotted = self.can_spot_monster(monster);
        let your = if spotted { "your " } else { "" };
        let on = self.objects.get(leash).corpse_species;
        let shown = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
        let m = self.monsters.get(monster);
        let (id, at, species) = (m.id, (m.position.x, m.position.y), m.species);
        if !spotted && !crate::display::glyph_is_invisible(shown) {
            // For the unleash case, we don't verify whether this unseen monster
            // is the creature attached to the current leash.
            let un = if on != 0 { "un" } else { "" };
            self.you(&format!("fail to {un}leash something."));
            self.map_invisible(x, y);
        } else if self.monsters.get(monster).tameness == 0 {
            let name = self.monster_name_upper(monster);
            let is = if on == 0 { "cannot be" } else { "is not" };
            self.print_message(&format!("{name} {is} leashed!"));
        } else if on == 0 {
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if self.monsters.get(monster).leashed {
                let name = if spotted {
                    self.monster_name_called(monster)
                } else {
                    "creature".to_owned()
                };
                self.print_message(&format!("This {name} is already leashed."));
            } else if t.unsolid() {
                self.print_message("The leash would just fall off.");
            } else if t.has_no_limbs() && !t.has_head() {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} has no extremities the leash would fit."));
            } else if species == PM_LONG_WORM {
                let mut name = self.monster_name_called(monster);
                if at != (x, y) {
                    name = format!("{} tail", crate::object::names::grammar::possessive(&name));
                }
                self.print_message(&format!("The leash won't fit onto {your}{name}."));
            } else {
                let name = self.monster_name_called(monster);
                self.you(&format!("slip the leash around {your}{name}."));
                let m = self.monsters.get_mut(monster);
                m.leashed = true;
                m.sleeping = false;
                self.objects.get_mut(leash).corpse_species = id as i32;
                self.update_inventory();
            }
        } else if on as u32 != id {
            self.print_message("This leash is not attached to that creature.");
        } else if self.objects.get(leash).cursed {
            self.print_message_the("leash would not come off!");
            self.set_buc_known(leash, true);
        } else {
            self.monsters.get_mut(monster).leashed = false;
            self.objects.get_mut(leash).corpse_species = 0;
            self.update_inventory();
            let name = self.monster_name_called(monster);
            self.you(&format!("remove the leash from {your}{name}."));
        }
    }

    /// Magic whistle `whistle` brings the hero's pets.
    /// C: apply.c:magic_whistled()
    pub(super) fn whistle_brings_pets(&mut self, whistle: ObjectId) {
        /// C: PLNMSG_enum, no specific message.
        const NO_MESSAGE: i32 = 12;
        // Stasis prevents magic-whistling.
        if self.level.stasis_until >= self.clock.moves {
            return;
        }
        let kind = self.objects.get(whistle).kind;
        let discovered = self.catalog.object_types.types[kind.index()].name_known;
        let (mut shift, mut appear, mut disappear, mut trapped) = (0, 0, 0, 0);
        let (mut shifts, mut appears, mut disappears) =
            (String::new(), String::new(), String::new());
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if !self.monsters.contains(monster) {
                continue;
            }
            let m = self.monsters.get(monster);
            if m.is_dead() || m.tameness == 0 || self.hero.steed == Some(monster) {
                continue;
            }
            let (x, y) = (m.position.x, m.position.y);
            if m.trapped {
                self.monsters.get_mut(monster).trapped = false;
                self.fill_pit(x, y);
            }
            let seen = self.can_spot_monster(monster);
            // Get the name before it moves; it might disappear.
            let mut name = if seen {
                self.monster_name_your(monster)
            } else {
                String::new()
            };
            // A mimic must be revealed before we know whether it actually
            // moves because line-of-sight may change.
            if self.monsters.get(monster).appearance_kind() != APPEARANCE_NOTHING {
                self.reveal_mimic(monster);
            }
            let flags = if discovered { RLOC_NONE } else { RLOC_MSG };
            self.move_monster_next_to_with(monster, flags);
            let m = self.monsters.get(monster);
            let to = (m.position.x, m.position.y);
            if to == (x, y) {
                continue;
            }
            if self.monsters.get(monster).undetected {
                self.monsters.get_mut(monster).undetected = false;
                self.update_location(to.0, to.1);
            }
            self.options.instance_flags.last_msg = NO_MESSAGE;
            if self.trigger_monster_trap(monster, 0) == TrapResult::Killed {
                self.hero.change_luck(-1);
            }
            if self.options.instance_flags.last_msg != NO_MESSAGE {
                trapped += 1;
                continue;
            }
            let sees = !self.monsters.get(monster).is_dead() && self.can_spot_monster(monster);
            if sees {
                name = self.monster_name_your(monster);
                if seen {
                    shift += 1;
                    if shift == 1 {
                        shifts = format!("{name} shifts location");
                    }
                } else {
                    appear += 1;
                    if appear == 1 {
                        appears = format!("{name} appears");
                    }
                }
            } else if seen {
                disappear += 1;
                if disappear == 1 {
                    disappears = format!("{name} disappears");
                }
            }
        }
        if !discovered {
            // If the only noticeable change was pets disappearing, the whistle
            // won't become discovered.
            if shift + appear + trapped > 0 {
                self.make_known(kind);
            }
            return;
        }
        // One cumulative message.
        let mut text = String::new();
        if shift > 0 {
            if shift > 1 {
                shifts = format!("{} creatures shift locations", how_many(shift));
            }
            text = capitalized(shifts);
        }
        if appear > 0 {
            if appear > 1 {
                let what = match shift {
                    0 => "creatures",
                    1 => "other creatures",
                    _ => "others",
                };
                appears = format!("{} {what} appear", how_many(appear));
            }
            if shift == 0 {
                text = capitalized(appears);
            } else {
                let and = if disappear != 0 { "," } else { " and" };
                text.push_str(&format!("{and} {appears}"));
            }
        }
        if disappear > 0 {
            if disappear > 1 {
                let what = if shift == 0 && appear == 0 {
                    "creatures"
                } else if shift < 2 && appear < 2 {
                    "other creatures"
                } else {
                    "others"
                };
                disappears = format!("{} {what} disappear", how_many(disappear));
            }
            if shift + appear == 0 {
                text = capitalized(disappears);
            } else {
                let comma = if shift != 0 && appear != 0 { "," } else { "" };
                text.push_str(&format!("{comma} and {disappears}"));
            }
        }
        if !text.is_empty() {
            self.print_message(&format!("{text}."));
        }
    }

    /// The hero listens to `monster` at (`x`, `y`) with a stethoscope.
    /// C: apply.c:use_stethoscope()
    pub(super) fn listen_to_monster(&mut self, monster: MonsterId, x: i16, y: i16) {
        use crate::monster::names::{
            Article, SUPPRESS_INVISIBLE, SUPPRESS_IT, SUPPRESS_MAPPEARANCE,
        };
        // A stethoscope reveals the true form; the disguise is dropped below.
        let suppress = SUPPRESS_IT | SUPPRESS_INVISIBLE | SUPPRESS_MAPPEARANCE;
        let name = self.monster_name_with(monster, Article::A, None, suppress, false);
        self.context.projectile_position = Coord { x, y };
        let m = self.monsters.get(monster);
        let at = (m.position.x, m.position.y);
        let (pose, appearance, female) = (m.appearance_kind(), m.appearance, m.female);
        let undetected = m.undetected;
        self.context.not_on_head = at != (x, y);
        if undetected {
            if !self.can_spot_monster(monster) {
                self.print_message(&format!("There is {name} hidden there."));
            }
            self.monsters.get_mut(monster).undetected = false;
            self.update_location(at.0, at.1);
        } else if appearance != 0 {
            let mut plural = false;
            let what = match pose {
                APPEARANCE_OBJECT => {
                    let kind = ObjectTypeId(appearance as i16);
                    let t = &self.catalog.object_types.types[kind.index()];
                    plural = kind == LENSES
                        || (t.class == ARMOR_CLASS && [ARM_BOOTS, ARM_GLOVES].contains(&t.subtype));
                    // A mimicked fruit has its own name.
                    let fruit = self
                        .monsters
                        .get(monster)
                        .extensions
                        .as_ref()
                        .map(|x| x.corpse_species)
                        .filter(|&f| kind == SLIME_MOLD && f != i32::from(NON_PM.0));
                    match fruit {
                        Some(fruit) => {
                            // Made by hand: a real one would draw its id.
                            let shown = self.objects.insert(crate::object::Object {
                                id: u32::MAX,
                                kind,
                                class: FOOD_CLASS,
                                quantity: 1,
                                special: fruit as i8,
                                ..Default::default()
                            });
                            let what = self.simple_object_names(shown);
                            self.objects.remove(shown);
                            what
                        }
                        None => self.catalog.simple_type_name(&self.hero_extras, kind),
                    }
                }
                APPEARANCE_MONSTER => {
                    // Ignore hallucination here.
                    let t = &self.catalog.monster_types[appearance as usize];
                    crate::monster::names::species_name(t, female).to_owned()
                }
                APPEARANCE_FURNITURE => nethack_data::tables::DEFSYMS[appearance as usize]
                    .explanation
                    .unwrap_or_default()
                    .to_owned(),
                _ => "thing".to_owned(),
            };
            self.reveal_mimic(monster);
            let (that, is) = if plural {
                ("Those", "are")
            } else {
                ("That", "is")
            };
            self.print_message(&format!("{that} {what} {is} really {name}."));
        } else if self.flags.verbose && !self.can_spot_monster(monster) {
            self.print_message(&format!("There is {name} there."));
        }
        self.report_monster_status(monster);
        if !self.can_spot_monster(monster) {
            self.map_invisible(x, y);
        }
    }

    /// The first monster that a beam of no substance reaches from the hero, and
    /// that could see it: it must be visible or see the invisible.
    /// C: zap.c:bhit(), for INVIS_BEAM
    fn first_monster_in_line(&mut self) -> Option<MonsterId> {
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let (mut x, mut y) = (self.hero.position.x, self.hero.position.y);
        for _ in 0..crate::dungeon::level::COLNO {
            x += dx;
            y += dy;
            if !is_on_map(x, y) {
                return None;
            }
            self.context.projectile_position = Coord { x, y };
            if let Some(monster) = self.level.monster_at_position(x, y) {
                let m = self.monsters.get(monster);
                self.context.not_on_head = m.position != (Coord { x, y });
                if !m.invisible
                    || self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .perceives()
                {
                    return Some(monster);
                }
            }
            if self.level.terrain_at(x, y).is_obstructed() || self.level.closed_door(x, y) {
                return None;
            }
        }
        None
    }

    /// The hero holds `mirror`, called `name`, up to a monster in the direction
    /// chosen.
    /// C: apply.c:use_mirror()
    pub(super) fn mirror_faces_monster(&mut self, mirror: ObjectId, name: &str) {
        let invisible_mirror = self.hero.invisible();
        let Some(monster) = self.first_monster_in_line() else {
            return;
        };
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !t.has_eyes() || self.context.not_on_head {
            return;
        }
        let seen = self.can_see_monster(monster);
        // Ways to directly see monster.
        let how = if seen {
            self.how_monster_seen(monster)
                & (crate::display::vision::MONSEEN_NORMAL
                    | crate::display::vision::MONSEEN_SEEINVIS
                    | crate::display::vision::MONSEEN_INFRAVIS)
        } else {
            0
        };
        let m = self.monsters.get(monster).clone();
        let perceives = !m.invisible || t.perceives();
        let able = !m.cancelled && perceives;
        let species = m.species;
        let tell = |g: &mut Self, what: &str| {
            if seen {
                let who = g.monster_name_upper(monster);
                g.print_message(&format!("{who} {what}"));
            }
        };
        if m.sleeping {
            tell(self, &format!("is too tired to look at your {name}."));
        } else if !m.can_see {
            tell(self, "can't see anything right now.");
        } else if invisible_mirror && !t.perceives() {
            tell(self, &format!("fails to notice your {name}."));
        } else if how == crate::display::vision::MONSEEN_INFRAVIS {
            // Infravision doesn't produce an image in the mirror.
            let who = self.monster_name_upper(monster);
            let far = Some("too far away to see");
            let is = self.monster_verb_itself(monster, &who, "are", far);
            self.print_message(&format!("{is} in the dark."));
        } else if t.symbol == S_VAMPIRE || t.symbol == S_GHOST || m.is_vampire_shapeshifter() {
            tell(self, "doesn't have a reflection.");
        } else if able && species == PM_MEDUSA {
            if self.monster_reflects(monster) {
                self.report_reflection(monster, "The gaze is reflected away by ", "!");
                return;
            }
            tell(self, "is turned to stone!");
            self.context.death_state.stoned = true;
            self.hero_killed(monster);
        } else if able && species == PM_FLOATING_EYE {
            let sides = i32::from(t.attacks[0].dice_sides);
            let mut turns = self.rng.dice(i32::from(m.level), sides);
            if self.rng.below(4) == 0 {
                turns = 120;
            }
            if seen {
                tell(self, "is frozen by its reflection.");
            } else {
                self.you_hear("something stop moving.");
            }
            let frozen = i32::from(self.monsters.get(monster).frozen_timeout);
            self.monsters.paralyze_monster(monster, frozen + turns);
        } else if able && species == PM_UMBER_HULK {
            tell(self, "confuses itself!");
            self.monsters.get_mut(monster).confused = true;
        } else if able && (t.symbol == S_NYMPH || species == PM_AMOROUS_DEMON) {
            if seen {
                let who = self.monster_name_upper(monster);
                let admires = self.monster_verb_itself(monster, &who, "admire", None);
                self.print_message(&format!("{admires} in your {name}."));
                let she = capitalized(self.monster_he(monster).to_owned());
                self.print_message(&format!("{she} takes it!"));
            } else {
                self.print_message(&format!("It steals your {name}!"));
            }
            self.set_not_worn(Some(mirror)); // In case it was wielded.
            self.remove_from_inventory(mirror);
            self.monster_pick_up(monster, mirror);
            if !self.teleport_restricted(monster) {
                self.relocate_monster_with(monster, RLOC_MSG);
            }
        } else if !t.is_unicorn()
            && !t.humanoid()
            && !t.is_demon()
            && perceives
            && self.rng.below(5) != 0
        {
            if m.frozen_timeout != 0 {
                if seen {
                    let who = self.monster_name(monster);
                    self.you(&format!("discern no obvious reaction from {who}."));
                } else {
                    self.you_feel("a bit silly gesturing the mirror in that direction.");
                }
            } else {
                tell(self, "is frightened by its reflection.");
                let turns = self.rng.dice(2, 4);
                self.monster_flees(monster, turns, false, false);
            }
        } else if !self.hero.blind() && (!m.invisible || self.hero.see_invisible()) {
            let who = self.monster_name_upper(monster);
            let his = self.monster_his(monster);
            self.print_message(&if perceives {
                format!("{who} ignores {his} reflection.")
            } else {
                format!("{who} doesn't seem to notice {his} reflection.")
            });
        }
    }

    /// The flash of `camera`, or of an artifact, goes off in the direction
    /// chosen.
    /// C: apply.c:do_blinding_ray()
    /// C: zap.c:bhit(), for FLASHED_LIGHT
    pub(crate) fn camera_flashes(&mut self, camera: ObjectId) {
        use crate::display::{DISP_BEAM, DISP_END};
        let glyph = self.topology.map_symbol_glyph(&self.hero, S_flashbeam);
        self.temporary_glyph_at(DISP_BEAM, glyph as i16);
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let hero = self.hero.position;
        // The flash comes from the hero, not from where the camera was.
        let c = self.objects.get_mut(camera);
        c.position = Coord {
            x: hero.x,
            y: hero.y,
        };
        let Coord { mut x, mut y } = hero;
        let mut target = None;
        for _ in 0..crate::dungeon::level::COLNO {
            x += dx;
            y += dy;
            if !is_on_map(x, y) {
                break;
            }
            self.context.projectile_position = Coord { x, y };
            if !self.hero.blind() {
                self.show_transient_light(Coord { x, y });
            }
            // A mimic posing as an object seems not to be there.
            let monster = self
                .level
                .monster_at_position(x, y)
                .filter(|&m| self.monsters.get(m).appearance_kind() != APPEARANCE_OBJECT);
            if let Some(monster) = monster {
                let m = self.monsters.get(monster);
                self.context.not_on_head = m.position != (Coord { x, y });
                if !m.invisible {
                    target = Some(monster);
                    break;
                }
                // The flash passes through an invisible monster.
                self.flash_hits_monster(monster, camera);
            }
            if self.level.terrain_at(x, y).is_obstructed() || self.level.closed_door(x, y) {
                break;
            }
            let shown = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
            if crate::display::glyph_is_invisible(shown)
                && self.display.vision.can_see_location(x, y)
            {
                self.unmap_object(x, y);
                self.update_location(x, y);
            }
            self.temporary_glyph_at(x, y);
            self.window.delay_output();
        }
        self.temporary_glyph_at(DISP_END, 0);
        if let Some(monster) = target {
            self.flash_hits_monster(monster, camera);
            if self.objects.get(camera).kind == EXPENSIVE_CAMERA {
                self.see_monster_close_up(monster, true);
            }
        }
        self.transient_light_cleanup();
    }
}

impl HeroExtras {
    /// The leashes that the hero has in use.
    /// C: apply.c:number_leashed()
    pub(crate) fn leashes_in_use(&self, objects: &ObjectStore) -> Vec<ObjectId> {
        objects
            .object_chain(self.inventory)
            .into_iter()
            .filter(|&o| objects.get(o).kind == LEASH && objects.leash_in_use(o))
            .collect()
    }
}

impl ObjectStore {
    /// Leash `leash` is in use: C's `leashmon` is not 0.
    fn leash_in_use(&self, leash: ObjectId) -> bool {
        self.get(leash).corpse_species != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's HowMany() in apply.c, from two up: "two", "three", "four",
    /// "several" to seven, then "many".
    #[test]
    fn counts_of_creatures_are_words() {
        for (count, word) in [
            (2, "two"),
            (3, "three"),
            (4, "four"),
            (5, "several"),
            (7, "several"),
            (8, "many"),
            (100, "many"),
        ] {
            assert_eq!(how_many(count), word, "{count}");
        }
    }
}

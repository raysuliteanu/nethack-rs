// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from dog.c, mon.c and invent.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! The starting pet (`dog.c`), with the parts of `mon.c` and `invent.c`
//! that placing it reaches.
//!
//! C: dog.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::tables::ids::*;

/// What a monster poses as.
/// C: M_AP_NOTHING, M_AP_MONSTER
const APPEARANCE_NOTHING: u8 = 0;
const APPEARANCE_MONSTER: u8 = 3;

/// What the hero's conduct records. Each counts how often the hero did it.
/// C: struct u_conduct
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Conduct {
    pub unvegetarian: i64,
    pub unvegan: i64,
    pub food: i64,
    pub gnostic: i64,
    /// C: u.uconduct.weaphit
    pub weapon_hits: i64,
    /// C: u.uconduct.killer
    pub kills: i64,
    pub literate: i64,
    /// C: u.uconduct.polypiles
    pub polymorphed_objects: i64,
    /// C: u.uconduct.polyselfs
    pub polymorphed_self: i64,
    pub wishes: i64,
    /// C: u.uconduct.wisharti
    pub artifact_wishes: i64,
    pub hf_reserved1: i64,
    /// C: u.uconduct.sokocheat
    pub sokoban_cheats: i64,
    pub pets: i64,
    pub reserved1: i64,
    pub reserved2: i64,
    pub reserved3: i64,
    pub reserved4: i64,
}

impl Game {
    /// The starting pet's type: the role's, the player's choice, or a
    /// kitten or little dog at random.
    /// C: dog.c:pet_type()
    fn pet_type(&mut self) -> i16 {
        if self.role.pet_species != NON_PM {
            self.role.pet_species
        } else if self.preferred_pet == b'c' {
            PM_KITTEN
        } else if self.preferred_pet == b'd' {
            PM_LITTLE_DOG
        } else if self.rng.below(2) != 0 {
            PM_KITTEN
        } else {
            PM_LITTLE_DOG
        }
    }

    /// Makes the hero's starting pet next to the hero, named and tame.
    /// C: dog.c:makedog()
    pub fn make_starting_pet(&mut self) -> Option<MonsterId> {
        if self.preferred_pet == b'n' {
            self.action_context.starting_pet_species = i32::from(NON_PM);
            return None;
        }
        let pet_type = self.pet_type();
        self.action_context.starting_pet_species = i32::from(pet_type);
        let mut pet_name = match pet_type {
            PM_LITTLE_DOG => self.dog_name.clone(),
            PM_KITTEN => self.cat_name.clone(),
            PM_PONY => self.horse_name.clone(),
            _ => String::new(),
        };
        if pet_name.is_empty() && pet_type == PM_LITTLE_DOG {
            let role = self.role.species;
            if role == PM_CAVE_DWELLER {
                pet_name = "Slasher".to_owned();
            }
            if role == PM_SAMURAI {
                pet_name = "Hachi".to_owned();
            }
            if role == PM_BARBARIAN {
                pet_name = "Idefix".to_owned();
            }
            if role == PM_RANGER {
                pet_name = "Sirius".to_owned();
            }
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let monster = self.make_monster(Some(pet_type), hero_x, hero_y, MM_EDOG | NO_MINVENT)?;

        if self.action_context.starting_pet_id == 0 {
            self.action_context.starting_pet_id = self.monsters.get(monster).id;
            if !self.hero.roleplay.pauper && pet_type == PM_PONY {
                self.put_saddle_on_monster(None, monster);
            }
            let m = self.monsters.get(monster);
            self.projectile_position = crate::dungeon::level::Coord { x: m.x, y: m.y };
            self.not_on_head = false;
            let photo = self.carrying(EXPENSIVE_CAMERA).is_some();
            self.see_monster_close_up(monster, photo);
        } else {
            panic!("makedog() when startingpet_mid is already non-zero?");
        }

        let used = self.pet_name_used;
        self.pet_name_used += 1;
        if used == 0 && !pet_name.is_empty() {
            self.name_monster(monster, &pet_name);
        }
        self.init_pet_memory(monster, true);
        Some(monster)
    }

    /// What kind of familiar figurine `object`, or without one the spell,
    /// makes.
    /// C: dog.c:pick_familiar_pm()
    fn pick_familiar_species(&mut self, object: Option<ObjectId>, quietly: bool) -> Option<i16> {
        if let Some(object) = object {
            let species = self.objects.get(object).corpse_species as i16;
            // Activating a figurine provides one way to exceed the maximum
            // number of the target critter created, unless it has a special
            // limit (erinys, Nazgul).
            let extinct = u16::from(self.monster_vitals[species as usize].flags) & G_EXTINCT != 0;
            if extinct && matches!(species, PM_NAZGUL | PM_ERINYS) {
                if !quietly {
                    self.print_message("... into a pile of dust.");
                }
                return None;
            }
            return Some(species);
        }
        if self.rng.below(3) == 0 {
            return Some(self.pet_type());
        }
        let skill = self.spell_skill_type(SPE_CREATE_FAMILIAR);
        let max = 3 * i32::from(self.skill_level(skill));
        let species = self.random_species_adjusted(0, max);
        if species.is_none() && !quietly {
            self.print_message("There seems to be nothing available for a familiar.");
        }
        species
    }

    /// Figurine `object`, or a spell, makes a monster at (`x`, `y`) that is
    /// probably a pet.
    /// C: dog.c:make_familiar()
    pub(crate) fn make_familiar(
        &mut self,
        object: Option<ObjectId>,
        x: i16,
        y: i16,
        quietly: bool,
    ) -> Option<MonsterId> {
        let mut made = None;
        for _ in 0..100 {
            let species = self.pick_familiar_species(object, quietly)?;
            // The same as corpses' and statues' (C `CORPSTAT_*`).
            let gender = match object.map(|o| self.objects.get(o).special & 0x03) {
                Some(1) => MM_FEMALE,
                Some(2) => MM_MALE,
                _ => 0,
            };
            let flags = MM_EDOG | MM_IGNOREWATER | NO_MINVENT | MM_NOMSG | gender;
            made = self.make_monster(Some(species), x, y, flags);
            if object.is_some() {
                if let Some(monster) = made {
                    // An Angel may be made as a minion of random allegiance,
                    // which is not wanted in case it becomes a pet.
                    self.monsters.get_mut(monster).is_minion = false;
                } else if !quietly {
                    // It has been genocided or the target spot is occupied.
                    self.print_message_the("figurine writhes and then shatters into pieces!");
                }
                break;
            }
            if made.is_some() {
                break;
            }
        }
        let monster = made?;
        let m = self.monsters.get(monster);
        if self.is_pool(m.x, m.y) && self.monster_in_liquid(monster) {
            return None;
        }
        let mut tame = true;
        if let Some(object) = object {
            // The resulting monster might not become a pet: 0 tame, 1
            // peaceful, 2 hostile.
            let mut chance = self.rng.below(10);
            let o = self.objects.get(object);
            let name = o.given_name().map(str::to_owned);
            if chance > 2 {
                chance = match (o.blessed, o.cursed) {
                    (true, _) => 0,
                    (_, false) => 1,
                    _ => 2,
                };
            }
            tame = chance == 0;
            if chance == 2 {
                if !quietly {
                    self.you("get a bad feeling about this.");
                }
                self.monsters.get_mut(monster).peaceful = false;
                self.set_malign(monster);
            }
            // If figurine has been named, give same name to the monster.
            if let Some(name) = name {
                self.name_monster(monster, &name);
            }
        }
        if tame {
            self.init_pet_memory(monster, true);
        }
        self.monsters.get_mut(monster).sleeping = false;
        self.set_malign(monster); // More alignment changes.
        let m = self.monsters.get(monster);
        let (x, y, is_pet) = (m.x, m.y, m.tameness != 0);
        self.update_location(x, y);
        // Must wield weapon immediately since pets will otherwise drop it.
        if is_pet && self.monster_type_of(monster).has_attack_type(AT_WEAP) {
            self.monsters.get_mut(monster).weapon_check = crate::monster::movement::NEED_HTH_WEAPON;
            self.monster_wields_item(monster);
        }
        Some(monster)
    }

    /// Makes `monster` a tame pet; with `everything`, also resets what it
    /// has learned.
    /// C: dog.c:initedog()
    pub(crate) fn init_pet_memory(&mut self, monster: MonsterId, everything: bool) {
        let min_hungry_time = self.moves + 1000;
        let domestic = self.monster_type_of(monster).is_domestic();
        let min_tameness = if domestic { 10 } else { 5 };
        let m = self.monsters.get_mut(monster);
        m.tameness = m.tameness.max(min_tameness);
        m.peaceful = true;
        m.deserves_retaliation = false;
        self.set_malign(monster);
        let charisma = i32::from(self.current_attribute(A_CHA));
        let m = self.monsters.get_mut(monster);
        if everything {
            m.leashed = false;
            m.eating_timeout = 0;
        }
        let pet_memory = m
            .extensions
            .as_mut()
            .and_then(|x| x.pet.as_mut())
            .expect("a pet has its extension");
        if everything {
            pet_memory.drop_time = 0;
            pet_memory.drop_distance = 10000;
            pet_memory.training = charisma;
            pet_memory.whistle_time = 0;
            pet_memory.previous_goal = crate::dungeon::level::Coord { x: -1, y: -1 };
            pet_memory.abuse = 0;
            pet_memory.revivals = 0;
            pet_memory.max_hit_points_penalty = 0;
            pet_memory.killed_by_hero = false;
        } else if pet_memory.training <= 0 {
            pet_memory.training = 1;
        }
        if pet_memory.hungry_time < min_hungry_time {
            pet_memory.hungry_time = min_hungry_time;
        }
        // The starting pet is made before the move loop, and is not logged.
        if self.first_breach(|c| &mut c.pets) && self.program_state.in_move_loop {
            let (his, what) = (
                self.hero_his(),
                crate::object::names::grammar::an(self.monster_species_name(monster)),
            );
            let text = format!("obtained {his} first pet ({what})");
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
    }

    /// Records that the hero has seen monster `monster` up close, and with
    /// `photo` that it was photographed.
    /// C: mon.c:see_monster_closeup()
    pub(crate) fn see_monster_close_up(&mut self, monster: MonsterId, photo: bool) {
        // Hallucinatory monsters are not recorded.
        if self.hallucination() || (self.blind() && !self.has_property(TELEPAT)) {
            return;
        }
        let m = self.monsters.get(monster);
        let mut species = self.monster_type_of(monster).species_index_of();
        if m.appearance_kind() == APPEARANCE_MONSTER && !self.senses_monster(monster) {
            species = m.appearance as i16;
        }
        if species == PM_LONG_WORM && self.not_on_head {
            species = PM_LONG_WORM_TAIL;
        }
        let vitals = &mut self.monster_vitals[species as usize];
        if !vitals.seen_up_close {
            vitals.seen_up_close = true;
            self.action_context.lifelist.total_seen_upclose += 1;
        }
        let m = self.monsters.get(monster);
        if m.appearance_kind() == APPEARANCE_MONSTER && photo {
            species = m.appearance as i16; // Cloned Wizard of Yendor.
        }
        if photo
            && !m.invisible
            && !m.undetected
            && (m.appearance_kind() == APPEARANCE_NOTHING
                || m.appearance_kind() == APPEARANCE_MONSTER)
            && !self.monster_vitals[species as usize].photographed
        {
            self.monster_vitals[species as usize].photographed = true;
            self.action_context.lifelist.total_photographed += 1;
            let is_starting_pet = m.id == self.action_context.starting_pet_id
                && i32::from(species) == self.action_context.starting_pet_species;
            // Tourists earn points for the first instance of each type.
            if self.role.species == PM_TOURIST
                && !is_starting_pet
                && species == self.monster_type_of(monster).species_index_of()
            {
                let photographed = self.monsters.get(monster).clone();
                let points = self.experience_for_kill(&photographed, 0);
                self.more_experienced(points, 0);
                self.check_new_experience_level();
            }
        }
    }

    /// Moves monster `monster` next to the hero, without a message.
    pub fn move_monster_next_to(&mut self, monster: MonsterId) {
        self.move_monster_next_to_with(monster, crate::dungeon::teleport::RLOC_NOMSG);
    }

    /// The first object of type `object_type` in the hero's inventory.
    /// C: invent.c:carrying()
    pub(crate) fn carrying(&self, object_type: i16) -> Option<ObjectId> {
        let mut object = self.inventory;
        while let Some(o) = object {
            if self.objects.get(o).kind == object_type {
                return Some(o);
            }
            object = self.objects.get(o).next;
        }
        None
    }
}

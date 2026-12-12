//! The starting pet (`dog.c`), with the parts of `mon.c` and `invent.c`
//! that placing it reaches. Pets' behaviour is Phase 8.5.
//!
//! C: dog.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::tables::ids::*;

/// C `M_AP_NOTHING`, `M_AP_MONSTER` (`monst.h`): what a monster poses as.
const APPEARANCE_NOTHING: u8 = 0;
const APPEARANCE_MONSTER: u8 = 3;

/// What the hero's conduct records; the original C type is
/// `struct u_conduct`. Each counts how often the hero did it.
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
    pub fn pet_type(&mut self) -> i16 {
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
        let pettype = self.pet_type();
        self.action_context.starting_pet_species = i32::from(pettype);
        let mut petname = match pettype {
            PM_LITTLE_DOG => self.dog_name.clone(),
            PM_KITTEN => self.cat_name.clone(),
            PM_PONY => self.horse_name.clone(),
            _ => String::new(),
        };
        if petname.is_empty() && pettype == PM_LITTLE_DOG {
            let role = self.role.species;
            if role == PM_CAVE_DWELLER {
                petname = "Slasher".to_owned();
            }
            if role == PM_SAMURAI {
                petname = "Hachi".to_owned();
            }
            if role == PM_BARBARIAN {
                petname = "Idefix".to_owned();
            }
            if role == PM_RANGER {
                petname = "Sirius".to_owned();
            }
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let monster = self.make_monster(Some(pettype), hero_x, hero_y, MM_EDOG | NO_MINVENT)?;

        if self.action_context.starting_pet_id == 0 {
            self.action_context.starting_pet_id = self.monsters.get(monster).id;
            if !self.hero.roleplay.pauper && pettype == PM_PONY {
                self.put_saddle_on_monster(None, monster);
            }
            let m = self.monsters.get(monster);
            self.projectile_position = crate::level::Coord { x: m.x, y: m.y };
            self.not_on_head = false;
            let photo = self.carrying(EXPENSIVE_CAMERA).is_some();
            self.see_monster_close_up(monster, photo);
        } else {
            panic!("makedog() when startingpet_mid is already non-zero?");
        }

        let used = self.pet_name_used;
        self.pet_name_used += 1;
        if used == 0 && !petname.is_empty() {
            self.name_monster(monster, &petname);
        }
        self.init_pet_memory(monster, true);
        Some(monster)
    }

    /// Makes `monster` a tame pet; with `everything`, also resets what it
    /// has learned.
    /// C: dog.c:initedog()
    pub fn init_pet_memory(&mut self, monster: MonsterId, everything: bool) {
        let minhungry = self.moves + 1000;
        let domestic = self.monster_type_of(monster).is_domestic();
        let minimumtame = if domestic { 10 } else { 5 };
        let m = self.monsters.get_mut(monster);
        m.tameness = m.tameness.max(minimumtame);
        m.peaceful = true;
        m.deserves_retaliation = false;
        self.set_malign(monster);
        let apport = i32::from(self.current_attribute(A_CHA));
        let m = self.monsters.get_mut(monster);
        if everything {
            m.leashed = false;
            m.eating_timeout = 0;
        }
        let edog = m
            .extensions
            .as_mut()
            .and_then(|x| x.pet.as_mut())
            .expect("a pet has its extension");
        if everything {
            edog.drop_time = 0;
            edog.drop_distance = 10000;
            edog.training = apport;
            edog.whistle_time = 0;
            edog.previous_goal = crate::level::Coord { x: -1, y: -1 };
            edog.abuse = 0;
            edog.revivals = 0;
            edog.max_hit_points_penalty = 0;
            edog.killed_by_hero = false;
        } else if edog.training <= 0 {
            edog.training = 1;
        }
        if edog.hungry_time < minhungry {
            edog.hungry_time = minhungry;
        }
        // C livelogs a first pet obtained in play; a starting pet is made
        // before the move loop, and the oracle keeps no livelog.
        self.hero.conduct.pets += 1;
    }

    /// Records that the hero has seen monster `monster` up close, and with
    /// `photo` that it was photographed.
    /// C: mon.c:see_monster_closeup()
    pub fn see_monster_close_up(&mut self, monster: MonsterId, photo: bool) {
        let p = &self.hero.properties;
        assert!(
            !self.hero.roleplay.blind && p[BLINDED].intrinsic == 0 && p[HALLUC].intrinsic == 0,
            "a blind or hallucinating hero is not ported yet"
        );
        let m = self.monsters.get(monster);
        let mut species = self.monster_type_of(monster).species_index_of();
        assert!(
            m.appearance_type != APPEARANCE_MONSTER,
            "sensemon() for a monster posing as another is not ported yet"
        );
        if species == PM_LONG_WORM && self.not_on_head {
            species = PM_LONG_WORM_TAIL;
        }
        let vitals = &mut self.monster_vitals[species as usize];
        if !vitals.seen_up_close {
            vitals.seen_up_close = true;
            self.action_context.lifelist.total_seen_upclose += 1;
        }
        let m = self.monsters.get(monster);
        if photo
            && !m.invisible
            && !m.undetected
            && (m.appearance_type == APPEARANCE_NOTHING || m.appearance_type == APPEARANCE_MONSTER)
            && !self.monster_vitals[species as usize].photographed
        {
            self.monster_vitals[species as usize].photographed = true;
            self.action_context.lifelist.total_photographed += 1;
            let is_starting_pet = m.id == self.action_context.starting_pet_id
                && i32::from(species) == self.action_context.starting_pet_species;
            assert!(
                self.role.species != PM_TOURIST
                    || is_starting_pet
                    || species != self.monster_type_of(monster).species_index_of(),
                "a Tourist's experience for photographs is not ported yet"
            );
        }
    }

    /// Moves monster `monster` next to the hero.
    ///
    /// C first keeps a steed with the hero and lets wizard mode choose the
    /// spot; the hero has no steed and the oracle no wizard mode yet.
    /// C: mon.c:mnexto()
    pub fn move_monster_next_to(&mut self, monster: MonsterId) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let data = self.monsters.get(monster).species;
        match self.nearby_position(hero_x, hero_y, data) {
            Some(mm) if crate::teleport::is_on_map(mm.x, mm.y) => {
                self.relocate_monster_to(monster, mm.x, mm.y)
            }
            _ => panic!("deal_with_overcrowding() is not ported yet"),
        }
    }

    /// The first object of type `object_type` in the hero's inventory.
    /// C: invent.c:carrying()
    pub fn carrying(&self, object_type: i16) -> Option<ObjectId> {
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

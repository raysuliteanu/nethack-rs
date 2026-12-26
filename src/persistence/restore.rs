// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from restore.c, shk.c, priest.c, timeout.c,
// light.c, region.c, mkmaze.c, decl.c, dungeon.c, track.c, save.c, end.c,
// artifact.c, rumors.c, nhlua.c, files.c, engrave.c, mkroom.c, worm.c,
// o_init.c and calendar.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2009.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Dean Luick, 1994
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! Reading levels and games back from level files, bones and the save file.
//! C: restore.c

use crate::command::chronicle::ChronicleEvents;
use crate::display::light::{LS_OBJECT, LightId, LightSource};
use crate::dungeon::level::{COLNO, Level, ROWNO, Room, Stairway, Terrain, cell_index};
use crate::end_of_game::game_panic;
use crate::game::Clock;
use crate::game::{
    Catalog, Game, Hero, HeroExtras, LevelExtras, MonsterId, MonsterVitals, ObjectId, Restoring,
};
use crate::hero::movement::{OVERLOADED, UNENCUMBERED};
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::monster::{MON_MIGRATING, MON_PARKED, Monster, MonsterExtensions, TERRAIN_FALLOUT_MASK};
use crate::object::container::age_is_relative;
use crate::object::names::Fruit;
use crate::object::{
    OBJ_BURIED, OBJ_CONTAINED, OBJ_FREE, OBJ_INVENT, OBJ_MIGRATING, OBJ_MINVENT, OBJ_ONBILL, Object,
};
use crate::persistence::save::{GAME_ID_SIZE, PLAYER_ID_SIZE};
use crate::persistence::save_header::HeaderProblem;
use crate::persistence::save_layout::{SaveError, SaveReader, SavedLayout};
use crate::persistence::save_structs::{
    DeadHero, FlagsOfLevel, NamedPlaces, SavedArgument, SavedEngraving, SavedKiller, SavedLogEntry,
    SavedObjectType, SavedPlace,
};
use crate::program::Program;
use crate::program::playground::MAX_LEVELS;
use crate::timer::{MELT_ICE_AWAY, TIMER_GLOBAL, Timer, TimerArg};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// `Monster::max_hit_points` of a monster from bones that this game has no
/// more room for.
/// C: DEFUNCT_MONSTER
pub(super) const DEFUNCT_MONSTER: i32 = -100;

/// How a saved killer is told without an article.
/// C: KILLED_BY
const KILLED_BY: i32 = 1;

/// What is being read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LevelSource {
    /// This game's own level file or save file.
    Game,
    /// Another hero's bones: ids change, and times are shifted.
    /// C: NHF_BONESFILE
    Bones,
}

const NOWHERE: Coord = Coord { x: 0, y: 0 };

impl SaveReader {
    /// The end of a list, or that another entry of `size` bytes follows.
    fn another(&mut self, size: usize) -> Result<bool, SaveError> {
        match self.i32()? {
            -1 => Ok(false),
            found if usize::try_from(found) == Ok(size) => Ok(true),
            _ => Err(SaveError::Invalid("size of a struct")),
        }
    }

    /// A struct after its size, or none if that is 0.
    fn sized<T: SavedLayout + Default>(&mut self) -> Result<Option<T>, SaveError> {
        match self.count()? {
            0 => Ok(None),
            size if size == T::SIZE => self.structure(T::default()).map(Some),
            _ => Err(SaveError::Invalid("size of a struct")),
        }
    }

    fn sized_text(&mut self) -> Result<Option<String>, SaveError> {
        match self.count()? {
            0 => Ok(None),
            size => self.text(size).map(Some),
        }
    }

    /// A monster and what extends it, but not what it carries.
    /// C: restore.c:restmon()
    /// C: restore.c:relative_time_to_moves()
    fn monster(&mut self, turn: i64) -> Result<Monster, SaveError> {
        let mut monster = self.structure(Monster::default())?;
        if monster.extensions.is_some() {
            let given_name = self.sized_text()?;
            let guard = self.sized()?;
            let priest = self.sized()?;
            let shopkeeper = self.sized()?;
            let minion = self.sized()?;
            let mut pet: Option<crate::monster::PetMemory> = self.sized()?;
            if let Some(pet) = &mut pet {
                // C's longs wrap, for a file with impossible turns.
                pet.drop_time = pet.drop_time.wrapping_add(turn);
                pet.hungry_time = pet.hungry_time.wrapping_add(turn);
                pet.training = pet.training.max(1); // Prevents rn2(0).
            }
            let remnant = self.sized()?;
            monster.extensions = Some(Box::new(MonsterExtensions {
                given_name,
                guard,
                minion,
                priest,
                shopkeeper,
                pet,
                remnant,
                corpse_species: self.i32()?,
            }));
        }
        // C follows these flags to their records (ESHK(), EGD(), EPRI(),
        // EMIN()), which a game makes with them.
        let records = monster.extensions.as_deref();
        let lacks = |has: fn(&MonsterExtensions) -> bool| !records.is_some_and(has);
        if (monster.is_shopkeeper && lacks(|x| x.shopkeeper.is_some()))
            || (monster.is_guard && lacks(|x| x.guard.is_some()))
            || (monster.is_priest && lacks(|x| x.priest.is_some()))
            || (monster.is_minion && lacks(|x| x.minion.is_some()))
        {
            return Err(SaveError::Invalid("monster without its record"));
        }
        // C names the god of a temple's priest and of a minion from these,
        // which a game sets from an altar, the hero or a god: an alignment,
        // or none.
        let gods = [crate::game::A_NONE, -1, 0, 1];
        if records.is_some_and(|x| {
            x.priest.iter().any(|p| !gods.contains(&p.shrine_alignment))
                || x.minion.iter().any(|m| !gods.contains(&m.alignment))
        }) {
            return Err(SaveError::Invalid("alignment"));
        }
        // C indexes its kinds of shop and the bill with these, and moves the
        // shopkeeper to the post by the door; shkinit() sets them from a shop
        // of the map.
        if let Some(shop) = records.and_then(|x| x.shopkeeper.as_ref())
            && monster.is_shopkeeper
        {
            use crate::dungeon::level::RoomKind;
            let kinds = RoomKind::Shop as i32..=RoomKind::CandleShop as i32;
            let on_map = |at: Coord| crate::dungeon::level::is_on_map(at.x, at.y);
            if !kinds.contains(&shop.shop_type)
                || !(0..=crate::monster::BILLSZ as i32).contains(&shop.bill_count)
                || !on_map(shop.usual_position)
                || !on_map(shop.door)
            {
                return Err(SaveError::Invalid("shopkeeper"));
            }
        }
        // C changes the map at the spots of a guard's corridor. A guard digs
        // only on the map, and takes back from the start what it dug.
        if let Some(guard) = records.and_then(|x| x.guard.as_ref()) {
            let on_map = |s: &crate::monster::vault::CorridorSpot| {
                crate::dungeon::level::is_on_map(s.position.x, s.position.y)
            };
            if guard.corridor_start > guard.corridor.len() || !guard.corridor.iter().all(on_map) {
                return Err(SaveError::Invalid("guard's corridor"));
            }
        }
        Ok(monster)
    }

    /// An object and what extends it, but not what it contains.
    /// C: restore.c:restobj()
    fn object(&mut self, turn: i64) -> Result<Object, SaveError> {
        let mut object = self.structure(Object::default())?;
        object.lua_reference_count = 0;
        if let Some(extensions) = &mut object.extensions {
            extensions.name = self.sized_text()?;
            extensions.monster = match self.count()? {
                0 => None,
                Monster::SIZE => Some(Box::new(self.monster(turn)?)),
                _ => return Err(SaveError::Invalid("size of a struct")),
            };
            extensions.mail_command = self.sized_text()?;
            extensions.monster_id = self.u32()?;
        }
        Ok(object)
    }

    /// The heroes who left bones on a level.
    /// C: restore.c:restcemetery()
    pub(crate) fn dead_heroes(&mut self) -> Result<Vec<DeadHero>, SaveError> {
        let mut heroes = Vec::new();
        let mut another = self.i32()? == 0;
        while another {
            let hero = self.structure(DeadHero::default())?;
            another = hero.another_follows;
            heroes.push(hero);
        }
        Ok(heroes)
    }

    /// The names of slime molds, in the order of C's list.
    /// C: restore.c:loadfruitchn()
    fn fruits(&mut self) -> Result<Vec<Fruit>, SaveError> {
        let mut fruits = Vec::new();
        loop {
            let fruit = self.structure(Fruit {
                name: Vec::new(),
                id: 0,
            })?;
            if fruit.id == 0 {
                break;
            }
            fruits.insert(0, fruit);
        }
        Ok(fruits)
    }
}

/// Refuses a monster whose kind, shape-shifter's kind or mimicked
/// appearance indexes nothing, from a level or one an object remembers.
fn check_kind_of_monster(monster: &Monster) -> Result<(), SaveError> {
    let species = monster.species_index;
    if !(LOW_PM.0..NUMMONS).contains(&species.0) {
        return Err(SaveError::Invalid("kind of monster"));
    }
    // C indexes mons[] with it, which is undefined for a file with an
    // impossible one.
    let shifter = monster.shapeshifter_species;
    if shifter != NON_PM && !(LOW_PM.0..NUMMONS).contains(&shifter.0) {
        return Err(SaveError::Invalid("kind of shape-shifter"));
    }
    // C draws what a mimic looks like from these, as an index into
    // its map symbols or object types, and for a corpse or such, the
    // monster types; none (NON_PM) is a tengu's. On other monsters
    // the species means something else.
    let (kind, appearance) = (monster.appearance_kind(), monster.appearance);
    let looks_like_corpse = kind == APPEARANCE_OBJECT
        && [STATUE, FIGURINE, CORPSE, EGG, TIN].contains(&ObjectTypeId(appearance as i16));
    let fits = match kind {
        APPEARANCE_FURNITURE => appearance < MAXPCHARS,
        APPEARANCE_OBJECT => appearance < NUM_OBJECTS as u32,
        _ => true,
    } && !(looks_like_corpse
        && monster.extensions.as_ref().is_some_and(|x| {
            let species = x.corpse_species;
            species != i32::from(NON_PM.0)
                && !(i32::from(LOW_PM.0)..i32::from(NUMMONS)).contains(&species)
        }));
    if !fits {
        return Err(SaveError::Invalid("mimic"));
    }
    Ok(())
}

impl Game {
    /// Reads a list of objects, with their contents, and returns the first.
    /// `frozen` is for what is in an ice box, where time stands still.
    /// C: restore.c:restobjchn()
    /// C: restore.c:ghostfruit()
    /// C: restore.c:add_id_mapping()
    fn restore_objects(
        &mut self,
        reader: &mut SaveReader,
        source: LevelSource,
        frozen: bool,
    ) -> Result<Option<ObjectId>, SaveError> {
        let mut first = None;
        let mut previous: Option<ObjectId> = None;
        while reader.another(Object::SIZE)? {
            let mut object = reader.object(self.clock.moves)?;
            let kind = object.kind;
            if usize::try_from(kind.0).map_or(true, |k| k >= self.catalog.object_types.types.len())
            {
                return Err(SaveError::Invalid("object type"));
            }
            // C indexes its classes of objects with this.
            if !(0..MAXOCLASSES).contains(&object.class) {
                return Err(SaveError::Invalid("class of object"));
            }
            // C indexes the monster types with the species of these; an
            // empty tin and an egg of no kind have none. On other objects
            // the field means something else.
            let species = object.corpse_species;
            let is_species = (i32::from(LOW_PM.0)..i32::from(NUMMONS)).contains(&species);
            let fits = if matches!(kind, CORPSE | STATUE | FIGURINE) || object.globby {
                is_species
            } else if matches!(kind, EGG | TIN) {
                is_species || species == i32::from(NON_PM.0)
            } else {
                true
            };
            if !fits {
                return Err(SaveError::Invalid("kind of monster"));
            }
            // A corpse or statue's monster comes back to life as it was.
            let remembered = object
                .extensions
                .as_ref()
                .and_then(|x| x.monster.as_deref());
            if let Some(monster) = remembered {
                check_kind_of_monster(monster)?;
            }
            // C indexes its artifacts with this; 0 is none.
            if !(0..=NROFARTIFACTS).contains(&i16::from(object.artifact)) {
                return Err(SaveError::Invalid("artifact"));
            }
            // Only a potion blowing up, which no list holds, is exploding; C
            // gives no object back when one is carried, and uses that.
            if object.how_lost == nethack_data::tables::ids::LOST_EXPLODING {
                return Err(SaveError::Invalid("exploding object"));
            }
            if source == LevelSource::Bones {
                let id = self.context.next_id(&mut self.rng);
                self.program.bones_ids.insert(object.id, id);
                object.id = id;
                if kind == SLIME_MOLD {
                    let old = self.catalog.bones_fruits.iter();
                    let old = old.clone().find(|f| f.id == i32::from(object.special));
                    match old.map(|f| f.name.clone()) {
                        Some(name) => {
                            object.special =
                                self.catalog
                                    .add_fruit(&mut self.flags, &mut self.rng, &name)
                                    as i8
                        }
                        None => self.impossible("no old fruit?"),
                    }
                }
                if !frozen && !age_is_relative(kind) {
                    let away = self.clock.moves.wrapping_sub(self.clock.level_left_at);
                    object.age = object.age.wrapping_add(away);
                }
            }
            object.bypass = false;
            let has_contents = object.contents.take().is_some();
            let id = object.id();
            if self.objects.contains(id) {
                return Err(SaveError::Invalid("repeated object"));
            }
            if source == LevelSource::Game && !self.could_have_id(id.0) {
                return Err(SaveError::Invalid("object id"));
            }
            self.objects.insert(object);
            match previous {
                Some(previous) => self.objects.get_mut(previous).next = Some(id),
                None => first = Some(id),
            }
            previous = Some(id);
            if has_contents {
                let contents = self.restore_objects(reader, source, kind == ICE_BOX)?;
                self.objects.get_mut(id).contents = contents;
                for content in self.objects.object_chain(contents) {
                    let content = self.objects.get_mut(content);
                    content.container = Some(id);
                    content.location = OBJ_CONTAINED;
                }
            }
            if source == LevelSource::Game {
                let context = &mut self.context.action;
                if id.0 == context.meal.piece_id {
                    context.meal.piece = Some(id);
                }
                if id.0 == context.tin.tin_id {
                    context.tin.tin = Some(id);
                }
                if id.0 == context.spellbook.book_id {
                    context.spellbook.book = Some(id);
                }
            }
        }
        Ok(first)
    }

    /// Refuses a list of objects that are not all at `location`. Restoring
    /// sets it only for what is on the floor, in a container or carried by
    /// a monster; C follows a container or carrier from the file elsewhere.
    fn check_locations(&self, first: Option<ObjectId>, location: i8) -> Result<(), SaveError> {
        let objects = self.objects.object_chain(first);
        if objects
            .iter()
            .any(|&o| self.objects.get(o).location != location)
        {
            return Err(SaveError::Invalid("place of an object"));
        }
        Ok(())
    }

    /// Reads a list of monsters, with what they carry, and returns the first.
    /// C: restore.c:restmonchn()
    /// C: shk.c:restshk()
    /// C: priest.c:restpriest()
    fn restore_monsters(
        &mut self,
        reader: &mut SaveReader,
        source: LevelSource,
    ) -> Result<Option<MonsterId>, SaveError> {
        let mut first = None;
        let mut previous: Option<MonsterId> = None;
        while reader.another(Monster::SIZE)? {
            let mut monster = reader.monster(self.clock.moves)?;
            check_kind_of_monster(&monster)?;
            let species = monster.species_index;
            monster.species = species;
            if source == LevelSource::Bones {
                let id = self.context.next_id(&mut self.rng);
                self.program.bones_ids.insert(monster.id, id);
                monster.id = id;
                let counted = if monster.shapeshifter_species == NON_PM {
                    species
                } else {
                    monster.shapeshifter_species
                };
                if !self.catalog.propagate(counted, true, true) {
                    monster.max_hit_points = DEFUNCT_MONSTER;
                }
            }
            let has_inventory = monster.inventory.take().is_some();
            let has_weapon = monster.weapon.take().is_some();
            let id = monster.id();
            if self.monsters.contains(id) {
                return Err(SaveError::Invalid("repeated monster"));
            }
            if source == LevelSource::Game && !self.could_have_id(id.0) {
                return Err(SaveError::Invalid("monster id"));
            }
            let (is_shopkeeper, is_priest) = (monster.is_shopkeeper, monster.is_priest);
            self.monsters.insert(monster);
            match previous {
                Some(previous) => self.monsters.get_mut(previous).next = Some(id),
                None => first = Some(id),
            }
            previous = Some(id);
            if has_inventory {
                let inventory = self.restore_objects(reader, source, false)?;
                self.monsters.get_mut(id).inventory = inventory;
                let carried = self.objects.object_chain(inventory);
                for &object in &carried {
                    let object = self.objects.get_mut(object);
                    object.carrier = Some(id);
                    object.location = OBJ_MINVENT;
                }
                if has_weapon {
                    let wielded = |&o: &ObjectId| self.objects.get(o).worn_mask.contains(W_WEP);
                    let weapon = carried.iter().copied().find(wielded);
                    self.monsters.get_mut(id).weapon = weapon;
                }
            }
            if has_weapon && self.monsters.get(id).weapon.is_none() {
                self.impossible("bad monster weapon restore");
            }
            let here = self.hero.level;
            if here.level != 0 {
                let extensions = self.monsters.get_mut(id).extensions.as_mut();
                if is_shopkeeper {
                    let shop = extensions.and_then(|x| x.shopkeeper.as_mut());
                    let shop = shop.expect("monster() refuses a shopkeeper without its record");
                    if shop.bill_state != crate::monster::BillState::Away {
                        shop.bill_state = crate::monster::BillState::Active;
                    }
                    if source == LevelSource::Bones {
                        shop.shop_level = here;
                        let same = shop
                            .customer
                            .eq_ignore_ascii_case(&self.hero_extras.player_name);
                        if !self.monsters.get(id).peaceful && !same {
                            self.monsters.calm_shopkeeper(id, true);
                        }
                    }
                } else if is_priest && source == LevelSource::Bones {
                    let priest = extensions.and_then(|x| x.priest.as_mut());
                    let priest = priest.expect("monster() refuses a priest without its record");
                    priest.shrine_level = here;
                }
            }
            // A guard parked at 0,0 by 5.0.0, which had no mark for that.
            let m = self.monsters.get_mut(id);
            if m.is_guard && m.position.x == 0 && m.state & (MON_PARKED | MON_MIGRATING) == 0 {
                m.state &= !TERRAIN_FALLOUT_MASK;
                m.state |= MON_PARKED;
            }
            if source == LevelSource::Game && id.0 == self.context.action.polearm.monster_id {
                self.context.action.polearm.hit_monster = Some(id);
            }
        }
        Ok(first)
    }

    /// Whether a game's object or monster can have `id`: a new one gets the
    /// next id, which is above all those in use, and none is 0 (the port
    /// gives 0 to objects it makes only to show them). Before the game's
    /// state is read, while the hero is on no level yet, any id can.
    fn could_have_id(&self, id: u32) -> bool {
        self.hero.level.level == 0 || (id != 0 && id < self.context.action.next_id)
    }

    /// Gives the timers, lights and corpses of bones the new ids of what they
    /// belong to, and checks that all of it is there.
    /// C: timeout.c:relink_timers()
    /// C: light.c:relink_light_sources()
    /// C: light.c:find_mid()
    /// C: light.c:whereis_mon()
    /// C: restore.c:reset_oattached_mids()
    fn relink(&mut self, source: LevelSource, timers: &[u64]) -> Result<(), SaveError> {
        if source == LevelSource::Bones {
            for index in 0..self.level_extras.timers.len() {
                if timers.contains(&self.level_extras.timers[index].id)
                    && let TimerArg::Object(old) = self.level_extras.timers[index].argument
                    && let Some(new) = self.program.id_from_bones(old.0)
                {
                    self.level_extras.timers[index].argument = TimerArg::Object(ObjectId(new));
                }
            }
            for index in 0..self.level_extras.lights.len() {
                let new = match self.level_extras.lights[index].id {
                    LightId::Object(ObjectId(old)) => self
                        .program
                        .id_from_bones(old)
                        .map(|id| LightId::Object(ObjectId(id))),
                    LightId::Monster(MonsterId(old)) => self
                        .program
                        .id_from_bones(old)
                        .map(|id| LightId::Monster(MonsterId(id))),
                    LightId::Hero | LightId::Flash => None,
                };
                if let Some(new) = new {
                    self.level_extras.lights[index].id = new;
                }
            }
            for id in self.objects.object_chain(self.level.floor_objects) {
                let bones_ids = &self.program.bones_ids;
                let Some(extensions) = self.objects.get_mut(id).extensions.as_mut() else {
                    continue;
                };
                if let Some(monster) = extensions.monster.as_mut() {
                    monster.id = 0;
                    monster.peaceful = false;
                    monster.tameness = 0; // Pet's owner died!
                }
                let old = extensions.monster_id;
                extensions.monster_id = bones_ids.get(&old).copied().unwrap_or(0);
            }
        }
        let timers_found = self
            .level_extras
            .timers
            .iter()
            .all(|timer| match timer.argument {
                TimerArg::Object(id) => self.objects.contains(id),
                TimerArg::Monster(_) => false, // C has no monster timers.
                _ => true,
            });
        let lights_found = self.level_extras.lights.iter().all(|light| match light.id {
            LightId::Object(id) => self.objects.contains(id),
            LightId::Monster(id) => self.monsters.contains(id),
            LightId::Hero | LightId::Flash => true,
        });
        if timers_found && lights_found {
            Ok(())
        } else {
            Err(SaveError::Invalid("timer or light source"))
        }
    }

    /// Reads the regions, which age by the time that the hero was away; those
    /// that have expired are gone, without what they do at the end.
    /// C: region.c:rest_regions()
    /// C: region.c:reset_region_mids()
    fn restore_regions(
        &mut self,
        reader: &mut SaveReader,
        source: LevelSource,
    ) -> Result<(), SaveError> {
        let bones = source == LevelSource::Bones;
        let saved_at = reader.i64()?;
        let elapsed = if bones {
            0
        } else {
            self.clock.moves.wrapping_sub(saved_at)
        };
        let blank = crate::level_generation::rooms::Rect {
            low_x: 0,
            low_y: 0,
            high_x: 0,
            high_y: 0,
        };
        let count = reader.count()?;
        self.level.regions.clear();
        for _ in 0..count {
            let mut region = crate::dungeon::region::Region::new();
            region.bounding_box = reader.structure(blank)?;
            for _ in 0..reader.i16()? {
                region.rects.push(reader.structure(blank)?);
            }
            region.attached_to_hero = reader.bool()?;
            region.attached_to_monster = reader.u32()?;
            for _ in 0..2 {
                // The messages, which no region has.
                let length = reader.count()?;
                reader.take(length)?;
            }
            region.time_to_live = reader.i64()?;
            if region.time_to_live >= 0 {
                region.time_to_live = region.time_to_live.wrapping_sub(elapsed).max(0);
            }
            for callback in [
                &mut region.expire_callback,
                &mut region.can_enter_callback,
                &mut region.enter_callback,
                &mut region.can_leave_callback,
                &mut region.leave_callback,
                &mut region.inside_callback,
            ] {
                *callback = reader.i16()?;
            }
            // C calls its callbacks by these indices. A game's regions are
            // gas clouds or have none: no other function would be called.
            {
                use crate::dungeon::region::{EXPIRE_GAS_CLOUD, INSIDE_GAS_CLOUD, NO_CALLBACK};
                let none = [
                    region.can_enter_callback,
                    region.enter_callback,
                    region.can_leave_callback,
                    region.leave_callback,
                ];
                if !none.iter().all(|&c| c == NO_CALLBACK)
                    || ![NO_CALLBACK, EXPIRE_GAS_CLOUD].contains(&region.expire_callback)
                    || ![NO_CALLBACK, INSIDE_GAS_CLOUD].contains(&region.inside_callback)
                {
                    return Err(SaveError::Invalid("region"));
                }
            }
            region.player_flags = reader.u32()?;
            if bones {
                // They were about the old hero.
                region.player_flags &= !crate::dungeon::region::REG_HERO_INSIDE;
                region.player_flags |= crate::dungeon::region::REG_NOT_HEROS;
            }
            for _ in 0..reader.i16()? {
                region.monsters.push(reader.u32()?);
            }
            region.monster_room = region.monsters.len();
            region.visible = reader.bool()?;
            region.glyph = reader.i32()?;
            region.argument = reader.structure(SavedArgument::default())?.0;
            self.level.regions.push(region);
        }
        self.level.region_room = count;
        for index in (0..count).rev() {
            if self.level.regions[index].time_to_live == 0 {
                self.remove_region(index);
            } else if bones {
                let monsters = &mut self.level.regions[index].monsters;
                let mut i = 0;
                while i < monsters.len() {
                    match self.program.bones_ids.get(&monsters[i]) {
                        Some(&id) => {
                            monsters[i] = id;
                            i += 1;
                        }
                        // The order does not matter.
                        None => drop(monsters.swap_remove(i)),
                    }
                }
            }
        }
        Ok(())
    }

    /// C: restore.c:rest_bubbles()
    /// C: mkmaze.c:restore_waterlevel()
    fn restore_bubbles(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        if reader.i8()? == 0 {
            return Ok(());
        }
        let count = reader.count()?;
        for bound in &mut self.level.bubble_area {
            let wide = reader.i32()?;
            *bound = i16::try_from(wide).map_err(|_| SaveError::Invalid("water level"))?;
        }
        // C draws bubbles on its map, moving them up to one step beyond the
        // inner part of these bounds; a game's bounds are well inside it.
        let [min_x, min_y, max_x, max_y] = self.level.bubble_area.map(i32::from);
        if min_x < 1
            || min_y < 0
            || max_x > COLNO as i32 - 1
            || max_y > ROWNO as i32 - 1
            || min_x + 1 > max_x - 1
            || min_y + 1 > max_y - 1
        {
            return Err(SaveError::Invalid("water level"));
        }
        for index in 0..count {
            let bubble = reader.structure(crate::dungeon::level::Bubble {
                top_left: Coord { x: 0, y: 0 },
                dx: 0,
                dy: 0,
                bitmap: [0; crate::dungeon::level::MAX_BMASK + 2],
            })?;
            let [width, height] = [bubble.bitmap[0], bubble.bitmap[1]].map(i32::from);
            let (right, bottom) = (
                i32::from(bubble.top_left.x) + width,
                i32::from(bubble.top_left.y) + height,
            );
            // Each row of the bitmap is a byte, and a bubble fits between
            // the bounds, as C's clamping assumes.
            if bubble.top_left.x < 0
                || bubble.top_left.y < 0
                || right > COLNO as i32
                || bottom > ROWNO as i32
                || usize::from(bubble.bitmap[1]) > crate::dungeon::level::MAX_BMASK
                || width > 8
                || width > max_x - min_x - 1
                || height > max_y - min_y - 1
            {
                return Err(SaveError::Invalid("bubble"));
            }
            self.level.bubbles.push(bubble);
            self.move_bubble(index, 0, 0, true, Vec::new());
        }
        Ok(())
    }

    /// Reads a level and makes it the current one. `ledger` is its number, if
    /// that is known. Reading reverses the lists that C builds from the front.
    /// C: restore.c:getlev()
    /// C: restore.c:rest_levl()
    /// C: restore.c:rest_stairs()
    /// C: restore.c:restdamage()
    /// C: restore.c:find_lev_obj()
    /// C: restore.c:rest_adjust_levelflags()
    /// C: restore.c:bones_time_adjust()
    /// C: restore.c:clear_id_mapping()
    /// C: decl.c:level_status_init()
    /// C: dungeon.c:load_exclusions()
    /// C: track.c:rest_track()
    pub(super) fn restore_level(
        &mut self,
        reader: &mut SaveReader,
        ledger: Option<i32>,
        source: LevelSource,
    ) -> Result<(), SaveError> {
        self.level_generation.shops_ready = false;
        self.program.bones_ids.clear();
        if source == LevelSource::Bones {
            self.catalog.bones_fruits = reader.fruits()?;
        }
        let process_id = reader.i32()?;
        let found = i32::from(reader.i8()?);
        if let Some(ledger) = ledger {
            let why = if self.program.state.restoring == Restoring::No
                && !self.program.state.saving
                && process_id != self.program.process_id
            {
                Some(format!(
                    "PID ({process_id}) doesn't match saved PID ({})!",
                    self.program.process_id
                ))
            } else if found != ledger {
                Some(format!("This is level {found}, not {ledger}!"))
            } else {
                None
            };
            if let Some(why) = why {
                if self.options.wizard_mode {
                    self.print_message(&why);
                }
                self.report_trickery(&why);
            }
        }
        self.level = crate::dungeon::level::Level::default();
        self.level.dead_heroes = reader.dead_heroes()?;
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let place = reader.structure(SavedPlace::default())?;
                // C draws the remembered map with this as an index into its
                // glyphs.
                if !(0..MAX_GLYPH).contains(&place.memory.glyph) {
                    return Err(SaveError::Invalid("glyph"));
                }
                let index = cell_index(x, y);
                self.level.cells[index] = place.cell;
                self.level.memory[index] = place.memory;
            }
        }
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let terrain = Terrain::from_c(reader.u8()?);
                self.level.memory[cell_index(x, y)].last_seen_terrain =
                    terrain.ok_or(SaveError::Invalid("kind of terrain"))?;
            }
        }
        // C changes the portcullis that a drawbridge's span points at, off
        // its map past the edge; a game's drawbridges have their portcullis
        // on the map.
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let span = Coord { x, y };
                if matches!(
                    self.level.cells[cell_index(x, y)].terrain,
                    Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
                ) {
                    let wall = self.level.portcullis_of(span);
                    if self.level.cell(wall).is_err() {
                        return Err(SaveError::Invalid("drawbridge"));
                    }
                }
                // C names the god of an altar from its mask, which a game
                // sets from an alignment (C's Align2amask()) or to none.
                let cell = &self.level.cells[cell_index(x, y)];
                if cell.terrain == Terrain::Altar && ![0, 1, 2, 4].contains(&(cell.door_flags & 7))
                {
                    return Err(SaveError::Invalid("altar"));
                }
            }
        }
        self.clock.level_left_at = reader.i64()?;
        let elapsed = self.clock.moves.wrapping_sub(self.clock.level_left_at);
        let here = self.hero.level;
        let relative = self.program.state.restoring != Restoring::GameState;
        // The game's dungeons, which the save file's first reading of the
        // current level comes before.
        let dungeons = relative.then_some(self.topology.dungeons.len() as i32);
        while reader.another(Stairway::SIZE)? {
            let mut stairway = reader.structure(Stairway {
                position: NOWHERE,
                destination: here,
                up: false,
                is_ladder: false,
                traversed: false,
            })?;
            // C indexes the map with a stairway's place and its dungeons with
            // the destination; a game's stairs lead to one of its dungeons.
            if !crate::dungeon::level::is_on_map(stairway.position.x, stairway.position.y)
                || dungeons.is_some_and(|count| {
                    !(0..count).contains(&i32::from(stairway.destination.dungeon))
                })
            {
                return Err(SaveError::Invalid("stairway"));
            }
            if relative && stairway.destination.dungeon == here.dungeon {
                // C's arithmetic on its d_level wraps.
                stairway.destination.level = stairway.destination.level.wrapping_add(here.level);
            }
            self.level.stairs.insert(0, stairway);
        }
        self.level_extras.up_destination = reader.structure(Default::default())?;
        self.level_extras.down_destination = reader.structure(Default::default())?;
        reader.structure(FlagsOfLevel(&mut self.level))?;
        // Kept relative to the level's time, or for bones to the dead hero's.
        self.level.stasis_until = self.level.stasis_until.wrapping_add(self.clock.moves);
        if source != LevelSource::Bones {
            self.level.stasis_until = self.level.stasis_until.wrapping_sub(elapsed);
        }
        let door_room = reader.count()?;
        let doors = (0..door_room).map(|_| reader.coord());
        self.level.doors = doors.collect::<Result<_, _>>()?;
        self.level.door_room = door_room;
        self.level.restore_rooms(reader)?;
        let used = self
            .level
            .rooms
            .last()
            .map_or(Some(0), |r| r.first_door.checked_add(r.door_count));
        let Some(used) = used.filter(|&used| used <= door_room) else {
            return Err(SaveError::Invalid("number of doors"));
        };
        self.level.spare_doors.clone_from(&self.level.doors);
        self.level.doors.truncate(used);

        let adjustment = if source == LevelSource::Bones {
            elapsed
        } else {
            0
        };
        let restored = self.level_extras.restore_timers(reader, adjustment)?;
        self.level_extras.restore_lights(reader)?;
        self.level.monsters = self.restore_monsters(reader, source)?;
        self.level.restore_worms(reader)?;
        // C follows a worm's number to its tail, which a game keeps for each
        // long worm of the level, from its head on.
        let mut tails = vec![false; self.level.worms.segments.len()];
        for id in self.monsters.monster_chain(self.level.monsters) {
            let number = usize::from(self.monsters.get(id).worm_number);
            if number != 0 {
                if tails[number] || self.level.worms.segments[number].is_none() {
                    return Err(SaveError::Invalid("long worm"));
                }
                tails[number] = true;
            }
        }
        loop {
            let mut trap = reader.structure(crate::dungeon::trap::Trap {
                position: NOWHERE,
                destination: here,
                launch: NOWHERE,
                kind: 0,
                seen: false,
                once: false,
                made_by_hero: false,
                launch_info: [0; 4],
            })?;
            if trap.position.x == 0 {
                break;
            }
            // C indexes the map with a trap's place, its symbols with its
            // kind, and its dungeons with the destination of a hole (always
            // one of them) or another trap (none, -1, or for a portal to Fort
            // Ludios not yet placed, the dungeon count).
            let kind = i32::from(trap.kind);
            let lowest = if crate::dungeon::trap::is_hole(kind) {
                0
            } else {
                -1
            };
            if !crate::dungeon::level::is_on_map(trap.position.x, trap.position.y)
                || !(1..TRAPNUM).contains(&kind)
                || dungeons.is_some_and(|count| {
                    let highest = if lowest == 0 { count - 1 } else { count };
                    !(lowest..=highest).contains(&i32::from(trap.destination.dungeon))
                })
            {
                return Err(SaveError::Invalid("trap"));
            }
            // C looks for a rolling boulder at both its launch places, and
            // names a squeaky board's note from its table of twelve: a game
            // puts the places on clear paths through the trap (or on it) and
            // picks a note from the table.
            let [a, b, c, d] = trap.launch_info;
            let (first, second) = (i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d]));
            if (kind == nethack_data::tables::ids::ROLLING_BOULDER_TRAP
                && !(crate::dungeon::level::is_on_map(trap.launch.x, trap.launch.y)
                    && crate::dungeon::level::is_on_map(first, second)))
                || (kind == nethack_data::tables::ids::SQKY_BOARD && !(0..12).contains(&first))
            {
                return Err(SaveError::Invalid("trap"));
            }
            if relative && trap.destination.dungeon == here.dungeon {
                trap.destination.level = trap.destination.level.wrapping_add(here.level);
            }
            self.level.traps.insert(0, trap);
        }
        let floor = self.restore_objects(reader, source, false)?;
        self.level.buried_objects = self.restore_objects(reader, source, false)?;
        self.check_locations(self.level.buried_objects, OBJ_BURIED)?;
        self.off_level_lists.bill_objects = self.restore_objects(reader, source, false)?;
        self.check_locations(self.off_level_lists.bill_objects, OBJ_ONBILL)?;
        self.level.restore_engravings(&self.clock, reader)?;
        self.restore_level_monsters(elapsed, source)?;
        self.level_generation.shops_ready = true;
        // Once the shopkeepers are in their shops.
        self.place_restored_objects(floor)?;
        for _ in 0..reader.count()? {
            let mut damage = reader.structure(crate::dungeon::level::Damage {
                when: 0,
                cost: 0,
                place: NOWHERE,
                terrain: 0,
                flags: 0,
            })?;
            // C indexes the map with the place and puts the terrain back
            // there; a shop's damage is on the map, of a kind of terrain.
            if !crate::dungeon::level::is_on_map(damage.place.x, damage.place.y)
                || u8::try_from(damage.terrain).map_or(true, |t| Terrain::from_c(t).is_none())
            {
                return Err(SaveError::Invalid("damage"));
            }
            damage.when = damage.when.wrapping_add(adjustment);
            self.level.damage.insert(0, damage);
        }
        self.restore_regions(reader, source)?;
        self.restore_bubbles(reader)?;
        for _ in 0..reader.count()? {
            let zone = crate::dungeon::level::ExclusionZone {
                zone_type: crate::level_generation::special_level::LevelRegionKind(reader.i16()?),
                low_x: reader.i16()?,
                low_y: reader.i16()?,
                high_x: reader.i16()?,
                high_y: reader.i16()?,
            };
            self.level.exclusion_zones.insert(0, zone);
        }
        self.hero_extras.track_count = reader.i32()?;
        self.hero_extras.track_index = reader.i32()?;
        let places = 0..=self.hero_extras.track.len() as i32;
        if !places.contains(&self.hero_extras.track_count)
            || !places.contains(&self.hero_extras.track_index)
        {
            return Err(SaveError::Invalid("trail of the hero"));
        }
        for index in 0..self.hero_extras.track_count as usize {
            self.hero_extras.track[index] = reader.coord()?;
        }
        if source == LevelSource::Bones {
            self.catalog.bones_fruits.clear();
            self.fit_bones_into_dungeon(ledger.unwrap_or(0));
        }
        self.relink(source, &restored)?;
        self.program.bones_ids.clear();
        if self.hero.level.level != 0 && self.topology.is_invocation_level(self.hero.level) {
            self.level.invocation_position = Some(self.level_extras.invocation_position);
        }
        Ok(())
    }

    /// Places the floor's objects again, in an order that leaves the list and
    /// the piles as they were.
    /// C: restore.c:find_lev_obj()
    fn place_restored_objects(&mut self, first: Option<ObjectId>) -> Result<(), SaveError> {
        let objects = self.objects.object_chain(first);
        for &id in &objects {
            let object = self.objects.get_mut(id);
            object.location = OBJ_FREE;
            object.next = None;
            if !crate::dungeon::level::is_on_map(object.position.x, object.position.y) {
                return Err(SaveError::Invalid("place of an object"));
            }
        }
        for &id in objects.iter().rev() {
            let (x, y) = (
                self.objects.get(id).position.x,
                self.objects.get(id).position.y,
            );
            // C's timers do not know their objects again yet, so that ice does
            // not change how fast a corpse rots.
            let timers = std::mem::take(&mut self.level_extras.timers);
            self.place_object(id, x, y);
            self.level_extras.timers = timers;
            if self.hero.level.level != 0 {
                let mask = self.objects.get(id).worn_mask;
                if mask.intersects(W_BALL | W_CHAIN) {
                    self.set_worn(Some(id), mask);
                }
            }
        }
        Ok(())
    }

    /// Joins a level from bones to this game's dungeon: stairs down where this
    /// game needs them, and the way into another dungeon.
    /// C: restore.c:getlev()
    fn fit_bones_into_dungeon(&mut self, ledger: i32) {
        let here = self.hero.level;
        let ledger_of = |g: &Game, name: &str| {
            g.topology
                .named_levels
                .get(name)
                .map_or(0, |&level| g.topology.ledger_no(level))
        };
        let has_way_down = self
            .level
            .stairs
            .iter()
            .any(|s| !s.is_ladder && !s.up && s.destination.dungeon == here.dungeon);
        if ledger > ledger_of(self, "medusa") && ledger < ledger_of(self, "castle") && !has_way_down
        {
            let mut below = here;
            below.level += 1;
            let at = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            self.level.stairway_add(at, false, false, below);
            self.level
                .cell_mut(at)
                .expect("random_maze_position() picks a place inside the maze")
                .terrain = Terrain::Stairs;
        }
        let portal = MAGIC_PORTAL;
        match self.topology.is_branch_level(here) {
            Some(index) if here.level == 1 => {
                let branch = &self.topology.connections[index];
                let other = if branch.end1 == here {
                    branch.end2
                } else {
                    branch.end1
                };
                if branch.kind == crate::dungeon::init::BranchType::Portal {
                    let traps = &mut self.level.traps;
                    traps
                        .iter_mut()
                        .find(|t| i32::from(t.kind) == portal)
                        .unwrap_or_else(|| game_panic("getlev: need portal but none found"))
                        .destination = other;
                } else if let Some(stairs) = self
                    .level
                    .stairs
                    .iter_mut()
                    .find(|s| s.destination.dungeon != here.dungeon)
                {
                    stairs.destination = other;
                }
            }
            Some(_) => {}
            None => {
                // Remove any dangling portals.
                while let Some(index) = self
                    .level
                    .traps
                    .iter()
                    .position(|t| i32::from(t.kind) == portal)
                {
                    self.delete_trap(index);
                }
            }
        }
    }

    /// Makes `contents`, the file of level `ledger`, the current level.
    pub(super) fn load_level_file(&mut self, contents: Vec<u8>, ledger: i32) {
        let mut reader = SaveReader::new(contents);
        if let Err(error) = self.restore_level(&mut reader, Some(ledger), LevelSource::Game) {
            self.print_message(&error.to_string());
            let messages = self.interface.windows.message;
            self.window.display_window(messages, true);
            game_panic("Error reading level file.");
        }
    }

    /// Returns to the level of ledger number `ledger`, which the hero left.
    /// C: save.c:tricked_fileremoved()
    pub(crate) fn return_to_level(&mut self, ledger: i32) {
        match self.program.read_level_file(&self.hero_extras, ledger) {
            Ok(contents) => self.load_level_file(contents, ledger),
            Err(why) => {
                self.print_message(&why);
                self.print_message("Probably someone removed it.");
                self.end_by_trickery(&why);
                game_panic("Cannot continue this game.");
            }
        }
    }

    /// A file is not what it should be.
    /// C: restore.c:trickery()
    pub(super) fn report_trickery(&mut self, why: &str) {
        self.print_message("Strange, this map is not as I remember it.");
        self.print_message("Somebody is trying some trickery here...");
        self.print_message("This game is void.");
        self.end_by_trickery(why);
    }

    /// Reads the state of the game besides its levels; false if it cannot go
    /// on.
    /// C: restore.c:restgamestate()
    /// C: restore.c:restlevchn()
    /// C: restore.c:restore_gamelog()
    /// C: restore.c:restore_msghistory()
    /// C: restore.c:freefruitchn()
    /// C: end.c:restore_killers()
    /// C: artifact.c:restore_artifacts()
    /// C: rumors.c:restore_oracles()
    /// C: nhlua.c:restore_luadata()
    fn restore_game_state(&mut self, reader: &mut SaveReader) -> Result<bool, SaveError> {
        let user = reader.u64()?;
        self.program.game_id = reader.text(GAME_ID_SIZE)?;
        self.clock.moves = reader.i64()?;
        if user != u64::from(crate::program::playground::user_id()) {
            let converted = std::mem::take(&mut self.program.converted_save_loaded);
            if !converted {
                self.print_message("Saved game was not yours.");
                if !self.options.wizard_mode {
                    return Ok(false);
                }
            }
        }
        let new_context = self.context.action.clone();
        self.context.action = reader.structure(self.context.action.clone())?;
        // C's longs wrap, for a file with impossible turns.
        let context = &mut self.context.action;
        context.seer_turn = context.seer_turn.wrapping_add(self.clock.moves);
        context.digging.last_dig_time =
            context.digging.last_dig_time.wrapping_add(self.clock.moves);
        // C indexes its map with the place being dug, which a game sets only
        // to places of the map (zeros before any digging).
        let dug = context.digging.position;
        if !(0..COLNO as i16).contains(&dug.x) || !(0..ROWNO as i16).contains(&dug.y) {
            return Err(SaveError::Invalid("place being dug"));
        }
        let new_flags = self.flags.clone();
        self.flags = reader.structure(self.flags.clone())?;
        // C indexes its names of menu styles with this.
        let styles = crate::flags::MENU_TRADITIONAL.0..=crate::flags::MENU_PARTIAL.0;
        if !styles.contains(&self.flags.menu_style.0) {
            return Err(SaveError::Invalid("menu style"));
        }
        // And its names of these options' values with these.
        let flags = &self.flags;
        let sort_orders = crate::command::enlightenment::SORT_ORDERS.len();
        if !(UNENCUMBERED..=OVERLOADED).contains(&flags.pickup_burden)
            || !(crate::game_loop::RUN_TPORT..=crate::game_loop::RUN_CRAWL).contains(&flags.runmode)
            || usize::from(flags.vanquished_sort_mode) >= sort_orders
        {
            return Err(SaveError::Invalid("option"));
        }
        // The player can ask for another mode than the saved one.
        self.options.instance_flags.deferred_x = new_flags.explore && !self.flags.explore;
        if self.options.wizard_mode {
            (self.flags.debug, self.flags.explore) = (true, false);
            self.options.instance_flags.deferred_x = false;
        } else if self.flags.debug {
            self.options.wizard_mode = true;
            self.hero_extras.player_name = "wizard".to_owned();
        }
        // C takes the gods of a role that has none (a Priest's) from the
        // role this names, which a game picks among those that have gods; -1
        // has role_init() pick one.
        let roles = &nethack_data::tables::ROLES[..nethack_data::tables::ROLES.len() - 1];
        let pantheon = usize::try_from(self.flags.pantheon)
            .ok()
            .and_then(|p| roles.get(p));
        if self.flags.pantheon != -1 && !pantheon.is_some_and(|r| r.lawful_god.is_some()) {
            return Err(SaveError::Invalid("pantheon"));
        }
        self.role_init();
        self.program.reserved = (reader.i64()?, reader.i32()?);
        self.hero = reader.structure(Hero::default())?;
        self.hero.shapeshifter_species = self.hero.vampire_species;
        self.clock.birthday = read_time(reader, self.clock.now)?;
        self.clock.play_time.total = reader.i64()?;
        read_time(reader, self.clock.now)?;
        self.clock.play_time.counted_until = self.clock.now;
        // C indexes its table of circles with these; -1 is no X-ray vision.
        let radius = 0..crate::display::vision::CIRCLE_START.len() as i32;
        if !radius.contains(&self.hero.night_vision_range)
            || !(self.hero.xray_range == -1 || radius.contains(&self.hero.xray_range))
        {
            return Err(SaveError::Invalid("range of sight"));
        }
        // These go back into the remembered map when the ball or chain moves.
        let glyphs = [self.hero.glyph_under_ball, self.hero.glyph_under_chain];
        if !glyphs.iter().all(|glyph| (0..MAX_GLYPH).contains(glyph)) {
            return Err(SaveError::Invalid("glyph"));
        }
        // C indexes the map and its vision tables with the hero's place.
        let place = self.hero.position;
        if !(0..COLNO as i32).contains(&i32::from(place.x))
            || !(0..ROWNO as i32).contains(&i32::from(place.y))
        {
            return Err(SaveError::Invalid("hero's position"));
        }
        // C indexes its names of hunger with this.
        if self.hero.hunger_state as usize >= crate::interface::status_line::HU_STAT.len() {
            return Err(SaveError::Invalid("hunger"));
        }
        // C indexes the record of advanced skills with the count, and the
        // skills with what the record holds up to it.
        let record = &self.hero.skill_record.0;
        let advanced = usize::try_from(self.hero.skills_advanced).ok();
        let Some(advanced) = advanced.and_then(|count| record.get(..count)) else {
            return Err(SaveError::Invalid("skills"));
        };
        if !advanced
            .iter()
            .all(|&skill| (0..P_NUM_SKILLS.into()).contains(&skill))
        {
            return Err(SaveError::Invalid("skills"));
        }
        // C squares the hero's levels in skills, and names them; a game's
        // are from restricted to grand master.
        use nethack_data::tables::ids::{P_GRAND_MASTER, P_ISRESTRICTED};
        let levels = i16::from(P_ISRESTRICTED)..=i16::from(P_GRAND_MASTER);
        let mut skills = self.hero.weapon_skills.0.iter();
        if !skills.all(|s| levels.contains(&s.skill) && levels.contains(&s.max_skill)) {
            return Err(SaveError::Invalid("skills"));
        }
        // C indexes its alignments with these (aligns[1 - u.ualign.type]),
        // which for a hero are chaotic, neutral or lawful.
        let hero = &self.hero;
        let alignments = [
            hero.alignment.kind,
            hero.base_alignments[0],
            hero.base_alignments[1],
        ];
        if !alignments.iter().all(|a| (-1..=1).contains(a)) {
            return Err(SaveError::Invalid("alignment"));
        }
        // C indexes the hit points and energy gained at each level with it.
        let most = nethack_data::tables::ids::MAXULEV as i32;
        if !(1..=most).contains(&self.hero.experience_level) {
            return Err(SaveError::Invalid("experience level"));
        }
        // C indexes the monster types with these.
        let species = LOW_PM.0..NUMMONS;
        let hero = &self.hero;
        let shifter = hero.vampire_species;
        if !species.contains(&hero.original_species.0)
            || !(shifter == nethack_data::tables::ids::NON_PM || species.contains(&shifter.0))
        {
            return Err(SaveError::Invalid("kind of monster"));
        }
        if !(LOW_PM.0..NUMMONS).contains(&self.hero.current_species.0) {
            return Err(SaveError::Invalid("kind of monster"));
        }
        // A hero is a lycanthrope of a kind of monster or of none. What they
        // rise as after death is a kind of monster, or one of C's markers
        // below NON_PM, which index nothing.
        let hero = &self.hero;
        let lycanthropy = hero.lycanthropy;
        if !(lycanthropy == nethack_data::tables::ids::NON_PM || species.contains(&lycanthropy.0))
            || hero.rises_as >= NUMMONS
        {
            return Err(SaveError::Invalid("kind of monster"));
        }
        self.set_hero_as_monster();
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.bring_into_view(x, y);
        if self.hero.hit_points <= 0
            && (!self.hero.is_polymorphed() || self.hero.polymorph_hit_points <= 0)
        {
            self.hero.position = NOWHERE; // Affects messages.
            self.you("were not healthy enough to survive restoration.");
            self.hero = Hero {
                level: crate::dungeon::LevelAddress {
                    dungeon: 0,
                    level: 1,
                },
                ..Hero::default()
            };
            self.options.instance_flags.deferred_x = false;
            self.flags = new_flags;
            self.context.action = new_context;
            return Ok(false);
        }
        self.hero.previous_level = self.hero.level;

        self.hero_extras.last_killer = reader.structure(SavedKiller::default())?;
        self.context.loop_state.delayed_killers.clear();
        let mut another = self.hero_extras.last_killer.another_follows;
        while another {
            let killer = reader.structure(SavedKiller::default())?;
            another = killer.another_follows;
            let delayed = crate::end_of_game::DelayedKiller {
                property: killer.property as u8,
                proper: killer.format == KILLED_BY,
                name: killer.name,
            };
            self.context.loop_state.delayed_killers.insert(0, delayed);
        }
        self.level_extras.next_timer_id = reader.u64()?;
        self.level_extras.restore_timers(reader, 0)?;
        self.level_extras.restore_lights(reader)?;
        self.hero_extras.inventory = self.restore_objects(reader, LevelSource::Game, false)?;
        self.check_locations(self.hero_extras.inventory, OBJ_INVENT)?;
        // The ball and chain, if they are neither on the floor nor carried.
        let loose = self.restore_objects(reader, LevelSource::Game, false)?;
        self.check_locations(loose, OBJ_FREE)?;
        for id in self.objects.object_chain(loose) {
            self.objects.get_mut(id).next = None;
            let mask = self.objects.get(id).worn_mask;
            if !mask.is_empty() {
                self.set_worn(Some(id), mask);
            }
        }
        self.off_level_lists.migrating_objects =
            self.restore_objects(reader, LevelSource::Game, false)?;
        self.check_locations(self.off_level_lists.migrating_objects, OBJ_MIGRATING)?;
        self.off_level_lists.migrating_monsters =
            self.restore_monsters(reader, LevelSource::Game)?;
        for vitals in &mut self.catalog.monster_vitals {
            *vitals = reader.structure(MonsterVitals::default())?;
        }
        // Some things from here on can show the map too early.
        self.context.defer_see_monsters = true;
        for id in self.objects.object_chain(self.hero_extras.inventory) {
            let mask = self.objects.get(id).worn_mask;
            if !mask.is_empty() {
                self.set_worn(Some(id), mask);
            }
        }
        // The player gets a reminder about bashing in the next fight with
        // bare hands or an unusual item.
        let weapon = self.hero_extras.worn.weapon.take();
        self.set_weapon(weapon);
        let unusual = [Some(PICK_AXE), Some(GRAPPLING_HOOK), None];
        if unusual.contains(
            &self
                .hero_extras
                .worn
                .weapon
                .map(|w| self.objects.get(w).kind),
        ) {
            self.hero_extras.wielding_non_weapon = true;
        }
        self.restore_dungeon(reader)?;
        self.context.loop_state.hero_sequence = self.clock.moves << 3;
        self.hero_extras.quest_status = reader.structure(Default::default())?;
        for spell in &mut self.hero_extras.spellbook {
            *spell = reader.structure(Default::default())?;
            // C indexes its object types and their skills with the id. A game
            // learns only the spells of books, at the book's level.
            use nethack_data::tables::ids::{SPE_CHAIN_LIGHTNING, SPE_DIG};
            let learnable = (SPE_DIG.0..=SPE_CHAIN_LIGHTNING.0).contains(&spell.id.0);
            if spell.id != crate::hero::new_hero::NO_SPELL
                && !(learnable && (1..=7).contains(&spell.level))
            {
                return Err(SaveError::Invalid("spell"));
            }
        }
        for state in &mut self.catalog.artifacts.states {
            *state = reader.structure(Default::default())?;
        }
        for artifact in &mut self.catalog.artifacts.discovered {
            let number = reader.i16()?;
            // C indexes its artifacts with this; 0 is an empty place.
            if !(0..=NROFARTIFACTS).contains(&number) {
                return Err(SaveError::Invalid("artifact"));
            }
            *artifact = (number != 0).then_some(nethack_data::tables::ArtifactNumber(number));
        }
        self.customize_artifacts();
        let oracles = reader.count()?;
        let offsets = (0..oracles).map(|_| reader.u64().map(|offset| offset as usize));
        let offsets: Vec<usize> = offsets.collect::<Result<_, _>>()?;
        let oracle_offsets = &mut self.dungeon_state.oracle_offsets;
        oracle_offsets.offsets = (oracles > 0).then_some(offsets);
        // C then has no need to read the file.
        oracle_offsets.unopenable &= oracles == 0;
        self.hero_extras.role_name = reader.text(32)?;
        // A game that C 5.0.0 restored was saved again without it (UB-081).
        if self.hero_extras.role_name.is_empty() {
            let female = if self.hero.is_polymorphed() {
                self.hero.own_female
            } else {
                self.flags.female
            };
            let names = self.hero_extras.role.name;
            let name = names.female.filter(|_| female).or(names.male);
            self.hero_extras.role_name = name.unwrap_or_default().to_owned();
        }
        self.catalog.player_fruit = reader.text(32)?;
        self.catalog.fruits = reader.fruits()?;
        self.catalog.restore_object_types(reader)?;
        self.restore_messages(reader)?;
        let size = reader.count()?;
        let mut variables = reader.take(size)?.to_vec();
        variables.truncate(variables.iter().position(|&b| b == 0).unwrap_or(size));
        self.restore_core_variables(&variables)?;
        self.relink(LevelSource::Game, &[])?;
        self.catalog.enrage_erinyes(self.hero.alignment.abuse);
        Ok(true)
    }

    /// Reads the messages that the player can look back at, and the log of
    /// major events.
    fn restore_messages(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        let mut count = 0;
        loop {
            match reader.i32()? {
                -1 => break,
                size @ 0..256 => {
                    let message = reader.text(size as usize)?;
                    self.window.put_message_history(Some(&message), true);
                    count += 1;
                }
                _ => return Err(SaveError::Invalid("message")),
            }
        }
        if count > 0 {
            self.window.put_message_history(None, true);
        }
        loop {
            match reader.i32()? {
                -1 => return Ok(()),
                size @ 0..512 => {
                    let text = reader.text(size as usize)?;
                    let entry = reader.structure(SavedLogEntry::default())?;
                    self.interface.game_log_add(
                        ChronicleEvents::from_bits_retain(entry.flags),
                        entry.turn,
                        &text,
                    );
                }
                _ => return Err(SaveError::Invalid("logged event")),
            }
        }
    }

    /// C: dungeon.c:restore_dungeon()
    fn restore_dungeon(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        use crate::dungeon::init::{Branch, BranchType, PlacedLevel};
        use crate::dungeon::{Dungeon, DungeonDefinition, LevelDefinition, LevelFlags};

        let nowhere = crate::dungeon::LevelAddress::default();
        self.topology = Default::default();
        for index in 0..reader.count()? {
            let dungeon = reader.structure(Dungeon {
                index: index as i16,
                definition: DungeonDefinition {
                    name: String::new(),
                    bone_id: None,
                    proto_file: None,
                    fill_level: None,
                    theme_rooms: None,
                    base: 0,
                    range: 0,
                    entry: 0,
                    chance: 0,
                    flags: LevelFlags::default(),
                },
                entry_level: 0,
                level_count: 0,
                deepest_reached: 0,
                ledger_start: 0,
                depth_start: None,
            })?;
            self.topology.dungeons.push(dungeon);
        }
        reader.structure(NamedPlaces(&mut self.topology))?;
        self.topology.castle_tune = reader.text(6)?;
        for _ in 0..reader.count()? {
            let branch = reader.structure(Branch {
                id: 0,
                kind: BranchType::Stair,
                end1: nowhere,
                end2: nowhere,
                end1_up: false,
            })?;
            self.topology.connections.push(branch);
        }
        let count = reader.count()?;
        if count >= MAX_LEVELS {
            return Err(SaveError::Invalid("number of levels"));
        }
        self.dungeon_state.level_info = reader.take(count)?.to_vec();
        self.dungeon_state.level_info.resize(MAX_LEVELS, 0);
        self.level_extras.invocation_position = reader.coord()?;
        self.dungeon_state
            .restore_seen_levels(&self.topology, reader)?;
        for _ in 0..reader.count()? {
            let level = reader.structure(PlacedLevel {
                definition: LevelDefinition {
                    dungeon: 0,
                    name: String::new(),
                    bone_id: None,
                    chain_level: None,
                    base: 0,
                    range: 0,
                    random_variants: 0,
                    chance: 0,
                    flags: LevelFlags::default(),
                },
                address: nowhere,
                flags: LevelFlags::default(),
            })?;
            self.topology.special_levels.push(level);
        }
        // C indexes its dungeons with these; a game's are all in them. (Not so
        // the ends of the branches: until a vault gets the portal to Fort
        // Ludios, C keeps its end past the last dungeon.)
        let topology = &self.topology;
        let count = topology.dungeons.len();
        let addresses = (topology.named_levels.values().copied())
            .chain(topology.special_levels.iter().map(|level| level.address));
        if !addresses
            .into_iter()
            .all(|address| usize::try_from(address.dungeon).is_ok_and(|d| d < count))
        {
            return Err(SaveError::Invalid("dungeon"));
        }
        // C finds these levels by name, and its special levels and dungeons
        // by these numbers. A game has every named level but the Big Room
        // (which only some have; the file holds zeros for a level it lacks)
        // in its dungeon's levels, names each special level, and has each
        // special dungeon.
        let special = &topology.special_dungeons;
        let in_dungeon = |address: crate::dungeon::LevelAddress| {
            (1..=topology.dungeons[address.dungeon as usize].level_count).contains(&address.level)
        };
        if !crate::dungeon::init::LEVEL_NAMES
            .iter()
            .filter(|&&name| name != "bigrm")
            .all(|&name| topology.named_levels.contains_key(name))
            || !topology
                .named_levels
                .values()
                .all(|&address| in_dungeon(address))
            || !topology
                .special_levels
                .iter()
                .all(|level| in_dungeon(level.address) && !level.definition.name.is_empty())
            || ![
                special.quest,
                special.sokoban,
                special.mines,
                special.tower,
                special.tutorial,
            ]
            .iter()
            .all(|&d| usize::try_from(d).is_ok_and(|d| d < count))
        {
            return Err(SaveError::Invalid("named level"));
        }
        // C keeps a flag of each level in a table of MAXLINFO, and counts
        // levels from the last dungeon.
        if topology.dungeons.is_empty()
            || !usize::try_from(topology.max_ledger_number()).is_ok_and(|count| count <= MAX_LEVELS)
        {
            return Err(SaveError::Invalid("number of levels"));
        }
        Ok(())
    }

    /// The saved games of this user: the name of each hero with their role, race,
    /// gender and alignment, and how the game is played.
    /// C: files.c:get_saved_games()
    /// C: files.c:plname_from_file()
    /// C: restore.c:get_plname_from_file()
    /// C: files.c:strcmp_wrap()
    pub(crate) fn saved_games(&mut self) -> Vec<(String, char)> {
        let Some(directory) = self.program.playground.path("save") else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(directory) else {
            return Vec::new();
        };
        let user = crate::program::playground::user_id().to_string();
        let mut games = Vec::new();
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            // C reads the number of whatever starts with one.
            let digits = file.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0
                || file[..digits].parse::<u32>().ok() != user.parse().ok()
                || digits == file.len()
            {
                continue;
            }
            let name = format!("save/{file}");
            let name = crate::program::playground::without_compression(&name);
            self.uncompress_file(&name);
            let contents = self.program.playground.read(&name).ok();
            // Only a file that could be opened is compressed again.
            let opened = contents.is_some();
            let id = contents.and_then(|contents| {
                let mut reader = SaveReader::new(contents);
                let checked = self.check_header(&mut reader, Some(&name));
                checked.ok()?.ok()?;
                if reader.count().ok()? != PLAYER_ID_SIZE {
                    return None;
                }
                let id = reader.take(PLAYER_ID_SIZE).ok()?.to_vec();
                let mode = char::from(id[PLAYER_ID_SIZE - 1]);
                if !"-XD".contains(mode) {
                    return None;
                }
                // The role and the rest come after the name.
                let shown = &id[..PLAYER_ID_SIZE - 2];
                let end = shown.iter().position(|&c| c == 0)?;
                let mut text = shown.to_vec();
                text[end] = b'-';
                let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
                Some((String::from_utf8_lossy(&text[..end]).into_owned(), mode))
            });
            if opened {
                self.compress_file(&name);
            }
            games.extend(id);
        }
        games.sort();
        games
    }

    /// Looks for a saved game of this player and goes on with it; false if
    /// there is none that can be used.
    /// C: files.c:restore_saved_game()
    /// C: files.c:problematic_savefile()
    pub fn restore_saved_game(&mut self) -> bool {
        let name = self.program.save_file_name(&self.hero_extras);
        self.uncompress_file(&name);
        let Ok(contents) = self.program.playground.read(&name) else {
            return false;
        };
        let mut reader = SaveReader::new(contents);
        match self.check_header(&mut reader, Some(&name)) {
            Ok(Ok(())) => {}
            Ok(Err(problem)) => {
                let what = match problem {
                    HeaderProblem::Outdated => "an outdated savefile",
                    HeaderProblem::Sizes => "a generic savefile mismatch",
                };
                self.raw_print_message(&format!("\n{name} is {what}\n"));
                return false;
            }
            Err(error) => {
                self.print_message(&error.to_string());
                return false;
            }
        }
        self.program.playground.set_readable(&name, false); // Disallow parallel restores.
        self.print_message("Restoring save file...");
        self.window.mark_synch();
        match self.restore_game(reader) {
            Ok(true) => {}
            Ok(false) => return false,
            Err(error) => {
                // C's error() ends the program here.
                self.print_message(&error.to_string());
                let messages = self.interface.windows.message;
                self.window.display_window(messages, true);
                self.program.delete_save_file(&self.hero_extras);
                game_panic("Error restoring old game.");
            }
        }
        if self.flags.explore {
            self.you("are in non-scoring explore/discovery mode.");
        }
        if self.flags.explore || self.options.wizard_mode {
            if self.ask_yes_no("Do you want to keep the save file?", "yn", b'n', true) == b'n' {
                self.program.delete_save_file(&self.hero_extras);
            } else {
                self.program.playground.set_readable(&name, true);
                self.compress_file(&name);
            }
        }
        true
    }

    /// Splits a save file into level files and goes on with the game.
    /// C: restore.c:dorecover()
    /// C: restore.c:restlevelfile()
    /// C: restore.c:restlevelstate()
    fn restore_game(&mut self, mut reader: SaveReader) -> Result<bool, SaveError> {
        self.program.state.restoring = Restoring::GameState;
        self.hero_extras.restore_player_name(&mut reader)?;
        self.restore_level(&mut reader, None, LevelSource::Game)?;
        if !self.restore_game_state(&mut reader)? {
            let messages = self.interface.windows.message;
            self.window.display_window(messages, true);
            self.save_level_and_free();
            self.program.delete_save_file(&self.hero_extras);
            (self.hero.saved_steed, self.hero.saved_stuck_to) = (None, None);
            self.program.state.restoring = Restoring::No;
            return Ok(false);
        }
        let dungeons = self.topology.dungeons.len();
        if !usize::try_from(self.hero.level.dungeon).is_ok_and(|d| d < dungeons) {
            return Err(SaveError::Invalid("dungeon"));
        }
        // C takes a level 0 for one that is being left or saved, and more than
        // the dungeon has for none; a game's hero is on a level of the
        // dungeon.
        let levels = self.topology.dungeons[self.hero.level.dungeon as usize].level_count;
        if !(1..=levels).contains(&self.hero.level.level) {
            return Err(SaveError::Invalid("level"));
        }
        // After the object classes are known.
        self.catalog.object_types.init_class_probabilities();
        let here = self.topology.ledger_no(self.hero.level);
        // C indexes its levels with these; a game's are in range.
        let is_level = |ledger: i32| (1..MAX_LEVELS as i32).contains(&ledger);
        if !is_level(here) {
            return Err(SaveError::Invalid("level"));
        }
        self.put_restored_level(here);
        self.program.state.restoring = Restoring::Levels;
        (self.hero.stuck_to, self.hero.steed) = (None, None);
        while !reader.at_end() {
            let ledger = i32::from(reader.i8()?);
            if !is_level(ledger) {
                return Err(SaveError::Invalid("level"));
            }
            self.restore_level(&mut reader, Some(ledger), LevelSource::Game)?;
            self.put_restored_level(ledger);
        }
        reader.rewind();
        let _ = self.check_header(&mut reader, None)?;
        self.hero_extras.restore_player_name(&mut reader)?;
        self.program.state.restoring = Restoring::CurrentLevel;
        self.restore_level(&mut reader, None, LevelSource::Game)?;
        // C follows these to the monster, which in a game is on this level;
        // an engulfed hero always has one.
        let here = self.monsters.monster_chain(self.level.monsters);
        let (stuck_to, steed) = (self.hero.stuck_to, self.hero.steed);
        if (self.hero.swallowed && stuck_to.is_none())
            || [stuck_to, steed]
                .iter()
                .flatten()
                .any(|id| !here.contains(id))
        {
            return Err(SaveError::Invalid("engulfer, holder or steed"));
        }
        self.program.state.something_worth_saving = true;
        if !self.options.wizard_mode && !self.flags.explore {
            self.program.delete_save_file(&self.hero_extras);
        }
        if self.topology.is_named(self.hero.level, "rogue") {
            self.display
                .symbols
                .assign_graphics(crate::display::symbols::GraphicsSet::Rogue);
        }
        self.reset_glyph_map(crate::display::GlyphMapTrigger::LevelChange);
        self.hero_extras.set_max_rank_title_length();
        if self.hero_extras.worn.ball.is_some() != self.hero_extras.worn.chain.is_some() {
            self.impossible("restgamestate: lost ball & chain");
            self.set_worn(None, W_CHAIN);
            self.set_worn(None, W_BALL);
        }
        self.finish_objects_in_use(false);
        self.reglyph_dark_room();
        self.vision_reset();
        self.display.vision.full_recalc = true;
        self.run_timers(); // Expire all timers that have gone off while away.
        self.program.state.restoring = Restoring::No;
        // The first checkpoint of the restored session: every level file has
        // been written and the current level read back in.
        self.save_current_state();
        if self.interface.message_state.early_raw_messages != 0
            && !self.program.state.beyond_savefile_load
        {
            // Give the player a chance to see them.
            self.interface.message_state.early_raw_messages = 0;
            self.window.wait_synch();
        }
        (self.hero.saved_steed, self.hero.saved_stuck_to) = (None, None);
        self.program.state.beyond_savefile_load = true;
        self.redraw_screen();
        let messages = self.interface.windows.message;
        self.clear_window(messages);
        self.welcome(false);
        self.check_special_room(false);
        Ok(true)
    }

    /// Puts the current level in its file.
    /// C: restore.c:restlevelfile()
    fn put_restored_level(&mut self, ledger: i32) {
        let mut writer = crate::persistence::save_layout::SaveWriter::default();
        self.save_level(&mut writer, ledger, true);
        if let Err(why) = self.write_level_file(ledger, &writer.finish().0) {
            // Don't attempt to make a panic save.
            self.program.state.something_worth_saving = false;
            game_panic(format_args!("restlevelfile: {why}"));
        }
    }

    /// Things that were being used up when the game was saved are gone.
    /// C: restore.c:inven_inuse()
    fn finish_objects_in_use(&mut self, quietly: bool) {
        for id in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.get(id).in_use {
                if !quietly {
                    let name = self.object_name(id);
                    self.print_message(&format!("Finishing off {name}..."));
                }
                self.use_up(id);
            }
        }
    }
}

impl Level {
    /// C: engrave.c:rest_engravings()
    fn restore_engravings(
        &mut self,
        clock: &Clock,
        reader: &mut SaveReader,
    ) -> Result<(), SaveError> {
        self.engravings.clear();
        while reader.i32()? != 0 {
            let saved = reader.structure(SavedEngraving::default())?;
            let size = saved.text_size as usize;
            let mut engraving = saved.engraving;
            engraving.actual = reader.text(size)?;
            engraving.remembered = reader.text(size)?;
            engraving.pristine = reader.text(size)?;
            engraving.skip_spaces();
            // Finished, as the hero must be to move again.
            engraving.time = clock.moves;
            self.engravings.insert(0, engraving);
        }
        Ok(())
    }

    /// C: mkroom.c:rest_rooms()
    /// C: mkroom.c:rest_room()
    fn restore_rooms(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        /// Reads a room's subrooms into `subrooms`. C counts a subroom only
        /// after reading it, so one that has subrooms itself is overwritten by
        /// them: UB-079 (docs/upstream-bugs.md), bug-compatible with C.
        fn read_room(
            reader: &mut SaveReader,
            subrooms: &mut Vec<Room>,
            count: &mut usize,
            at: Option<usize>,
        ) -> Result<Room, SaveError> {
            let mut room = reader.structure(Room::ordinary(0, 0, 0, 0))?;
            // C indexes the map with a room's floor and walls, and picks
            // spots between its bounds. A game makes a room inside the map's
            // edge (mklev.c:do_room_or_subroom()), and flipping a level
            // keeps it there.
            let columns = 1..=crate::dungeon::level::COLNO as i16 - 2;
            let rows = 1..=crate::dungeon::level::ROWNO as i16 - 2;
            if !(columns.contains(&room.low_x)
                && columns.contains(&room.high_x)
                && rows.contains(&room.low_y)
                && rows.contains(&room.high_y)
                && room.low_x <= room.high_x
                && room.low_y <= room.high_y)
            {
                return Err(SaveError::Invalid("room"));
            }
            if let Some(at) = at {
                put(subrooms, at, room.clone());
            }
            let mut index = 0;
            // The count is in the room that the subroom may overwrite.
            while index < at.map_or(room.subrooms.len(), |at| subrooms[at].subrooms.len()) {
                let place = *count;
                match at {
                    Some(at) => subrooms[at].subrooms[index] = place,
                    None => room.subrooms[index] = place,
                }
                read_room(reader, subrooms, count, Some(place))?;
                *count += 1;
                index += 1;
            }
            Ok(room)
        }
        fn put(subrooms: &mut Vec<Room>, at: usize, room: Room) {
            let empty = Room {
                needs_joining: false,
                ..Room::ordinary(0, 0, 0, 0)
            };
            if subrooms.len() <= at {
                subrooms.resize(at + 1, empty);
            }
            subrooms[at] = room;
        }
        let rooms = reader.count()?;
        if rooms > crate::dungeon::level::MAX_ROOMS {
            return Err(SaveError::Invalid("number of rooms"));
        }
        let (mut subrooms, mut count) = (Vec::new(), 0);
        self.rooms = (0..rooms)
            .map(|_| read_room(reader, &mut subrooms, &mut count, None))
            .collect::<Result<_, _>>()?;
        if count > subrooms.len() {
            put(
                &mut subrooms,
                count - 1,
                Room {
                    needs_joining: false,
                    ..Room::ordinary(0, 0, 0, 0)
                },
            );
        }
        if count > crate::dungeon::level::MAX_ROOMS {
            return Err(SaveError::Invalid("number of subrooms"));
        }
        self.subrooms = subrooms;
        Ok(())
    }

    /// C: worm.c:rest_worm()
    fn restore_worms(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        let worms = &mut self.worms;
        for segments in &mut worms.segments[1..] {
            let count = reader.count()?;
            let places = (0..count).map(|_| reader.coord());
            let places: Vec<Coord> = places.collect::<Result<_, _>>()?;
            // C marks the map with these; a segment off the map is at 0,0.
            let in_map =
                |at: &Coord| (0..COLNO as i16).contains(&at.x) && (0..ROWNO as i16).contains(&at.y);
            if !places.iter().all(in_map) {
                return Err(SaveError::Invalid("place of a worm's segment"));
            }
            *segments = (count > 0).then_some(places);
        }
        for turn in &mut worms.grow_time {
            *turn = reader.i64()?;
        }
        Ok(())
    }
}

impl Catalog {
    /// C: o_init.c:restnames()
    fn restore_object_types(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        for base in &mut self.object_types.bases {
            *base = reader.i32()?;
        }
        // C indexes the object types with these; a game's are in order.
        let bases = &self.object_types.bases;
        let in_range = bases.iter().all(|&b| (0..=NUM_OBJECTS as i32).contains(&b));
        if !in_range || !bases.is_sorted() {
            return Err(SaveError::Invalid("first object of a class"));
        }
        let count = self.object_types.discoveries.len();
        for discovery in &mut self.object_types.discoveries {
            let object_type = reader.i16()?;
            if !usize::try_from(object_type).is_ok_and(|t| t < count) {
                return Err(SaveError::Invalid("object type"));
            }
            *discovery = ObjectTypeId(object_type);
        }
        for index in 0..count {
            reader.structure(SavedObjectType {
                types: &mut self.object_types,
                index,
            })?;
        }
        for name in self.object_types.called_names[..count].iter_mut().flatten() {
            let size = reader.count()?;
            *name = reader.text(size)?;
        }
        Ok(())
    }
}

impl HeroExtras {
    /// Reads who the hero of a save file is; only the name matters. C panics
    /// at a size or a mode that cannot be; the port gives up on the file as
    /// for anything else impossible in it.
    /// C: restore.c:get_plname_from_file()
    /// C: restore.c:plnabort()
    fn restore_player_name(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        const NAME_SIZE: usize = 32;
        if reader.count()? != PLAYER_ID_SIZE {
            return Err(SaveError::Invalid("player"));
        }
        let id = reader.take(PLAYER_ID_SIZE)?.to_vec();
        if !b"-XD".contains(&id[PLAYER_ID_SIZE - 1]) {
            return Err(SaveError::Invalid("player"));
        }
        self.player_name = SaveReader::new(id).text(NAME_SIZE - 1)?;
        Ok(())
    }
}

impl Program {
    /// The new id of the thing or monster that bones call `old`.
    /// C: restore.c:lookup_id_mapping()
    fn id_from_bones(&self, old: u32) -> Option<u32> {
        self.bones_ids.get(&old).copied()
    }
}

impl LevelExtras {
    /// Reads timers; those of bones end `adjustment` turns later.
    /// C: timeout.c:restore_timers()
    /// C: timeout.c:relink_timers()
    fn restore_timers(
        &mut self,
        reader: &mut SaveReader,
        adjustment: i64,
    ) -> Result<Vec<u64>, SaveError> {
        let mut ids = Vec::new();
        for _ in 0..reader.count()? {
            let mut timer = reader.structure(Timer {
                timeout: 0,
                id: 0,
                kind: TIMER_GLOBAL,
                function_index: 0,
                argument: TimerArg::Global(0),
                needs_fixup: false,
            })?;
            // C calls its timer functions through a table with this index,
            // and each takes its argument as an object, or the ice's place,
            // which indexes its map: a game's ice is on the map.
            let fits = match timer.argument {
                TimerArg::Location(at) => {
                    timer.function_index == MELT_ICE_AWAY
                        && crate::dungeon::level::is_on_map(at.x, at.y)
                }
                TimerArg::Object(_) => (0..MELT_ICE_AWAY).contains(&timer.function_index),
                TimerArg::Monster(_) | TimerArg::Global(_) => false,
            };
            if !fits {
                return Err(SaveError::Invalid("timer"));
            }
            timer.timeout = timer.timeout.wrapping_add(adjustment);
            ids.push(timer.id);
            self.insert_timer(timer);
        }
        Ok(ids)
    }

    /// C: light.c:restore_light_sources()
    fn restore_lights(&mut self, reader: &mut SaveReader) -> Result<(), SaveError> {
        for _ in 0..reader.count()? {
            let light = reader.structure(LightSource {
                position: Coord { x: 0, y: 0 },
                range: 0,
                flags: 0,
                kind: LS_OBJECT,
                id: LightId::Flash,
            })?;
            // C indexes its circle tables with the range; a game makes no
            // light outside 1..=MAX_RADIUS.
            if !(1..=crate::display::light::MAX_RADIUS).contains(&light.range) {
                return Err(SaveError::Invalid("light source"));
            }
            self.lights.insert(0, light);
        }
        Ok(())
    }
}

/// A date and time as 14 digits.
/// C: calendar.c:time_from_yyyymmddhhmmss()
fn read_time(reader: &mut SaveReader, now: i64) -> Result<i64, SaveError> {
    let digits = reader.text(14)?;
    nethack_data::support::calendar::time_from_digits(&digits, now)
        .ok_or(SaveError::Invalid("date"))
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(test)]
#[cfg(not(miri))]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::Path;
    use std::rc::Rc;

    use crate::game::Game;
    use crate::interface::window::HeadlessWindowPort;
    use crate::program::startup::StartupOptions;

    /// A game for seed 1, made with `new_game()` if `new`; prompts get `keys`.
    fn game(new: bool, keys: &[u8]) -> Game {
        game_and_keys(new, keys).0
    }

    /// [`game`], with the keys still to be typed.
    fn game_and_keys(new: bool, keys: &[u8]) -> (Game, Rc<RefCell<VecDeque<u8>>>) {
        let options = StartupOptions {
            seed: 1,
            role: "Val".to_owned(),
            player_name: "fuzzer".to_owned(),
            data_directory: Some(crate::REFERENCE_DAT_DIR.into()),
            ..StartupOptions::default()
        };
        let mut window = HeadlessWindowPort::new();
        window.scripted_prompts = true;
        window.push_input(keys);
        let queue = window.input_queue();
        let mut game = options.game_with_window(Box::new(window), None);
        game.init_windows();
        game.init_sound_display_windows();
        if new {
            game.new_game(Path::new(crate::REFERENCE_DAT_DIR), false, Some(1))
                .expect("seed 1 makes a game");
        }
        (game, queue)
    }

    /// The save file of a new game that `damage` changed first.
    fn damaged_save(damage: impl FnOnce(&mut Game)) -> Vec<u8> {
        let mut game = game(true, &[]);
        damage(&mut game);
        assert!(game.save_game(), "the game saves");
        game.program
            .playground
            .read(&game.program.save_file_name(&game.hero_extras))
            .expect("the game was saved")
    }

    /// What restoring `save` and then doing `then` panicked with, if it did.
    fn panic_from(save: &[u8], then: impl FnOnce(&mut Game)) -> Option<String> {
        panic_from_typing(save, None, then)
    }

    /// [`panic_from`], with only `keys` to be typed after restoring if given.
    fn panic_from_typing(
        save: &[u8],
        keys: Option<&[u8]>,
        then: impl FnOnce(&mut Game),
    ) -> Option<String> {
        let failure = catch_unwind(AssertUnwindSafe(|| {
            let (mut game, queue) = game_and_keys(false, &[b'n', 0x1b, 0x1b, 0x1b]);
            let name = game.program.save_file_name(&game.hero_extras);
            game.program
                .playground
                .write(&name, save)
                .expect("in memory");
            assert!(game.restore_saved_game(), "the game is restored");
            if let Some(keys) = keys {
                let mut queue = queue.borrow_mut();
                queue.clear();
                queue.extend(keys);
            }
            then(&mut game);
        }))
        .err()?;
        let text = failure.downcast_ref::<&str>().map(|t| (*t).to_owned());
        Some(
            text.or_else(|| failure.downcast_ref::<String>().cloned())
                .unwrap_or_default(),
        )
    }

    /// Restoring `save` fails as C's error() ends the game, before `then`
    /// can use what the file holds.
    fn assert_refused(save: &[u8], then: impl FnOnce(&mut Game)) {
        let failure = panic_from(save, then);
        assert_eq!(failure.as_deref(), Some("Error restoring old game."));
    }

    #[test]
    fn impossible_menu_styles_are_refused() {
        let save = damaged_save(|g| g.flags.menu_style = crate::flags::MenuStyle(9));
        assert_refused(&save, |g| {
            g.all_options_command();
        });
    }

    #[test]
    fn impossible_skill_records_are_refused() {
        let save = damaged_save(|g| {
            g.hero.skills_advanced = 1;
            g.hero.skill_record.0[0] = 1000;
        });
        assert_refused(&save, |g| g.drain_weapon_skill(1));
        let save = damaged_save(|g| g.hero.skills_advanced = 61);
        assert_refused(&save, |g| g.drain_weapon_skill(1));
    }

    #[test]
    fn impossible_skill_levels_are_refused() {
        use nethack_data::tables::ids::P_LONG_SWORD;
        let damages: [fn(&mut Game); 3] = [
            |g| g.hero.weapon_skills.0[P_LONG_SWORD.index()].skill = 30000,
            |g| g.hero.weapon_skills.0[P_LONG_SWORD.index()].skill = -1,
            |g| g.hero.weapon_skills.0[P_LONG_SWORD.index()].max_skill = 7,
        ];
        for damage in damages {
            assert_refused(&damaged_save(damage), |g| {
                g.use_skill(P_LONG_SWORD, 1);
            });
        }
    }

    #[test]
    fn impossible_alignments_of_the_hero_are_refused() {
        let damages: [fn(&mut Game); 3] = [
            |g| g.hero.alignment.kind = 2,
            |g| g.hero.base_alignments[0] = -128,
            |g| g.hero.base_alignments[1] = 100,
        ];
        for damage in damages {
            assert_refused(&damaged_save(damage), |g| {
                g.save_game();
            });
        }
    }

    #[test]
    fn heroes_on_no_level_of_their_dungeon_are_refused() {
        use crate::dungeon::LevelAddress;
        // The Dungeons of Doom have fewer than 60 levels; level 0 of a later
        // dungeon has the ledger number of a level of the one before.
        for (dungeon, level) in [(0, 60), (2, 0)] {
            let save = damaged_save(|g| g.hero.level = LevelAddress { dungeon, level });
            assert_refused(&save, |_| {});
        }
    }

    /// A saddled pony that is trapped where there is no trap can be ridden.
    #[test]
    fn trapped_monsters_without_traps_are_not_held() {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_PONY};
        let save = damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let pony = g.make_monster(Some(PM_PONY), at, NO_MM_FLAGS);
            let pony = pony.expect("there is room");
            g.put_saddle_on_monster(None, pony);
            let pony = g.monsters.get_mut(pony);
            (pony.tameness, pony.peaceful, pony.trapped) = (10, true, true);
        });
        let ride = |g: &mut Game| {
            g.context.queue_direction(1, 0, 0);
            g.ride_command();
        };
        assert_eq!(panic_from(&save, ride), None);
    }

    /// The next id would be that of an object or monster in use.
    #[test]
    fn ids_ahead_of_the_next_one_are_refused() {
        use nethack_data::tables::ids::LONG_SWORD;
        let save = damaged_save(|g| g.context.action.next_id = 1);
        assert_refused(&save, |g| {
            g.make_object(LONG_SWORD, false, false);
        });
    }

    /// The save file of a new game whose hero also carries an object of
    /// type `kind` with `corpse_species`.
    fn save_carrying(kind: nethack_data::tables::ObjectTypeId, corpse_species: i32) -> Vec<u8> {
        damaged_save(|g| {
            let object = g.make_object(kind, false, false);
            g.objects.get_mut(object).corpse_species = corpse_species;
            g.add_to_inventory(object);
        })
    }

    /// Names everything the hero carries.
    fn name_inventory(game: &mut Game) {
        for object in game.objects.object_chain(game.hero_extras.inventory) {
            game.full_object_name(object);
        }
    }

    #[test]
    fn impossible_species_of_objects_are_refused() {
        use nethack_data::tables::ids::{CORPSE, EGG, LEASH, NON_PM};
        assert_refused(&save_carrying(CORPSE, 5000), name_inventory);
        assert_refused(&save_carrying(EGG, -2), name_inventory);
        // An egg of no kind, and a leash's pet, which the field also holds.
        let none = i32::from(NON_PM.0);
        assert_eq!(panic_from(&save_carrying(EGG, none), name_inventory), None);
        assert_eq!(
            panic_from(&save_carrying(LEASH, 5000), name_inventory),
            None
        );
    }

    /// The save file of a new game whose hero also carries an object of
    /// type `kind` that `damage` changed.
    fn save_with_damaged_object(
        kind: nethack_data::tables::ObjectTypeId,
        damage: impl FnOnce(&mut crate::object::Object),
    ) -> Vec<u8> {
        damaged_save(|g| {
            let object = g.make_object(kind, false, false);
            damage(g.objects.get_mut(object));
            g.add_to_inventory(object);
        })
    }

    /// What impossible() has reported.
    fn impossibilities(game: &Game) -> String {
        let log = game.program.playground.read("paniclog");
        String::from_utf8_lossy(&log.unwrap_or_default()).into_owned()
    }

    /// C names an object whose class has no name "glorkum" and reports it.
    #[test]
    fn objects_of_no_class_are_named_as_c_does() {
        use nethack_data::tables::ids::{ILLOBJ_CLASS, LONG_SWORD};
        let save = save_with_damaged_object(LONG_SWORD, |o| o.class = ILLOBJ_CLASS);
        let named = |g: &mut Game| {
            name_inventory(g);
            let reported = format!("xname_flags: glorkum {ILLOBJ_CLASS} {} 0", LONG_SWORD.0);
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, named), None);
    }

    /// The first object of type `kind` the hero carries.
    fn carried(game: &Game, kind: nethack_data::tables::ObjectTypeId) -> crate::game::ObjectId {
        let inventory = game.objects.object_chain(game.hero_extras.inventory);
        let mut objects = inventory.into_iter();
        objects
            .find(|&o| game.objects.get(o).kind == kind)
            .expect("the hero carries it")
    }

    /// C reports armor of an unknown category when it is named or taken
    /// off, finds it a silly thing to wear, and goes on.
    #[test]
    fn armor_of_no_category_is_handled_as_c_does() {
        use nethack_data::tables::ids::SMALL_SHIELD;
        // A Valkyrie wears her small shield.
        let save = damaged_save(|g| g.catalog.object_types.types[SMALL_SHIELD.index()].subtype = 9);
        let removed = |g: &mut Game| {
            let shield = carried(g, SMALL_SHIELD);
            let name = g.armor_simple_name(shield);
            let reported = format!("unknown armor category ({name} => 9)");
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
            g.take_off_command();
            let reported = format!("Taking off unknown armor ({}: 9), no delay", SMALL_SHIELD.0);
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, removed), None);
        let save = damaged_save(|g| {
            let shield = g
                .hero_extras
                .worn
                .shield
                .expect("a Valkyrie wears a shield");
            g.set_worn(None, g.objects.get(shield).worn_mask);
            g.catalog.object_types.types[SMALL_SHIELD.index()].subtype = 9;
        });
        let worn = |g: &mut Game| {
            let shield = carried(g, SMALL_SHIELD);
            assert_eq!(g.objects.get(shield).inventory_letter, b'c' as i8);
            g.wear_command();
            assert_eq!(g.hero_extras.worn.shield, None);
        };
        assert_eq!(panic_from_typing(&save, Some(b"c"), worn), None);
    }

    #[test]
    fn objects_in_impossible_places_are_refused() {
        use crate::object::{OBJ_BURIED, OBJ_CONTAINED, OBJ_INVENT, OBJ_MINVENT};
        use nethack_data::tables::ids::{DAGGER, LONG_SWORD};
        let take_out = |g: &mut Game| {
            let dagger = carried(g, DAGGER);
            g.extract_object(dagger);
        };
        // The Valkyrie's dagger.
        for location in [OBJ_CONTAINED, OBJ_MINVENT, 100] {
            let save = damaged_save(|g| {
                let dagger = carried(g, DAGGER);
                g.objects.get_mut(dagger).location = location;
            });
            assert_refused(&save, take_out);
        }
        // A buried object said to be carried.
        let save = damaged_save(|g| {
            let sword = g.make_object(LONG_SWORD, false, false);
            g.objects.get_mut(sword).position = g.hero.position;
            g.bury_an_object(sword);
            assert_eq!(g.objects.get(sword).location, OBJ_BURIED);
            g.objects.get_mut(sword).location = OBJ_INVENT;
        });
        assert_refused(&save, |g| {
            let buried = g.level.buried_objects.expect("the sword is buried");
            g.extract_object(buried);
        });
    }

    /// Worn masks are kept as read; C reports merging a stack worn
    /// elsewhere than as a weapon and goes on.
    #[test]
    fn strangely_worn_stacks_merge_as_c_does() {
        use nethack_data::tables::ids::{ARROW, W_ARMC};
        let save = damaged_save(|g| {
            let kept = g.make_object(ARROW, false, false);
            g.add_to_inventory(kept);
            let worn = g.make_object(ARROW, false, false);
            g.objects.get_mut(worn).cursed = true;
            g.add_to_inventory(worn);
            let worn = g.objects.get_mut(worn);
            worn.cursed = false;
            worn.worn_mask = W_ARMC;
        });
        let merged = |g: &mut Game| {
            let arrows = g.objects.object_chain(g.hero_extras.inventory);
            let arrows: Vec<_> = arrows
                .into_iter()
                .filter(|&o| g.objects.get(o).kind == ARROW)
                .collect();
            assert_eq!(g.merged(arrows[0], arrows[1]), Some(arrows[0]));
            let reported = format!("merging strangely worn items ({:x})", W_ARMC.bits());
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, merged), None);
    }

    /// The nutrition of each object type is kept in the save file; C
    /// reports eating some of a food without any and goes on.
    #[test]
    fn food_without_nutrition_is_reported_as_c_does() {
        use nethack_data::tables::ids::FOOD_RATION;
        let save = damaged_save(|g| {
            g.catalog.object_types.types[FOOD_RATION.index()].nutrition = 0;
        });
        let eaten = |g: &mut Game| {
            // The Valkyrie's food ration.
            let food = carried(g, FOOD_RATION);
            g.consume_eaten_nutrition(food, 1);
            let reported = format!(
                "oeaten: attempting to set 0 nutrition food ({}) partially eaten",
                FOOD_RATION.0
            );
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, eaten), None);
    }

    /// The codec checks that a timer's function takes an object, not that
    /// the object burns; C reports lighting another one when its burn
    /// timer goes off late, and goes on.
    #[test]
    fn burn_timers_of_other_objects_are_reported_as_c_does() {
        use crate::timer::{BURN_OBJECT, TIMER_OBJECT, TimerArg};
        use nethack_data::tables::ids::LONG_SWORD;
        let save = damaged_save(|g| {
            let sword = g.make_object(LONG_SWORD, false, false);
            g.objects.get_mut(sword).age = 100;
            g.add_to_inventory(sword);
            g.start_timer(5, TIMER_OBJECT, BURN_OBJECT, TimerArg::Object(sword));
        });
        let burnt = |g: &mut Game| {
            g.clock.moves += 10;
            g.run_timers();
            assert!(
                impossibilities(g).contains("begin burn: unexpected long sword"),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, burnt), None);
    }

    /// Whether an object is lit is kept apart from the light sources; C
    /// reports throwing a lit object that is none, and goes on.
    #[test]
    fn lit_objects_without_light_are_thrown_as_c_does() {
        use nethack_data::tables::ids::OIL_LAMP;
        let save = save_with_damaged_object(OIL_LAMP, |o| o.lit = true);
        let thrown = |g: &mut Game| {
            assert_eq!(
                g.objects.get(carried(g, OIL_LAMP)).inventory_letter,
                b'e' as i8
            );
            g.throw_command();
            let reported = "transient light lit lamp is not a light source?";
            assert!(
                impossibilities(g).contains(reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from_typing(&save, Some(b"el"), thrown), None);
    }

    #[test]
    fn impossible_descriptions_are_refused() {
        use nethack_data::tables::ids::{AMULET_OF_YENDOR, LONG_SWORD, SAPPHIRE, TURQUOISE};
        let wish = |g: &mut Game| {
            let _ = g.read_object_name(Some(b"Amulet of Yendor"));
        };
        let save = damaged_save(|g| {
            g.catalog.object_types.description_index[AMULET_OF_YENDOR.index()] = LONG_SWORD.0;
        });
        assert_refused(&save, wish);
        // A gem may look like another, as in any game.
        let save = damaged_save(|g| {
            let types = &mut g.catalog.object_types;
            types.description_index[TURQUOISE.index()] = types.description_index[SAPPHIRE.index()];
        });
        assert_eq!(panic_from(&save, wish), None);
    }

    /// Which artifacts exist and are discovered is kept apart from the
    /// objects; C reports finding one that does not exist, or discovering
    /// one when the list is full, and goes on.
    #[test]
    fn impossible_artifact_records_are_reported_as_c_does() {
        use nethack_data::tables::ArtifactNumber;
        use nethack_data::tables::ids::{ART_EXCALIBUR, LONG_SWORD};
        let save = save_with_damaged_object(LONG_SWORD, |o| {
            o.artifact = ART_EXCALIBUR.0 as i8;
            o.description_known = true;
        });
        let found = |g: &mut Game| {
            name_inventory(g);
            let reported = format!("artifact doesn't exist yet? ({})", ART_EXCALIBUR.0);
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, found), None);
        let save = damaged_save(|g| {
            g.catalog.artifacts.discovered.fill(Some(ArtifactNumber(2)));
        });
        let discovered = |g: &mut Game| {
            g.discover_artifact(ART_EXCALIBUR);
            let reported = format!("couldn't discover artifact ({})", ART_EXCALIBUR.0);
            assert!(
                impossibilities(g).contains(&reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, discovered), None);
    }

    /// What the hero calls a type and the discoveries are restored apart;
    /// C reports forgetting a called type missing from the discoveries.
    #[test]
    fn called_types_missing_from_discoveries_are_reported_as_c_does() {
        use nethack_data::tables::ids::POT_GAIN_LEVEL;
        let save = damaged_save(|g| {
            g.catalog.object_types.called_names[POT_GAIN_LEVEL.index()] = Some("up".to_owned());
        });
        let forgotten = |g: &mut Game| {
            g.catalog.object_types.called_names[POT_GAIN_LEVEL.index()] = None;
            g.undiscover_object(POT_GAIN_LEVEL);
            let reported = "named object not in disco";
            assert!(
                impossibilities(g).contains(reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, forgotten), None);
    }

    #[test]
    fn exploding_objects_are_refused() {
        use nethack_data::tables::ids::{DAGGER, LOST_EXPLODING};
        let save = damaged_save(|g| {
            let dagger = carried(g, DAGGER);
            g.objects.get_mut(dagger).how_lost = LOST_EXPLODING;
        });
        assert_refused(&save, |g| {
            let dagger = carried(g, DAGGER);
            g.remove_from_inventory(dagger);
            g.add_to_inventory(dagger);
        });
    }

    /// A save file keeps the core Lua state's variables as a script, which
    /// can set anything; C reports what it then cannot use and goes on.
    #[test]
    fn unusable_lua_variables_are_reported_as_c_does() {
        let save = damaged_save(|g| {
            let script = b"function get_variables_string() return 'nh_lua_variables = 5' end";
            g.restore_core_variables(script).expect("the script runs");
        });
        let used = |g: &mut Game| {
            g.restore_core_variables(b"nh.variable('x')")
                .expect("the script runs");
            let reported = "nh_lua_variables is not a lua table";
            assert!(
                impossibilities(g).contains(reported),
                "{}",
                impossibilities(g)
            );
            let script = b"function get_variables_string() error('unsaveable') end";
            g.restore_core_variables(script).expect("the script runs");
            assert!(g.core_variables().is_empty());
            let reported = "Lua error: get_nh_lua_variables";
            assert!(
                impossibilities(g).contains(reported),
                "{}",
                impossibilities(g)
            );
        };
        assert_eq!(panic_from(&save, used), None);
    }

    /// A monster's worn mask can name armor it does not wear; a ray of
    /// disintegration then destroys nothing, as in C.
    #[test]
    fn rays_at_strangely_worn_monsters_hit_as_c_does() {
        use crate::combat::rays::Ray;
        use nethack_data::tables::ids::{
            DISINT_RES, FROMOUTSIDE, NO_MINVENT, PM_JACKAL, W_ARM, W_ARMS,
        };
        for mask in [W_ARMS, W_ARM] {
            let save = damaged_save(move |g| {
                let near = g
                    .nearby_position(g.hero.position, PM_JACKAL)
                    .expect("room for one");
                let jackal = g
                    .make_monster(Some(PM_JACKAL), near, NO_MINVENT)
                    .expect("a jackal is made");
                g.monsters.get_mut(jackal).worn_mask = mask;
            });
            let breathe = |g: &mut Game| {
                g.hero.properties[DISINT_RES].intrinsic |= FROMOUTSIDE;
                let jackal = g.level.monsters.expect("the jackal is there");
                let (from, to) = (g.hero.position, g.monsters.get(jackal).position);
                g.ray_flies(Ray {
                    kind: 24,
                    dice: 6,
                    from,
                    direction: (i32::from(to.x - from.x), i32::from(to.y - from.y)),
                    report_hits: true,
                    report_misses: true,
                    misses: false,
                    shooter: None,
                    from_horn: false,
                });
            };
            assert_eq!(panic_from(&save, breathe), None);
        }
    }

    /// C weighs objects in int arithmetic, which wraps for the quantity of a
    /// damaged file.
    #[test]
    fn huge_stacks_are_weighed_as_c_does() {
        use nethack_data::tables::ids::{ARROW, LARGE_BOX};
        let save = damaged_save(|g| {
            let arrows = g.make_object(ARROW, false, false);
            g.objects.get_mut(arrows).quantity = i64::from(i32::MAX);
            let box_ = g.make_object(LARGE_BOX, false, false);
            g.objects.get_mut(box_).contents = None;
            g.add_to_container(box_, arrows);
            g.add_to_inventory(box_);
        });
        let weigh = |g: &mut Game| {
            let box_ = carried(g, LARGE_BOX);
            g.objects.weight(&g.catalog, box_);
        };
        assert_eq!(panic_from(&save, weigh), None);
    }

    #[test]
    fn impossible_remembered_monsters_are_refused() {
        use crate::monster::Monster;
        use nethack_data::tables::Species;
        use nethack_data::tables::ids::{CORPSE, PM_JACKAL};
        let corpse_of = |species| {
            save_with_damaged_object(CORPSE, move |o| {
                o.corpse_species = i32::from(PM_JACKAL.0);
                let monster = Monster {
                    species_index: species,
                    species,
                    max_hit_points: 3,
                    ..Monster::default()
                };
                o.extensions.get_or_insert_default().monster = Some(Box::new(monster));
            })
        };
        let revive = |g: &mut Game| {
            let corpse = carried(g, CORPSE);
            g.revive(corpse, true);
        };
        assert_refused(&corpse_of(Species(9000)), revive);
        assert_eq!(panic_from(&corpse_of(PM_JACKAL), revive), None);
    }

    /// What the hero calls a type is kept in the save file, also for a
    /// scroll type with no name; C reports writing one with impossible()
    /// and finds the marker too dry.
    #[test]
    fn scrolls_without_a_cost_are_reported_as_c_does() {
        use nethack_data::tables::ids::{MAGIC_MARKER, SCR_BLANK_PAPER, SCROLL_CLASS};
        let save = damaged_save(|g| {
            let types = &mut g.catalog.object_types;
            let scrolls = types.bases[SCROLL_CLASS as usize] as usize;
            let nameless = (scrolls..).find(|&t| types.types[t].name.is_none());
            types.called_names[nameless.expect("some scroll labels are no scroll")] =
                Some("nameless".to_owned());
            let marker = g.make_object(MAGIC_MARKER, false, false);
            g.objects.get_mut(marker).special = 50;
            g.add_to_inventory(marker);
            let paper = g.make_object(SCR_BLANK_PAPER, false, false);
            g.add_to_inventory(paper);
        });
        let written = |g: &mut Game| {
            let letter = |g: &Game, kind| g.objects.get(carried(g, kind)).inventory_letter;
            assert_eq!(letter(g, MAGIC_MARKER), b'e' as i8);
            assert_eq!(letter(g, SCR_BLANK_PAPER), b'f' as i8);
            g.apply_command();
            assert!(impossibilities(g).contains("You can't write such a weird scroll!"));
            assert_eq!(g.objects.get(carried(g, MAGIC_MARKER)).special, 50);
        };
        assert_eq!(
            panic_from_typing(&save, Some(b"efnameless\n"), written),
            None
        );
    }

    /// C reports a potion, scroll, wand or spellbook of another class's type
    /// with impossible() when it is used, and goes on.
    #[test]
    fn magic_of_another_class_is_reported_as_c_does() {
        use nethack_data::tables::ids::{
            LONG_SWORD, POTION_CLASS, SCROLL_CLASS, SPBOOK_CLASS, WAND_CLASS,
        };
        type Use = fn(&mut Game, crate::game::ObjectId);
        let uses: [(i8, &str, Use); 5] = [
            (POTION_CLASS, "What a funny potion! ({})", |g, o| {
                g.spell_potion(o)
            }),
            (SCROLL_CLASS, "What weird effect is this? ({})", |g, o| {
                g.scroll_effects(o);
            }),
            (WAND_CLASS, "zapyourself: object {} used?", |g, o| {
                g.zap_yourself(o, true);
            }),
            (WAND_CLASS, "What an interesting effect ({})", |g, o| {
                let target = g.hero_extras.inventory.expect("the hero carries things");
                g.beam_hit_object(target, o);
            }),
            (
                SPBOOK_CLASS,
                "Unknown spellbook level 0, book {};",
                |g, o| {
                    g.study_book(o);
                },
            ),
        ];
        for (class, text, use_it) in uses {
            let save = save_with_damaged_object(LONG_SWORD, |o| o.class = class);
            let reported = text.replace("{}", &LONG_SWORD.0.to_string());
            let used = |g: &mut Game| {
                let object = carried(g, LONG_SWORD);
                use_it(g, object);
                assert!(impossibilities(g).contains(&reported), "{reported}");
            };
            assert_eq!(panic_from(&save, used), None);
        }
    }

    /// The save file of a new game with a giant mimic next to the hero that
    /// looks like `appearance` of `kind`, with `corpse_species` if any.
    fn save_with_mimic(kind: u8, appearance: u32, corpse_species: Option<i32>) -> Vec<u8> {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_GIANT_MIMIC};
        damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let mimic = g.make_monster(Some(PM_GIANT_MIMIC), at, NO_MM_FLAGS);
            let mimic = g.monsters.get_mut(mimic.expect("there is room"));
            mimic.appearance_type = kind;
            mimic.appearance = appearance;
            if let Some(species) = corpse_species {
                let extensions = mimic.extensions.get_or_insert_with(Default::default);
                extensions.corpse_species = species;
            }
        })
    }

    /// Writes the map to the dumplog as a swallowed hero, who sees what they
    /// remember of it.
    fn dump_remembered_map(game: &mut Game) {
        game.hero.swallowed = true;
        game.dump_map();
    }

    /// A vault guard that 5.0.0 left at 0,0 is marked as parked, as 5.0.1
    /// marks one it parks there, which drops its terrain effects; placing it
    /// clears the mark again, in C too.
    #[test]
    fn guards_that_5_0_0_parked_are_marked() {
        use crate::monster::TERRAIN_FALLOUT_MASK;
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_GUARD};
        let save = damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let guard = g.make_monster(Some(PM_GUARD), at, NO_MM_FLAGS);
            let guard = g.monsters.get_mut(guard.expect("there is room"));
            guard.is_guard = true;
            let extensions = guard.extensions.get_or_insert_with(Default::default);
            extensions.guard = Some(Default::default());
            guard.position.x = 0;
            guard.state = TERRAIN_FALLOUT_MASK;
        });
        let parked = |g: &mut Game| {
            let guards = g.monsters.monster_chain(g.level.monsters).into_iter();
            let mut guards = guards.filter(|&m| g.monsters.get(m).is_guard);
            let guard = guards.next().expect("the guard is restored");
            assert_eq!(g.monsters.get(guard).state, 0);
            assert_eq!(g.context.loop_state.pending_terrain_effects, 0);
        };
        assert_eq!(panic_from(&save, parked), None);
    }

    /// C 5.0.1 gives the role's name back to a game that 5.0.0 restored and
    /// saved without it (UB-081).
    #[test]
    fn a_lost_role_name_is_found_again() {
        let save = damaged_save(|g| g.hero_extras.role_name.clear());
        let found = |g: &mut Game| assert_eq!(g.hero_extras.role_name, "Valkyrie");
        assert_eq!(panic_from(&save, found), None);
    }

    /// A place of the room floor away from the hero, with nothing on it.
    fn floor_spot(game: &Game) -> nethack_data::support::coord::Coord {
        use crate::dungeon::level::{COLNO, ROWNO, Terrain};
        use nethack_data::support::coord::Coord;
        (1..COLNO as i16)
            .flat_map(|x| (0..ROWNO as i16).map(move |y| Coord { x, y }))
            .find(|&at| {
                game.level
                    .cell(at)
                    .is_ok_and(|c| c.terrain == Terrain::Room)
                    && game.hero.distance_to(at.x, at.y) > 2
                    && game.level.trap_at(at).is_none()
            })
            .expect("the first level has floor")
    }

    /// The save file of a new game with a trap of `kind`, which `damage`
    /// then changes.
    fn save_with_trap(kind: i32, damage: impl FnOnce(&mut crate::dungeon::trap::Trap)) -> Vec<u8> {
        damaged_save(|g| {
            let trap = g
                .make_trap(floor_spot(g), kind)
                .expect("the floor takes a trap");
            damage(&mut g.level.traps[trap]);
        })
    }

    /// Monsters look at every trap of the level.
    fn see_traps(game: &mut Game) {
        for trap in 0..game.level.traps.len() {
            game.monsters_see_trap(trap);
            game.trap_name(game.level.traps[trap].kind, true);
        }
    }

    #[test]
    fn impossible_traps_are_refused() {
        use nethack_data::tables::ids::{ARROW_TRAP, HOLE, LEVEL_TELEP, MAGIC_PORTAL};
        assert_refused(
            &save_with_trap(ARROW_TRAP, |t| t.position.x = 200),
            see_traps,
        );
        assert_refused(
            &save_with_trap(ARROW_TRAP, |t| t.position.y = -3),
            see_traps,
        );
        assert_refused(&save_with_trap(ARROW_TRAP, |t| t.kind = 0), see_traps);
        assert_refused(&save_with_trap(ARROW_TRAP, |t| t.kind = 30), see_traps);
        assert_refused(
            &save_with_trap(HOLE, |t| t.destination.dungeon = -1),
            see_traps,
        );
        assert_refused(
            &save_with_trap(MAGIC_PORTAL, |t| t.destination.dungeon = 40),
            see_traps,
        );
        // A trap that leads nowhere, and a hole, as the game makes them.
        for kind in [LEVEL_TELEP, HOLE] {
            assert_eq!(panic_from(&save_with_trap(kind, |_| {}), see_traps), None);
        }
    }

    #[test]
    fn impossible_stairways_are_refused() {
        let up_stairs = |g: &mut Game| g.hero_on_up_stairs();
        let save = damaged_save(|g| g.level.stairs.iter_mut().for_each(|s| s.position.x = 0));
        assert_refused(&save, up_stairs);
        let save = damaged_save(|g| g.level.stairs.iter_mut().for_each(|s| s.position.y = 40));
        assert_refused(&save, up_stairs);
        let save = damaged_save(|g| {
            g.level
                .stairs
                .iter_mut()
                .for_each(|s| s.destination.dungeon = 20);
        });
        assert_refused(&save, up_stairs);
    }

    /// What reading the first level of a new game back as bones, after
    /// `damage` changed it and `between` the game, and then doing `then`
    /// panicked with; `Some("refused")` if the bones were refused.
    fn panic_from_bones(
        damage: impl FnOnce(&mut Game),
        between: impl FnOnce(&mut Game),
        then: impl FnOnce(&mut Game),
    ) -> Option<String> {
        use super::LevelSource;
        use crate::persistence::save_layout::{SaveReader, SaveWriter};
        let failure = catch_unwind(AssertUnwindSafe(|| {
            let mut game = game(true, &[]);
            damage(&mut game);
            let mut writer = SaveWriter::default();
            game.catalog.save_fruits(&mut writer);
            let ledger = game.topology.ledger_no(game.hero.level);
            game.save_level(&mut writer, ledger, false);
            between(&mut game);
            let mut reader = SaveReader::new(writer.finish().0);
            if game
                .restore_level(&mut reader, None, LevelSource::Bones)
                .is_err()
            {
                panic!("refused");
            }
            then(&mut game);
        }))
        .err()?;
        let text = failure.downcast_ref::<&str>().map(|t| (*t).to_owned());
        Some(
            text.or_else(|| failure.downcast_ref::<String>().cloned())
                .unwrap_or_default(),
        )
    }

    /// Damage to a shop of `terrain` at `place` on the turn `when`.
    fn shop_damage(place: (i16, i16), terrain: i8, when: i64) -> crate::dungeon::level::Damage {
        crate::dungeon::level::Damage {
            when,
            cost: 0,
            place: nethack_data::support::coord::Coord {
                x: place.0,
                y: place.1,
            },
            terrain,
            flags: 0,
        }
    }

    #[test]
    fn impossible_shop_damage_is_refused() {
        use crate::dungeon::level::Terrain;
        let wall = Terrain::HorizontalWall as i8;
        for damage in [shop_damage((0, 3), wall, 1), shop_damage((5, 30), wall, 1)] {
            assert_refused(&damaged_save(|g| g.level.damage.push(damage)), |_| {});
        }
        let save = damaged_save(|g| g.level.damage.push(shop_damage((5, 3), -4, 1)));
        assert_refused(&save, |_| {});
        // A time from bones that C's long arithmetic wraps.
        let late = |g: &mut Game| g.level.damage.push(shop_damage((5, 3), wall, i64::MAX));
        let later = |g: &mut Game| g.clock.moves += 10;
        assert_eq!(panic_from_bones(late, later, |_| {}), None);
    }

    #[test]
    fn destinations_far_below_wrap() {
        let far = |g: &mut Game| {
            let here = g.hero.level;
            for stairway in &mut g.level.stairs {
                stairway.destination.level = here.level + 100;
            }
            let trap = g.make_trap(floor_spot(g), nethack_data::tables::ids::HOLE);
            let trap = trap.expect("the floor takes a hole");
            g.level.traps[trap].destination.level = here.level + 100;
        };
        let deep = |g: &mut Game| g.hero.level.level = i16::MAX;
        assert_eq!(panic_from_bones(far, deep, |_| {}), None);
    }

    /// The save file of a new game whose first level is the Plane of Water,
    /// with bubbles within `area` like `bubble`, which `damage` changes.
    fn save_with_bubble(
        area: [i16; 4],
        damage: impl FnOnce(&mut crate::dungeon::level::Bubble),
    ) -> Vec<u8> {
        use crate::dungeon::level::{Bubble, MAX_BMASK};
        use nethack_data::support::coord::Coord;
        damaged_save(|g| {
            let here = g.hero.level;
            g.topology.named_levels.insert("water".to_owned(), here);
            g.level.bubble_area = area;
            let mut bitmap = [0; MAX_BMASK + 2];
            bitmap[..4].copy_from_slice(&[2, 2, 0x3, 0x3]);
            let mut bubble = Bubble {
                top_left: Coord { x: 10, y: 5 },
                dx: 1,
                dy: 0,
                bitmap,
            };
            damage(&mut bubble);
            g.level.bubbles.push(bubble);
        })
    }

    #[test]
    fn impossible_bubbles_are_refused() {
        let area = [3, 1, 78, 20];
        let wide = |b: &mut crate::dungeon::level::Bubble| {
            b.bitmap[0] = 9;
            b.bitmap[2] = 0xff;
        };
        assert_refused(&save_with_bubble(area, wide), |_| {});
        let far = |b: &mut crate::dungeon::level::Bubble| b.top_left.x = i16::MAX - 1;
        assert_refused(&save_with_bubble(area, far), |_| {});
        let edge = |b: &mut crate::dungeon::level::Bubble| b.top_left.x = 0;
        assert_refused(&save_with_bubble([-50, 1, 78, 20], edge), |_| {});
        assert_refused(&save_with_bubble([3, 1, 78, 300], |_| {}), |_| {});
        assert_eq!(panic_from(&save_with_bubble(area, |_| {}), |_| {}), None);
    }

    #[test]
    fn impossible_region_callbacks_are_refused() {
        let cloud = |damage: fn(&mut crate::dungeon::region::Region)| {
            damaged_save(move |g| {
                let at = floor_spot(g);
                g.create_gas_cloud(at.x, at.y, 2, 5);
                damage(g.level.regions.last_mut().expect("a cloud was made"));
            })
        };
        let walk_in = |g: &mut Game| {
            let at = g.level.regions[0].bounding_box;
            g.level.in_out_region(at.low_x, at.low_y);
        };
        assert_refused(&cloud(|r| r.can_enter_callback = 0), walk_in);
        assert_refused(&cloud(|r| r.leave_callback = 7), walk_in);
        assert_refused(&cloud(|r| r.inside_callback = 9), walk_in);
        assert_refused(&cloud(|r| r.expire_callback = -5), walk_in);
        assert_eq!(panic_from(&cloud(|_| {}), walk_in), None);
    }

    /// The hero's place names a room that the level does not have, which a
    /// game's subrooms can also do.
    #[test]
    fn rooms_a_level_does_not_have_are_not_seen() {
        use crate::dungeon::level::{ROOM_OFFSET, cell_index};
        let rogue_vision = |g: &mut Game| {
            g.topology
                .named_levels
                .insert("rogue".to_owned(), g.hero.level);
            g.display.vision.full_recalc = true;
            g.recalculate_vision(0);
        };
        for room_no in [0, 60] {
            let save = damaged_save(|g| {
                let past = g.level.rooms.len() as u8 + ROOM_OFFSET;
                let here = cell_index(g.hero.position.x, g.hero.position.y);
                g.level.cells[here].room_no = room_no.max(past);
            });
            assert_eq!(panic_from(&save, rogue_vision), None);
        }
    }

    #[test]
    fn drawbridges_to_beyond_the_map_are_refused() {
        use crate::dungeon::drawbridge::{DB_EAST, DB_NORTH};
        use crate::dungeon::level::{Terrain, cell_index};
        use nethack_data::support::coord::Coord;
        for (x, y, direction) in [(79, 5, DB_EAST), (10, 0, DB_NORTH)] {
            let save = damaged_save(|g| {
                let span = &mut g.level.cells[cell_index(x, y)];
                span.terrain = Terrain::DrawbridgeUp;
                span.door_flags = direction;
            });
            assert_refused(&save, |g| g.open_drawbridge(Coord { x, y }));
        }
    }

    #[test]
    fn ice_that_melts_off_the_map_is_refused() {
        use crate::timer::{MELT_ICE_AWAY, TIMER_LEVEL, TimerArg};
        use nethack_data::support::coord::Coord;
        for at in [
            Coord { x: 300, y: 4 },
            Coord { x: 5, y: -2 },
            Coord { x: 0, y: 3 },
        ] {
            let save = damaged_save(|g| {
                g.start_timer(1, TIMER_LEVEL, MELT_ICE_AWAY, TimerArg::Location(at));
            });
            assert_refused(&save, |g| {
                g.clock.moves += 5;
                g.run_timers();
            });
        }
    }

    #[test]
    fn missing_or_impossible_named_levels_are_refused() {
        let fall_in_quest = |g: &mut Game| {
            let mut quest = g.hero.level;
            quest.dungeon = g.topology.special_dungeons.quest;
            g.topology.fall_limit(&g.hero, quest);
        };
        let saves = [
            damaged_save(|g| {
                g.topology.named_levels.remove("x-loca");
            }),
            damaged_save(|g| {
                g.topology.named_levels.remove("medusa");
            }),
            damaged_save(|g| {
                let loca = g.topology.named_levels.get_mut("x-loca");
                loca.expect("a game has a quest").level = 999;
            }),
            damaged_save(|g| g.topology.special_dungeons.quest = 40),
            damaged_save(|g| g.topology.special_levels[0].definition.name.clear()),
        ];
        for save in saves {
            assert_refused(&save, fall_in_quest);
        }
        // Only some games have the Big Room.
        let save = damaged_save(|g| {
            g.topology.named_levels.remove("bigrm");
        });
        assert_eq!(panic_from(&save, fall_in_quest), None);
    }

    #[test]
    fn digging_off_the_map_is_refused() {
        use nethack_data::support::coord::Coord;
        for at in [
            Coord { x: -1, y: 5 },
            Coord { x: 80, y: 5 },
            Coord { x: 3, y: -1 },
        ] {
            let save = damaged_save(|g| g.context.action.digging.position = at);
            assert_refused(&save, |_| {});
        }
    }

    /// Level scripts leave areas that start or end off the map, which C
    /// clamps to it; a damaged file's can lie wholly off it.
    #[test]
    fn destination_areas_off_the_map_place_nothing() {
        use crate::level_generation::special_level::DestinationArea;
        let area = |low_x, low_y, high_x, high_y| DestinationArea {
            low_x,
            low_y,
            high_x,
            high_y,
            ..DestinationArea::default()
        };
        let arrive = |g: &mut Game| g.hero_on_random_spot(true, false);
        for off in [
            area(200, 3, 200, 5),
            area(10, 8, 4, 9),
            area(-30000, 3, 20000, 5),
        ] {
            let save = damaged_save(|g| g.level_extras.up_destination = off);
            assert_eq!(panic_from(&save, arrive), None);
        }
    }

    #[test]
    fn impossible_light_ranges_are_refused() {
        let see = |g: &mut Game| {
            g.display.vision.full_recalc = true;
            g.recalculate_vision(0);
        };
        let mut lamp_light = None;
        let save = damaged_save(|g| {
            let lamp = g.make_object(nethack_data::tables::ids::OIL_LAMP, false, false);
            let at = floor_spot(g);
            g.place_object(lamp, at.x, at.y);
            g.begin_burn(lamp, false);
            lamp_light = g.level_extras.lights.first().copied();
        });
        let light = lamp_light.expect("the lamp is lit");
        // The light's place and range, as the file holds them.
        let fields = |range: i16| {
            [light.position.x, light.position.y, range]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        let found = fields(light.range);
        for range in [0, -3, 40] {
            let mut damaged = save.clone();
            let at = damaged
                .windows(found.len())
                .position(|w| w == found.as_slice())
                .expect("the file holds the light");
            damaged[at..at + found.len()].copy_from_slice(&fields(range));
            assert_refused(&damaged, see);
        }
    }

    #[test]
    fn impossible_mimics_are_refused() {
        use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
        use nethack_data::tables::ids::{CORPSE, NON_PM, S_altar, SLIME_MOLD};
        let corpse = CORPSE.0 as u32;
        let save = save_with_mimic(APPEARANCE_OBJECT, corpse, Some(9000));
        assert_refused(&save, dump_remembered_map);
        let save = save_with_mimic(APPEARANCE_FURNITURE, 30000, None);
        assert_refused(&save, dump_remembered_map);
        let save = save_with_mimic(APPEARANCE_OBJECT, 30000, None);
        assert_refused(&save, dump_remembered_map);
        // A tengu's corpse, a fruit, and an altar's alignment, which the
        // species also holds.
        let none = Some(i32::from(NON_PM.0));
        let fine = [
            save_with_mimic(APPEARANCE_OBJECT, corpse, none),
            save_with_mimic(APPEARANCE_OBJECT, SLIME_MOLD.0 as u32, Some(5000)),
            save_with_mimic(APPEARANCE_FURNITURE, S_altar, Some(4)),
        ];
        for save in fine {
            assert_eq!(panic_from(&save, dump_remembered_map), None);
        }
    }

    #[test]
    fn impossible_artifacts_are_refused() {
        use nethack_data::tables::ArtifactNumber;
        use nethack_data::tables::ids::LONG_SWORD;
        let save = damaged_save(|g| {
            let sword = g.make_object(LONG_SWORD, false, false);
            g.objects.get_mut(sword).artifact = 100;
            g.add_to_inventory(sword);
        });
        assert_refused(&save, name_inventory);
        let save = damaged_save(|g| g.catalog.artifacts.discovered[0] = Some(ArtifactNumber(100)));
        assert_refused(&save, |g| {
            g.discoveries_command();
        });
    }

    #[test]
    fn impossible_remembered_glyphs_are_refused() {
        use crate::dungeon::level::cell_index;
        let save = damaged_save(|g| g.level.memory[cell_index(1, 1)].glyph = 100_000);
        assert_refused(&save, dump_remembered_map);
        let save = damaged_save(|g| g.hero.glyph_under_ball = -1);
        assert_refused(&save, dump_remembered_map);
    }

    #[test]
    fn impossible_option_values_are_refused() {
        let damages: [fn(&mut Game); 3] = [
            |g| g.flags.pickup_burden = 6,
            |g| g.flags.runmode = -1,
            |g| g.flags.vanquished_sort_mode = 8,
        ];
        for damage in damages {
            assert_refused(&damaged_save(damage), |g| {
                g.all_options_command();
            });
        }
    }

    #[test]
    fn impossible_pantheons_are_refused() {
        // A Priest's, whose role has no gods of its own.
        let priest = |pantheon| {
            damaged_save(move |g| {
                g.flags.initial_role = 6;
                g.flags.pantheon = pantheon;
            })
        };
        assert_refused(&priest(100), |_| {});
        assert_refused(&priest(6), |_| {});
        assert_eq!(panic_from(&priest(0), |_| {}), None);
    }

    #[test]
    fn engulfed_heroes_without_engulfers_are_refused() {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_FOG_CLOUD};
        assert_refused(&damaged_save(|g| g.hero.swallowed = true), |_| {});
        let engulfed = damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let cloud = g.make_monster(Some(PM_FOG_CLOUD), at, NO_MM_FLAGS);
            g.hero.stuck_to = Some(cloud.expect("there is room"));
            g.hero.swallowed = true;
        });
        let swallowed = |g: &mut Game| assert!(g.hero.swallowed && g.hero.stuck_to.is_some());
        assert_eq!(panic_from(&engulfed, swallowed), None);
    }

    #[test]
    fn guards_priests_and_minions_without_records_are_refused() {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_NEWT};
        let damages: [fn(&mut crate::monster::Monster); 4] = [
            |m| m.is_guard = true,
            |m| m.is_priest = true,
            |m| m.is_minion = true,
            |m| m.is_shopkeeper = true,
        ];
        for damage in damages {
            let save = damaged_save(|g| {
                let mut at = g.hero.position;
                at.x += 1;
                let newt = g.make_monster(Some(PM_NEWT), at, NO_MM_FLAGS);
                damage(g.monsters.get_mut(newt.expect("there is room")));
            });
            assert_refused(&save, |_| {});
        }
    }

    /// The save file of a new game with a vault guard of this level next to
    /// the hero, who has dug one spot of corridor where it stands, and whose
    /// record `damage` changed.
    fn save_with_guard(damage: fn(&mut crate::monster::vault::GuardInfo)) -> Vec<u8> {
        use crate::dungeon::level::Terrain;
        use crate::monster::vault::{CorridorSpot, GuardInfo};
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_GUARD};
        damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let level = g.hero.level;
            let guard = g.make_monster(Some(PM_GUARD), at, NO_MM_FLAGS);
            let guard = g.monsters.get_mut(guard.expect("there is room"));
            guard.is_guard = true;
            let mut info = GuardInfo {
                level,
                corridor: vec![CorridorSpot {
                    position: at,
                    terrain: Terrain::Stone,
                    flags: 0,
                }],
                ..GuardInfo::default()
            };
            damage(&mut info);
            guard.extensions.get_or_insert_with(Default::default).guard = Some(info);
        })
    }

    #[test]
    fn impossible_guard_corridors_are_refused() {
        assert_refused(&save_with_guard(|i| i.corridor[0].position.x = 0), |_| {});
        assert_refused(&save_with_guard(|i| i.corridor[0].position.y = -1), |_| {});
        assert_refused(&save_with_guard(|i| i.corridor_start = 2), |_| {});
        // All of it taken back, and none dug yet.
        assert_eq!(
            panic_from(&save_with_guard(|i| i.corridor_start = 1), |_| {}),
            None
        );
        assert_eq!(
            panic_from(&save_with_guard(|i| i.corridor.clear()), |_| {}),
            None
        );
    }

    /// The save file of a new game with a long worm next to the hero, which
    /// `damage` changed with its number.
    fn save_with_worm(damage: fn(&mut Game, crate::game::MonsterId, usize)) -> Vec<u8> {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_LONG_WORM};
        damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let worm = g.make_monster(Some(PM_LONG_WORM), at, NO_MM_FLAGS);
            let worm = worm.expect("there is room");
            let number = usize::from(g.monsters.get(worm).worm_number);
            assert_ne!(number, 0, "a new long worm has a tail");
            damage(g, worm, number);
        })
    }

    #[test]
    fn long_worms_without_their_tails_are_refused() {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_NEWT};
        let lost: fn(&mut Game, _, usize) = |g, _, n| g.level.worms.segments[n] = None;
        assert_refused(&save_with_worm(lost), |_| {});
        let shared: fn(&mut Game, _, usize) = |g, _, n| {
            let mut at = g.hero.position;
            at.x -= 1;
            let newt = g.make_monster(Some(PM_NEWT), at, NO_MM_FLAGS);
            g.monsters.get_mut(newt.expect("there is room")).worm_number = n as u8;
        };
        assert_refused(&save_with_worm(shared), |_| {});
        let far: fn(&mut Game, _, usize) = |g, _, n| {
            let segments = g.level.worms.segments[n].as_mut().expect("the worm's tail");
            segments.insert(0, nethack_data::support::coord::Coord { x: 300, y: 2 });
        };
        assert_refused(&save_with_worm(far), |_| {});
        // A segment off the map is at 0,0.
        let off: fn(&mut Game, _, usize) = |g, _, n| {
            let segments = g.level.worms.segments[n].as_mut().expect("the worm's tail");
            segments.insert(0, nethack_data::support::coord::Coord { x: 0, y: 0 });
        };
        assert_eq!(panic_from(&save_with_worm(off), |_| {}), None);
    }

    /// The save file of a new game with a shopkeeper next to the hero, of a
    /// general store with its door and post there, whose record `damage`
    /// changed.
    fn save_with_shopkeeper(damage: fn(&mut crate::monster::ShopkeeperInfo)) -> Vec<u8> {
        use crate::dungeon::level::RoomKind;
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_SHOPKEEPER};
        damaged_save(|g| {
            let mut at = g.hero.position;
            at.x += 1;
            let keeper = g.make_monster(Some(PM_SHOPKEEPER), at, NO_MM_FLAGS);
            let keeper = g.monsters.get_mut(keeper.expect("there is room"));
            keeper.is_shopkeeper = true;
            let mut shop = crate::monster::ShopkeeperInfo {
                shop_type: RoomKind::Shop as i32,
                usual_position: at,
                door: at,
                shop_level: g.hero.level,
                ..Default::default()
            };
            damage(&mut shop);
            keeper
                .extensions
                .get_or_insert_with(Default::default)
                .shopkeeper = Some(shop);
        })
    }

    #[test]
    fn impossible_shopkeepers_are_refused() {
        let damages: [fn(&mut crate::monster::ShopkeeperInfo); 5] = [
            |s| s.shop_type = 1,
            |s| s.bill_count = 201,
            |s| s.bill_count = -1,
            |s| s.usual_position.x = 0,
            |s| s.door.y = 30,
        ];
        for damage in damages {
            assert_refused(&save_with_shopkeeper(damage), |_| {});
        }
        assert_eq!(panic_from(&save_with_shopkeeper(|_| {}), |_| {}), None);
    }

    #[test]
    fn impossible_spells_are_refused() {
        use crate::hero::new_hero::KnownSpell;
        use nethack_data::tables::ObjectTypeId;
        use nethack_data::tables::ids::{LONG_SWORD, SPE_BLANK_PAPER, SPE_DIG};
        // The spell of `id` at `level`, or at its book's.
        let spell = |id: ObjectTypeId, level: Option<i16>| {
            damaged_save(move |g| {
                let types = &g.catalog.object_types.types;
                let level = level.unwrap_or_else(|| types[id.index()].spell_level().into());
                g.hero_extras.spellbook[0] = KnownSpell {
                    id,
                    level,
                    retention: 100,
                }
            })
        };
        for (id, level) in [
            (ObjectTypeId(30000), 1),
            (LONG_SWORD, 1),
            (SPE_BLANK_PAPER, 1),
            (SPE_DIG, 0),
            (SPE_DIG, 300),
        ] {
            assert_refused(&spell(id, Some(level)), |_| {});
        }
        for id in SPE_DIG.0..SPE_BLANK_PAPER.0 {
            assert_eq!(panic_from(&spell(ObjectTypeId(id), None), |_| {}), None);
        }
    }

    /// Practice in a skill wraps past the most an unsigned short holds, as
    /// in C.
    #[test]
    fn skill_practice_wraps() {
        use nethack_data::tables::ids::P_LONG_SWORD;
        let save = damaged_save(|g| {
            g.hero.weapon_skills[P_LONG_SWORD.index()].advance = u16::MAX;
        });
        let practise = |g: &mut Game| {
            g.use_skill(P_LONG_SWORD, 2);
            assert_eq!(g.hero.weapon_skills[P_LONG_SWORD.index()].advance, 1);
        };
        assert_eq!(panic_from(&save, practise), None);
    }

    /// A timer to revive a corpse is on a statue: as in C, reviving it is
    /// impossible and the game goes on.
    #[test]
    fn statues_with_revival_timers_are_impossible() {
        use crate::timer::{REVIVE_MON, TIMER_OBJECT, TimerArg};
        use nethack_data::tables::ids::{PM_TROLL, STATUE};
        let save = damaged_save(|g| {
            let statue = g.make_object(STATUE, false, false);
            g.objects.get_mut(statue).corpse_species = i32::from(PM_TROLL.0);
            g.add_to_inventory(statue);
            let when = g.clock.moves + 1;
            g.start_timer(when, TIMER_OBJECT, REVIVE_MON, TimerArg::Object(statue));
        });
        let revive = |g: &mut Game| {
            g.clock.moves = g.level_extras.timers[0].timeout;
            g.run_timers();
        };
        assert_eq!(panic_from(&save, revive), None);
    }

    /// The hero is past the highest experience level, or below the first.
    #[test]
    fn impossible_experience_levels_are_refused() {
        for level in [31, 0, -4] {
            let save = damaged_save(|g| g.hero.experience_level = level);
            assert_refused(&save, |g| g.lose_experience_level(None));
        }
    }

    /// A spellbook that repeats one spell has no room for another, which the
    /// hero is learning: as in C, that is impossible and they go on.
    #[test]
    fn spells_learned_into_a_full_spellbook_are_impossible() {
        use crate::hero::new_hero::{KnownSpell, MAXSPELL};
        use nethack_data::tables::ids::{SPE_DIG, SPE_FORCE_BOLT};
        let save = damaged_save(|g| {
            for spell in g.hero_extras.spellbook.iter_mut().take(MAXSPELL) {
                *spell = KnownSpell {
                    id: SPE_DIG,
                    level: 5,
                    retention: 100,
                };
            }
        });
        let learn = |g: &mut Game| {
            let book = g.make_object(SPE_FORCE_BOLT, false, false);
            g.objects.get_mut(book).cursed = false;
            g.add_to_inventory(book);
            g.context.action.spellbook.book = Some(book);
            g.context.action.spellbook.delay = 0;
            assert_eq!(g.learn(), 0);
            assert_eq!(g.context.action.spellbook.book, None);
        };
        assert_eq!(panic_from(&save, learn), None);
    }

    /// The hero is a lycanthrope of no kind of monster, or rises after death
    /// as none.
    #[test]
    fn impossible_monsters_of_the_hero_are_refused() {
        use nethack_data::tables::Species;
        use nethack_data::tables::ids::{NO_MM_FLAGS, NUMMONS, PM_GNOME_LEADER};
        let save = damaged_save(|g| g.hero.lycanthropy = Species(NUMMONS + 3));
        assert_refused(&save, |g| g.hero_turns_beast());
        let save = damaged_save(|g| g.hero.rises_as = NUMMONS + 3);
        assert_refused(&save, |g| {
            let mut at = g.hero.position;
            at.x += 1;
            let gnome = g.make_monster(Some(PM_GNOME_LEADER), at, NO_MM_FLAGS);
            g.hero_killed_by_monster(
                gnome.expect("there is room"),
                crate::end_of_game::Death::Died,
            );
        });
    }

    /// The hero pays for a bag on the bill that is not marked unpaid.
    #[test]
    fn billed_bags_that_are_paid_for_are_skipped() {
        use crate::dungeon::level::{ROOM_OFFSET, RoomKind};
        use nethack_data::tables::ids::{LONG_SWORD, NO_MM_FLAGS, PM_SHOPKEEPER, SACK};
        let save = damaged_save(|g| {
            let hero = g.hero.position;
            let room = g.level.cell(hero).expect("the hero is on the map").room_no;
            let index = usize::from(room - ROOM_OFFSET);
            g.level.rooms[index].kind = RoomKind::Shop;
            g.hero.shops[0] = room;
            let mut at = hero;
            at.x += 1;
            let keeper = g.make_monster(Some(PM_SHOPKEEPER), at, NO_MM_FLAGS);
            let keeper = keeper.expect("there is room");
            let sack = g.make_object(SACK, false, false);
            let sword = g.make_object(LONG_SWORD, false, false);
            g.add_to_container(sack, sword);
            g.add_to_inventory(sack);
            let mut shop = crate::monster::ShopkeeperInfo {
                shop_type: RoomKind::Shop as i32,
                shop_room: room as i8,
                usual_position: at,
                door: at,
                shop_level: g.hero.level,
                bill_count: 1,
                credit: 1000,
                bill_state: crate::monster::BillState::Active,
                ..Default::default()
            };
            shop.bill[0] = crate::monster::BillEntry {
                object_id: g.objects.get(sack).id().0,
                used_up: false,
                price: 10,
                quantity: 1,
            };
            let keeper = g.monsters.get_mut(keeper);
            keeper.is_shopkeeper = true;
            keeper.peaceful = true;
            keeper
                .extensions
                .get_or_insert_with(Default::default)
                .shopkeeper = Some(shop);
        });
        let pay = |g: &mut Game| {
            // Without a menu, which the scripted interface would cancel.
            g.options.instance_flags.menu_requested =
                g.flags.menu_style != crate::flags::MENU_TRADITIONAL;
            g.pay_command();
        };
        assert_eq!(panic_from(&save, pay), None);
    }

    /// A shopkeeper whose shop is no room of the level leaves this life.
    #[test]
    fn shopkeepers_without_shops_can_go() {
        let gone = |g: &mut Game| {
            let keepers = g.monsters.monster_chain(g.level.monsters).into_iter();
            let keeper = keepers.clone().find(|&m| g.monsters.get(m).is_shopkeeper);
            g.shopkeeper_gone(keeper.expect("the shopkeeper is restored"));
        };
        let damages: [fn(&mut crate::monster::ShopkeeperInfo); 3] = [
            |s| s.shop_room = 2,
            |s| s.shop_room = 50,
            |s| s.shop_room = -5,
        ];
        for damage in damages {
            assert_eq!(panic_from(&save_with_shopkeeper(damage), gone), None);
        }
    }

    /// The hero dies with gold and an angry guard of this level about.
    fn pay_angry_guard(game: &mut Game) {
        use nethack_data::tables::ids::GOLD_PIECE;
        let guard = game.find_vault_guard().expect("the guard is restored");
        game.monsters.get_mut(guard).peaceful = false;
        let gold = game.make_object(GOLD_PIECE, false, false);
        game.objects.get_mut(gold).quantity = 100;
        game.add_to_inventory(gold);
        game.pay_vault_guard();
    }

    /// The gold stays with the hero when the guard's vault names no room.
    #[test]
    fn guards_without_vaults_leave_the_gold() {
        let save = save_with_guard(|i| i.vault_room = 30);
        let left = |g: &mut Game| {
            pay_angry_guard(g);
            let at = g.hero.position;
            assert!(g.level.gold_at(&g.objects, at.x, at.y).is_some());
        };
        assert_eq!(panic_from(&save, left), None);
        // A real vault: the first room stands in for one.
        assert_eq!(panic_from(&save_with_guard(|_| {}), pay_angry_guard), None);
    }

    #[test]
    fn impossible_classes_of_objects_are_refused() {
        let save = damaged_save(|g| {
            let sword = g.make_object(nethack_data::tables::ids::LONG_SWORD, false, false);
            g.objects.get_mut(sword).class = 100;
            g.add_to_inventory(sword);
        });
        assert_refused(&save, name_inventory);
    }

    /// The costs of a shop's damage of this turn are added up as C's long
    /// sum, which wraps.
    #[test]
    fn huge_costs_of_shop_damage_wrap() {
        let save = damaged_save(|g| {
            let mut place = g.hero.position;
            for _ in 0..2 {
                place.x += 1;
                g.level.damage.push(crate::dungeon::level::Damage {
                    when: g.clock.moves,
                    cost: i64::MAX,
                    place,
                    terrain: crate::dungeon::level::Terrain::Room as i8,
                    flags: 0,
                });
            }
        });
        assert_eq!(
            panic_from(&save, |g| g.pay_for_damage("break", false)),
            None
        );
    }

    /// No game changes a type's spellbook level, which C's spells index and
    /// multiply with.
    #[test]
    fn changed_spellbook_levels_are_refused() {
        use nethack_data::tables::ids::SPE_FORCE_BOLT;
        for level in [0, 8, 100] {
            let save = damaged_save(|g| {
                g.catalog.object_types.types[SPE_FORCE_BOLT.index()].extra2 = level;
            });
            assert_refused(&save, |_| {});
        }
    }

    /// A game gives an altar the mask of an alignment, or none.
    #[test]
    fn altars_of_no_alignment_are_refused() {
        let altar = |mask: u8| {
            damaged_save(move |g| {
                let cell = g
                    .level
                    .cell_mut(g.hero.position)
                    .expect("the hero is on the map");
                cell.terrain = crate::dungeon::level::Terrain::Altar;
                cell.door_flags = mask;
            })
        };
        let wrath = |g: &mut Game| g.altar_wrath(g.hero.position.x, g.hero.position.y);
        for mask in [3, 5, 6, 7, 8 | 7] {
            assert_refused(&altar(mask), wrath);
        }
        for mask in [0, 1, 2, 4, 8 | 4, 16 | 8] {
            assert_eq!(panic_from(&altar(mask), wrath), None);
        }
    }

    /// A game gives a temple's priest and a minion the alignment of a god.
    #[test]
    fn priests_and_minions_of_no_god_are_refused() {
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_ALIGNED_CLERIC, PM_ANGEL};
        let save = |minion: bool, alignment: i8| {
            damaged_save(move |g| {
                let mut at = g.hero.position;
                at.x += 1;
                let kind = if minion { PM_ANGEL } else { PM_ALIGNED_CLERIC };
                let made = g.make_monster(Some(kind), at, NO_MM_FLAGS);
                let m = g.monsters.get_mut(made.expect("there is room"));
                let records = m.extensions.get_or_insert_with(Default::default);
                if minion {
                    m.is_minion = true;
                    records.minion = Some(crate::monster::MinionInfo {
                        alignment,
                        ..Default::default()
                    });
                } else {
                    m.is_priest = true;
                    records.priest = Some(crate::monster::PriestInfo {
                        shrine_alignment: alignment,
                        ..Default::default()
                    });
                }
            })
        };
        for minion in [false, true] {
            for alignment in [2, 3, -2, 100] {
                assert_refused(&save(minion, alignment), |_| {});
            }
            for alignment in [crate::game::A_NONE, -1, 0, 1] {
                assert_eq!(panic_from(&save(minion, alignment), |_| {}), None);
            }
        }
    }

    /// Timers to revive, raise, hatch or bring to life an object go off on
    /// a sword, whose field of a species holds none.
    #[test]
    fn creature_timers_on_objects_of_no_species_do_not_panic() {
        use crate::timer::{
            FIG_TRANSFORM, HATCH_EGG, REVIVE_MON, TIMER_OBJECT, TimerArg, ZOMBIFY_MON,
        };
        use nethack_data::tables::ids::LONG_SWORD;
        for function in [REVIVE_MON, ZOMBIFY_MON, HATCH_EGG, FIG_TRANSFORM] {
            for species in [-5, 5000] {
                let save = damaged_save(|g| {
                    let sword = g.make_object(LONG_SWORD, false, false);
                    g.objects.get_mut(sword).corpse_species = species;
                    g.add_to_inventory(sword);
                    let when = g.clock.moves + 1;
                    g.start_timer(when, TIMER_OBJECT, function, TimerArg::Object(sword));
                });
                let go_off = |g: &mut Game| {
                    g.clock.moves = g.level_extras.timers[0].timeout;
                    g.run_timers();
                };
                assert_eq!(panic_from(&save, go_off), None);
            }
        }
    }

    /// An object's count of timers wraps as C's 16 bits do.
    #[test]
    fn counts_of_timers_wrap() {
        use crate::timer::{BURN_OBJECT, TIMER_OBJECT, TimerArg};
        use nethack_data::tables::ids::OIL_LAMP;
        // A lit lamp whose timer is on, and whose count is `count`.
        let save = |count: i16| {
            damaged_save(move |g| {
                let lamp = g.make_object(OIL_LAMP, false, false);
                g.add_to_inventory(lamp);
                let when = g.clock.moves + 1;
                g.start_timer(when, TIMER_OBJECT, BURN_OBJECT, TimerArg::Object(lamp));
                g.objects.get_mut(lamp).timer_count = count;
            })
        };
        let lamp = |g: &Game| {
            let mut lamps = g.objects.object_chain(g.hero_extras.inventory).into_iter();
            lamps
                .rfind(|&o| g.objects.get(o).kind == OIL_LAMP)
                .expect("the lamp is carried")
        };
        let stop_and_start = |g: &mut Game| {
            let lamp = TimerArg::Object(lamp(g));
            g.stop_timer(BURN_OBJECT, lamp);
            g.stop_timer(BURN_OBJECT, lamp);
            let when = g.clock.moves + 1;
            g.start_timer(when, TIMER_OBJECT, BURN_OBJECT, lamp);
        };
        assert_eq!(panic_from(&save(i16::MIN), stop_and_start), None);
        let start = |g: &mut Game| {
            let lamp = TimerArg::Object(lamp(g));
            let when = g.clock.moves + 1;
            g.start_timer(when, TIMER_OBJECT, BURN_OBJECT, lamp);
        };
        assert_eq!(panic_from(&save(i16::MAX), start), None);
    }

    /// A rolling boulder trap's launch places lie on the map, and a squeaky
    /// board plays one of twelve notes.
    #[test]
    fn traps_launching_off_the_map_or_of_no_note_are_refused() {
        use nethack_data::tables::ids::{ROLLING_BOULDER_TRAP, SQKY_BOARD};
        let roll = |g: &mut Game| {
            let trap = g.level.traps.len() - 1;
            g.launch_boulder(trap, crate::dungeon::trap::Launch::Known);
        };
        assert_refused(
            &save_with_trap(ROLLING_BOULDER_TRAP, |t| t.launch.x = -4),
            roll,
        );
        assert_refused(
            &save_with_trap(ROLLING_BOULDER_TRAP, |t| {
                t.launch_info[..2].copy_from_slice(&90_i16.to_le_bytes());
            }),
            roll,
        );
        assert_eq!(
            panic_from(&save_with_trap(ROLLING_BOULDER_TRAP, |_| {}), roll),
            None
        );
        let squeak = |g: &mut Game| {
            let trap = g.level.traps.len() - 1;
            crate::monster::trap_effects::squeak(&g.level.traps[trap]);
        };
        for note in [12_i16, -1, 300] {
            let save = save_with_trap(SQKY_BOARD, |t| {
                t.launch_info[..2].copy_from_slice(&note.to_le_bytes());
            });
            assert_refused(&save, squeak);
        }
        assert_eq!(
            panic_from(&save_with_trap(SQKY_BOARD, |_| {}), squeak),
            None
        );
    }

    /// A game's rooms and subrooms lie inside the map's edge, low bounds
    /// before high.
    #[test]
    fn rooms_off_the_map_are_refused() {
        let damages: [fn(&mut crate::dungeon::level::Room); 6] = [
            |r| r.low_x = 0,
            |r| r.high_x = 79,
            |r| r.low_y = -1,
            |r| r.high_y = 20,
            |r| r.low_x = r.high_x + 1,
            |r| r.high_y = r.low_y - 1,
        ];
        for damage in damages {
            let save = damaged_save(|g| damage(&mut g.level.rooms[0]));
            assert_refused(&save, |g| {
                g.level.random_room_spot_by_index(0, &mut g.rng);
            });
        }
    }

    /// Light on the Rogue level, where the hero's place names a room that
    /// the level does not have, lights no room.
    #[test]
    fn rooms_a_level_does_not_have_are_not_lit() {
        use crate::dungeon::level::{ROOM_OFFSET, cell_index};
        let light = |g: &mut Game| {
            g.topology
                .named_levels
                .insert("rogue".to_owned(), g.hero.level);
            g.light_room(true, None);
        };
        for room_no in [0, 60] {
            let save = damaged_save(|g| {
                let past = g.level.rooms.len() as u8 + ROOM_OFFSET;
                let here = cell_index(g.hero.position.x, g.hero.position.y);
                g.level.cells[here].room_no = room_no.max(past);
            });
            assert_eq!(panic_from(&save, light), None);
        }
    }

    /// A shopkeeper who follows the hero down the stairs keeps the post and
    /// the door of the shop left behind, and the game restores.
    #[test]
    fn shopkeepers_following_the_hero_are_restored() {
        use crate::dungeon::level::RoomKind;
        use nethack_data::tables::ids::{NO_MM_FLAGS, PM_SHOPKEEPER};
        let save = damaged_save(|g| {
            let stairs = g
                .level
                .stairs
                .iter()
                .find(|s| !s.up)
                .expect("level 1 leads down");
            let (down, below) = (stairs.position, stairs.destination);
            g.hero.position = down;
            let mut at = down;
            at.x += if g.level.terrain_at(at.x + 1, at.y).is_wall() {
                -1
            } else {
                1
            };
            let keeper = g.make_monster(Some(PM_SHOPKEEPER), at, NO_MM_FLAGS);
            let keeper = g.monsters.get_mut(keeper.expect("there is room"));
            keeper.is_shopkeeper = true;
            keeper
                .extensions
                .get_or_insert_with(Default::default)
                .shopkeeper = Some(crate::monster::ShopkeeperInfo {
                shop_type: RoomKind::Shop as i32,
                usual_position: at,
                door: at,
                following: true,
                ..Default::default()
            });
            g.go_to_level(below, true, false, false);
        });
        let keeper_here = |g: &mut Game| {
            assert_ne!(g.hero.level.level, 1, "the hero went down");
            let monsters = g.monsters.monster_chain(g.level.monsters).into_iter();
            let mut keepers = monsters.filter(|&m| g.monsters.get(m).is_shopkeeper);
            let follower = keepers.find(|&m| g.monsters.shop_of(m).following);
            assert!(follower.is_some(), "the shopkeeper came along");
        };
        assert_eq!(panic_from(&save, keeper_here), None);
    }
}

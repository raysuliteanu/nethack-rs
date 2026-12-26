// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from save.c, timeout.c, dog.c, restore.c,
// light.c, track.c, dungeon.c, do.c, files.c, end.c, artifact.c, rumors.c,
// nhlua.c, allmain.c, worn.c, region.c, mkmaze.c, mkroom.c, worm.c, engrave.c
// and o_init.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2009.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2009.
// NetHack may be freely redistributed.  See license for details.

//! Writing levels and games: level files, the save file and the checkpoint
//! that `recover` can make a save file from.
//! C: save.c

use crate::display::light::{LightId, LightSource};
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::{COLNO, Level, ROWNO, Room, cell_index};
use crate::end_of_game::game_panic;
use crate::game::Clock;
use crate::game::OffLevelLists;
use crate::game::{Catalog, Game, MonsterId, ObjectId, Restoring};
use crate::monster::Monster;
use crate::monster::MonsterStore;
use crate::object::{OBJ_BURIED, OBJ_CONTAINED, OBJ_FLOOR, OBJ_MINVENT, Object};
use crate::persistence::save_layout::{SaveWriter, SavedLayout};
use crate::persistence::save_structs::{
    DeadHero, FlagsOfLevel, NamedPlaces, SavedArgument, SavedEngraving, SavedKiller, SavedLogEntry,
    SavedObjectType, SavedPlace,
};
use crate::program::playground::VISITED;
use crate::timer::{TIMER_GLOBAL, TIMER_LEVEL, TIMER_MONSTER, TIMER_OBJECT, TimerArg};
use nethack_data::support::calendar::{LocalTime, yyyymmddhhmmss};
use nethack_data::support::coord::Coord;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::{W_BALL, W_CHAIN};

impl Game {
    /// Whether timer `timer` belongs to the current level.
    /// C: timeout.c:timer_is_local()
    fn timer_is_local(&self, timer: &crate::timer::Timer) -> bool {
        match (timer.kind, timer.argument) {
            (TIMER_LEVEL, _) => true,
            (TIMER_GLOBAL, _) => false,
            (TIMER_OBJECT, TimerArg::Object(o)) => self.object_is_local(o),
            (TIMER_MONSTER, TimerArg::Monster(m)) => {
                self.monsters.monster_is_local(&self.off_level_lists, m)
            }
            _ => game_panic("timer_is_local"),
        }
    }

    /// Whether object `object` is on the current level: on the floor, buried,
    /// or held there.
    /// C: timeout.c:obj_is_local()
    fn object_is_local(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        match o.location {
            OBJ_FLOOR | OBJ_BURIED => true,
            OBJ_CONTAINED => self.object_is_local(
                o.container
                    .expect("an object whose location is OBJ_CONTAINED has a container"),
            ),
            OBJ_MINVENT => self.monsters.monster_is_local(
                &self.off_level_lists,
                o.carrier
                    .expect("an object whose location is OBJ_MINVENT has a carrier"),
            ),
            // The hero's inventory and migrating objects go along.
            _ => false,
        }
    }

    /// Drops the monsters and objects migrating anywhere but the endgame
    /// (and the Wizard, wherever he is bound), as on entering the endgame
    /// or leaving the tutorial.
    /// C: dog.c:discard_migrations()
    pub(crate) fn discard_migrations(&mut self) {
        let in_endgame = |game: &Game, dungeon: i16, level: i16| {
            game.topology
                .in_endgame(crate::dungeon::LevelAddress { dungeon, level })
        };
        let mut kept: Vec<MonsterId> = Vec::new();
        for monster in self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters)
        {
            let m = self.monsters.get(monster);
            if m.is_wizard
                || in_endgame(self, m.believed_hero_position.x, m.believed_hero_position.y)
            {
                kept.push(monster);
                continue;
            }
            self.monsters.get_mut(monster).next = None;
            self.discard_monster_inventory(monster, false);
            if self.catalog.monster_types[self.monsters.get(monster).species.index()].emits_light()
                != 0
            {
                self.delete_light_source(
                    crate::display::light::LS_MONSTER,
                    crate::display::light::LightId::Monster(monster),
                );
            }
            self.monsters.remove(monster);
        }
        self.off_level_lists.migrating_monsters = kept.first().copied();
        for pair in kept.windows(2) {
            self.monsters.get_mut(pair[0]).next = Some(pair[1]);
        }
        if let Some(&last) = kept.last() {
            self.monsters.get_mut(last).next = None;
        }

        let mut kept: Vec<ObjectId> = Vec::new();
        for object in self
            .objects
            .object_chain(self.off_level_lists.migrating_objects)
        {
            let o = self.objects.get(object);
            if in_endgame(self, o.position.x, o.position.y) {
                kept.push(object);
                continue;
            }
            let o = self.objects.get_mut(object);
            o.next = None;
            o.location = crate::object::OBJ_FREE;
            o.worn_mask = WornSlots::empty();
            self.free_object_tree(object);
        }
        self.off_level_lists.migrating_objects = kept.first().copied();
        for pair in kept.windows(2) {
            self.objects.get_mut(pair[0]).next = Some(pair[1]);
        }
        if let Some(&last) = kept.last() {
            self.objects.get_mut(last).next = None;
        }
    }
}

impl MonsterStore {
    /// Whether monster `monster` is on the current level rather than migrating
    /// or following the hero.
    /// C: timeout.c:mon_is_local()
    pub(crate) fn monster_is_local(
        &self,
        off_level_lists: &OffLevelLists,
        monster: MonsterId,
    ) -> bool {
        !self
            .monster_chain(off_level_lists.migrating_monsters)
            .contains(&monster)
            && !self
                .monster_chain(off_level_lists.following_pets)
                .contains(&monster)
    }
}

/// How long a game has been played, in seconds.
/// C: struct u_realtime
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PlayTime {
    /// C: realtime
    pub(crate) total: i64,
    /// Since when `total` does not count.
    /// C: start_timing
    pub(crate) counted_until: i64,
}

/// The size of the hero's name with their role, race, gender, alignment and
/// the mode of play.
/// C: PL_NSIZ_PLUS
pub(super) const PLAYER_ID_SIZE: usize = 49;
/// The size of the name of a save file.
/// C: SAVESIZE
const SAVE_NAME_SIZE: usize = 54;
/// C: NHUUIDSZ
pub(super) const GAME_ID_SIZE: usize = 37;

impl SaveWriter {
    /// The end of a list whose entries start with their size.
    fn end_of_list(&mut self) {
        self.i32(-1);
    }

    /// A struct after its size, or 0 if there is none.
    fn sized<T: SavedLayout>(&mut self, value: Option<&mut T>) {
        match value {
            Some(value) => {
                self.i32(T::SIZE as i32);
                self.structure(value);
            }
            None => self.i32(0),
        }
    }

    /// A text after its size, with its NUL; 0 if there is none.
    fn sized_text(&mut self, text: Option<&str>) {
        match text {
            Some(text) => {
                self.i32(text.len() as i32 + 1);
                self.bytes(text.as_bytes());
                self.bytes(&[0]);
            }
            None => self.i32(0),
        }
    }

    /// A monster and what extends it, but not what it carries.
    /// C: save.c:savemon()
    /// C: restore.c:moves_to_relative_time()
    fn monster(&mut self, mut monster: Monster, turn: i64) {
        self.i32(Monster::SIZE as i32);
        self.structure(&mut monster);
        let Some(mut extensions) = monster.extensions else {
            return;
        };
        self.sized_text(extensions.given_name.as_deref());
        self.sized(extensions.guard.as_mut());
        self.sized(extensions.priest.as_mut());
        self.sized(extensions.shopkeeper.as_mut());
        self.sized(extensions.minion.as_mut());
        if let Some(pet) = &mut extensions.pet {
            // Only relative times are kept.
            pet.drop_time -= turn;
            pet.hungry_time -= turn;
        }
        self.sized(extensions.pet.as_mut());
        self.sized(extensions.remnant.as_mut());
        self.i32(extensions.corpse_species);
    }

    /// An object and what extends it, but not what it contains.
    /// C: save.c:saveobj()
    fn object(&mut self, mut object: Object, turn: i64) {
        self.i32(Object::SIZE as i32);
        self.structure(&mut object);
        let Some(extensions) = object.extensions else {
            return;
        };
        self.sized_text(extensions.name.as_deref());
        match extensions.monster {
            Some(monster) => self.monster(*monster, turn),
            None => self.i32(0),
        }
        self.sized_text(extensions.mail_command.as_deref());
        self.u32(extensions.monster_id);
    }

    /// The heroes who left bones on a level.
    /// C: save.c:savecemetery()
    pub(crate) fn dead_heroes(&mut self, heroes: &[DeadHero]) {
        self.i32(if heroes.is_empty() { -1 } else { 0 });
        for (index, hero) in heroes.iter().enumerate() {
            let mut hero = hero.clone();
            hero.another_follows = index + 1 < heroes.len();
            self.structure(&mut hero);
        }
    }
}

impl Game {
    /// Writes the objects of the chain from `head`, each with its contents,
    /// and frees them if `free`.
    /// C: save.c:saveobjchn()
    fn save_objects(&mut self, writer: &mut SaveWriter, head: Option<ObjectId>, free: bool) {
        for id in self.objects.object_chain(head) {
            writer.object(self.objects.get(id).clone(), self.clock.moves);
            let contents = self.objects.get(id).contents;
            if contents.is_some() {
                self.save_objects(writer, contents, free);
            }
            if free {
                self.drop_saved_object(id);
            }
        }
        writer.end_of_list();
    }

    /// Frees the objects of the chain from `head` with their contents.
    fn drop_saved_objects(&mut self, head: Option<ObjectId>) {
        for id in self.objects.object_chain(head) {
            self.drop_saved_objects(self.objects.get(id).contents);
            self.drop_saved_object(id);
        }
    }

    /// An object leaves memory with its level or game. What refers to it goes
    /// on by its id.
    /// C: save.c:saveobjchn(), with release_data()
    fn drop_saved_object(&mut self, id: ObjectId) {
        let context = &mut self.context.action;
        for (object, saved_id) in [
            (&mut context.meal.piece, &mut context.meal.piece_id),
            (&mut context.tin.tin, &mut context.tin.tin_id),
            (&mut context.spellbook.book, &mut context.spellbook.book_id),
        ] {
            if *object == Some(id) {
                *object = None;
                *saved_id = id.0;
            }
        }
        let object = self.objects.remove(id);
        let mask = object.worn_mask & (W_BALL | W_CHAIN);
        if mask.contains(W_BALL) {
            self.hero_extras.worn.ball = None;
        }
        if mask.contains(W_CHAIN) {
            self.hero_extras.worn.chain = None;
        }
        // The game's state, which comes after the level, has them unworn.
        let property = self.catalog.object_types.types[object.kind.index()].property;
        self.hero.properties[property].extrinsic &= !mask;
    }

    /// Writes the monsters of the chain from `head` with what they carry, and
    /// frees them if `free`.
    /// C: save.c:savemonchn()
    fn save_monsters(&mut self, writer: &mut SaveWriter, head: Option<MonsterId>, free: bool) {
        for id in self.monsters.monster_chain(head) {
            let monster = self.monsters.get_mut(id);
            monster.species_index = monster.species;
            monster.temporarily_lit = false;
            if monster.is_priest {
                self.monsters.forget_temple_entry(id);
            }
            let carried = self.monsters.get(id).inventory;
            if self.monsters.get(id).is_dead() && carried.is_some() {
                self.impossible("Dead monster still has minvent");
            }
            writer.monster(self.monsters.get(id).clone(), self.clock.moves);
            if carried.is_some() {
                self.save_objects(writer, carried, free);
            }
            if free {
                self.drop_saved_monster(id);
            }
        }
        writer.end_of_list();
    }

    /// A monster leaves memory with its level or game.
    /// C: save.c:savemonchn(), with release_data()
    fn drop_saved_monster(&mut self, id: MonsterId) {
        let polearm = &mut self.context.action.polearm;
        if polearm.hit_monster == Some(id) {
            polearm.hit_monster = None;
            polearm.monster_id = id.0;
        }
        if self.hero.stuck_to == Some(id) {
            self.hero.saved_stuck_to = Some(id);
        }
        if self.hero.steed == Some(id) {
            self.hero.saved_steed = Some(id);
        }
        self.monsters.remove(id);
    }

    /// Whether light source `light` belongs to the current level, and not to one
    /// who leaves it.
    /// C: light.c:maybe_write_ls()
    fn light_is_local(&self, light: &LightSource) -> bool {
        match light.id {
            LightId::Flash => true,
            LightId::Hero => false,
            LightId::Object(object) => self.object_is_local(object),
            // Those who are on their way to another level are at (0, 0).
            LightId::Monster(monster) => self.monsters.get(monster).position.x > 0,
        }
    }

    /// Writes the timers of the current level, or all others, and frees them if
    /// `free`.
    /// C: timeout.c:save_timers()
    /// C: timeout.c:maybe_write_timer()
    /// C: timeout.c:write_timer()
    fn save_timers(&mut self, writer: &mut SaveWriter, of_level: bool, free: bool) {
        if !of_level {
            writer.u64(self.level_extras.next_timer_id);
        }
        let (mut saved, rest): (Vec<_>, Vec<_>) = self
            .level_extras
            .timers
            .iter()
            .cloned()
            .partition(|timer| self.timer_is_local(timer) == of_level);
        writer.i32(saved.len() as i32);
        for timer in &mut saved {
            writer.structure(timer);
        }
        if free {
            self.level_extras.timers = rest;
        }
    }

    /// Writes the light sources of the current level, or all others, and frees
    /// them if `free`.
    /// C: light.c:save_light_sources()
    /// C: light.c:maybe_write_ls()
    /// C: light.c:write_ls()
    /// C: light.c:discard_flashes()
    fn save_lights(&mut self, writer: &mut SaveWriter, of_level: bool, free: bool) {
        self.level_extras
            .lights
            .retain(|light| light.id != LightId::Flash);
        self.display.vision.full_recalc = false;
        let (mut saved, rest): (Vec<_>, Vec<_>) = self
            .level_extras
            .lights
            .iter()
            .copied()
            .partition(|light| self.light_is_local(light) == of_level);
        writer.i32(saved.len() as i32);
        for light in &mut saved {
            writer.structure(light);
        }
        if free {
            self.level_extras.lights = rest;
        }
    }

    /// Writes the current level, which is number `ledger`, and frees it if
    /// `free`.
    /// C: save.c:savelev()
    /// C: save.c:savelev_core()
    /// C: save.c:savelevl()
    /// C: save.c:save_stairs()
    /// C: save.c:save_adjust_levelflags()
    /// C: save.c:savedamage()
    /// C: save.c:savetrapchn()
    /// C: track.c:save_track()
    /// C: dungeon.c:save_exclusions()
    pub(super) fn save_level(&mut self, writer: &mut SaveWriter, ledger: i32, free: bool) {
        // Purge any dead monsters and deleted objects.
        if self.options.instance_flags.monsters_to_purge != 0 {
            self.free_dead_monsters();
        }
        self.free_dead_objects();
        if let Some(info) = usize::try_from(ledger)
            .ok()
            .and_then(|l| self.dungeon_state.level_info.get_mut(l))
        {
            *info |= VISITED;
        }
        writer.i32(self.program.process_id);
        writer.ignore_last(4); // It differs for each game.
        writer.i8(ledger as i8);
        writer.dead_heroes(&self.level.dead_heroes);
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let index = cell_index(x, y);
                writer.structure(&mut SavedPlace {
                    cell: self.level.cells[index],
                    memory: self.level.memory[index],
                });
            }
        }
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                writer.i8(self.level.memory[cell_index(x, y)].last_seen_terrain as i8);
            }
        }
        // A level copied between files keeps the time it was left, as
        // `restore_level()` leaves it.
        let turn =
            if self.hero.level.level == 0 || self.program.state.restoring == Restoring::Levels {
                self.clock.level_left_at
            } else {
                self.clock.moves
            };
        writer.i64(turn);
        // Levels of the same dungeon are kept relative to this one, as it may
        // come back in another game's dungeon.
        let here = self.hero.level;
        let relative = self.program.state.restoring != Restoring::GameState;
        for stairway in &self.level.stairs {
            let mut stairway = stairway.clone();
            if relative && stairway.destination.dungeon == here.dungeon {
                stairway.destination.level -= here.level;
            }
            writer.sized(Some(&mut stairway));
        }
        writer.end_of_list();
        writer.structure(&mut self.level_extras.up_destination);
        writer.structure(&mut self.level_extras.down_destination);
        self.level.stasis_until -= turn;
        writer.structure(&mut FlagsOfLevel(&mut self.level));
        self.level.stasis_until += turn;
        let doors = self.level.door_room.max(self.level.doors.len());
        writer.i32(doors as i32);
        for index in 0..doors {
            let level = &self.level;
            let door = level.doors.get(index).or(level.spare_doors.get(index));
            writer.coord(door.copied().unwrap_or(Coord { x: 0, y: 0 }));
        }
        self.level.save_rooms(writer);
        // Timers and lights must be saved before monsters and objects.
        self.save_timers(writer, true, free);
        self.save_lights(writer, true, free);
        self.save_monsters(writer, self.level.monsters, free);
        self.level.save_worms(writer);
        for trap in &self.level.traps {
            let mut trap = trap.clone();
            if relative && trap.destination.dungeon == here.dungeon {
                trap.destination.level -= here.level;
            }
            writer.structure(&mut trap);
        }
        writer.bytes(&[0; crate::dungeon::trap::TRAP_C_SIZE]);
        self.save_objects(writer, self.level.floor_objects, free);
        self.save_objects(writer, self.level.buried_objects, free);
        self.save_objects(writer, self.off_level_lists.bill_objects, free);
        self.level.save_engravings(writer);
        writer.i32(self.level.damage.len() as i32);
        for damage in &mut self.level.damage {
            writer.structure(damage);
        }
        self.level.save_regions(&self.clock, writer);
        self.level.save_bubbles(&self.topology, writer, ledger);
        writer.i32(self.level.exclusion_zones.len() as i32);
        for zone in &self.level.exclusion_zones {
            for number in [
                zone.zone_type.0,
                zone.low_x,
                zone.low_y,
                zone.high_x,
                zone.high_y,
            ] {
                writer.i16(number);
            }
        }
        writer.i32(self.hero_extras.track_count);
        writer.i32(self.hero_extras.track_index);
        for &place in &self.hero_extras.track[..self.hero_extras.track_count as usize] {
            writer.coord(place);
        }
        if free {
            self.hero_extras.init_track();
            self.off_level_lists.bill_objects = None;
            // C then clears the level structures and zeroes the rooms
            // (UB-020); the port's next level starts from a new `Level`.
            self.level = crate::dungeon::level::Level::default();
        }
    }

    /// Frees the current level without writing it: the dead monsters that
    /// wait for the end of the turn (so that their count is credited, as
    /// `save_level()` does), the timers and light sources of things on it,
    /// its monsters with their inventories, its objects, then the level
    /// itself. Migrating monsters and objects stay.
    /// C: save.c:savelev()
    pub fn save_level_and_free(&mut self) {
        if self.options.instance_flags.monsters_to_purge != 0 {
            self.free_dead_monsters();
        }
        self.free_dead_objects();
        self.level_extras
            .lights
            .retain(|light| light.id != LightId::Flash);
        self.display.vision.full_recalc = false;
        let timers = std::mem::take(&mut self.level_extras.timers);
        let is_kept = |timer: &_| !self.timer_is_local(timer);
        self.level_extras.timers = timers.into_iter().filter(is_kept).collect();
        let lights = std::mem::take(&mut self.level_extras.lights);
        let is_kept = |light: &_| !self.light_is_local(light);
        self.level_extras.lights = lights.into_iter().filter(is_kept).collect();
        for monster in self.monsters.monster_chain(self.level.monsters) {
            self.drop_saved_objects(self.monsters.get(monster).inventory);
            self.drop_saved_monster(monster);
        }
        let bill = self.off_level_lists.bill_objects.take();
        for head in [self.level.floor_objects, self.level.buried_objects, bill] {
            self.drop_saved_objects(head);
        }
        self.hero_extras.init_track();
        // See `save_level()`.
        self.level = crate::dungeon::level::Level::default();
    }

    /// Leaves the current level for its file, from which `return_to_level()`
    /// brings it back; or says why that can't be.
    /// C: do.c:goto_level(), up to savelev()
    pub(crate) fn save_level_and_keep(&mut self) -> Result<(), String> {
        let ledger = self.topology.ledger_no(self.hero.level);
        let mut writer = SaveWriter::default();
        self.save_level(&mut writer, ledger, true);
        self.write_level_file(ledger, &writer.finish().0)
    }

    /// Writes the crash-recovery checkpoint: the level just reached and the
    /// state of the game, for C's `recover`.
    /// C: do.c:save_currentstate()
    /// C: do.c:currentlevel_rewrite()
    /// C: save.c:savestateinlock()
    /// C: files.c:save_savefile_name()
    /// C macro: config.h:INSURANCE
    pub(crate) fn save_current_state(&mut self) {
        // C also returns while recovering a game itself or within another
        // checkpoint; neither happens in the port.
        if !self.program.state.something_worth_saving || !self.flags.insurance_checkpoint {
            return;
        }
        // Writing the current level flushes output before writing.
        self.window.mark_synch();
        let ledger = self.topology.ledger_no(self.hero.level);
        let mut writer = SaveWriter::default();
        self.save_level(&mut writer, ledger, false);
        if let Err(why) = self.write_level_file(ledger, &writer.finish().0) {
            return self.print_message(&why);
        }
        self.save_state_for_recovery();
    }

    /// C: save.c:savestateinlock()
    pub(super) fn save_state_for_recovery(&mut self) {
        let was_saving = std::mem::replace(&mut self.program.state.saving, true);
        let mut writer = SaveWriter::default();
        writer.i32(self.program.process_id);
        writer.i32(self.topology.ledger_no(self.hero.level));
        writer.text(
            SAVE_NAME_SIZE,
            &self.program.save_file_name(&self.hero_extras),
        );
        writer.header();
        self.save_player_id(&mut writer);
        // The monsters are still in memory, unlike when the game is saved,
        // and recovery needs to know who they are.
        (self.hero.saved_stuck_to, self.hero.saved_steed) = (self.hero.stuck_to, self.hero.steed);
        self.save_game_state(&mut writer, false);
        self.program.state.saving = was_saving;
        if let Err(why) = self.write_level_file(0, &writer.finish().0) {
            self.print_message(&why);
        }
    }

    /// Writes who the hero is, so that a save file can be told from others.
    /// C: save.c:store_plname_in_file()
    fn save_player_id(&self, writer: &mut SaveWriter) {
        let mut id = self.player_id().into_bytes();
        id[self.hero_extras.player_name.len()] = 0; // Hides all but the name.
        id.resize(PLAYER_ID_SIZE, 0);
        id[PLAYER_ID_SIZE - 1] = self.options.play_mode_letter(&self.flags) as u8;
        writer.i32(PLAYER_ID_SIZE as i32);
        writer.bytes(&id);
    }

    /// The hero's name, role, race, gender and alignment, as they are now.
    fn player_id(&self) -> String {
        let alignment = match self.hero.alignment.kind {
            1.. => "Law",
            0 => "Neu",
            _ => "Cha",
        };
        format!(
            "{}-{}-{}-{}-{alignment}",
            self.hero_extras.player_name,
            self.hero_extras.role.file_code.unwrap_or_default(),
            self.hero_extras.race.file_code.unwrap_or_default(),
            if self.flags.female { "Fem" } else { "Mal" },
        )
    }

    /// Writes all of the game but its levels, and frees what it carries if
    /// `free`.
    /// C: save.c:savegamestate()
    /// C: save.c:save_bc()
    /// C: save.c:savelevchn()
    /// C: save.c:savefruitchn()
    /// C: save.c:save_msghistory()
    /// C: save.c:save_gamelog()
    /// C: end.c:save_killers()
    /// C: artifact.c:save_artifacts()
    /// C: rumors.c:save_oracles()
    /// C: nhlua.c:save_luadata()
    /// C: allmain.c:timet_delta()
    /// C: allmain.c:timet_to_seconds()
    /// C: worn.c:allunworn()
    fn save_game_state(&mut self, writer: &mut SaveWriter, free: bool) {
        writer.u64(crate::program::playground::user_id().into());
        writer.text(GAME_ID_SIZE, &self.program.game_id);
        writer.i64(self.clock.moves);
        let turn = self.clock.moves;
        let mut context = self.context.action.clone();
        context.seer_turn -= turn;
        context.digging.last_dig_time -= turn;
        writer.structure(&mut context);
        self.flags.debug = self.options.wizard_mode;
        writer.structure(&mut self.flags);
        let started = self.clock.play_time.counted_until;
        self.clock.play_time.total += self.clock.now - started;
        writer.i64(self.program.reserved.0);
        writer.i32(self.program.reserved.1);
        writer.structure(&mut self.hero);
        // Only the file needs them.
        (self.hero.saved_stuck_to, self.hero.saved_steed) = (None, None);
        let digits = |time| yyyymmddhhmmss(&LocalTime::from_epoch(time));
        writer.bytes(digits(self.clock.birthday).as_bytes());
        writer.i64(self.clock.play_time.total);
        writer.bytes(digits(started).as_bytes());
        self.clock.play_time.counted_until = self.clock.now;

        // The killer, then those that a property will bring, newest first.
        let delayed = self.context.loop_state.delayed_killers.iter().rev();
        let mut killers = vec![self.hero_extras.last_killer.clone()];
        killers.extend(delayed.map(|killer| SavedKiller {
            another_follows: false,
            property: killer.property.into(),
            format: i32::from(killer.proper),
            name: killer.name.clone(),
        }));
        let last = killers.len() - 1;
        for (index, mut killer) in killers.into_iter().enumerate() {
            killer.another_follows = index < last;
            writer.structure(&mut killer);
        }

        self.save_timers(writer, false, free);
        self.save_lights(writer, false, free);
        // The ball and chain, if they are neither on the floor nor carried.
        let in_limbo = |id: Option<ObjectId>| {
            id.filter(|&id| self.objects.get(id).location == crate::object::OBJ_FREE)
        };
        let (ball, chain) = (
            in_limbo(self.hero_extras.worn.ball),
            in_limbo(self.hero_extras.worn.chain),
        );
        self.save_objects(writer, self.hero_extras.inventory, free);
        for object in [ball, chain].into_iter().flatten() {
            writer.object(self.objects.get(object).clone(), turn);
            if free {
                self.drop_saved_object(object);
            }
        }
        writer.end_of_list();
        self.save_objects(writer, self.off_level_lists.migrating_objects, free);
        self.save_monsters(writer, self.off_level_lists.migrating_monsters, free);
        if free {
            (
                self.hero_extras.inventory,
                self.off_level_lists.migrating_objects,
            ) = (None, None);
            self.off_level_lists.migrating_monsters = None;
            self.hero_extras.worn = Default::default();
        }
        for vitals in &mut self.catalog.monster_vitals {
            writer.structure(vitals);
        }
        self.save_dungeon(writer);
        writer.i32(self.topology.special_levels.len() as i32);
        for level in &mut self.topology.special_levels {
            writer.structure(level);
        }
        writer.structure(&mut self.hero_extras.quest_status);
        for spell in &mut self.hero_extras.spellbook {
            writer.structure(spell);
        }
        for state in &mut self.catalog.artifacts.states {
            writer.structure(state);
        }
        for &artifact in &self.catalog.artifacts.discovered {
            writer.i16(artifact.map_or(0, |artifact| artifact.0));
        }
        let oracles = self
            .dungeon_state
            .oracle_offsets
            .offsets
            .as_deref()
            .unwrap_or_default();
        writer.i32(oracles.len() as i32);
        for &offset in oracles {
            writer.u64(offset as u64);
        }
        writer.text(32, &self.hero_extras.role_name);
        writer.text(32, &self.catalog.player_fruit);
        self.catalog.save_fruits(writer);
        self.catalog.save_object_types(writer);
        writer.start_part("message history");
        let mut init = true;
        while let Some(message) = self.window.get_message_history(init) {
            init = false;
            let message =
                &message.as_bytes()[..message.len().min(nethack_data::support::util::BUFSZ - 1)];
            if !message.is_empty() {
                writer.i32(message.len() as i32);
                writer.bytes(message);
            }
        }
        writer.end_of_list();
        writer.start_part("chronicle");
        for &(flags, turn, ref text) in &self.interface.message_state.game_log {
            writer.i32(text.len() as i32);
            writer.bytes(text.as_bytes());
            writer.structure(&mut SavedLogEntry {
                turn,
                flags: flags.bits(),
            });
        }
        writer.end_of_list();
        let variables = self.core_variables();
        writer.i32(variables.len() as i32 + 1);
        writer.bytes(&variables);
        writer.bytes(&[0]);
    }

    /// C: dungeon.c:save_dungeon()
    fn save_dungeon(&mut self, writer: &mut SaveWriter) {
        writer.i32(self.topology.dungeons.len() as i32);
        for dungeon in &mut self.topology.dungeons {
            writer.structure(dungeon);
        }
        writer.structure(&mut NamedPlaces(&mut self.topology));
        writer.text(6, &self.topology.castle_tune);
        writer.i32(self.topology.connections.len() as i32);
        for branch in &mut self.topology.connections {
            writer.structure(branch);
        }
        let count = self.topology.max_ledger_number();
        writer.i32(count);
        writer.bytes(&self.dungeon_state.level_info[..count as usize]);
        writer.coord(self.level_extras.invocation_position);
        self.dungeon_state.save_seen_levels(&self.topology, writer);
    }

    /// The `#save` command.
    /// C: save.c:dosave()
    pub(crate) fn save_command(&mut self) -> crate::command::CommandResult {
        let messages = self.interface.windows.message;
        self.clear_window(messages);
        if self.ask_yes_no("Really save?", "yn", b'n', true) == b'n' {
            self.clear_window(messages);
            if self.context.multi_turn > 0 {
                self.set_multi_turn(0);
            }
            return crate::command::CommandResult::OK;
        }
        self.clear_window(messages);
        self.print_message("Saving...");
        if self.save_game() {
            self.hero.hit_points = -1; // Universal game's over indicator.
            // Make sure they see the Saving message.
            self.window.display_window(messages, true);
            self.window.exit_windows(Some("Be seeing you..."));
            self.leave_program();
        }
        self.redraw_screen();
        crate::command::CommandResult::OK
    }

    /// Writes the save file, which takes the place of the level files, and
    /// tells whether that worked. The game is gone from memory then.
    /// C: save.c:dosave0()
    /// C: files.c:create_savefile()
    /// C: files.c:open_savefile()
    pub fn save_game(&mut self) -> bool {
        self.program.state.saving = true;
        self.options.accessibility.notices_blocked += 1;
        let saved = self.write_save_file();
        self.options.accessibility.notices_blocked -= 1;
        self.program.state.saving = false;
        saved
    }

    fn write_save_file(&mut self) -> bool {
        self.hero.invulnerable = false;
        self.hero.swallowed |= std::mem::take(&mut self.options.instance_flags.saved_swallowed);
        self.hero.underwater |= std::mem::take(&mut self.options.instance_flags.saved_underwater);
        self.hero.buried |= std::mem::take(&mut self.options.instance_flags.saved_buried);
        self.place_objects_in_limbo();
        // Upstream bug UB-114 (docs/upstream-bugs.md): bug-compatible with
        // C, which names the file again from the player's name here and so
        // drops the `.e` of a panic save.
        self.program.state.error_save = false;
        if !self.program.state.something_worth_saving {
            return false;
        }
        let name = self.program.save_file_name(&self.hero_extras);
        let messages = self.interface.windows.message;
        if self.options.instance_flags.window_initialized && !self.program.state.hung_up {
            self.uncompress_file(&name);
            if self.program.playground.read(&name).is_ok() {
                self.clear_window(messages);
                self.print_message("There seems to be an old save file.");
                if self.ask_yes_no("Overwrite the old file?", "yn", b'n', true) == b'n' {
                    self.compress_file(&name);
                    return false;
                }
            }
        }
        self.window.mark_synch(); // Flush any buffered screen output.
        if self.program.playground.write(&name, &[]).is_err() {
            self.print_message("Cannot open save file.");
            self.program.delete_save_file(&self.hero_extras);
            return false;
        }
        self.recalculate_vision(2);
        // Undo date-dependent luck adjustments made at startup time.
        if self.flags.moon_phase == crate::game_loop::FULL_MOON as u32 {
            self.hero.change_luck(-1);
        }
        if self.flags.friday_13th {
            self.hero.change_luck(1);
        }
        if self.options.instance_flags.window_initialized {
            self.clear_window(messages);
        }
        let mut writer = SaveWriter::default();
        writer.header();
        self.save_player_id(&mut writer);
        let here = self.hero.level;
        let here_ledger = self.topology.ledger_no(here);
        self.save_level(&mut writer, here_ledger, true);
        self.save_game_state(&mut writer, true);
        // While copying the other level files, the hero is on none.
        self.hero.level = Default::default();
        self.hero.stuck_to = None;
        self.hero.swallowed = false;
        self.hero.steed = None;
        for ledger in 1..=self.topology.max_ledger_number() {
            if ledger == here_ledger
                || self.dungeon_state.level_info[ledger as usize]
                    & crate::program::playground::HAS_FILE
                    == 0
            {
                continue;
            }
            let level = match self.program.read_level_file(&self.hero_extras, ledger) {
                Ok(level) => level,
                Err(why) => {
                    self.print_message(&why);
                    self.program.delete_save_file(&self.hero_extras);
                    self.end_by_trickery(&why);
                    return false;
                }
            };
            self.load_level_file(level, ledger);
            writer.i8(ledger as i8);
            self.save_level(&mut writer, ledger, true);
            self.delete_level_file(ledger);
        }
        let (contents, description) = writer.finish();
        self.hero.level = here;
        if let Err(error) = self.program.playground.write(&name, &contents) {
            game_panic(format_args!(
                "cannot write {} bytes to file {name}: {error}",
                contents.len()
            ));
        }
        if let Some(hook) = self.interface.saved_file_hook.as_mut() {
            hook(description);
        }
        // Get rid of current level.
        self.delete_level_file(here_ledger);
        self.delete_level_file(0);
        self.compress_file(&name);
        self.program.state.something_worth_saving = false;
        true
    }

    /// The monsters of the level are becoming inactive.
    /// C: dog.c:update_mlstmv()
    /// C: dog.c:set_mon_lastmove()
    pub(crate) fn note_last_moves(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            self.monsters.get_mut(monster).last_move = self.clock.moves;
        }
    }
}

impl Level {
    /// C: region.c:save_regions()
    fn save_regions(&mut self, clock: &Clock, writer: &mut SaveWriter) {
        writer.i64(clock.moves);
        writer.i32(self.regions.len() as i32);
        for region in &mut self.regions {
            writer.structure(&mut region.bounding_box);
            writer.i16(region.rects.len() as i16);
            for rect in &mut region.rects {
                writer.structure(rect);
            }
            writer.bool(region.attached_to_hero);
            writer.u32(region.attached_to_monster);
            // No region has messages for entering and leaving it.
            writer.u32(0);
            writer.u32(0);
            writer.i64(region.time_to_live);
            for callback in [
                region.expire_callback,
                region.can_enter_callback,
                region.enter_callback,
                region.can_leave_callback,
                region.leave_callback,
                region.inside_callback,
            ] {
                writer.i16(callback);
            }
            writer.u32(region.player_flags);
            writer.i16(region.monsters.len() as i16);
            for &monster in &region.monsters {
                writer.u32(monster);
            }
            writer.bool(region.visible);
            writer.i32(region.glyph);
            writer.structure(&mut SavedArgument(region.argument));
        }
    }

    /// Writes the bubbles of the Plane of Water or the clouds of the Plane of
    /// Air.
    /// C: save.c:save_bubbles()
    /// C: mkmaze.c:save_waterlevel()
    /// C: mkmaze.c:unsetup_waterlevel()
    fn save_bubbles(&mut self, topology: &DungeonTopology, writer: &mut SaveWriter, ledger: i32) {
        let has_bubbles = ["water", "air"].iter().any(|&name| {
            let level = topology.named_levels.get(name);
            level.is_some_and(|&level| topology.ledger_no(level) == ledger)
        });
        writer.i8(if has_bubbles { ledger as i8 } else { 0 });
        if !has_bubbles || self.bubbles.is_empty() {
            return;
        }
        writer.i32(self.bubbles.len() as i32);
        for bound in self.bubble_area {
            writer.i32(bound.into());
        }
        for bubble in &mut self.bubbles {
            writer.structure(bubble);
        }
    }

    /// Writes the rooms, each followed by its subrooms.
    /// C: mkroom.c:save_rooms()
    /// C: mkroom.c:save_room()
    fn save_rooms(&self, writer: &mut SaveWriter) {
        fn save_room(level: &Level, writer: &mut SaveWriter, room: &Room) {
            writer.structure(&mut room.clone());
            for &subroom in &room.subrooms {
                save_room(level, writer, &level.subrooms[subroom]);
            }
        }
        writer.i32(self.rooms.len() as i32);
        for room in &self.rooms {
            save_room(self, writer, room);
        }
    }

    /// C: worm.c:save_worm()
    fn save_worms(&self, writer: &mut SaveWriter) {
        let worms = &self.worms;
        for segments in &worms.segments[1..] {
            let segments = segments.as_deref().unwrap_or_default();
            writer.i32(segments.len() as i32);
            for &segment in segments {
                writer.coord(segment);
            }
        }
        for &turn in &worms.grow_time {
            writer.i64(turn);
        }
    }

    /// C: engrave.c:save_engravings()
    fn save_engravings(&mut self, writer: &mut SaveWriter) {
        for engraving in &mut self.engravings {
            if engraving.actual.is_empty() {
                continue; // It has worn away.
            }
            engraving.unskip_spaces();
            let texts = [
                &engraving.actual,
                &engraving.remembered,
                &engraving.pristine,
            ];
            let size = texts.map(String::len).into_iter().max().unwrap_or(0) + 1;
            let mut saved = SavedEngraving {
                engraving: engraving.clone(),
                text_size: size as u32,
            };
            writer.u32(3 * size as u32);
            writer.structure(&mut saved);
            for text in texts {
                writer.text(size, text);
            }
        }
        writer.u32(0);
    }
}

impl Catalog {
    /// Writes the names of slime molds that are in use.
    /// C: save.c:savefruitchn()
    pub(super) fn save_fruits(&mut self, writer: &mut SaveWriter) {
        for fruit in self.fruits.iter_mut().filter(|fruit| fruit.id >= 0) {
            writer.structure(fruit);
        }
        writer.bytes(&[0; <crate::object::names::Fruit as SavedLayout>::SIZE]);
    }

    /// C: o_init.c:savenames()
    fn save_object_types(&mut self, writer: &mut SaveWriter) {
        for &base in &self.object_types.bases {
            writer.i32(base);
        }
        for &object_type in &self.object_types.discoveries {
            writer.i16(object_type.0);
        }
        let count = self.object_types.discoveries.len();
        for index in 0..count {
            writer.structure(&mut SavedObjectType {
                types: &mut self.object_types,
                index,
            });
        }
        for name in self.object_types.called_names[..count].iter().flatten() {
            writer.sized_text(Some(name));
        }
    }
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(test)]
#[cfg(not(miri))]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use crate::dungeon::LevelAddress;
    use crate::game::Game;
    use crate::interface::window::HeadlessWindowPort;
    use crate::persistence::save_layout::SaveDescription;
    use crate::program::startup::StartupOptions;

    /// A new game for seed 1 whose `saved_file_hook` keeps what it is given.
    fn recorded_game(wizard: bool, keys: &[u8]) -> (Game, Rc<RefCell<Vec<SaveDescription>>>) {
        let options = StartupOptions {
            seed: 1,
            role: "Val".to_owned(),
            player_name: "tester".to_owned(),
            wizard,
            ..StartupOptions::default()
        };
        let mut window = HeadlessWindowPort::new();
        window.scripted_prompts = true;
        window.push_input(keys);
        let mut game = options.game_with_window(Box::new(window), None);
        game.init_windows();
        game.init_sound_display_windows();
        game.new_game(Path::new(crate::REFERENCE_DAT_DIR), wizard, Some(1))
            .expect("seed 1 makes a game");
        let written = Rc::new(RefCell::new(Vec::new()));
        let record = written.clone();
        game.interface.saved_file_hook = Some(Box::new(move |description| {
            record.borrow_mut().push(description);
        }));
        (game, written)
    }

    fn assert_one_description(written: &[SaveDescription]) {
        assert_eq!(written.len(), 1, "one description per file written");
        assert!(!written[0].meaning.is_empty());
        assert!(!written[0].parts.is_empty());
    }

    /// Entering the endgame frees the level just after a kill; 5.0.1 then
    /// credits the dead monster, so the next purge finds no mismatch.
    #[test]
    fn freeing_a_level_purges_its_dead_monsters() {
        let mut game = Game::new(1, 1);
        game.monsters.insert(crate::monster::Monster {
            id: 2,
            ..crate::monster::Monster::default()
        });
        game.level.monsters = Some(crate::game::MonsterId(2));
        game.options.instance_flags.monsters_to_purge = 1;
        game.save_level_and_free();
        assert_eq!(game.options.instance_flags.monsters_to_purge, 0);
    }

    #[test]
    fn saving_a_game_describes_the_save_file() {
        let (mut game, written) = recorded_game(false, &[]);
        assert!(game.save_game(), "a new game saves");
        assert_one_description(&written.borrow());
    }

    #[test]
    fn leaving_bones_describes_the_bones_file() {
        let (mut game, written) = recorded_game(true, b"y");
        let level = (2..)
            .map(|level| LevelAddress { dungeon: 0, level })
            .find(|&level| !game.topology.no_bones_on_level(level))
            .expect("the Dungeons of Doom have levels for bones");
        game.go_to_new_level(Path::new(crate::REFERENCE_DAT_DIR), level, Some(1))
            .expect("seed 1 makes the level");
        game.hero_on_up_stairs();
        assert!(written.borrow().is_empty());
        game.leave_bones(
            crate::end_of_game::Death::Died,
            crate::end_of_game::Killer::An("tester"),
            None,
        );
        assert_one_description(&written.borrow());
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from bones.c, end.c, trap.c, priest.c,
// apply.c, shk.c, mkobj.c, files.c and engrave.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985,1993.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Bones: the level a hero died on, with their things, perhaps a ghost, and a
//! grave, kept in a file for a later hero to find.
//!
//! C: bones.c
//! C: end.c

use crate::dungeon::level::Level;
use crate::dungeon::level::{ROOM_OFFSET, RoomKind, Terrain};
use crate::end_of_game::{Death, Killer};
use crate::game::Catalog;
use crate::game::HeroExtras;
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::RemnantInfo;
use crate::object::ObjectStore;
use crate::persistence::restore::{DEFUNCT_MONSTER, LevelSource};
use crate::persistence::save::GAME_ID_SIZE;
use crate::persistence::save_layout::{SaveError, SaveReader, SaveWriter};
use crate::persistence::save_structs::DeadHero;
use nethack_data::support::calendar::{LocalTime, yyyymmddhhmmss};
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;
use nethack_data::tables::{ALIGNS, GENDERS, RACES, ROLES};

/// `Hero::rises_as` when the body is gone, so that there is no corpse.
/// C: NON_PM - 2
pub(crate) const LEAVES_NO_CORPSE: i16 = NON_PM.0 - 2;

/// `Hero::rises_as` when the body is a statue.
/// C: LEAVESTATUE
pub(crate) const LEAVES_STATUE: i16 = NON_PM.0 - 1;

/// Where the hero is when they are not on the map.
const NOWHERE: Coord = Coord { x: 0, y: 0 };

impl Game {
    /// Puts down a boulder that was rolling when the hero died.
    /// C: trap.c:launch_in_progress()
    /// C: trap.c:force_launch_placement()
    pub(crate) fn place_rolling_boulder(&mut self) {
        if let Some((boulder, at)) = self.context.loop_state.rolling_boulder.take() {
            self.objects.get_mut(boulder).trapped = false;
            self.place_object(boulder, at.x, at.y);
        }
    }

    /// Priests away from their temple's level leave.
    /// C: priest.c:clearpriests()
    pub(crate) fn dismiss_foreign_priests(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if !m.is_dead()
                && m.is_priest
                && m.extensions
                    .as_ref()
                    .and_then(|e| e.priest.as_ref())
                    .is_some_and(|p| p.shrine_level != self.hero.level)
            {
                self.remove_monster(monster);
            }
        }
    }

    /// The hero's leashes and pets are let go.
    /// C: apply.c:unleash_all()
    pub(crate) fn unleash_all(&mut self) {
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get_mut(object);
            if o.kind == LEASH {
                o.corpse_species = 0; // No longer on a leash.
            }
        }
        for monster in self.monsters.monster_chain(self.level.monsters) {
            self.monsters.get_mut(monster).leashed = false;
        }
    }

    /// The shopkeeper who takes the dead hero's things gets them.
    /// C: shk.c:finish_paybill()
    pub(crate) fn finish_settling_debts(&mut self) {
        let hero = self.hero.position;
        let (shopkeeper, at) = match self.context.loop_state.repossessor {
            Some((shopkeeper, at)) => (Some(shopkeeper), at),
            None => (None, hero),
        };
        // Normally done by savebones(), but that's too late in this case.
        self.unleash_all();
        if let Some(shopkeeper) = shopkeeper {
            let money = self.hero_extras.money_count(&self.objects);
            if money != 0 {
                self.pay_monster(shopkeeper, money);
            }
        }
        // Transfer rest of the character's inventory to the shop floor.
        self.drop_upon_death(None, None, at.x, at.y);
    }

    /// `object` goes to a monster next to (`x`, `y`) that likes such things, or
    /// else lies there.
    /// C: bones.c:give_to_nearby_mon()
    fn give_to_nearby_monster(&mut self, object: ObjectId, x: i16, y: i16) {
        let mut selected = None;
        let mut count = 0;
        for near_x in x - 1..=x + 1 {
            for near_y in y - 1..=y + 1 {
                if !crate::dungeon::level::is_on_map(near_x, near_y)
                    || self.hero.is_at(near_x, near_y)
                {
                    continue;
                }
                let Some(monster) = self.level.monster_at_position(near_x, near_y) else {
                    continue;
                };
                // This doesn't do any checks on otmp's class or the like.
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                if t.likes_gold() || t.likes_gems() || t.likes_objects() || t.likes_magic() {
                    count += 1;
                    if self.rng.below(count) == 0 {
                        selected = Some(monster);
                    }
                }
            }
        }
        match selected {
            Some(monster) if self.monster_can_carry(monster, object) != 0 => {
                self.add_to_monster_inventory(monster, object);
            }
            _ => self.place_object(object, x, y),
        }
    }

    /// The dead hero's things go to `monster`, which the hero became, or are
    /// left at (`x`, `y`), in `container` if any; most are cursed.
    /// C: bones.c:drop_upon_death()
    fn drop_upon_death(
        &mut self,
        monster: Option<MonsterId>,
        container: Option<ObjectId>,
        x: i16,
        y: i16,
    ) {
        // Not all that silly (dual wielding).
        self.hero.two_weapon = false;
        while let Some(object) = self.hero_extras.inventory {
            self.extract_object(object);
            // When turning into green slime, all gear remains held; other
            // types "arise from the dead" and do aggressively "let go".
            if monster.is_none_or(|m| self.monsters.monster_type_of(&self.catalog, m).is_undead()) {
                self.object_no_longer_held(object);
            }
            let smothers = container.is_some() || self.objects.artifact_light(object);
            if smothers && self.objects.get(object).lit {
                self.end_burn(object, true); // Smother in statue.
            }
            self.objects.get_mut(object).worn_mask = WornSlots::empty();
            self.catalog.keep_fruit(&self.objects, object);
            if self.rng.below(5) != 0 {
                self.curse(object);
            }
            if let Some(monster) = monster {
                self.add_to_monster_inventory(monster, object);
            } else if let Some(container) = container {
                self.add_to_container(container, object);
            } else if self.rng.below(8) == 0 {
                self.give_to_nearby_monster(object, x, y);
            } else {
                self.place_object(object, x, y);
            }
        }
        if let Some(container) = container {
            let weight = self.objects.weight(&self.catalog, container) as u32;
            self.objects.get_mut(container).weight = weight;
        }
    }

    /// The dead hero's corpse, under a gravestone that tells `story`.
    /// C: end.c:really_done()
    /// C: mkobj.c:mk_named_object()
    pub(crate) fn bury_hero(&mut self, story: &str) -> Option<ObjectId> {
        let species = if self.hero.is_polymorphed() {
            self.hero.current_species
        } else {
            self.hero_extras.race.species
        };
        if self.hero.rises_as != NON_PM.0
            || self.catalog.monster_vitals[self.hero.current_species.index()]
                .flags
                .intersects(STATUS_NO_CORPSE)
        {
            return None;
        }
        let Coord { x, y } = self.hero.position;
        let was_grave = self.level.terrain_at(x, y) == Terrain::Grave;
        let corpse = self.make_corpse_or_statue(CORPSE, Some(species), x, y, CORPSTAT_INIT);
        let name = self.hero_extras.player_name.clone();
        let corpse = self.name_object(corpse, &name, 0);
        self.make_grave_at(Coord { x, y }, Some(&format!("{name}, {story}")));
        if self.level.terrain_at(x, y) == Terrain::Grave && !was_grave {
            // Corpse isn't buried.
            self.level
                .cell_mut(Coord { x, y })
                .expect("the hero is on the map: restore refuses a save with the hero off it")
                .door_flags = 1; // The grave is empty.
        }
        Some(corpse)
    }

    /// Makes Oracle `oracle` peaceful and puts her back in Delphi, if the hero
    /// died on her level; false elsewhere.
    /// C: bones.c:fixuporacle()
    fn fix_up_oracle(&mut self, oracle: MonsterId) -> bool {
        // Oracle doesn't move, but knight's joust or monk's staggering blow
        // could push her onto a hole in the floor; at present, traps don't
        // activate in such situation hence she won't fall to another level;
        // however, that could change so be prepared to cope with such things.
        if !self.topology.is_named(self.hero.level, "oracle") {
            return false;
        }
        self.monsters.get_mut(oracle).peaceful = true;
        let room_of = |g: &Game| {
            let m = g.monsters.get(oracle);
            let room = g.level.cell(m.position).expect(
                "a monster of the level is on the map: restore refuses a level with one off it",
            );
            usize::from(room.room_no).checked_sub(usize::from(ROOM_OFFSET))
        };
        let delphi = RoomKind::Delphi;
        let current = room_of(self);
        if current.is_some_and(|r| {
            self.level
                .room_by_c_index(r)
                .is_some_and(|r| r.kind == delphi)
        }) {
            return true; // No fixup needed.
        }
        // The Oracle isn't in DELPHI room. Either hero entered her chamber and
        // got the one-time welcome message, converting it into an ordinary
        // room, or she got teleported out, or both. Try to put her back inside
        // her room, if necessary, and restore its type.
        let rooms = 0..crate::dungeon::level::SUBROOM_BASE + self.level.subrooms.len();
        let was_delphi = |&r: &usize| {
            let room = self.level.room_by_c_index(r);
            room.is_some_and(|r| r.original_kind == delphi)
        };
        let Some(home) = rooms.into_iter().find(was_delphi) else {
            return true;
        };
        if current != Some(home) {
            let room = self
                .level
                .room_by_c_index(home)
                .expect("home was found among the rooms that exist");
            let (x, y) = (
                (room.low_x + room.high_x) / 2,
                (room.low_y + room.high_y) / 2,
            );
            let species = self.monsters.get(oracle).species;
            if let Some(c) = self.nearby_position(Coord { x, y }, species) {
                self.relocate_monster_to(oracle, c);
            }
        }
        if room_of(self) == Some(home) {
            self.level.room_by_c_index_mut(home).kind = delphi;
        }
        true
    }

    /// Leaves the level as the dead hero's bones, `corpse` and all, unless there
    /// are bones for this level already.
    /// C: bones.c:savebones()
    /// C: files.c:open_bonesfile()
    /// C: files.c:delete_bonesfile()
    /// C: files.c:compress_bonesfile()
    pub fn leave_bones(&mut self, how: Death, killer: Killer, corpse: Option<ObjectId>) {
        self.clear_bypasses();
        let (file, _) = self.bones_file_name(self.hero.level);
        self.uncompress_file(&file);
        if self.program.playground.read(&file).is_ok() {
            let query = "Bones file already exists.  Replace it?";
            let mut replaces = false;
            if self.options.wizard_mode && self.ask_yes_no(query, "yn", b'n', true) == b'y' {
                replaces = self.program.playground.remove(&file).is_ok();
                if !replaces {
                    self.print_message("Cannot unlink old bones.");
                }
            }
            if !replaces {
                self.compress_file(&file);
                return;
            }
        }
        if self.lay_out_bones(corpse) {
            self.make_level_anonymous();
            self.write_bones(how, killer);
        }
    }

    /// Gives the dead hero's things to who or what is left of them; false if
    /// that fails.
    /// C: bones.c:savebones()
    /// C: bones.c:remove_mon_from_bones()
    /// C: mkobj.c:obj_attach_mid()
    /// C: engrave.c:forget_engravings()
    fn lay_out_bones(&mut self, corpse: Option<ObjectId>) -> bool {
        self.unleash_all();
        if self.hero_extras.worn.ball.is_some() {
            self.unpunish();
        }
        if self.hero.steed.is_some() {
            self.dismount(crate::monster::death::DismountReason::Bones);
        }
        // In case these characters are not in their home bases.
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead() {
                continue;
            }
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if m.is_wizard
                || m.species == PM_MEDUSA
                || t.sound == MS_NEMESIS
                || t.sound == MS_LEADER
                || m.species == PM_VLAD_THE_IMPALER
                || m.shapeshifter_species == PM_VLAD_THE_IMPALER
                || (m.species == PM_ORACLE && !self.fix_up_oracle(monster))
            {
                self.remove_monster(monster);
            }
        }
        self.free_dead_monsters();
        for engraving in &mut self.level.engravings {
            (engraving.read, engraving.revealed) = (false, false);
        }
        // Those that turn up on the level are kept.
        for fruit in &mut self.catalog.fruits {
            fruit.id = -fruit.id;
        }
        self.objects.mark_ghostly(self.hero_extras.inventory);
        let Coord { x, y } = self.hero.position;
        let name = self.hero_extras.player_name.clone();
        let rises_as = self.hero.rises_as;
        let monster = if (LOW_PM.0..NUMMONS).contains(&rises_as) {
            // Give possessions to the monster.
            self.level_generation.making_level = true; // Use <u.ux,u.uy> as-is.
            let monster = self.make_monster(Some(Species(rises_as)), Coord { x, y }, NO_MINVENT);
            self.level_generation.making_level = false;
            let Some(monster) = monster else {
                // Arise-type might have been genocided.
                self.drop_upon_death(None, None, x, y);
                self.hero.rises_as = NON_PM.0; // In case caller cares.
                return false;
            };
            self.monsters.give_hero_resistances(&self.hero, monster);
            self.monsters.name_monster(monster, &name);
            self.update_location(x, y);
            // Turning into slime isn't rising--keep hold of the inventory.
            self.drop_upon_death(Some(monster), None, x, y);
            // `monster` may now be wearing a mummy wrapping.
            if self.monsters.monster_type_of(&self.catalog, monster).symbol == S_MUMMY
                && self
                    .monsters
                    .monster_carries(&self.objects, monster, MUMMY_WRAPPING)
                    .is_none()
            {
                self.give_monster_object(monster, MUMMY_WRAPPING);
            }
            self.monster_wear(monster, true);
            monster
        } else if rises_as == LEAVES_STATUE {
            // Embed possessions in the statue.
            let species = self.hero.current_species;
            let statue = self.make_corpse_or_statue(STATUE, Some(species), x, y, 0);
            let statue = self.name_object(statue, &name, 0);
            self.drop_upon_death(None, Some(statue), x, y);
            return true;
        } else {
            // Drop everything.
            self.drop_upon_death(None, None, x, y);
            // Trick makemon() into allowing monster creation on your location.
            self.level_generation.making_level = true;
            let ghost = self.make_monster(Some(PM_GHOST), Coord { x, y }, MM_NONAME);
            self.level_generation.making_level = false;
            let Some(ghost) = ghost else {
                return false;
            };
            self.monsters.name_monster(ghost, &name);
            if let Some(corpse) = corpse {
                let id = self.monsters.get(ghost).id;
                self.objects
                    .get_mut(corpse)
                    .extensions
                    .get_or_insert_default()
                    .monster_id = id;
            }
            ghost
        };
        let m = self.monsters.get_mut(monster);
        m.level = (self.hero.experience_level.max(1)) as u8;
        m.hit_points = self.hero.max_hit_points;
        m.max_hit_points = self.hero.max_hit_points;
        m.female = self.flags.female;
        m.sleeping = true;
        self.remember_hero(monster);
        true
    }

    /// Notes in `monster`, what is left of the hero, who that was.
    /// C: bones.c:savebones()
    /// C: bones.c:newebones()
    fn remember_hero(&mut self, monster: MonsterId) {
        let hero = &self.hero;
        let role = ROLES.iter();
        let role = role.take_while(|r| r.name.male != self.hero_extras.role.name.male);
        let race = RACES
            .iter()
            .take_while(|r| r.noun != self.hero_extras.race.noun);
        let mut remnant = RemnantInfo {
            owner_id: 0,
            role: role.count() as u8,
            race: race.count() as u8,
            alignment: hero.alignment,
            death_level: hero.experience_level as u8,
            luck: hero.luck,
            species: self.hero_extras.role.species,
            female: self.flags.female,
            demigod: hero.events.demigod,
            // C keeps one bit of a number up to 3.
            crowned: hero.events.hand_of_elbereth & 1 != 0,
        };
        let m = self.monsters.get_mut(monster);
        remnant.owner_id = m.id;
        m.extensions.get_or_insert_default().remnant = Some(remnant);
    }

    /// Makes the level one that the next hero has not seen, with nothing that
    /// belongs to this one.
    /// C: bones.c:savebones()
    fn make_level_anonymous(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let carried = self.monsters.get(monster).inventory;
            self.objects.mark_ghostly(carried);
            self.forget_objects(carried);
            let m = self.monsters.get_mut(monster);
            m.last_move = 0;
            if m.tameness != 0 {
                (m.tameness, m.peaceful) = (0, false);
            }
            // Observations about the current hero won't apply to future game.
            m.seen_resistances = 0;
        }
        for trap in &mut self.level.traps {
            trap.made_by_hero = false;
            trap.seen = i32::from(trap.kind) == HOLE;
        }
        for head in [self.level.floor_objects, self.level.buried_objects] {
            self.objects.mark_ghostly(head);
            self.forget_objects(head);
        }
        // Hero is no longer on the map.
        let died_at = std::mem::replace(&mut self.hero.position, NOWHERE);
        self.hero.previous_position = Coord {
            x: died_at.x,
            y: died_at.y,
        };
        for x in 1..crate::dungeon::level::COLNO as i16 {
            for y in 0..crate::dungeon::level::ROWNO as i16 {
                self.level.memory[crate::dungeon::level::cell_index(x, y)] = Default::default();
            }
        }
    }

    /// Writes the level to the bones file. If that fails, only the paniclog
    /// tells.
    /// C: bones.c:savebones()
    /// C: files.c:create_bonesfile()
    /// C: files.c:commit_bonesfile()
    fn write_bones(&mut self, how: Death, killer: Killer) {
        const HOW_LENGTH: usize = 100;
        let code = |code: Option<&str>| code.unwrap_or_default().chars().take(3).collect();
        let codes: [String; 4] = [
            code(self.hero_extras.role.file_code),
            code(self.hero_extras.race.file_code),
            code(GENDERS[usize::from(self.flags.female)].file_code),
            code(ALIGNS[(1 - self.hero.alignment.kind) as usize].file_code),
        ];
        let dead = DeadHero {
            another_follows: !self.level.dead_heroes.is_empty(),
            who: format!("{}-{}", self.hero_extras.player_name, codes.join("-")),
            how: self.context.story_of_death(how, killer, true, HOW_LENGTH),
            when: yyyymmddhhmmss(&LocalTime::from_epoch(self.clock.now)),
            position: self.hero.previous_position,
            known: false,
        };
        // The most recent comes first.
        self.level.dead_heroes.insert(0, dead);
        self.level.wizard_bones |= self.options.wizard_mode;

        let here = self.hero.level;
        let (file, id) = self.bones_file_name(here);
        let mut writer = SaveWriter::default();
        writer.header();
        writer.text(GAME_ID_SIZE, &self.program.game_id);
        writer.i8(id.len() as i8 + 1);
        writer.bytes(id.as_bytes());
        writer.bytes(&[0]);
        self.catalog.save_fruits(&mut writer);
        self.note_last_moves();
        self.save_level(&mut writer, self.topology.ledger_no(here), false);
        let (contents, description) = writer.finish();
        // Under this name until it is complete, so that no game finds it.
        let draft = self.program.bones_draft_name(&self.hero_extras);
        if let Err(error) = self.program.playground.write(&draft, &contents) {
            let number = error.raw_os_error().unwrap_or(0);
            let why = format!("Cannot create bones \"{draft}\", id {id} (errno {number}).");
            if self.options.wizard_mode {
                self.print_message(&why);
            }
            self.log_trouble("savebones", &why);
            return;
        }
        if let Some(hook) = self.interface.saved_file_hook.as_mut() {
            hook(description);
        }
        if self.program.playground.rename(&draft, &file).is_err() && self.options.wizard_mode {
            self.print_message(&format!("couldn't rename {draft} to {file}."));
        }
        self.compress_file(&file);
    }

    /// Looks for bones that the hero finds instead of a new level; true if this
    /// is the level now. Bones are found only once.
    /// C: bones.c:getbones()
    /// C: engrave.c:sanitize_engravings()
    pub fn find_bones(&mut self) -> bool {
        const LONGEST_ID: usize = 40;
        if self.flags.explore || !self.flags.bones {
            return false;
        }
        // Only once in three times do we find bones.
        if self.rng.below(3) != 0 && !self.options.wizard_mode {
            return false;
        }
        let here = self.hero.level;
        if self.topology.no_bones_on_level(here) {
            return false;
        }
        let (file, id) = self.bones_file_name(here);
        self.uncompress_file(&file);
        let Ok(contents) = self.program.playground.read(&file) else {
            return false;
        };
        let mut reader = SaveReader::new(contents);
        let mut valid = matches!(self.check_header(&mut reader, Some(&file)), Ok(Ok(())));
        if !valid {
            if !self.options.wizard_mode {
                self.print_message("Discarding unusable bones; no need to panic...");
            }
        } else {
            if self.options.wizard_mode && self.ask_yes_no("Get bones?", "yn", b'n', true) == b'n' {
                self.compress_file(&file);
                return false;
            }
            let found = reader.text(GAME_ID_SIZE).and_then(|_| {
                let length = usize::from(reader.u8()?);
                let fits = (1..=LONGEST_ID).contains(&length);
                fits.then(|| reader.text(length)).transpose()
            });
            match found {
                Ok(Some(found)) if found == id => {
                    valid = self.move_into_bones(&mut reader);
                }
                Ok(Some(found)) => {
                    let why = format!("This is bones level '{found}', not '{id}'!");
                    if self.options.wizard_mode {
                        self.print_message(&why);
                        valid = false; // Won't die of trickery.
                    }
                    self.report_trickery(&why);
                }
                _ => {
                    self.compress_file(&file);
                    return false;
                }
            }
        }
        for engraving in &mut self.level.engravings {
            engraving.actual = crate::object::names::sanitized(&engraving.actual);
        }
        self.hero.roleplay.bones_count += 1;
        if self.options.wizard_mode && self.ask_yes_no("Unlink bones?", "yn", b'n', true) == b'n' {
            self.compress_file(&file);
            return valid;
        }
        // If it fails, another game has found them too: make a new level.
        self.program.playground.remove(&file).is_ok() && valid
    }

    /// Makes the level in bones file `reader` the current one. A damaged file,
    /// which makes C go on with whatever it has read, changes nothing.
    /// C: bones.c:getbones()
    fn move_into_bones(&mut self, reader: &mut SaveReader) -> bool {
        let objects = self.objects.clone();
        let monsters = self.monsters.clone();
        let (timers, lights) = (
            self.level_extras.timers.clone(),
            self.level_extras.lights.clone(),
        );
        let restored: Result<(), SaveError> = self.restore_level(reader, None, LevelSource::Bones);
        if restored.is_err() {
            (self.objects, self.monsters) = (objects, monsters);
            (self.level_extras.timers, self.level_extras.lights) = (timers, lights);
            self.level = Default::default();
            self.print_message("Discarding unusable bones; no need to panic...");
            return false;
        }
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get_mut(monster);
            if let Some(name) = m.extensions.as_mut().and_then(|x| x.given_name.as_mut()) {
                *name = crate::object::names::sanitized(name);
            }
            if m.max_hit_points == DEFUNCT_MONSTER {
                self.remove_monster(monster);
            } else {
                // To correctly reset named artifacts on the level.
                let carried = m.inventory;
                self.adopt_objects(carried);
            }
        }
        self.adopt_objects(self.level.floor_objects);
        self.adopt_objects(self.level.buried_objects);
        self.catch_up_shop_repairs();
        true
    }

    /// Fits the things of the chain from `head`, found in bones, into this game:
    /// there can be no second artifact.
    /// C: bones.c:resetobjs()
    fn adopt_objects(&mut self, head: Option<ObjectId>) {
        for object in self.objects.object_chain(head) {
            self.adopt_objects(self.objects.get(object).contents);
            let o = self.objects.get(object);
            if o.in_use {
                // A bag of holding that was blowing up when the hero died
                // takes what it still holds with it.
                self.delete_contents(object);
                self.extract_object(object);
                self.objects.remove(object);
                continue;
            }
            let name = o.given_name().unwrap_or_default().to_owned();
            if o.artifact != 0 {
                if self.catalog.exist_artifact(o.kind, &name)
                    || self.objects.is_quest_artifact(&self.hero_extras, object)
                {
                    // Prevent duplicate--revert to ordinary object.
                    let o = self.objects.get_mut(object);
                    o.artifact = 0;
                    if let Some(x) = o.extensions.as_mut() {
                        x.name = None;
                    }
                } else {
                    self.objects.artifact_exists(
                        &mut self.catalog,
                        object,
                        &name,
                        true,
                        ONAME_BONES,
                    );
                }
            } else if let Some(x) = self.objects.get_mut(object).extensions.as_mut()
                && let Some(name) = x.name.as_mut()
            {
                *name = crate::object::names::sanitized(name);
            }
            let o = self.objects.get(object);
            if o.class == FOOD_CLASS && o.nutrition_left != 0 {
                let free = self.lies_in_tended_shop(object);
                self.objects.get_mut(object).no_charge = free;
            }
        }
    }

    /// Whether `object`, or what holds it, lies in a shop with a shopkeeper in
    /// it.
    /// C: bones.c:resetobjs()
    fn lies_in_tended_shop(&self, object: ObjectId) -> bool {
        let mut top = object;
        while let Some(container) = self.objects.get(top).container {
            top = container;
        }
        if self.objects.get(top).location != crate::object::OBJ_FLOOR {
            return false;
        }
        let o = self.objects.get(top);
        self.level.inside_shop(o.position)
            && self
                .shop_resident(self.level.shop_room_at(o.position.x, o.position.y))
                .is_some_and(|shopkeeper| self.in_own_shop(shopkeeper))
    }

    /// `object` from bones is picked up: those who had it may have used their
    /// other hand.
    /// C: bones.c:fix_ghostly_obj()
    pub(crate) fn adjust_ghostly_object(&mut self, object: ObjectId) {
        let o = self.objects.get_mut(object);
        if !std::mem::take(&mut o.ghostly) {
            return;
        }
        if matches!(o.kind, BOW | ELVEN_BOW | ORCISH_BOW | YUMI | BOOMERANG) {
            let name = self.the_object_name(object);
            let right = self.hero.handedness == crate::hero::new_hero::RIGHT_HANDED;
            let hand = if right { "right" } else { "left" };
            self.you(&format!(
                "make adjustments to {name} to suit your {hand} hand."
            ));
        }
    }

    /// Makes the things of the chain from `head` new to the next hero, and
    /// those that must be unique ordinary.
    /// C: bones.c:resetobjs()
    fn forget_objects(&mut self, head: Option<ObjectId>) {
        for object in self.objects.object_chain(head) {
            self.forget_objects(self.objects.get(object).contents);
            if self.objects.get(object).in_use {
                // A bag of holding that was blowing up when the hero died
                // takes what it still holds with it.
                self.delete_contents(object);
                self.extract_object(object);
                self.objects.remove(object);
                continue;
            }
            let uses_known = {
                let kind = self.objects.get(object).kind.index();
                self.catalog.object_types.types[kind].uses_known
            };
            let o = self.objects.get_mut(object);
            if uses_known {
                o.known = false;
            }
            (o.description_known, o.buc_known) = (false, false);
            (o.erosion_proof_known, o.lock_known) = (false, false);
            (o.contents_known, o.trap_known) = (false, false);
            (o.inventory_letter, o.no_charge) = (0, false);
            o.how_lost = 0;
            // Strip names that the hero gave.
            let keeps_name = o.artifact != 0
                || matches!(o.kind, STATUE | SPE_NOVEL)
                || (o.kind == CORPSE && o.corpse_species >= i32::from(SPECIAL_PM.0));
            if !keeps_name && let Some(x) = o.extensions.as_mut() {
                x.name = None;
            }
            self.make_ordinary(object);
        }
    }

    /// C: bones.c:resetobjs()
    fn make_ordinary(&mut self, object: ObjectId) {
        self.catalog.keep_fruit(&self.objects, object);
        let prizes = &self.context.action.achievements;
        let is_prize = [prizes.mines_prize_id, prizes.sokoban_prize_id].contains(&object.0);
        let o = self.objects.get_mut(object);
        match o.kind {
            SCR_MAIL if o.special == 0 => o.special = 1, // No longer just delivered.
            EGG => o.special = 0,                        // Not "laid by you" in next game.
            TIN => {
                // Make tins of unique monster's meat be empty.
                let species = o.corpse_species;
                if usize::try_from(species)
                    .is_ok_and(|s| self.catalog.monster_types[s].unique_corpse_statue())
                {
                    self.objects.get_mut(object).corpse_species = i32::from(NON_PM.0);
                }
            }
            CORPSE | STATUE => {
                let species = Species(o.corpse_species as i16);
                let remembers = o.extensions.as_ref().is_some_and(|x| x.monster.is_some());
                let other = crate::monster::revival::revives_as_other(
                    &self.catalog.monster_types,
                    species,
                    false,
                    false,
                );
                if let Some(other) = other.filter(|_| remembers) {
                    let o = self.objects.get_mut(object);
                    let corpse = o.kind == CORPSE;
                    if let Some(x) = o.extensions.as_mut() {
                        x.monster = None;
                    }
                    if corpse && other == PM_DOPPELGANGER {
                        self.set_corpse_species(object, i32::from(other.0));
                    }
                }
            }
            // In case the prize was moved off its original level.
            _ if is_prize => o.no_merge = false,
            AMULET_OF_YENDOR => {
                o.kind = FAKE_AMULET_OF_YENDOR;
                self.curse(object);
            }
            CANDELABRUM_OF_INVOCATION => {
                if o.lit {
                    self.end_burn(object, true);
                }
                let o = self.objects.get_mut(object);
                o.kind = WAX_CANDLE;
                o.age = 50; // Assume used.
                if o.special > 0 {
                    o.quantity = i64::from(o.special);
                }
                o.special = 0;
                let weight = self.objects.weight(&self.catalog, object);
                self.objects.get_mut(object).weight = weight as _;
                self.curse(object);
            }
            BELL_OF_OPENING => {
                o.kind = BELL;
                self.curse(object);
            }
            SPE_BOOK_OF_THE_DEAD => {
                o.kind = SPE_BLANK_PAPER;
                self.curse(object);
            }
            _ => {}
        }
    }
}

impl Level {
    /// Whether a hero of this player's name left bones on the level.
    /// C: bones.c:bones_include_name()
    pub(crate) fn died_here_before(&self, hero_extras: &HeroExtras) -> bool {
        let start = format!("{}-", hero_extras.player_name);
        let heroes = &self.dead_heroes;
        heroes.iter().any(|dead| dead.who.starts_with(&start))
    }
}

impl Catalog {
    /// If `object` is a slime mold, the bones need the name of its fruit.
    /// C: bones.c:goodfruit()
    fn keep_fruit(&mut self, objects: &ObjectStore, object: ObjectId) {
        let o = objects.get(object);
        let id = i32::from(o.special);
        if o.kind == SLIME_MOLD
            && let Some(fruit) = self.fruits.iter_mut().find(|fruit| fruit.id == -id)
        {
            fruit.id = id;
        }
    }
}

impl ObjectStore {
    /// Marks the things of the chain from `head` as ones from bones.
    /// C: bones.c:set_ghostly_objlist()
    fn mark_ghostly(&mut self, head: Option<ObjectId>) {
        for object in self.object_chain(head) {
            self.get_mut(object).ghostly = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::save_structs::DeadHero;

    /// C's bones_include_name() in bones.c: a dead hero's record starts with
    /// the name and a hyphen, so a longer name with the same start is not
    /// the same.
    #[test]
    fn bones_tell_whether_a_hero_of_this_name_died_there() {
        let hero_extras = HeroExtras {
            player_name: "Bob".to_owned(),
            ..HeroExtras::default()
        };
        for (who, died) in [
            (vec!["Bob-Val-Hum-Fem-Law"], true),
            (vec!["Alice-Wiz-Elf-Mal-Cha", "Bob-Sam-Hum-Mal-Law"], true),
            (vec!["Bobby-Val-Hum-Fem-Law"], false),
            (vec!["bob-Val-Hum-Fem-Law"], false),
            (vec!["Bob"], false),
            (vec![], false),
        ] {
            let level = Level {
                dead_heroes: who
                    .iter()
                    .map(|&who| DeadHero {
                        who: who.to_owned(),
                        ..DeadHero::default()
                    })
                    .collect(),
                ..Level::default()
            };
            assert_eq!(level.died_here_before(&hero_extras), died, "{who:?}");
        }
    }
}

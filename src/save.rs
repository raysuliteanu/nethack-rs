//! Leaving a level. Writing it to a level file comes with saving games in
//! Phase 10; until then a level that is left is freed.
//! C: save.c
//! C: restore.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::object::{OBJ_BURIED, OBJ_CONTAINED, OBJ_FLOOR, OBJ_MINVENT};
use crate::timer::{TIMER_GLOBAL, TIMER_LEVEL, TIMER_MONSTER, TIMER_OBJECT, TimerArg};

impl Game {
    /// Frees the current level as C `savelev()` does in `FREEING` mode,
    /// without writing it: the timers and light sources of things on the
    /// level, its monsters with their inventories, its floor and buried
    /// objects, then the level itself. Migrating monsters and objects stay.
    /// C: save.c:savelev(), in FREEING mode.
    /// C: timeout.c:save_timers(), releasing RANGE_LEVEL.
    /// C: light.c:save_light_sources(), releasing RANGE_LEVEL.
    pub fn save_level_and_free(&mut self) {
        let timers = std::mem::take(&mut self.timers);
        self.timers = timers
            .into_iter()
            .filter(|t| !self.timer_is_local(t))
            .collect();
        let lights = std::mem::take(&mut self.lights);
        self.lights = lights
            .into_iter()
            .filter(|l| match l.id {
                crate::light::LightId::Flash | crate::light::LightId::Hero => true,
                crate::light::LightId::Object(o) => !self.object_is_local(o),
                crate::light::LightId::Monster(m) => !self.monster_is_local(m),
            })
            .collect();
        for monster in self.monsters.monster_chain(self.level.monsters) {
            for object in self
                .objects
                .object_chain(self.monsters.get(monster).inventory)
            {
                self.free_saved_object_tree(object);
            }
            self.monsters.remove(monster);
        }
        for head in [self.level.floor_objects, self.level.buried_objects] {
            for object in self.objects.object_chain(head) {
                self.free_saved_object_tree(object);
            }
        }
        // C then clears the level structures and zeroes the rooms
        // (UB-020); the port's next level starts from a new `Level`.
        self.level = crate::level::Level::default();
    }

    /// Frees object `object` and its contents.
    fn free_saved_object_tree(&mut self, object: ObjectId) {
        for content in self.objects.object_chain(self.objects.get(object).contents) {
            self.free_saved_object_tree(content);
        }
        self.objects.remove(object);
    }

    /// Whether timer `timer` belongs to the current level.
    /// C: timeout.c:timer_is_local()
    pub(crate) fn timer_is_local(&self, timer: &crate::timer::Timer) -> bool {
        match (timer.kind, timer.argument) {
            (TIMER_LEVEL, _) => true,
            (TIMER_GLOBAL, _) => false,
            (TIMER_OBJECT, TimerArg::Object(o)) => self.object_is_local(o),
            (TIMER_MONSTER, TimerArg::Monster(m)) => self.monster_is_local(m),
            _ => panic!("timer_is_local"),
        }
    }

    /// Whether object `object` is on the current level: on the floor, buried,
    /// or held there.
    /// C: timeout.c:obj_is_local()
    pub(crate) fn object_is_local(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        match o.location {
            OBJ_FLOOR | OBJ_BURIED => true,
            OBJ_CONTAINED => self.object_is_local(o.container.expect("contained")),
            OBJ_MINVENT => self.monster_is_local(o.carrier.expect("carried")),
            // The hero's inventory and migrating objects go along.
            _ => false,
        }
    }

    /// Whether monster `monster` is on the current level rather than migrating
    /// or following the hero.
    /// C: timeout.c:mon_is_local()
    pub(crate) fn monster_is_local(&self, monster: MonsterId) -> bool {
        !self
            .monsters
            .monster_chain(self.migrating_monsters)
            .contains(&monster)
            && !self
                .monsters
                .monster_chain(self.following_pets)
                .contains(&monster)
    }

    /// Drops the monsters and objects migrating anywhere but the endgame
    /// (and the Wizard, wherever he is bound), as on entering the endgame
    /// or leaving the tutorial.
    /// C: dog.c:discard_migrations()
    pub fn discard_migrations(&mut self) {
        let in_endgame = |game: &Game, dungeon: i16, level: i16| {
            game.topology
                .in_endgame(crate::dungeon::LevelAddress { dungeon, level })
        };
        let mut kept: Vec<MonsterId> = Vec::new();
        for monster in self.monsters.monster_chain(self.migrating_monsters) {
            let m = self.monsters.get(monster);
            if m.is_wizard || in_endgame(self, m.believed_hero_x, m.believed_hero_y) {
                kept.push(monster);
                continue;
            }
            self.monsters.get_mut(monster).next = None;
            self.discard_monster_inventory(monster, false);
            if self.monster_types[self.monsters.get(monster).species as usize].emits_light() != 0 {
                self.delete_light_source(
                    crate::light::LS_MONSTER,
                    crate::light::LightId::Monster(monster),
                );
            }
            self.monsters.remove(monster);
        }
        self.migrating_monsters = kept.first().copied();
        for pair in kept.windows(2) {
            self.monsters.get_mut(pair[0]).next = Some(pair[1]);
        }
        if let Some(&last) = kept.last() {
            self.monsters.get_mut(last).next = None;
        }

        let mut kept: Vec<ObjectId> = Vec::new();
        for object in self.objects.object_chain(self.migrating_objects) {
            let o = self.objects.get(object);
            if in_endgame(self, o.x, o.y) {
                kept.push(object);
                continue;
            }
            let o = self.objects.get_mut(object);
            o.next = None;
            o.location = crate::object::OBJ_FREE;
            o.worn_mask = 0;
            self.free_object_tree(object);
        }
        self.migrating_objects = kept.first().copied();
        for pair in kept.windows(2) {
            self.objects.get_mut(pair[0]).next = Some(pair[1]);
        }
        if let Some(&last) = kept.last() {
            self.objects.get_mut(last).next = None;
        }
    }
}

/// A level the hero has left, kept as C keeps it in its level file: the
/// level, its timers and light sources, the turn it was left on, the
/// hero's trail on it, and its arrival areas.
#[derive(Clone, Debug)]
pub struct SavedLevel {
    pub level: crate::level::Level,
    pub timers: Vec<crate::timer::Timer>,
    pub lights: Vec<crate::light::LightSource>,
    /// The turn when it was saved.
    /// C: omoves
    pub saved_at_turn: i64,
    /// C: utrack
    pub hero_track: Vec<crate::level::Coord>,
    /// C: utcnt
    pub hero_track_count: i32,
    /// C: utpnt
    pub hero_track_index: i32,
    /// C: updest
    pub up_destination: crate::special_level::DestinationArea,
    /// C: dndest
    pub down_destination: crate::special_level::DestinationArea,
    /// C: billobjs
    pub bill_objects: Option<ObjectId>,
}

impl Game {
    /// Keeps the current level as C `savelev()` writes it and then frees
    /// it (`WRITING | FREEING`), so that `load_saved_level()` can bring it back.
    /// The objects and monsters stay in their stores.
    /// C: save.c:savelev()
    /// C: save.c:savelev_core()
    /// C: track.c:save_track()
    /// C: save.c:save_adjust_levelflags()
    pub fn save_level_and_keep(&mut self) {
        let ledger = self.topology.ledger_no(self.hero.level);
        // C purges dead monsters and deleted objects first.
        if self.instance_flags.monsters_to_purge != 0 {
            self.free_dead_monsters();
        }
        self.level.stasis_until -= self.moves;
        // Timers and light sources local to the level, in list order.
        let timers = std::mem::take(&mut self.timers);
        let (local, global): (Vec<_>, Vec<_>) =
            timers.into_iter().partition(|t| self.timer_is_local(t));
        self.timers = global;
        let lights = std::mem::take(&mut self.lights);
        let (local_lights, global_lights): (Vec<_>, Vec<_>) =
            lights.into_iter().partition(|l| match l.id {
                crate::light::LightId::Flash | crate::light::LightId::Hero => false,
                crate::light::LightId::Object(o) => self.object_is_local(o),
                crate::light::LightId::Monster(m) => self.monster_is_local(m),
            });
        self.lights = global_lights;
        let track_count = self.hero_track_count;
        let saved = SavedLevel {
            level: std::mem::take(&mut self.level),
            timers: local,
            lights: local_lights,
            saved_at_turn: self.moves,
            hero_track: self.hero_track[..track_count as usize].to_vec(),
            hero_track_count: track_count,
            hero_track_index: self.hero_track_index,
            up_destination: std::mem::take(&mut self.up_destination),
            down_destination: std::mem::take(&mut self.down_destination),
            bill_objects: self.bill_objects.take(),
        };
        self.saved_levels.insert(ledger, saved);
        self.init_hero_track();
    }

    /// Brings back the level at ledger `ledger` as C `getlev()` reads its
    /// level file. Reading reverses the lists C rebuilds by prepending:
    /// the stairs, traps, engravings, shop damage and light sources; and
    /// each spot's pile is rebuilt from the floor list.
    /// C: restore.c:getlev()
    /// C: restore.c:find_lev_obj()
    /// C: track.c:rest_track()
    /// C: engrave.c:rest_engravings()
    /// C: restore.c:rest_adjust_levelflags()
    pub fn load_saved_level(&mut self, ledger: i32) {
        let saved = self
            .saved_levels
            .remove(&ledger)
            .expect("goto_level: returning to a level not kept");
        self.level = saved.level;
        let elapsed = self.moves - saved.saved_at_turn;
        self.level.stairs.reverse();
        self.up_destination = saved.up_destination;
        self.down_destination = saved.down_destination;
        // Each timer is inserted in saved order.
        for timer in saved.timers {
            self.insert_timer(timer);
        }
        for light in saved.lights {
            self.lights.insert(0, light);
        }
        self.level.traps.reverse();
        // The floor objects are placed again in list order.
        let objects = self.objects.object_chain(self.level.floor_objects);
        self.level.objects_at.iter_mut().for_each(|o| *o = None);
        self.level.floor_objects = None;
        for &o in objects.iter().rev() {
            self.objects.get_mut(o).location = crate::object::OBJ_FREE;
            self.objects.get_mut(o).next = None;
        }
        // C reverses the chain, then places each object from the old
        // tail end, which puts them back in order.
        for &o in objects.iter().rev() {
            // C's shops have no shopkeeper yet, so the hero's goods there are
            // no longer free: UB-047 (docs/upstream-bugs.md), bug-compatible
            // with C.
            self.objects.get_mut(o).no_charge = false;
            let (x, y) = (self.objects.get(o).x, self.objects.get(o).y);
            self.place_object(o, x, y);
        }
        self.bill_objects = saved.bill_objects;
        self.level.engravings.reverse();
        let moves = self.moves;
        for engraving in &mut self.level.engravings {
            engraving.unskip_spaces();
            engraving.skip_spaces();
            engraving.time = moves;
        }
        self.shift_pet_times(elapsed);
        self.restore_level_monsters(elapsed);
        self.level.stasis_until += self.moves;
        self.level.damage.reverse();
        // C makes just enough room for the regions and their monsters.
        self.level.region_room = self.level.regions.len();
        for region in &mut self.level.regions {
            region.monster_room = region.monsters.len();
        }
        // The regions age by the time away.
        for region in &mut self.level.regions {
            if region.time_to_live >= 0 {
                region.time_to_live = if region.time_to_live > elapsed {
                    region.time_to_live - elapsed
                } else {
                    0
                };
            }
        }
        // Those that have expired are gone, without what they do at the end.
        for region in (0..self.level.regions.len()).rev() {
            if self.level.regions[region].time_to_live == 0 {
                self.remove_region(region);
            }
        }
        self.hero_track_count = saved.hero_track_count;
        self.hero_track_index = saved.hero_track_index;
        for (i, c) in saved.hero_track.into_iter().enumerate() {
            self.hero_track[i] = c;
        }
    }

    /// The monsters of the level are becoming inactive.
    /// C: dog.c:update_mlstmv()
    /// C: dog.c:set_mon_lastmove()
    pub(crate) fn note_last_moves(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            self.monsters.get_mut(monster).last_move = self.moves;
        }
    }

    /// The pets of the level the hero returns to after `turns`, and those
    /// its corpses remember, keep their times relative to the current turn.
    /// C: restore.c:relative_time_to_moves()
    fn shift_pet_times(&mut self, turns: i64) {
        let mut heads = vec![self.level.floor_objects, self.level.buried_objects];
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get_mut(monster);
            m.shift_pet_times(turns);
            heads.push(m.inventory);
        }
        heads.push(self.bill_objects);
        while let Some(head) = heads.pop() {
            for object in self.objects.object_chain(head) {
                let o = self.objects.get_mut(object);
                heads.push(o.contents);
                if let Some(m) = o.extensions.as_mut().and_then(|x| x.monster.as_mut()) {
                    m.shift_pet_times(turns);
                }
            }
        }
    }
}

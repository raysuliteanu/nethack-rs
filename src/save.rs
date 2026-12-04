//! Leaving a level. Writing it to a level file comes with saving games in
//! Phase 10; until then a level that is left is freed.

use crate::game::{Game, MonsterId, ObjectId};
use crate::obj::{OBJ_BURIED, OBJ_CONTAINED, OBJ_FLOOR, OBJ_MINVENT};
use crate::timeout::{TIMER_GLOBAL, TIMER_LEVEL, TIMER_MONSTER, TIMER_OBJECT, TimerArg};

impl Game {
    /// Frees the current level as C `savelev()` does in `FREEING` mode,
    /// without writing it: the timers and light sources of things on the
    /// level, its monsters with their inventories, its floor and buried
    /// objects, then the level itself. Migrating monsters and objects stay.
    /// C: save.c:savelev(), in FREEING mode.
    /// C: timeout.c:save_timers(), releasing RANGE_LEVEL.
    /// C: light.c:save_light_sources(), releasing RANGE_LEVEL.
    pub fn savelev_free(&mut self) {
        let timers = std::mem::take(&mut self.timers);
        self.timers = timers
            .into_iter()
            .filter(|t| !self.timer_is_local(t))
            .collect();
        let lights = std::mem::take(&mut self.lights);
        self.lights = lights
            .into_iter()
            .filter(|l| match l.id {
                crate::light::LightId::Object(o) => !self.obj_is_local(o),
                crate::light::LightId::Monster(m) => !self.mon_is_local(m),
            })
            .collect();
        for mon in self.monsts.nmon_chain(self.level.monlist) {
            for obj in self.objs.nobj_chain(self.monsts.get(mon).minvent) {
                self.free_obj_tree(obj);
            }
            self.monsts.remove(mon);
        }
        for head in [self.level.objlist, self.level.buriedobjlist] {
            for obj in self.objs.nobj_chain(head) {
                self.free_obj_tree(obj);
            }
        }
        // C then clears the level structures and zeroes the rooms
        // (UB-020); the port's next level starts from a new `Level`.
        self.level = crate::level::Level::default();
    }

    /// Frees object `obj` and its contents.
    fn free_obj_tree(&mut self, obj: ObjectId) {
        for content in self.objs.nobj_chain(self.objs.get(obj).cobj) {
            self.free_obj_tree(content);
        }
        self.objs.remove(obj);
    }

    /// Whether timer `timer` belongs to the current level.
    /// C: timeout.c:timer_is_local()
    fn timer_is_local(&self, timer: &crate::timeout::Timer) -> bool {
        match (timer.kind, timer.arg) {
            (TIMER_LEVEL, _) => true,
            (TIMER_GLOBAL, _) => false,
            (TIMER_OBJECT, TimerArg::Object(o)) => self.obj_is_local(o),
            (TIMER_MONSTER, TimerArg::Monster(m)) => self.mon_is_local(m),
            _ => panic!("timer_is_local"),
        }
    }

    /// Whether object `obj` is on the current level: on the floor, buried,
    /// or held there.
    /// C: timeout.c:obj_is_local()
    fn obj_is_local(&self, obj: ObjectId) -> bool {
        let o = self.objs.get(obj);
        match o.where_ {
            OBJ_FLOOR | OBJ_BURIED => true,
            OBJ_CONTAINED => self.obj_is_local(o.ocontainer.expect("contained")),
            OBJ_MINVENT => self.mon_is_local(o.ocarry.expect("carried")),
            // The hero's inventory and migrating objects go along.
            _ => false,
        }
    }

    /// Whether monster `mon` is on the current level rather than migrating
    /// or following the hero.
    /// C: timeout.c:mon_is_local()
    fn mon_is_local(&self, mon: MonsterId) -> bool {
        !self.monsts.nmon_chain(self.migrating_mons).contains(&mon)
            && !self.monsts.nmon_chain(self.mydogs).contains(&mon)
    }

    /// Drops the monsters and objects migrating anywhere but the endgame
    /// (and the Wizard, wherever he is bound), as on entering the endgame
    /// or leaving the tutorial.
    /// C: dog.c:discard_migrations()
    pub fn discard_migrations(&mut self) {
        let endgame = |game: &Game, dungeon: i16, level: i16| {
            game.topology
                .in_endgame(crate::dungeon::LevelAddress { dungeon, level })
        };
        let mut kept: Vec<MonsterId> = Vec::new();
        for mon in self.monsts.nmon_chain(self.migrating_mons) {
            let m = self.monsts.get(mon);
            if m.iswiz || endgame(self, m.mux, m.muy) {
                kept.push(mon);
                continue;
            }
            self.monsts.get_mut(mon).nmon = None;
            self.discard_minvent(mon, false);
            if self.monsters[self.monsts.get(mon).data as usize].emits_light() != 0 {
                self.del_light_source(
                    crate::light::LS_MONSTER,
                    crate::light::LightId::Monster(mon),
                );
            }
            self.monsts.remove(mon);
        }
        self.migrating_mons = kept.first().copied();
        for pair in kept.windows(2) {
            self.monsts.get_mut(pair[0]).nmon = Some(pair[1]);
        }
        if let Some(&last) = kept.last() {
            self.monsts.get_mut(last).nmon = None;
        }

        let mut kept: Vec<ObjectId> = Vec::new();
        for obj in self.objs.nobj_chain(self.migrating_objs) {
            let o = self.objs.get(obj);
            if endgame(self, o.ox, o.oy) {
                kept.push(obj);
                continue;
            }
            let o = self.objs.get_mut(obj);
            o.nobj = None;
            o.where_ = crate::obj::OBJ_FREE;
            o.owornmask = 0;
            self.obfree_tree(obj);
        }
        self.migrating_objs = kept.first().copied();
        for pair in kept.windows(2) {
            self.objs.get_mut(pair[0]).nobj = Some(pair[1]);
        }
        if let Some(&last) = kept.last() {
            self.objs.get_mut(last).nobj = None;
        }
    }
}

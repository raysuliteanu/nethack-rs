//! The timer queue of `timeout.c`: events due on a later turn, attached to
//! an object, a monster, a location or the game, kept in C's order.

use crate::game::{Game, MonsterId, ObjectId};
use crate::level::Coord;

/// C `enum timeout_types`: what a timer does when it goes off.
pub const ROT_ORGANIC: i16 = 0;
pub const ROT_CORPSE: i16 = 1;
pub const REVIVE_MON: i16 = 2;
pub const ZOMBIFY_MON: i16 = 3;
pub const BURN_OBJECT: i16 = 4;
pub const HATCH_EGG: i16 = 5;
pub const FIG_TRANSFORM: i16 = 6;
pub const SHRINK_GLOB: i16 = 7;
pub const MELT_ICE_AWAY: i16 = 8;
pub const NUM_TIME_FUNCS: i16 = 9;

/// C timer kinds (`TIMER_*`).
pub const TIMER_LEVEL: i16 = 1;
pub const TIMER_GLOBAL: i16 = 2;
pub const TIMER_OBJECT: i16 = 3;
pub const TIMER_MONSTER: i16 = 4;

/// C `MAX_EGG_HATCH_TIME`: the longest an egg stays unhatched.
pub const MAX_EGG_HATCH_TIME: i32 = 200;

/// What a timer is attached to; C keeps it in an `anything` union, chosen
/// by the timer's kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerArg {
    Object(ObjectId),
    Monster(MonsterId),
    /// A location, for level timers (C packs it into a long).
    Location(Coord),
    Global(i64),
}

/// One pending timer; the original C type is `timer_element`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    /// The turn it goes off on.
    pub timeout: i64,
    /// C `unsigned long`.
    pub tid: u64,
    pub kind: i16,
    pub func_index: i16,
    pub arg: TimerArg,
    pub needs_fixup: bool,
}

impl Game {
    /// Starts timer `func_index` of `kind` for `arg`, going off `when`
    /// turns from now, unless `arg` already has that timer. The queue is
    /// kept in timeout order, a new timer going before others due on the
    /// same turn.
    ///
    /// C reports a duplicate with impossible() and panics on a bad kind or
    /// function.
    /// C: timeout.c:start_timer()
    pub fn start_timer(&mut self, when: i64, kind: i16, func_index: i16, arg: TimerArg) -> bool {
        assert!(
            (TIMER_LEVEL..=TIMER_MONSTER).contains(&kind)
                && (0..NUM_TIME_FUNCS).contains(&func_index),
            "start_timer ({kind}: {func_index})"
        );
        if self
            .timers
            .iter()
            .any(|t| t.kind == kind && t.func_index == func_index && t.arg == arg)
        {
            return false;
        }
        let timer = Timer {
            timeout: self.moves + when,
            tid: self.timer_id,
            kind,
            func_index,
            arg,
            needs_fixup: false,
        };
        self.timer_id = self.timer_id.wrapping_add(1);
        self.insert_timer(timer);
        if let (TIMER_OBJECT, TimerArg::Object(obj)) = (kind, arg) {
            self.objs.get_mut(obj).timed += 1;
        }
        true
    }

    /// C: timeout.c:insert_timer()
    pub(crate) fn insert_timer(&mut self, timer: Timer) {
        let at = self
            .timers
            .iter()
            .position(|t| t.timeout >= timer.timeout)
            .unwrap_or(self.timers.len());
        self.timers.insert(at, timer);
    }

    /// Removes the first timer `func_index` for `arg`.
    /// C: timeout.c:remove_timer()
    fn remove_timer(&mut self, func_index: i16, arg: TimerArg) -> Option<Timer> {
        let at = self
            .timers
            .iter()
            .position(|t| t.func_index == func_index && t.arg == arg)?;
        Some(self.timers.remove(at))
    }

    /// Stops timer `func_index` for `arg`, returning the turns it had left,
    /// or 0 if there was none.
    /// C: timeout.c:stop_timer()
    pub fn stop_timer(&mut self, func_index: i16, arg: TimerArg) -> i64 {
        let Some(doomed) = self.remove_timer(func_index, arg) else {
            return 0;
        };
        if let (TIMER_OBJECT, TimerArg::Object(obj)) = (doomed.kind, arg) {
            self.objs.get_mut(obj).timed -= 1;
        }
        if let (BURN_OBJECT, TimerArg::Object(obj)) = (doomed.func_index, arg) {
            self.cleanup_burn(obj, doomed.timeout);
        }
        doomed.timeout - self.moves
    }

    /// The turn timer `func_index` for `arg` goes off, or 0 if none.
    /// C: timeout.c:peek_timer()
    pub fn peek_timer(&self, func_index: i16, arg: TimerArg) -> i64 {
        self.timers
            .iter()
            .find(|t| t.func_index == func_index && t.arg == arg)
            .map_or(0, |t| t.timeout)
    }

    /// Stops every timer of object `obj`.
    /// C: timeout.c:obj_stop_timers()
    pub fn obj_stop_timers(&mut self, obj: ObjectId) {
        let arg = TimerArg::Object(obj);
        let burning = self
            .timers
            .iter()
            .find(|t| t.kind == TIMER_OBJECT && t.arg == arg && t.func_index == BURN_OBJECT)
            .copied();
        self.timers
            .retain(|t| !(t.kind == TIMER_OBJECT && t.arg == arg));
        if let Some(burn) = burning {
            self.cleanup_burn(obj, burn.timeout);
        }
        self.objs.get_mut(obj).timed = 0;
    }

    /// Decides whether and when egg `egg` hatches, replacing any hatch
    /// timer it has; `when` 0 picks a random time.
    /// C: timeout.c:attach_egg_hatch_timeout()
    pub fn attach_egg_hatch_timeout(&mut self, egg: ObjectId, when: i64) {
        let arg = TimerArg::Object(egg);
        self.stop_timer(HATCH_EGG, arg);
        let mut when = when;
        if when == 0 {
            for i in (MAX_EGG_HATCH_TIME - 50 + 1)..=MAX_EGG_HATCH_TIME {
                if self.rng.rnd(i) > 150 {
                    when = i64::from(i);
                    break;
                }
            }
        }
        if when != 0 {
            self.start_timer(when, TIMER_OBJECT, HATCH_EGG, arg);
        }
    }

    /// Gives object `dest` a copy of each timer of object `src`.
    /// C: timeout.c:obj_split_timers()
    pub fn obj_split_timers(&mut self, src: ObjectId, dest: ObjectId) {
        let copies: Vec<Timer> = self
            .timers
            .iter()
            .filter(|t| t.kind == TIMER_OBJECT && t.arg == TimerArg::Object(src))
            .copied()
            .collect();
        for t in copies {
            self.start_timer(
                t.timeout - self.moves,
                TIMER_OBJECT,
                t.func_index,
                TimerArg::Object(dest),
            );
        }
    }
}

impl Game {
    /// Stops every level timer `func_index` at `(x, y)`. MELT_ICE_AWAY, the
    /// only level timer, has no cleanup function.
    /// C: timeout.c:spot_stop_timers()
    pub fn spot_stop_timers(&mut self, x: i16, y: i16, func_index: i16) {
        let arg = TimerArg::Location(Coord { x, y });
        self.timers
            .retain(|t| !(t.kind == TIMER_LEVEL && t.func_index == func_index && t.arg == arg));
    }
}

impl Game {
    /// Once a turn: luck times out, the hero's timed troubles count down
    /// and end, and the timers that are due go off.
    /// C: timeout.c:nh_timeout()
    pub fn nh_timeout(&mut self) {
        use crate::tables::ids::*;
        let mut baseluck = i8::from(self.flags.moonphase == 4);
        if self.flags.friday13 {
            baseluck -= 1;
        }
        if self.quest_status.killed_leader {
            baseluck -= 4;
        }
        if self.urole.mnum == PM_ARCHEOLOGIST
            && self
                .uworn
                .uarmh
                .is_some_and(|h| self.objs.get(h).otyp == FEDORA)
        {
            baseluck += 1;
        }
        let period = if self.hero.uhave.amulet || self.hero.ugangr != 0 {
            300
        } else {
            600
        };
        assert!(
            !(self.hero.uluck != baseluck && self.moves % period == 0),
            "luck timing out (stone_luck()) is Phase 7.5"
        );
        if self.hero.uinvulnerable {
            // Things past this point could kill the hero.
            return;
        }
        let p = &self.hero.uprops;
        let timed = |prop: u8| p[prop].intrinsic & crate::attrib::TIMEOUT != 0;
        assert!(
            p[STONED].intrinsic == 0
                && p[SLIMED].intrinsic == 0
                && p[VOMITING].intrinsic == 0
                && p[STRANGLED].intrinsic == 0
                && p[SICK].intrinsic == 0
                && !timed(LEVITATION)
                && !timed(PASSES_WALLS)
                && !timed(MAGICAL_BREATHING)
                && !timed(SLEEPY),
            "the dialogues of timed troubles are Phase 7.2"
        );
        assert!(self.hero.mtimedone == 0, "polymorph timeouts are Phase 9.3");
        if self.hero.ucreamed != 0 {
            self.hero.ucreamed -= 1;
        }
        // Dissipate spell-based protection.
        if self.hero.usptime != 0 {
            self.hero.usptime -= 1;
            if self.hero.usptime == 0 && self.hero.uspellprot != 0 {
                self.hero.usptime = self.hero.uspmtime;
                self.hero.uspellprot -= 1;
                self.find_ac();
                if !self.blind() {
                    let msg = format!(
                        "The golden haze around you {}.",
                        if self.hero.uspellprot != 0 {
                            "becomes less dense"
                        } else {
                            "disappears"
                        }
                    );
                    assert!(!self.hallucination(), "hcolor() is not ported yet");
                    self.norep(&msg);
                }
            }
        }
        if self.hero.ugallop != 0 {
            self.hero.ugallop -= 1;
            assert!(
                !(self.hero.ugallop == 0 && self.hero.usteed.is_some()),
                "galloping is Phase 9.2"
            );
        }
        for i in 0..self.hero.uprops.0.len() {
            let upp = &mut self.hero.uprops.0[i];
            if upp.intrinsic & crate::attrib::TIMEOUT != 0 {
                upp.intrinsic -= 1;
                if upp.intrinsic & crate::attrib::TIMEOUT == 0 {
                    panic!("property {i} timing out is Phase 7.2");
                }
            }
        }
        self.run_timers();
    }

    /// Runs the timers that are due, earliest first.
    /// C: timeout.c:run_timers()
    pub fn run_timers(&mut self) {
        // The list is ordered: done when the first timer is in the
        // future. Each function may add or remove timers.
        while let Some(first) = self.timers.first()
            && first.timeout <= self.moves
        {
            let curr = self.timers.remove(0);
            if let TimerArg::Object(o) = curr.arg {
                self.objs.get_mut(o).timed -= 1;
            }
            match (curr.func_index, curr.arg) {
                (ROT_ORGANIC, TimerArg::Object(o)) => self.rot_organic(o),
                (ROT_CORPSE, TimerArg::Object(o)) => self.rot_corpse(o),
                (BURN_OBJECT, TimerArg::Object(o)) => self.burn_object(o, curr.timeout),
                (func, _) => panic!("timer function {func} going off is not ported yet"),
            }
        }
    }
}

impl Game {
    /// An organic object rots away; its contents are buried.
    /// C: dig.c:rot_organic()
    pub fn rot_organic(&mut self, obj: ObjectId) {
        while let Some(content) = self.objs.get(obj).cobj {
            // The contents need the map position, not to be placed.
            let (ox, oy) = (self.objs.get(obj).ox, self.objs.get(obj).oy);
            let c = self.objs.get_mut(content);
            c.ox = ox;
            c.oy = oy;
            self.bury_an_obj(content);
        }
        self.obj_extract_self(obj);
        self.obfree(obj, None);
    }

    /// A corpse rots away completely.
    /// C: dig.c:rot_corpse()
    pub fn rot_corpse(&mut self, obj: ObjectId) {
        use crate::obj::{OBJ_FLOOR, OBJ_INVENT, OBJ_MIGRATING, OBJ_MINVENT};
        let o = self.objs.get(obj);
        let on_floor = o.where_ == OBJ_FLOOR;
        let (x, y) = (o.ox, o.oy);
        match o.where_ {
            OBJ_INVENT => panic!("a corpse rotting in the inventory is Phase 7.4.2"),
            OBJ_MINVENT => assert!(o.owornmask == 0, "setmnotwielded() is Phase 8"),
            OBJ_MIGRATING => self.objs.get_mut(obj).owornmask = 0,
            _ => {}
        }
        self.rot_organic(obj);
        if on_floor {
            // A hiding monster may be exposed.
            assert!(self.m_at(x, y).is_none(), "hiding monsters are Phase 8");
            assert!(
                !(self.u_at(x, y) && self.hero.uundetected),
                "a hiding hero is Phase 9.3"
            );
            self.newsym(x, y);
        }
    }
}

impl Game {
    /// Lights object `obj`, which burns until its fuel reaches the next
    /// point that says something; `already_lit` if it goes on burning.
    /// Its age becomes the fuel left then.
    /// C: timeout.c:begin_burn()
    pub fn begin_burn(&mut self, obj: ObjectId, already_lit: bool) {
        use crate::tables::ids::*;
        let o = self.objs.get(obj);
        if o.age == 0 && o.otyp != MAGIC_LAMP && !self.artifact_light(obj) {
            return;
        }
        let age = o.age;
        // The fuel over the highest of `marks` it is above.
        let over = |marks: &[i64]| age - marks.iter().find(|&&m| age > m).copied().unwrap_or(0);
        let (turns, radius) = match o.otyp {
            MAGIC_LAMP => (None, 3),
            POT_OIL => {
                let turns = if o.obroken {
                    // C `odiluted`
                    (3 * age + 2) / 4
                } else {
                    age
                };
                (Some(turns), 1)
            }
            BRASS_LANTERN | OIL_LAMP => (Some(over(&[150, 100, 50, 25])), 3),
            CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE => {
                (Some(over(&[75, 15])), self.candle_light_range(obj))
            }
            _ => panic!("lit artifacts are Phase 9.3"),
        };
        let carried = o.where_ == crate::obj::OBJ_INVENT;
        match turns {
            Some(turns) => {
                let arg = TimerArg::Object(obj);
                if self.start_timer(turns, TIMER_OBJECT, BURN_OBJECT, arg) {
                    let o = self.objs.get_mut(obj);
                    o.lamplit = true;
                    o.age -= turns;
                    if carried && !already_lit {
                        self.update_inventory();
                    }
                } else {
                    self.objs.get_mut(obj).lamplit = false;
                }
            }
            None => {
                // Magic lamps burn forever.
                self.objs.get_mut(obj).lamplit = true;
                if carried && !already_lit {
                    self.update_inventory();
                }
            }
        }
        if self.objs.get(obj).lamplit && !already_lit {
            let (x, y) = self
                .get_obj_location(obj)
                .expect("begin_burn: can't get obj position");
            self.new_light_source(
                x,
                y,
                radius,
                crate::light::LS_OBJECT,
                crate::light::LightId::Object(obj),
            );
        }
    }

    /// Puts out object `obj`, stopping its timer if it has one.
    /// C: timeout.c:end_burn()
    pub fn end_burn(&mut self, obj: ObjectId, timer_attached: bool) {
        let o = self.objs.get(obj);
        if !o.lamplit {
            let name = self.xname(obj);
            self.impossible(&format!("end_burn: obj {name} not lit"));
            return;
        }
        let timed =
            timer_attached && o.otyp != crate::tables::ids::MAGIC_LAMP && !self.artifact_light(obj);
        if timed {
            self.stop_timer(BURN_OBJECT, TimerArg::Object(obj));
        } else {
            self.darken(obj);
        }
    }

    /// A burning object's timer stopped: it keeps the fuel it had left.
    /// C: timeout.c:cleanup_burn()
    fn cleanup_burn(&mut self, obj: ObjectId, expire_time: i64) {
        let moves = self.moves;
        self.objs.get_mut(obj).age += expire_time - moves;
        self.darken(obj);
    }

    /// Sets when cursed `figurine`, being carried, comes to life.
    /// C: timeout.c:attach_fig_transform_timeout()
    pub fn attach_fig_transform_timeout(&mut self, figurine: ObjectId) {
        let arg = TimerArg::Object(figurine);
        self.stop_timer(FIG_TRANSFORM, arg);
        let i = self.rng.rnd(9000) + 200;
        self.start_timer(i64::from(i), TIMER_OBJECT, FIG_TRANSFORM, arg);
    }

    /// Takes away lit object `obj`'s light.
    fn darken(&mut self, obj: ObjectId) {
        self.del_light_source(crate::light::LS_OBJECT, crate::light::LightId::Object(obj));
        self.objs.get_mut(obj).lamplit = false;
        if self.objs.get(obj).where_ == crate::obj::OBJ_INVENT {
            self.update_inventory();
        }
    }

    /// Uses up a burnt-out object.
    fn burnt_up(&mut self, obj: ObjectId) {
        if self.objs.get(obj).where_ == crate::obj::OBJ_INVENT {
            self.useupall(obj);
        } else {
            self.obj_extract_self(obj);
            // C: maybe_unhide_at(); no monsters yet.
            assert!(self.level.monlist.is_none(), "maybe_unhide_at() is Phase 8");
            self.obfree(obj, None);
        }
    }

    /// Burning object `obj` reaches the point its timer was set for:
    /// getting low, or going out.
    /// C: timeout.c:burn_object()
    /// C: timeout.c:see_lamp_flicker()
    /// C: timeout.c:lantern_message()
    fn burn_object(&mut self, obj: ObjectId, timeout: i64) {
        use crate::obj::{OBJ_FLOOR, OBJ_INVENT, OBJ_MIGRATING, OBJ_MINVENT};
        use crate::objnam::an;
        use crate::tables::ids::*;
        let o = self.objs.get(obj);
        let (otyp, where_) = (o.otyp, o.where_);
        let menorah = otyp == CANDELABRUM_OF_INVOCATION;
        let candle = otyp == TALLOW_CANDLE || otyp == WAX_CANDLE;
        let many = if menorah { o.spe > 1 } else { o.quan > 1 };
        // The time passed while the hero was away.
        if timeout != self.moves {
            let how_long = self.moves - timeout;
            if how_long >= o.age {
                self.objs.get_mut(obj).age = 0;
                self.end_burn(obj, false);
                if menorah {
                    self.objs.get_mut(obj).spe = 0;
                    self.objs.get_mut(obj).owt = self.weight(obj) as u32;
                } else if candle || otyp == POT_OIL {
                    self.burnt_up(obj);
                }
            } else {
                self.objs.get_mut(obj).age -= how_long;
                self.begin_burn(obj, true);
            }
            return;
        }
        assert!(
            matches!(where_, OBJ_INVENT | OBJ_FLOOR | OBJ_MIGRATING),
            "a monster's light going out is Phase 8"
        );
        let location = self.get_obj_location(obj);
        let canseeit = location.is_some_and(|(x, y)| !self.blind() && self.vision.cansee(x, y));
        let held = matches!(where_, OBJ_INVENT | OBJ_MINVENT);
        // The heat of a lit lamp or candle is felt, but not a lantern's.
        let bytouch = where_ == OBJ_INVENT && otyp != BRASS_LANTERN;
        let mut need_newsym = false;
        let mut need_invupdate = false;
        // "Your ", for what the hero carries.
        let whose = "Your ";
        let age = o.age;
        match otyp {
            POT_OIL => {
                if canseeit && held {
                    need_invupdate = true;
                    self.pline(&format!("{whose}potion of oil has burnt away."));
                } else if canseeit && where_ == OBJ_FLOOR {
                    self.you_see("a burning potion of oil go out.");
                    need_newsym = true;
                }
                self.end_burn(obj, false);
                self.burnt_up(obj);
            }
            BRASS_LANTERN | OIL_LAMP => {
                let lantern = otyp == BRASS_LANTERN;
                match age {
                    150 | 100 | 50 | 25 if canseeit => {
                        if lantern {
                            if held {
                                self.your("lantern is getting dim.");
                                if self.hallucination() {
                                    self.pline("Batteries have not been invented yet.");
                                }
                            } else {
                                self.you_see("a lantern getting dim.");
                            }
                        } else if held {
                            let name = self.yname2(obj);
                            self.pline(&match age {
                                25 => format!("{name} seems about to go out."),
                                50 => format!("{name} flickers considerably."),
                                _ => format!("{name} flickers."),
                            });
                        } else {
                            let name = an(&self.xname(obj));
                            self.you_see(&match age {
                                25 => format!("{name} about to go out."),
                                50 => format!("{name} flicker considerably."),
                                _ => format!("{name} flicker."),
                            });
                        }
                    }
                    0 => {
                        // Holding it, the hero knows even when blind.
                        if canseeit || bytouch {
                            if held {
                                need_invupdate = true;
                                if lantern {
                                    self.pline(&format!("{whose}lantern has run out of power."));
                                } else {
                                    let name = self.yname2(obj);
                                    self.pline(&format!("{name} has gone out."));
                                }
                            } else if lantern {
                                self.you_see("a lantern run out of power.");
                            } else {
                                let name = an(&self.xname(obj));
                                self.you_see(&format!("{name} go out."));
                            }
                        }
                        self.end_burn(obj, false);
                    }
                    // Refuelled while lit, or too dark to see.
                    _ => {}
                }
                if age != 0 {
                    self.begin_burn(obj, true);
                }
            }
            CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE => {
                let mut gone = false;
                let candelabrums = if menorah { "candelabrum's " } else { "" };
                let floor = if menorah {
                    "a candelabrum's "
                } else if many {
                    "some "
                } else {
                    "a "
                };
                match age {
                    75 if canseeit => {
                        if held {
                            let s = if many { "s are" } else { " is" };
                            self.pline(&format!("{whose}{candelabrums}candle{s} getting short."));
                        } else {
                            let s = if many { "s" } else { "" };
                            self.you_see(&format!("{floor}candle{s} getting short."));
                        }
                    }
                    15 if canseeit => {
                        let poss = if many { "s'" } else { "'s" };
                        let s = if many { "s" } else { "" };
                        if held {
                            let v = if many { "" } else { "s" };
                            self.pline(&format!(
                                "{whose}{candelabrums}candle{poss} flame{s} flicker{v} low!"
                            ));
                        } else {
                            self.you_see(&format!("{floor}candle{poss} flame{s} flicker low!"));
                        }
                    }
                    0 => {
                        if canseeit || bytouch {
                            if menorah {
                                if held {
                                    need_invupdate = true;
                                    let s = if many { "s die" } else { " dies" };
                                    self.pline(&format!("{whose}candelabrum's flame{s}."));
                                } else {
                                    let s = if many { "s" } else { "" };
                                    self.you_see(&format!("a candelabrum's flame{s} die."));
                                }
                            } else {
                                if held {
                                    let name = self.yname2(obj);
                                    let are = if many { "are" } else { "is" };
                                    self.pline(&format!("{name} {are} consumed!"));
                                } else {
                                    let name = self.xname(obj);
                                    let name = if many {
                                        format!("some {name}")
                                    } else {
                                        an(&name)
                                    };
                                    self.you_see(&format!("{name} consumed!"));
                                    need_newsym = true;
                                }
                                let msg = match (self.hallucination(), self.blind(), many) {
                                    (true, _, true) => "They shriek!",
                                    (true, _, false) => "It shrieks!",
                                    (_, true, _) => "",
                                    (_, _, true) => "Their flames die.",
                                    (_, _, false) => "Its flame dies.",
                                };
                                self.pline(msg);
                            }
                        }
                        self.end_burn(obj, false);
                        if menorah {
                            self.objs.get_mut(obj).spe = 0;
                            self.objs.get_mut(obj).owt = self.weight(obj) as u32;
                            need_invupdate |= where_ == OBJ_INVENT;
                        } else {
                            self.burnt_up(obj);
                            gone = true;
                        }
                    }
                    _ => {}
                }
                if !gone && age != 0 {
                    self.begin_burn(obj, true);
                }
            }
            _ => {
                let name = self.xname(obj);
                self.impossible(&format!("burn_object: unexpected obj {name}"));
            }
        }
        if need_newsym && let Some((x, y)) = location {
            self.newsym(x, y);
        }
        if need_invupdate {
            self.update_inventory();
        }
    }
}

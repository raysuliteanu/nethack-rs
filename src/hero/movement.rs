// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from hack.c, monmove.c, pickup.c, eat.c,
// shk.c, mkmaze.c, cmd.c, mthrowu.c, dothrow.c, region.c, do_wear.c, apply.c,
// mon.c, trap.c and teleport.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The hero's position and load (`hack.c`), and what arriving at a spot
//! does (`pickup.c`'s autopickup); moving, running and travel.
//!
//! C: hack.c

use crate::dungeon::level::{ROOM_OFFSET, RoomKind, Terrain};
use crate::game::{Game, MonsterId};
use crate::game_loop::AfterMove;

/// The hero's load, from none to too much to move.
/// C: UNENCUMBERED, OVERLOADED
pub const UNENCUMBERED: i32 = 0;
pub const SLT_ENCUMBER: i32 = 1;
pub const MOD_ENCUMBER: i32 = 2;
pub const HVY_ENCUMBER: i32 = 3;
pub const EXT_ENCUMBER: i32 = 4;
pub const OVERLOADED: i32 = 5;

/// A C room-number string (`u.urooms` and the like): up to four room
/// numbers, then NULs.
pub type RoomString = [u8; 5];

/// The room numbers in `s`, up to its first NUL.
pub(crate) fn room_chars(s: &RoomString) -> &[u8] {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    &s[..end]
}

/// `chars` as a C room-number string.
fn to_room_string(chars: &[u8]) -> RoomString {
    let mut s = [0; 5];
    s[..chars.len()].copy_from_slice(chars);
    s
}

/// What a trap does to a boulder pushed onto it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BoulderInTrap {
    Unaffected,
    /// It has been pushed there, with nothing more to do.
    Pushed,
    /// No other boulder moves.
    Stopped,
}

impl Game {
    /// Tells that the hero notices `monster`, once, if option `mon_notices` is
    /// on.
    /// C: hack.c:notice_mon()
    pub(crate) fn notice_monster(&mut self, monster: MonsterId) {
        use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
        use crate::monster::names::{Article, SUPPRESS_SADDLE};
        let state = self.accessibility;
        if !state.monster_notices || state.notices_blocked != 0 {
            return;
        }
        let spots = self.can_spot_monster(monster);
        let m = self.monsters.get(monster);
        let species = self.monster_types[m.species as usize];
        let is_disguised = species.is_hider()
            && (m.undetected
                || matches!(
                    m.appearance_kind(),
                    APPEARANCE_FURNITURE | APPEARANCE_OBJECT
                ));
        if !spots || is_disguised {
            self.monsters.get_mut(monster).spotted = false;
            return;
        }
        if m.spotted || m.is_dead() {
            return;
        }
        let (x, y) = (m.x, m.y);
        let has_name = self.monster_has_given_name(monster);
        let is_tame = m.tameness != 0;
        let is_peaceful = m.peaceful && !is_tame;
        let article = if is_tame {
            Article::Your
        } else if !has_name && !species.type_is_proper_name() {
            Article::A
        } else {
            Article::None
        };
        self.monsters.get_mut(monster).spotted = true;
        self.set_message_location(x, y);
        let verb = if self.can_see_monster(monster) {
            "see"
        } else {
            "notice"
        };
        let adjective = is_peaceful.then_some("peaceful");
        let suppress = if has_name { SUPPRESS_SADDLE } else { 0 };
        let name = self.monster_name_with(monster, article, adjective, suppress, false);
        self.you(&format!("{verb} {name}."));
    }

    /// Tells of all monsters that the hero newly notices, the nearest first, and
    /// with `resets` forgets those out of sight.
    /// C: hack.c:notice_all_mons()
    /// C: hack.c:notice_mons_cmp()
    pub(crate) fn notice_all_monsters(&mut self, resets: bool) {
        let state = self.accessibility;
        if !state.monster_notices || state.notices_blocked != 0 {
            return;
        }
        let mut monsters = self.monsters.monster_chain(self.level.monsters);
        monsters.retain(|&monster| !self.monsters.get(monster).is_dead());
        let (mut spotted, unseen): (Vec<_>, Vec<_>) = monsters
            .into_iter()
            .partition(|&monster| self.can_spot_monster(monster));
        if resets || !spotted.is_empty() {
            for monster in unseen {
                self.monsters.get_mut(monster).spotted = false;
            }
        }
        crate::support::c_qsort::c_qsort(&mut spotted, size_of::<usize>(), |&one, &other| {
            let distance = |monster| {
                let m = self.monsters.get(monster);
                self.distance_to_hero(m.x, m.y)
            };
            distance(one) - distance(other)
        });
        for monster in spotted {
            self.notice_monster(monster);
        }
    }

    /// Tells that `monster`, which the hero has noticed, moved from (`old_x`,
    /// `old_y`), if option `mon_movement` is on.
    /// C: monmove.c:msg_mon_movement()
    pub(crate) fn report_monster_movement(&mut self, monster: MonsterId, old_x: i16, old_y: i16) {
        use crate::tables::ids::BOLT_LIM;
        if !self.accessibility.monster_movement
            || !self.can_spot_monster(monster)
            || !self.monsters.get(monster).spotted
        {
            return;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let distance = self.distance_to_hero(x, y);
        let is_closer = distance <= self.distance_to_hero(old_x, old_y);
        let how = if distance < 3 {
            " next to you"
        } else if distance > BOLT_LIM * BOLT_LIM {
            " in the distance"
        } else if is_closer {
            " closer"
        } else {
            " further away"
        };
        let verb = self.monster_types[m.species as usize].locomotion("move");
        let verb = crate::object::names::grammar::verb_tense(None, verb);
        let name = self.monster_name_upper(monster);
        self.set_message_location(x, y);
        self.print_message(&format!("{name} {verb}{how}."));
    }

    /// Records which rooms and shops the hero is in, has just entered and
    /// has just left; `new_level` clears them for a new level.
    /// C: hack.c:move_update()
    pub fn move_update(&mut self, new_level: bool) {
        let h = &mut self.hero;
        h.previous_rooms = h.rooms;
        h.previous_shops = h.shops;
        if new_level {
            h.rooms = [0; 5];
            h.entered_rooms = [0; 5];
            h.shops = [0; 5];
            h.entered_shops = [0; 5];
            h.left_shops = h.previous_shops;
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let hero_rooms = self.level.in_rooms(hero_x, hero_y, None);
        let previous_rooms = self.hero.previous_rooms;
        let previous_shops = self.hero.previous_shops;
        let (mut entered, mut shops, mut shops_entered) = (Vec::new(), Vec::new(), Vec::new());
        for &c in &hero_rooms {
            if !room_chars(&previous_rooms).contains(&c) {
                entered.push(c);
            }
            let is_shop = self
                .level
                .room_by_c_index(usize::from(c - ROOM_OFFSET))
                .is_some_and(|room| room.kind >= RoomKind::Shop);
            if is_shop {
                shops.push(c);
                if !room_chars(&previous_shops).contains(&c) {
                    shops_entered.push(c);
                }
            }
        }
        let left: Vec<u8> = room_chars(&previous_shops)
            .iter()
            .copied()
            .filter(|c| !shops.contains(c))
            .collect();
        let h = &mut self.hero;
        h.rooms = to_room_string(&hero_rooms);
        h.entered_rooms = to_room_string(&entered);
        h.shops = to_room_string(&shops);
        h.entered_shops = to_room_string(&shops_entered);
        h.left_shops = to_room_string(&left);
    }

    /// Updates the rooms the hero is in and reacts to entering one: shops,
    /// special rooms and Minetown. Entering an ordinary or themed room
    /// does nothing; the rest says something, which needs messages
    /// (Phase 5.5.6), and panics until then.
    /// C: hack.c:check_special_room()
    pub fn check_special_room(&mut self, new_level: bool) {
        self.move_update(new_level);
        if self.hero.previous_shops[0] != 0 {
            let left = room_chars(&self.hero.left_shops).to_vec();
            self.hero_left_shop(&left, new_level);
        }
        // The rest only happens on entering; C checks `u.ushops_entered` here.
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.level.has_town
            && !self.action_context.achievements.minetown_reached
            && self.topology.in_mines(self.hero.level)
            && self.level.in_town(crate::dungeon::level::Coord {
                x: hero_x,
                y: hero_y,
            })
        {
            const ACH_TOWN: i8 = 16;
            self.record_achievement(ACH_TOWN);
            self.action_context.achievements.minetown_reached = true;
        }
        let entered = self.hero.entered_rooms;
        if room_chars(&entered).is_empty() && room_chars(&self.hero.entered_shops).is_empty() {
            return;
        }
        if !room_chars(&self.hero.entered_shops).is_empty() {
            self.hero_entered_shop();
        }
        for &c in room_chars(&entered) {
            let room_number = usize::from(c - ROOM_OFFSET);
            let Some(room_kind) = self
                .level
                .room_by_c_index(room_number)
                .map(|room| room.kind)
            else {
                continue;
            };
            match room_kind {
                RoomKind::Zoo => self.print_message("Welcome to David's treasure zoo!"),
                RoomKind::Swamp => {
                    let msg = if self.blind() {
                        "It feels rather humid down here."
                    } else {
                        "It looks rather muddy down here."
                    };
                    self.print_message(msg);
                }
                RoomKind::Court => {
                    // Samuel's quest home has a throne room with none.
                    let throne = if self.furniture_present(Terrain::Throne, room_number) {
                        " throne"
                    } else {
                        ""
                    };
                    self.you(&format!("enter an opulent{throne} room!"));
                }
                RoomKind::Leprehall => self.you("enter a leprechaun hall!"),
                RoomKind::Morgue => {
                    let now = crate::support::calendar::LocalTime::from_epoch(self.now);
                    if crate::support::calendar::midnight(&now) {
                        let run = self.hero_locomotion("Run");
                        self.print_message(&format!("{run} away!  {run} away!"));
                    } else {
                        self.you("have an uncanny feeling...");
                    }
                }
                RoomKind::Beehive => self.you("enter a giant beehive!"),
                RoomKind::Cocknest => self.you("enter a disgusting nest!"),
                RoomKind::Anthole => self.you("enter an anthole!"),
                RoomKind::Barracks => {
                    use crate::tables::ids::{PM_CAPTAIN, PM_LIEUTENANT, PM_SERGEANT, PM_SOLDIER};
                    let manned = [PM_SOLDIER, PM_SERGEANT, PM_LIEUTENANT, PM_CAPTAIN]
                        .iter()
                        .any(|&s| self.monster_of_type_in_room(s, room_number).is_some());
                    self.you(if manned {
                        "enter a military barracks!"
                    } else {
                        "enter an abandoned barracks."
                    });
                }
                RoomKind::Delphi => {
                    if let Some(oracle) =
                        self.monster_of_type_in_room(crate::tables::ids::PM_ORACLE, room_number)
                    {
                        let name = self.player_name.clone();
                        let welcome = if self.monsters.get(oracle).peaceful {
                            let hello = self.hello(None);
                            format!("{hello}, {name}, welcome to Delphi!")
                        } else {
                            format!("You're in Delphi, {name}.")
                        };
                        self.verbalize(&welcome);
                        self.note_room(room_number);
                    }
                    self.level.room_by_c_index_mut(room_number).kind = RoomKind::Ordinary;
                    continue;
                }
                RoomKind::Temple => {
                    self.enter_temple(c);
                    self.note_room(room_number);
                    continue;
                }
                // Shops were announced already.
                kind if kind >= RoomKind::Shop => {
                    self.note_room(room_number);
                    continue;
                }
                // Vaults stay vaults, and the rest say nothing.
                _ => continue,
            }
            self.note_room(room_number);
            // A special room is announced only once.
            self.level.room_by_c_index_mut(room_number).kind = RoomKind::Ordinary;
            if self.search_special(Some(room_kind)).is_none() {
                match room_kind {
                    RoomKind::Court => self.level.has_court = false,
                    RoomKind::Swamp => self.level.has_swamp = false,
                    RoomKind::Morgue => self.level.has_morgue = false,
                    RoomKind::Zoo => self.level.has_zoo = false,
                    RoomKind::Barracks => self.level.has_barracks = false,
                    RoomKind::Beehive => self.level.has_beehive = false,
                    _ => {}
                }
            }
            if matches!(
                room_kind,
                RoomKind::Court | RoomKind::Swamp | RoomKind::Morgue | RoomKind::Zoo
            ) {
                for monster in self.monsters.monster_chain(self.level.monsters) {
                    let m = self.monsters.get(monster);
                    // UB-040, bug-compatible with C: the map's room numbers
                    // are ROOM_OFFSET higher, so this wakes the monsters of
                    // another room (or of none) instead of this one's.
                    if m.is_dead()
                        || self
                            .level
                            .cell(crate::dungeon::level::Coord { x: m.x, y: m.y })
                            .map_or(true, |cell| usize::from(cell.room_no) != room_number)
                    {
                        continue;
                    }
                    if !self.stealth() && self.rng.below(3) == 0 {
                        self.wake_message(monster, false);
                        self.monsters.get_mut(monster).sleeping = false;
                    }
                }
            }
        }
    }

    /// The monster of type `species` in room `room_number`, if any.
    /// C: hack.c:monstinroom()
    fn monster_of_type_in_room(&self, species: i16, room_number: usize) -> Option<MonsterId> {
        let wanted = room_number as u8 + ROOM_OFFSET;
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .find(|&monster| {
                let m = self.monsters.get(monster);
                !m.is_dead()
                    && m.species == species
                    && self.level.in_rooms(m.x, m.y, None).contains(&wanted)
            })
    }

    /// Whether room `room_number` has terrain `furniture`.
    /// C: hack.c:furniture_present()
    fn furniture_present(&self, furniture: Terrain, room_number: usize) -> bool {
        let Some(room) = self.level.room_by_c_index(room_number) else {
            return false;
        };
        (room.low_y..=room.high_y).any(|y| {
            (room.low_x..=room.high_x).any(|x| {
                self.terrain_at(x, y) == furniture
                    && (!room.irregular
                        || self
                            .level
                            .cell(crate::dungeon::level::Coord { x, y })
                            .is_ok_and(|c| {
                                !c.edge
                                    && usize::from(c.room_no)
                                        == room_number + usize::from(ROOM_OFFSET)
                            }))
            })
        })
    }

    /// The hero's load level, from `UNENCUMBERED` to `OVERLOADED`, with
    /// `extra_weight` more carried.
    /// C: hack.c:calc_capacity()
    pub fn calculate_capacity(&mut self, extra_weight: i32) -> i32 {
        let weight = self.inventory_weight() + extra_weight;
        if weight <= 0 {
            return UNENCUMBERED;
        }
        if self.weight_capacity <= 1 {
            return OVERLOADED;
        }
        let cap = (weight * 2 / self.weight_capacity) + 1;
        cap.min(OVERLOADED)
    }

    /// C: hack.c:near_capacity()
    pub fn near_capacity(&mut self) -> i32 {
        self.calculate_capacity(0)
    }

    /// Notes a change in the hero's load.
    /// C: pickup.c:encumber_msg()
    pub fn encumbrance_message(&mut self) {
        let new_load = self.near_capacity();
        if self.last_encumbrance < new_load {
            match new_load {
                1 => self.your("movements are slowed slightly because of your load."),
                2 => self.you("rebalance your load.  Movement is difficult."),
                3 => {
                    let verb =
                        self.monster_types[self.hero.current_species as usize].stagger("stagger");
                    self.you(&format!(
                        "{verb} under your heavy load.  Movement is very hard."
                    ));
                }
                _ => self.you(&format!(
                    "{} move a handspan with this load!",
                    if new_load == 4 {
                        "can barely"
                    } else {
                        "can't even"
                    }
                )),
            }
            self.display_state.update_status = true;
        } else if self.last_encumbrance > new_load {
            match new_load {
                0 => self.your("movements are now unencumbered."),
                1 => self.your("movements are only slowed slightly by your load."),
                2 => self.you("rebalance your load.  Movement is still difficult."),
                3 => {
                    let verb =
                        self.monster_types[self.hero.current_species as usize].stagger("stagger");
                    self.you(&format!(
                        "{verb} under your load.  Movement is still very hard."
                    ));
                }
                _ => {}
            }
            self.display_state.update_status = true;
        }
        self.last_encumbrance = new_load;
    }
}

/// The kind of move tried.
/// C: DOMOVE_WALK, DOMOVE_RUSH
pub const DOMOVE_WALK: i64 = 0x01;
pub const DOMOVE_RUSH: i64 = 0x02;

/// Modes of `test_move()`.
/// C: DO_MOVE, TEST_MOVE, TEST_TRAV, TEST_TRAP
pub const DO_MOVE: i32 = 0;
pub const TEST_MOVE: i32 = 1;
pub const TEST_TRAV: i32 = 2;
pub const TEST_TRAP: i32 = 3;

/// Door states.
/// C: D_NODOOR, D_BROKEN, D_ISOPEN, D_CLOSED
const D_NODOOR: u8 = 0;
const D_BROKEN: u8 = 1;

impl Game {
    /// Stops what the hero is doing over several moves, or makes the hero
    /// helpless for `-turns` turns.
    /// C: hack.c:nomul()
    pub fn set_multi_turn(&mut self, turns: i32) {
        if self.multi_turn < turns {
            // A bug fix by ab@unido.
            return;
        }
        self.display_state.update_status |= self.multi_turn >= 0;
        self.hero.invulnerable = false;
        self.hero.fell_asleep_at = 0;
        self.multi_turn = turns;
        if turns == 0 {
            self.loop_state.multi_reason = None;
        }
        self.end_running(true);
        self.loop_state.canned_queue.clear();
    }

    /// The hero can move again, with message `msg_override` or the
    /// pending one.
    /// C: hack.c:unmul()
    /// C: eat.c:Finish_digestion()
    pub fn end_multi_turn(&mut self, msg_override: Option<&str>) {
        self.display_state.update_status = true;
        self.multi_turn = 0;
        if let Some(msg) = msg_override {
            self.loop_state.can_move_message = Some(msg.to_owned());
        } else if self.loop_state.can_move_message.is_none() {
            self.loop_state.can_move_message = Some("You can move again.".to_owned());
        }
        if let Some(msg) = self.loop_state.can_move_message.clone()
            && !msg.is_empty()
        {
            self.print_message(&msg);
            // A reminder of the hero's form.
            if self.hero_polymorphed() && msg.starts_with("You survived that ") {
                let t = &self.monster_types[self.hero.current_species as usize];
                let form = crate::object::names::grammar::an(crate::monster::names::species_name(
                    t,
                    self.hero_own_form_is_female(),
                ));
                self.you(&format!("are {form}."));
            }
        }
        self.loop_state.can_move_message = None;
        self.hero.fell_asleep_at = 0;
        self.loop_state.multi_reason = None;
        match self.loop_state.after_move.take() {
            None => {}
            Some(AfterMove::HearAgain) => self.hear_again(),
            Some(AfterMove::Unfaint) => self.unfaint(),
            Some(AfterMove::FinishPrayer) => self.finish_prayer(),
            Some(AfterMove::ArmorOn(slot)) => self.armor_on(slot),
            Some(AfterMove::ArmorOff(slot)) => self.armor_off(slot),
            Some(AfterMove::ArmorStolen) => self.finish_giving_armor(),
            Some(AfterMove::ArmorKept) => self.finish_keeping_armor(),
            Some(AfterMove::FinishDigestion(species)) => self.corpse_post_effects(species),
            Some(AfterMove::StopMimicking) => self.stop_mimicking(),
        }
    }

    /// Stops running, and with `and_travel` traveling.
    /// C: hack.c:end_running()
    pub fn end_running(&mut self, and_travel: bool) {
        if self.action_context.run_mode != 0 {
            self.action_context.run_mode = 0;
            if self.flags.time {
                self.display_state.update_status_time = true;
            }
            if self.flags.terrainstatus {
                // Changes while running did not update the status line.
                self.instance_flags.terrain_type = crate::interface::status_line::UNKNOWN_TERRAIN;
                self.classify_terrain();
            }
        }
        if and_travel {
            self.action_context.travel = false;
            self.action_context.travel_first_step = false;
            self.action_context.multi_turn_move = false;
        }
        self.loop_state.travel_map = None;
        if self.multi_turn > 0 {
            self.multi_turn = 0;
        }
    }

    /// Slows the display while running or repeating, as `runmode` asks.
    /// C: hack.c:runmode_delay_output()
    pub fn run_mode_delay_output(&mut self) {
        use crate::game_loop::{RUN_CRAWL, RUN_LEAP, RUN_TPORT};
        if (self.action_context.run_mode != 0 || self.multi_turn != 0)
            && self.flags.runmode != RUN_TPORT
        {
            // Leap mode updates every 7th step; walk and crawl every step.
            if self.flags.runmode != RUN_LEAP || self.moves % 7 == 0 {
                // moveloop() suppresses time_botl while running.
                self.display_state.update_status_time = self.flags.time;
                self.cursor_on_hero();
                self.window.delay_output();
                if self.flags.runmode == RUN_CRAWL {
                    for _ in 0..4 {
                        self.window.delay_output();
                    }
                }
            }
        }
    }

    /// Loses a hit point from overexertion, or passes out.
    /// C: hack.c:overexert_hp()
    pub fn overexert_hit_points(&mut self) {
        let hit_points = if self.hero_polymorphed() {
            &mut self.hero.polymorph_hit_points
        } else {
            &mut self.hero.hit_points
        };
        if *hit_points > 1 {
            *hit_points -= 1;
            self.display_state.update_status = true;
        } else {
            self.you("pass out from exertion!");
            self.exercise(crate::tables::ids::A_CON, false);
            self.fall_asleep(-10, false);
        }
    }

    /// Whether the hero could step onto the boulders at (`boulder_x`, `boulder_y`).
    /// C: hack.c:could_move_onto_boulder()
    /// C macro: hack.c:squeezeablylightinvent()
    fn could_move_onto_boulder(&mut self, boulder_x: i16, boulder_y: i16) -> bool {
        if self.hero_passes_walls() {
            return true;
        }
        if self.hero.steed.is_some() {
            return false;
        }
        let you = &self.monster_types[self.hero.current_species as usize];
        if you.throws_rocks() {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            return self.hero.dx == 0
                || self.hero.dy == 0
                || !(self.terrain_at(hero_x, boulder_y).is_obstructed()
                    && self.terrain_at(boulder_x, hero_y).is_obstructed());
        }
        if you.is_very_small() {
            return true;
        }
        self.inventory.is_none() || self.inventory_weight() <= -WT_SQUEEZABLE_INV
    }

    /// The terrain at (`x`, `y`).
    pub fn terrain_at(&self, x: i16, y: i16) -> Terrain {
        self.level
            .cell(crate::dungeon::level::Coord { x, y })
            .map_or(Terrain::Stone, |c| c.terrain)
    }

    /// A doorway with no door or a broken one.
    /// C: hack.c:doorless_door()
    pub fn doorless_door(&self, x: i16, y: i16) -> bool {
        let Ok(cell) = self.level.cell(crate::dungeon::level::Coord { x, y }) else {
            return false;
        };
        if cell.terrain != Terrain::Door {
            return false;
        }
        // The Rogue level's doorways all act as doors.
        if self.topology.is_named(self.hero.level, "rogue") {
            return false;
        }
        cell.door_flags & !(D_NODOOR | D_BROKEN) == 0
    }

    /// Whether a shopkeeper blocks the hero leaving diagonally through
    /// the shop door at (`x`, `y`).
    /// C: shk.c:block_door()
    fn block_door(&mut self, x: i16, y: i16) -> bool {
        self.shopkeeper_blocks_door(x, y)
    }

    /// Whether a shopkeeper blocks the hero entering diagonally from the
    /// broken shop door the hero stands on.
    /// C: shk.c:block_entry()
    fn block_entry(&mut self, x: i16, y: i16) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let here = self.level.cell(crate::dungeon::level::Coord {
            x: hero_x,
            y: hero_y,
        });
        if !here.is_ok_and(|c| c.terrain == Terrain::Door && c.door_flags == D_BROKEN) {
            return false;
        }
        self.shopkeeper_blocks_entry(x, y)
    }

    /// C: hack.c:bad_rock()
    pub fn bad_rock(&self, monster_kind: i16, x: i16, y: i16) -> bool {
        let monster_type = &self.monster_types[monster_kind as usize];
        (self.topology.in_sokoban(self.hero.level)
            && self.object_kind_at(crate::tables::ids::BOULDER, x, y))
            || (self.terrain_at(x, y).is_obstructed()
                && (!monster_type.tunnels() || monster_type.needs_pick() || !self.may_dig(x, y))
                && !(monster_type.passes_walls() && self.may_pass_wall(x, y)))
    }

    /// C: hack.c:may_dig()
    pub fn may_dig(&self, x: i16, y: i16) -> bool {
        const W_NONDIGGABLE: u8 = 0x08;
        let t = self.terrain_at(x, y);
        let flags = self
            .level
            .cell(crate::dungeon::level::Coord { x, y })
            .map_or(0, |c| c.door_flags);
        !((t <= Terrain::DrawbridgeWall || t == Terrain::Tree) && flags & W_NONDIGGABLE != 0)
    }

    /// Whether the hero (or a monster) can squeeze through a tight
    /// diagonal: 0 if so, else why not (1 too big, 2 carrying too much,
    /// 3 Sokoban).
    /// C: hack.c:cant_squeeze_thru()
    fn hero_cant_squeeze_through(&mut self) -> i32 {
        if self.hero_passes_walls() {
            return 0;
        }
        let monster_type = &self.monster_types[self.hero.current_species as usize];
        if monster_type.is_big()
            && !(monster_type.amorphous()
                || monster_type.is_whirly()
                || monster_type.noncorporeal()
                || monster_type.slithy())
            && !self.hero_can_turn_to_fog()
        {
            return 1;
        }
        let amount = self.inventory_weight() + self.weight_cap();
        if amount > WT_TOOMUCH_DIAGONAL {
            return 2;
        }
        if self.topology.in_sokoban(self.hero.level) {
            return 3;
        }
        0
    }

    /// Whether the hero may move from (`hero_x`, `hero_y`) by (`dx`, `dy`); with
    /// `DO_MOVE` it is the real move, which may say why not or open a
    /// door.
    /// C: hack.c:test_move()
    pub fn test_move(&mut self, hero_x: i16, hero_y: i16, dx: i16, dy: i16, mode: i32) -> bool {
        let x = hero_x + dx;
        let y = hero_y + dy;
        self.action_context.door_opened = false;
        if !crate::dungeon::teleport::is_on_map(x, y) {
            return false;
        }
        let location = *self
            .level
            .cell(crate::dungeon::level::Coord { x, y })
            .expect("on the map");
        let mut test_diagonal = false;
        if location.terrain.is_obstructed() || location.terrain == Terrain::IronBars {
            if self.blind() && mode == DO_MOVE {
                self.feel_location(x, y);
            }
            let you = self.hero.current_species as usize;
            if self.hero_passes_walls() && self.may_pass_wall(x, y) {
                // Do nothing.
            } else if self.underwater() {
                if mode == DO_MOVE {
                    self.there("is an obstacle there.");
                }
                return false;
            } else if location.terrain == Terrain::IronBars {
                if mode == DO_MOVE
                    && (self.monster_types[you].has_damage_type(crate::tables::ids::AD_RUST)
                        || self.monster_types[you].has_damage_type(crate::tables::ids::AD_CORR)
                        || self.monster_types[you].metallivorous())
                    && self.still_chewing(x, y)
                {
                    return false;
                }
                if !(self.hero_passes_walls() || self.monster_types[you].passes_bars()) {
                    if mode == DO_MOVE && self.flags.mention_walls {
                        self.you("cannot pass through the bars.");
                    }
                    return false;
                }
            } else if self.monster_types[you].tunnels() && !self.monster_types[you].needs_pick() {
                if mode == DO_MOVE && self.still_chewing(x, y) {
                    return false;
                }
            } else if self.flags.autodig
                && self.action_context.run_mode == 0
                && !self.action_context.no_pickup
                && self.worn.weapon.is_some_and(|w| {
                    let object_type = self.objects.get(w).kind;
                    object_type == crate::tables::ids::PICK_AXE
                        || object_type == crate::tables::ids::DWARVISH_MATTOCK
                })
            {
                if mode == DO_MOVE {
                    let tool = self.worn.weapon.expect("a digging tool");
                    self.use_digging_tool(tool);
                }
                return false;
            } else {
                if mode == DO_MOVE {
                    if location.terrain == Terrain::DrawbridgeWall {
                        self.print_message("That drawbridge is up!");
                    } else if self.hero_passes_walls()
                        && !self.may_pass_wall(x, y)
                        && self.topology.in_sokoban(self.hero.level)
                    {
                        self.print_message_the("Sokoban walls resist your ability.");
                    } else if self.flags.mention_walls {
                        let glyph = self.back_to_glyph(x, y);
                        let symbol = if crate::display::glyph_is_map_symbol(glyph) {
                            Some(crate::display::glyph_map_symbol(glyph))
                        } else {
                            None
                        };
                        let buf = match symbol {
                            Some(s) if s == crate::tables::ids::S_stone => "solid stone".to_owned(),
                            Some(s) => crate::object::names::grammar::an(
                                crate::tables::DEFSYMS[s as usize]
                                    .explanation
                                    .unwrap_or_default(),
                            ),
                            None => format!("impossible [background glyph={glyph}]"),
                        };
                        let direction =
                            crate::command::direction_from_delta(i32::from(dx), i32::from(dy));
                        self.print_message_direction(
                            direction.unwrap_or(usize::MAX),
                            &format!("It's {buf}."),
                        );
                    }
                }
                return false;
            }
        } else if location.terrain == Terrain::Door {
            if self.closed_door(x, y) {
                if self.blind() && mode == DO_MOVE {
                    self.feel_location(x, y);
                }
                let you = self.hero.current_species as usize;
                if self.hero_passes_walls() {
                    // Do nothing.
                } else if self.can_ooze(crate::monster::traits::Creature::Hero) {
                    if mode == DO_MOVE {
                        self.you("ooze under the door.");
                    }
                } else if self.underwater() {
                    if mode == DO_MOVE {
                        self.print_message("There is an obstacle there.");
                    }
                    return false;
                } else if self.monster_types[you].tunnels() && !self.monster_types[you].needs_pick()
                {
                    if mode == DO_MOVE && self.still_chewing(x, y) {
                        return false;
                    }
                } else {
                    if mode == DO_MOVE {
                        if self.monster_types[you].amorphous() {
                            self.you(
                                "try to ooze under the door, but can't squeeze your possessions through.",
                            );
                        }
                        if self.flags.autoopen
                            && self.action_context.run_mode == 0
                            && !self.confusion()
                            && !self.stunned()
                            && !self.fumbling()
                        {
                            let result = self.open_door_in_direction(x, y);
                            // Option `autounlock` may have queued a kick at the
                            // door. That is the next command if the door counts
                            // as opened.
                            let will_kick =
                                result == crate::command::ECMD_OK && self.is_command_queued("kick");
                            self.action_context.door_opened = will_kick || !self.closed_door(x, y);
                            self.action_context.hero_moved =
                                hero_x != self.hero.position.x || hero_y != self.hero.position.y;
                        } else if x == hero_x || y == hero_y {
                            if self.blind()
                                || self.stunned()
                                || self.current_attribute(crate::tables::ids::A_DEX) < 10
                                || self.fumbling()
                            {
                                if let Some(steed) = self.hero.steed {
                                    let name = self.monster_name_your(steed);
                                    self.you_cant(&format!(
                                        "lead {name} through that closed door."
                                    ));
                                } else {
                                    self.print_message("Ouch!  You bump into a door.");
                                    self.exercise(crate::tables::ids::A_DEX, false);
                                }
                                // Use this move; running stops by hand.
                                self.action_context.door_opened = true;
                                self.action_context.hero_moved = true;
                                self.set_multi_turn(0);
                            } else {
                                self.print_message("That door is closed.");
                            }
                        }
                    } else if mode == TEST_TRAV || mode == TEST_TRAP {
                        test_diagonal = true;
                    }
                    if !test_diagonal {
                        return false;
                    }
                }
            } else {
                test_diagonal = true;
            }
            if test_diagonal
                && dx != 0
                && dy != 0
                && !self.hero_passes_walls()
                && (!self.doorless_door(x, y) || self.block_door(x, y))
            {
                // Diagonal moves into a door are not allowed.
                if mode == DO_MOVE {
                    if self.blind() {
                        self.feel_location(x, y);
                    }
                    if self.underwater() || self.flags.mention_walls {
                        self.you_cant("move diagonally into an intact doorway.");
                    }
                }
                return false;
            }
        }
        let you = self.hero.current_species;
        if dx != 0 && dy != 0 && self.bad_rock(you, hero_x, y) && self.bad_rock(you, x, hero_y) {
            // A move at a diagonal.
            match self.hero_cant_squeeze_through() {
                3 => {
                    if mode == DO_MOVE {
                        self.you("cannot pass that way.");
                    }
                    return false;
                }
                2 => {
                    if mode == DO_MOVE {
                        self.you("are carrying too much to get through.");
                    }
                    return false;
                }
                1 => {
                    if mode == DO_MOVE {
                        self.your("body is too large to fit through.");
                    }
                    return false;
                }
                _ => {}
            }
        } else if dx != 0 && dy != 0 && self.worm_crosses(hero_x, hero_y, x, y) {
            if mode == DO_MOVE {
                let worm = self.monster_at_position(hero_x, y).expect("the worm");
                let name = self.monster_name_your_upper(worm);
                self.print_message(&format!("{name} is in your way."));
            }
            return false;
        }
        // A travel path that crosses no known trap and no water or lava.
        if self.action_context.run_mode == 8 && mode != DO_MOVE && !self.hero_at(x, y) {
            let at = crate::dungeon::level::Coord { x, y };
            if let Some(t) = self.trap_at(at) {
                let trap = &self.level.traps[t];
                if trap.seen && i32::from(trap.kind) != crate::tables::ids::VIBRATING_SQUARE {
                    return mode == TEST_TRAP;
                }
            }
            if self.level.seen_angles_at(at) != 0
                && (self.is_pool(x, y) || self.is_lava(x, y))
                && (self.is_water_wall(x, y)
                    || self.terrain_at(x, y) == Terrain::LavaWall
                    || !(self.levitation()
                        || self.flying()
                        || (if self.is_pool(x, y) {
                            self.known_water_walking()
                        } else {
                            self.known_lava_walking()
                                && self.is_lava(self.hero.position.x, self.hero.position.y)
                        })))
            {
                return mode == TEST_TRAP;
            }
        }
        if mode == TEST_TRAP {
            // Do not move through traps.
            return false;
        }
        // Now see if other things block the way.
        if dx != 0
            && dy != 0
            && !self.hero_passes_walls()
            && self.terrain_at(hero_x, hero_y) == Terrain::Door
            && (!self.doorless_door(hero_x, hero_y) || self.block_entry(x, y))
        {
            // Can't move at a diagonal out of a doorway with a door.
            if mode == DO_MOVE && self.flags.mention_walls {
                self.you_cant("move diagonally out of an intact doorway.");
            }
            return false;
        }
        let sokoban = self.topology.in_sokoban(self.hero.level);
        if self.object_kind_at(crate::tables::ids::BOULDER, x, y)
            && (sokoban || !self.hero_passes_walls())
        {
            if mode != TEST_TRAV
                && self.action_context.run_mode >= 2
                && !(self.blind() || self.hallucination())
                && !self.could_move_onto_boulder(x, y)
            {
                if mode == DO_MOVE && self.flags.mention_walls {
                    let direction =
                        crate::command::direction_from_delta(i32::from(dx), i32::from(dy));
                    self.print_message_direction(
                        direction.unwrap_or(usize::MAX),
                        "A boulder blocks your path.",
                    );
                }
                return false;
            }
            if mode == DO_MOVE {
                // Tunneling monsters would chew before pushing.
                let chews = self.monster_types[you as usize].tunnels()
                    && !self.monster_types[you as usize].needs_pick()
                    && !sokoban;
                if chews {
                    if self.still_chewing(x, y) {
                        return false;
                    }
                } else if self.move_boulder() < 0 {
                    return false;
                }
            } else if mode == TEST_TRAV {
                // Never travel through boulders in Sokoban.
                if sokoban {
                    return false;
                }
                // Don't pick two boulders in a row, unless there's a way
                // through.
                if self.object_kind_at(crate::tables::ids::BOULDER, hero_x, hero_y)
                    && !self.hero_passes_walls()
                    && !self.could_move_onto_boulder(hero_x, hero_y)
                    && !(self.monster_types[you as usize].tunnels()
                        && !self.monster_types[you as usize].needs_pick())
                    && self.carrying(crate::tables::ids::PICK_AXE).is_none()
                    && self
                        .carrying(crate::tables::ids::DWARVISH_MATTOCK)
                        .is_none()
                    && !self
                        .carrying(crate::tables::ids::WAN_DIGGING)
                        .is_some_and(|o| {
                            !self.object_types.types[self.objects.get(o).kind as usize].name_known
                        })
                {
                    return false;
                }
            }
            // Assume the hero can push it on arrival.
        }
        true
    }

    /// Water walking the hero knows about.
    /// C macro: hack.c:Known_wwalking
    fn known_water_walking(&self) -> bool {
        let boots = self.worn.boots.map(|o| self.objects.get(o).kind);
        boots == Some(crate::tables::ids::WATER_WALKING_BOOTS)
            && self.object_types.types[crate::tables::ids::WATER_WALKING_BOOTS as usize].name_known
            && self.hero.steed.is_none()
    }

    /// Lava walking the hero knows about.
    /// C macro: hack.c:Known_lwalking
    fn known_lava_walking(&self) -> bool {
        let fire = self.hero.properties[crate::tables::ids::FIRE_RES];
        self.known_water_walking()
            && (fire.intrinsic != 0 || fire.extrinsic != 0)
            && self
                .worn
                .boots
                .is_some_and(|o| self.objects.get(o).erosion_proof)
            && self
                .objects
                .get(self.worn.boots.expect("checked"))
                .erosion_proof_known
    }
}

/// C: WT_SQUEEZABLE_INV, WT_TOOMUCH_DIAGONAL
const WT_SQUEEZABLE_INV: i32 = 850;
const WT_TOOMUCH_DIAGONAL: i32 = 600;

impl Game {
    /// Under water, the hero is pushed aside, or is too heavy to get out:
    /// whether they get nowhere.
    /// C: hack.c:water_turbulence()
    fn water_stops_hero(&mut self) -> bool {
        if !self.hero.underwater {
            return false;
        }
        self.water_turbulence();
        if self.hero.dx == 0 && self.hero.dy == 0 {
            self.set_multi_turn(0);
            return true;
        }
        // Are we trying to move out of water while carrying too much?
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        let most = if self.swimming() {
            MOD_ENCUMBER
        } else {
            SLT_ENCUMBER
        };
        if crate::dungeon::teleport::is_on_map(x, y)
            && !self.is_pool(x, y)
            && !self.is_water_plane(self.hero.level)
            && self.near_capacity() > most
        {
            self.you("are carrying too much to climb out of the water.");
            self.set_multi_turn(0);
            return true;
        }
        false
    }

    /// Moves the hero one step in direction (`u.dx`, `u.dy`), or does
    /// what bumping into the spot there does.
    /// C: hack.c:domove()
    /// C: mkmaze.c:maybe_adjust_hero_bubble()
    pub fn move_hero(&mut self) {
        let (from_x, from_y) = (self.hero.position.x, self.hero.position.y);
        self.loop_state.move_succeeded = 0;
        self.move_hero_core();
        if self.loop_state.move_succeeded & (DOMOVE_RUSH | DOMOVE_WALK) != 0 {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.maybe_smudge_engraving(from_x, from_y, hero_x, hero_y);
            self.hero_pushes_bubble();
        }
        self.move_attempt = 0;
        self.loop_state.kicked_location = crate::dungeon::level::Coord { x: 0, y: 0 };
    }

    /// C: hack.c:maybe_smudge_engr()
    fn maybe_smudge_engraving(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        if self.can_reach_floor(true) {
            use crate::action::engrave::HEADSTONE;
            if self
                .engraving_at(x1, y1)
                .is_some_and(|e| self.level.engravings[e].kind != HEADSTONE)
            {
                let count = self.rng.roll(5) as i16;
                self.wipe_engraving_at(x1, y1, count, false);
            }
            if (x2 != x1 || y2 != y1)
                && self
                    .engraving_at(x2, y2)
                    .is_some_and(|e| self.level.engravings[e].kind != HEADSTONE)
            {
                let count = self.rng.roll(5) as i16;
                self.wipe_engraving_at(x2, y2, count, false);
            }
        }
    }

    /// Whether the hero carries too much to move at all, saying so.
    /// C: hack.c:carrying_too_much()
    fn carrying_too_much(&mut self) -> bool {
        let load = self.near_capacity();
        let (hit_points, max_hit_points) = if self.hero_polymorphed() {
            (
                self.hero.polymorph_hit_points,
                self.hero.polymorph_max_hit_points,
            )
        } else {
            (self.hero.hit_points, self.hero.max_hit_points)
        };
        let limit = if self.hero_polymorphed() { 5 } else { 10 };
        if (load >= OVERLOADED
            || (load > SLT_ENCUMBER && hit_points < limit && hit_points != max_hit_points))
            && !self.topology.is_named(self.hero.level, "air")
        {
            if load < OVERLOADED {
                self.you("don't have enough stamina to move.");
                self.exercise(crate::tables::ids::A_CON, false);
            } else {
                self.you("collapse under your load.");
            }
            self.set_multi_turn(0);
            return true;
        }
        false
    }

    /// C: hack.c:move_out_of_bounds()
    fn move_out_of_bounds(&mut self, x: i16, y: i16) -> bool {
        if !crate::dungeon::teleport::is_on_map(x, y) {
            if self.action_context.force_fight {
                return self.move_fight_empty(x, y);
            }
            if self.flags.mention_walls {
                let (mut dx, mut dy) = (self.hero.dx, self.hero.dy);
                let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
                if dx != 0 && dy != 0 {
                    // Only as far as possible diagonally in the very
                    // corner; else whichever direction is at its limit.
                    if crate::dungeon::teleport::is_on_map(x, hero_y) {
                        dx = 0;
                    } else if crate::dungeon::teleport::is_on_map(hero_x, y) {
                        dy = 0;
                    }
                }
                let direction =
                    crate::command::direction_name(crate::command::direction_from_delta(dx, dy));
                self.you(&format!(
                    "have already gone as far {direction} as possible."
                ));
            }
            self.set_multi_turn(0);
            self.action_context.hero_moved = false;
            return true;
        }
        false
    }

    /// Whether the hero's form cannot move, with a message.
    /// C: hack.c:u_rooted()
    pub(crate) fn hero_is_rooted(&mut self) -> bool {
        if self.monster_types[self.hero.current_species as usize].speed != 0 {
            return false;
        }
        let hero_level = self.hero.level;
        let floats = self.levitation()
            || self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water");
        self.you(if floats {
            "are rooted in place."
        } else {
            "are rooted to the ground."
        });
        self.set_multi_turn(0);
        true
    }

    /// Some forms leave a cloud at (`x`, `y`), where the hero was.
    /// C: monmove.c:m_postmove_effect()
    fn hero_leaves_cloud(&mut self, x: i16, y: i16) {
        match self.hero.current_species {
            crate::tables::ids::PM_HEZROU => self.create_gas_cloud(x, y, 1, 8), // Stench.
            // Harmless vapor.
            crate::tables::ids::PM_STEAM_VORTEX => self.create_gas_cloud(x, y, 1, 0),
            _ => {}
        }
    }

    /// Whether the hero, stunned or confused, moves just anywhere.
    /// C: hack.c:u_maybe_impaired()
    pub fn hero_maybe_impaired(&mut self) -> bool {
        self.stunned() || (self.confusion() && self.rng.below(5) == 0)
    }

    /// Whether the hero cannot move diagonally.
    /// C macro: hack.h:NODIAG()
    pub(crate) fn hero_moves_like_grid_bug(&self) -> bool {
        self.hero.current_species == crate::tables::ids::PM_GRID_BUG
    }

    /// Picks a random direction, for an impaired hero.
    /// C: cmd.c:confdir()
    pub fn confused_direction(&mut self, force_impairment: bool) {
        if force_impairment || self.hero_maybe_impaired() {
            let directions = if self.hero_moves_like_grid_bug() {
                4
            } else {
                8
            };
            let k = DIRS_ORD[self.rng.below(directions) as usize];
            self.hero.dx = i32::from(crate::command::XDIR[k]);
            self.hero.dy = i32::from(crate::command::YDIR[k]);
        }
    }

    /// Sends an impaired hero in a random direction: true if there is
    /// none to go in.
    /// C: hack.c:impaired_movement()
    fn impaired_movement(&mut self) -> bool {
        if !self.hero_maybe_impaired() {
            return false;
        }
        for _ in 0..=50 {
            self.confused_direction(true);
            let x = self.hero.position.x + self.hero.dx as i16;
            let y = self.hero.position.y + self.hero.dy as i16;
            if crate::dungeon::teleport::is_on_map(x, y)
                && !self.bad_rock(self.hero.current_species, x, y)
            {
                return false;
            }
        }
        self.set_multi_turn(0);
        true
    }

    /// The hero's step, from the travel path to the arrival.
    /// C: hack.c:domove_core()
    /// C: hack.c:air_turbulence()
    /// C: hack.c:water_turbulence()
    fn move_hero_core(&mut self) {
        if self.action_context.travel {
            if !self.find_travel_path(TRAVP_TRAVEL) {
                self.find_travel_path(TRAVP_GUESS);
            }
            self.action_context.travel_first_step = false;
        }
        if self.carrying_too_much() {
            return;
        }
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            self.hero.dx = 0;
            self.hero.dy = 0;
            let m = self.monsters.get(engulfer);
            let (x, y) = (m.x, m.y);
            self.hero_on_new_position(x, y);
            return self.move_hero_to(x, y, Some(engulfer));
        }
        if self.air_turbulence() {
            return;
        }
        self.slippery_ice_fumbling();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.impaired_movement() {
            return;
        }
        // Turbulence might alter your actual destination.
        if self.water_stops_hero() {
            return;
        }
        let x = hero_x + self.hero.dx as i16;
        let y = hero_y + self.hero.dy as i16;
        if self.move_out_of_bounds(x, y) {
            return;
        }
        if self.avoid_running_into_trap_or_liquid(x, y) {
            return;
        }
        if self.fails_to_escape_holder(x, y) {
            return;
        }
        let monster = self.monster_at_position(x, y);
        if let Some(monster) = monster
            && !self.is_safe_monster(monster)
            && self.action_context.run_mode != 0
        {
            // Don't attack if you're running, and can see it. It's fine to
            // displace pets, though.
            let hidden = matches!(
                self.monsters.get(monster).appearance_kind(),
                crate::monster::creation::APPEARANCE_FURNITURE
                    | crate::monster::creation::APPEARANCE_OBJECT
            ) && !self.protected_from_shape_changers();
            if (!self.blind() && self.monster_visible(monster) && !hidden)
                || self.senses_monster(monster)
            {
                self.set_multi_turn(0);
                self.action_context.hero_moved = false;
                return;
            }
        }

        self.move_hero_to(x, y, monster);
    }

    /// The hero steps to (`x`, `y`), where `monster` is, if any; inside an
    /// engulfer, that is where they are.
    /// C: hack.c:domove_core()
    fn move_hero_to(&mut self, x: i16, y: i16, monster: Option<MonsterId>) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        self.hero.previous_x = hero_x;
        self.hero.previous_y = hero_y;
        self.projectile_position = crate::dungeon::level::Coord { x, y };
        let glyph = self.glyph_at(x, y);
        let mut displaces = false;
        if let Some(monster) = monster {
            // Don't stop travel when displacing pets.
            if !self.is_safe_monster(monster) || self.action_context.force_fight {
                self.set_multi_turn(0);
            }
            if self.bumps_into_monster(monster, glyph) {
                return;
            }
            displaces = self.monster_displaces_hero(monster, x, y);
            if !displaces && self.attacks_monster_ahead(monster) {
                return;
            }
        }
        let location = self
            .level
            .cell(crate::dungeon::level::Coord { x, y })
            .expect("on the map")
            .terrain;
        if !displaces && !self.may_step_to(x, y, location) {
            return;
        }
        // Move ball and chain.
        let drag = if self.worn.ball.is_some() {
            match self.drag_ball(x, y, true) {
                Some(drag) => Some(drag),
                None => return,
            }
        } else {
            None
        };
        if !self.in_out_region(x, y) {
            return;
        }
        // Tentatively move the hero; CLIPPING comes later.
        self.hero.position.x += self.hero.dx as i16;
        self.hero.position.y += self.hero.dy as i16;
        self.hero_leaves_cloud(hero_x, hero_y);
        if self.hero.steed.is_some() {
            self.steed_shares_position();
            self.exercise_riding();
        }
        // If safepet at destination then move the pet to the hero's previous
        // location. Ceiling-hiding pets are skipped, to be caught by the normal
        // falling-monster code.
        if displaces && let Some(monster) = self.monster_at_position(x, y) {
            self.monster_swaps_with_hero(monster, glyph);
        } else if let Some(monster) = self.monster_at_position(x, y)
            && self.is_safe_monster(monster)
            && !(self.monster_type_of(monster).is_hider() && self.monsters.get(monster).undetected)
            && !self.swaps_with_pet(monster, x, y)
        {
            // Didn't move after all.
            self.hero.position.x = self.hero.previous_x;
            self.hero.position.y = self.hero.previous_y;
        }
        let (new_x, new_y) = (self.hero.position.x, self.hero.position.y);
        self.hero_on_new_position(new_x, new_y);

        self.reset_occupations();
        if self.action_context.run_mode != 0
            && self.action_context.run_mode < 8
            && (location == Terrain::Door || location.is_obstructed() || location.is_furniture())
        {
            self.set_multi_turn(0);
        }
        // The hero's tread may disturb nearby buried zombies.
        if !self.levitation()
            && !self.flying()
            && !self.stealth()
            && self.monster_types[self.hero.current_species as usize].corpse_weight as i32
                >= WT_ELF / 2
        {
            self.disturb_buried_zombies(new_x, new_y);
        }
        let you = &self.monster_types[self.hero.current_species as usize];
        if you.hides_under()
            || you.symbol == crate::tables::ids::S_EEL
            || self.hero.dx != 0
            || self.hero.dy != 0
        {
            self.hero_hide_under();
        }
        // Mimics become noticeable if they move and are imitating something
        // that doesn't move.
        if (self.hero.dx != 0 || self.hero.dy != 0)
            && matches!(
                self.hero.appearance_type,
                crate::monster::creation::APPEARANCE_OBJECT
                    | crate::monster::creation::APPEARANCE_FURNITURE
            )
        {
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
        }
        self.pull_on_leashes(self.hero.previous_x, self.hero.previous_y);
        if self.hero.previous_x != new_x || self.hero.previous_y != new_y {
            // Let the caller know, so that it can smudge engravings.
            self.loop_state.move_succeeded |= self.move_attempt & (DOMOVE_RUSH | DOMOVE_WALK);
            self.hero.moved = true;
            // Clean the old position; vision_recalc() shows the new one.
            let (x0, y0) = (self.hero.previous_x, self.hero.previous_y);
            self.update_location(x0, y0);
            self.recalculate_vision(1);
            self.invocation_message();
        }
        if let Some(drag) = drag {
            self.settle_ball_and_chain(drag); // Put back ball and chain.
        }
        if self.hero.moved {
            self.spot_effects(true);
        }
        // Delay next move because of ball dragging; must come after we
        // finished picking up, in spoteffects().
        if drag.is_some_and(|drag| drag.delays) {
            self.set_multi_turn(-2);
            self.loop_state.multi_reason = Some("dragging an iron ball".to_owned());
            self.loop_state.can_move_message = Some(String::new());
        }
        self.run_mode_delay_output();
    }

    /// Whether mimic `monster` poses as a closed door.
    /// C macro: monst.h:is_door_mappear()
    fn looks_like_door(&self, monster: MonsterId) -> bool {
        use crate::tables::ids::{S_hcdoor, S_vcdoor};
        let m = self.monsters.get(monster);
        m.appearance_kind() == crate::monster::creation::APPEARANCE_FURNITURE
            && [S_hcdoor as i64, S_vcdoor as i64].contains(&(m.appearance as i64))
    }

    /// A monster that holds the hero may keep them from moving to (`x`, `y`).
    /// C: hack.c:escape_from_sticky_mon()
    fn fails_to_escape_holder(&mut self, x: i16, y: i16) -> bool {
        let Some(holder) = self.hero.stuck_to else {
            return false;
        };
        let m = self.monsters.get(holder);
        if (m.x, m.y) == (x, y) {
            return false;
        }
        if !self.monster_next_to_hero(holder) {
            // Perhaps it fled (or was teleported or ... ).
            self.set_hero_stuck_to(None);
            return false;
        }
        if self.monster_types[self.hero.current_species as usize].sticks() {
            // The monster is stuck to the hero, not the hero to it.
            self.set_hero_stuck_to(None);
            let name = self.monster_name_your(holder);
            self.you(&format!("release {name}."));
            return false;
        }
        // If holder is asleep or paralyzed: 37.5% chance of getting away, 12.5%
        // chance of waking/releasing it; otherwise: 7.5% chance of getting
        // away. If holder is tame and there is no conflict, guaranteed escape.
        let can_move = m.can_move;
        let roll = self.rng.below(if can_move { 40 } else { 8 });
        if roll == 3 && !can_move {
            // It's free to move on next turn.
            let m = self.monsters.get_mut(holder);
            m.frozen_timeout = 1;
            m.sleeping = false;
        }
        let m = self.monsters.get(holder);
        let holds = self.conflict() || m.confused || m.tameness == 0;
        let name = self.monster_name_your(holder);
        if roll >= 3 && holds {
            self.you(&format!("cannot escape from {name}!"));
            self.set_multi_turn(0);
            return true;
        }
        self.set_hero_stuck_to(None);
        self.you(&format!("pull free from {name}."));
        false
    }

    /// With the `m` prefix, the hero only bumps into `monster`.
    /// C: hack.c:domove_bump_mon()
    fn bumps_into_monster(&mut self, monster: MonsterId, glyph: i32) -> bool {
        if !self.action_context.no_pickup
            || self.action_context.travel
            || !(self.can_spot_monster(monster)
                || crate::display::glyph_is_invisible(glyph)
                || crate::interface::pick_position::glyph_is_warning(glyph))
        {
            return false;
        }
        let m = self.monsters.get(monster);
        let disguised = m.appearance_kind() != crate::monster::creation::APPEARANCE_NOTHING;
        let peaceful = m.peaceful;
        if disguised && !self.protected_from_shape_changers() && !self.senses_monster(monster) {
            self.stumble_onto_mimic(monster);
        } else if peaceful && !self.hallucination() {
            // "dog" or "Fido", no "invisible dog" or "it".
            let name = self.monster_exact_name(monster);
            self.print_message(&format!("Pardon me, {name}."));
        } else {
            let name = self.monster_name(monster);
            self.you(&format!("move right into {name}."));
        }
        true
    }

    /// Whether the hero, who has no monster in the way, goes on to (`x`, `y`),
    /// of `terrain`.
    /// C: hack.c:domove_core()
    fn may_step_to(&mut self, x: i16, y: i16, terrain: Terrain) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.action_context.force_fight {
            if let Some(weapon) = self.worn.weapon.filter(|_| terrain == Terrain::IronBars) {
                self.hero_hits_bars(weapon, x, y);
                return false;
            }
            let web = self
                .trap_at(crate::dungeon::level::Coord { x, y })
                .filter(|&t| {
                    let trap = &self.level.traps[t];
                    trap.seen && i32::from(trap.kind) == crate::tables::ids::WEB
                });
            if let Some(web) = web {
                self.hero_cuts_web(web);
                return false;
            }
        }
        if self.move_fight_empty(x, y) {
            return false;
        }
        self.unmap_invisible(x, y);
        if (self.hero.dx != 0 || self.hero.dy != 0) && self.steed_is_stuck(false) {
            self.set_multi_turn(0);
            return false;
        }
        if self.hero_is_rooted() {
            return false;
        }
        if self.is_careful(crate::flags::PARANOID_TRAP) && self.avoid_trap_or_region(x, y) {
            return false;
        }
        if self.hero.trap_turns != 0 {
            let moved = self.hero_struggles(x, y);
            if self.hero.trap_turns == 0 {
                self.display_state.update_status = true;
                self.free_hero_from_trap(true); // Might resume levitation or flight.
            }
            // Might not have escaped, or did escape but remain in same spot.
            if !moved {
                return false;
            }
        }
        let (dx, dy) = (x - hero_x, y - hero_y);
        if !self.test_move(hero_x, hero_y, dx, dy, DO_MOVE) {
            if !self.action_context.door_opened {
                self.action_context.hero_moved = false;
                self.set_multi_turn(0);
            }
            return false;
        }
        if self.swim_move_danger(x, y) {
            self.action_context.hero_moved = false;
            self.set_multi_turn(0);
            return false;
        }
        true
    }

    /// The hero strikes iron bars at (`x`, `y`) with `weapon`.
    /// C: hack.c:domove_fight_ironbars()
    /// C: mthrowu.c:hit_bars(), for the hero's weapon
    /// C: dothrow.c:hero_breaks()
    fn hero_hits_bars(&mut self, weapon: crate::game::ObjectId, x: i16, y: i16) {
        let hero = self.hero.position;
        let mut object = weapon;
        if self.break_test(object) {
            if self.objects.get(object).quantity > 1 {
                object = self.split_object(object, 1);
            } else {
                self.set_weapon(None);
            }
            self.remove_from_inventory(object);
            let acid = self.objects.get(object).kind == crate::tables::ids::POT_ACID;
            let in_view = !self.blind();
            self.break_message(object, in_view);
            self.break_object(
                object,
                hero.x,
                hero.y,
                crate::action::stairs_and_dropping::Breaker::HeroHolding,
            );
            if acid {
                self.acid_hits_bars(x, y);
            }
            return;
        }
        self.hero_batters_bars(object, x, y, 40);
    }

    /// The hero's `object` hits the iron bars at (`x`, `y`) and may break them
    /// apart; `odds` are the odds against that for a weak hero.
    /// C: mthrowu.c:hit_bars()
    pub(crate) fn hero_batters_bars(
        &mut self,
        object: crate::game::ObjectId,
        x: i16,
        y: i16,
        odds: i32,
    ) {
        let loud = self.bars_clang(object);
        let mut noise = if loud { 4 * 4 } else { 0 };
        let o = self.objects.get(object);
        if matches!(
            o.kind,
            crate::tables::ids::WAR_HAMMER | crate::tables::ids::HEAVY_IRON_BALL
        ) {
            // An iron ball's weight is normally 480 but can be increased by
            // increments of 160.
            let bonus = if o.kind == crate::tables::ids::HEAVY_IRON_BALL {
                o.weight as i32 / 160
            } else {
                i32::from(o.special)
            };
            let chance = odds - i32::from(self.condensed_strength()) - bonus;
            if self.rng.below(chance.max(2)) == 0 {
                self.you("break the bars apart!");
                self.dissolve_bars(x, y);
                noise *= 2;
            }
        }
        if noise != 0 {
            self.wake_monsters_near(x, y, noise);
        }
    }

    /// The hero cuts through `web`, or tries to.
    /// C: hack.c:domove_fight_web()
    fn hero_cuts_web(&mut self, web: usize) {
        use crate::tables::ids::{AD_FIRE, ART_STING, P_UNSKILLED};
        let at = self.level.traps[web].position;
        let weapon = self.worn.weapon;
        let skill = self.wielded_weapon_skill_type();
        // Restricted or unskilled: -1, basic: 0, skilled: 1, expert: 2, and so
        // on.
        let skill_bonus = i32::from(self.skill_level(skill)).max(i32::from(P_UNSKILLED)) - 2;
        // Higher value is worse for player.
        let roll = self.rng.below(if weapon.is_some() {
            20
        } else {
            45 - 5 * skill_bonus
        });
        let sting = self.wields_artifact(ART_STING);
        let burns = weapon.is_some_and(|w| {
            self.artifact_of(w)
                .is_some_and(|a| i32::from(a.attack.damage_type) == AD_FIRE)
        });
        if let Some(weapon) = weapon.filter(|_| sting || burns) {
            // Guaranteed success.
            let name = self.bare_artifact_name(weapon);
            let how = if sting { "cuts" } else { "burns" };
            self.print_message(&format!("{name} {how} through the web!"));
        } else if let Some(weapon) = weapon.filter(|&w| {
            !self.is_blade(w)
                && (!self.hero.two_weapon
                    || !self.worn.swap_weapon.is_some_and(|s| self.is_blade(s)))
        }) {
            let what = self.useless_web_cutters(weapon);
            self.you_cant(&format!("cut a web with {what}!"));
            return;
        } else {
            let bonus = weapon.map_or(0, |w| i32::from(self.objects.get(w).special) + skill_bonus);
            if roll > i32::from(self.condensed_strength()) - 2 + bonus {
                let how = if weapon.is_some() { "hack" } else { "thrash" };
                self.you(&format!("{how} ineffectually at some of the strands."));
                return;
            }
            let how = if weapon.is_some() { "cut" } else { "punch" };
            self.you(&format!("{how} through the web."));
            // Doesn't break "never hit with a wielded weapon" conduct.
            self.use_skill(skill, 1);
        }
        self.delete_trap(web);
        self.update_location(at.x, at.y);
    }

    /// What the hero wields that doesn't cut webs: `weapon` and perhaps a
    /// second one.
    /// C: hack.c:domove_fight_web()
    fn useless_web_cutters(&mut self, weapon: crate::game::ObjectId) -> String {
        let plural = |word: &str| {
            String::from_utf8_lossy(&crate::object::names::grammar::make_plural(word.as_bytes()))
                .into_owned()
        };
        let first = self.weapon_description(weapon);
        let second = self
            .worn
            .swap_weapon
            .filter(|_| self.hero.two_weapon)
            .map(|w| (self.weapon_description(w), self.objects.get(w).quantity));
        // Second weapon will only be mentioned if it has a different
        // description from primary.
        let other = second.as_ref().filter(|(name, _)| *name != first);
        let one = self.objects.get(weapon).quantity == 1;
        let what = if ["armor", "food", "venom"].contains(&first.to_ascii_lowercase().as_str()) {
            first.clone()
        } else if one && !(second.is_some() && other.is_none()) {
            crate::object::names::grammar::an(&first)
        } else {
            plural(&first)
        };
        match other {
            None => what,
            Some((name, 1)) => format!("{what} or {}", crate::object::names::grammar::an(name)),
            Some((name, _)) => format!("{what} or {}", plural(name)),
        }
    }

    /// Displacer beast `monster`, which the hero walks into, decides to swap
    /// places.
    /// C: hack.c:domove_attackmon_at()
    fn monster_displaces_hero(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        if !self.sees_target_ahead(monster) {
            return false;
        }
        let m = self.monsters.get(monster).clone();
        let (old_x, old_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy) = (self.hero.dx, self.hero.dy);
        let squeezes =
            |g: &Self, species: i16| g.bad_rock(species, x, old_y) && g.bad_rock(species, old_x, y);
        m.species == crate::tables::ids::PM_DISPLACER_BEAST
            && self.rng.below(2) == 0
            && (m.believed_hero_x, m.believed_hero_y) == (old_x, old_y)
            && !m.is_helpless()
            && m.eating_timeout == 0
            && !m.trapped
            && self.hero.trap_turns == 0
            && self.hero.stuck_to.is_none()
            && self.hero.steed.is_none()
            && !(dx != 0
                && dy != 0
                && (self.hero.current_species == crate::tables::ids::PM_GRID_BUG
                    || squeezes(self, m.species)
                    || squeezes(self, self.hero.current_species)))
            && self.good_position(old_x, old_y, Some(&m), crate::tables::ids::GP_ALLOW_U)
    }

    /// `monster` takes the place that the hero has just left for its own.
    /// C: hack.c:domove_core()
    fn monster_swaps_with_hero(&mut self, monster: MonsterId, glyph: i32) {
        let noticed = self.can_spot_monster(monster)
            || crate::display::glyph_is_invisible(glyph)
            || crate::interface::pick_position::glyph_is_warning(glyph);
        let hero = self.hero.position;
        let (old_x, old_y) = (self.hero.previous_x, self.hero.previous_y);
        self.take_monster_off_map(hero.x, hero.y);
        self.place_monster(monster, old_x, old_y);
        self.update_location(hero.x, hero.y);
        self.update_location(old_x, old_y);
        // It still knows where hero is.
        let m = self.monsters.get_mut(monster);
        m.believed_hero_x = hero.x;
        m.believed_hero_y = hero.y;
        let name = if noticed {
            self.monster_name_your_upper(monster)
        } else {
            "Something".to_owned()
        };
        self.print_message(&format!("{name} swaps places with you..."));
        if !self.can_spot_monster(monster) {
            self.map_invisible(old_x, old_y);
        }
        // Monster chose to swap places; hero doesn't get any credit or blame
        // if something bad happens to it.
        self.action_context.monster_moving = true;
        if !self.monster_in_liquid(monster) {
            self.trigger_monster_trap(monster, crate::monster::movement::NO_TRAP_FLAGS);
        }
        self.action_context.monster_moving = false;
    }

    /// Whether the hero would attack `monster`, which is in the way.
    /// C: hack.c:domove_attackmon_at()
    fn sees_target_ahead(&self, monster: MonsterId) -> bool {
        // Only attack if we know it's there or if we used the 'F' command to
        // fight blindly or if it hides_under, in which case we call
        // do_attack() to print the Wait! message.
        let t = self.monster_type_of(monster);
        self.action_context.force_fight
            || !self.monsters.get(monster).undetected
            || self.senses_monster(monster)
            || ((t.hides_under() || t.symbol == crate::tables::ids::S_EEL)
                && !self.is_safe_monster(monster))
    }

    /// The hero attacks `monster`, which is in the way; false if they go on
    /// into its place.
    /// C: hack.c:domove_attackmon_at()
    fn attacks_monster_ahead(&mut self, monster: MonsterId) -> bool {
        self.sees_target_ahead(monster) && self.hero_attacks(monster)
    }

    /// The hero, who has tentatively moved to (`x`, `y`), swaps places with the
    /// pet or peaceful `monster` there; false if they cannot.
    /// C: hack.c:domove_swap_with_pet()
    fn swaps_with_pet(&mut self, monster: MonsterId, x: i16, y: i16) -> bool {
        use crate::monster::movement::{NO_TRAP_FLAGS, TrapResult};
        use crate::monster::names::{Article, SUPPRESS_SADDLE};
        use crate::tables::ids::BOULDER;
        const TOO_HEAVY: i32 = 600;
        let (old_x, old_y) = (self.hero.previous_x, self.hero.previous_y);
        // Upstream bug UB-036 (docs/upstream-bugs.md): bug-compatible with C,
        // which looks where the hero is going, not where the pet is.
        let with_boulder = self.object_kind_at(BOULDER, x, y);
        // Seemimic/newsym should be done before moving hero, otherwise the
        // display code will draw the hero here before we possibly cancel the
        // swap below.
        self.hero.position = crate::dungeon::level::Coord { x: old_x, y: old_y };
        self.monsters.get_mut(monster).undetected = false;
        if self.monsters.get(monster).appearance_kind()
            != crate::monster::creation::APPEARANCE_NOTHING
        {
            self.reveal_mimic(monster);
        }
        self.hero.position = crate::dungeon::level::Coord { x, y }; // Resume swapping positions.
        let t = self.monster_type_of(monster);
        let trap = self
            .trap_at(crate::dungeon::level::Coord { x, y })
            .filter(|_| self.monsters.get(monster).trapped);
        if trap.is_none() {
            self.monsters.get_mut(monster).trapped = false;
        }
        let trapped = trap.is_some();
        let in_pit = trap.is_some_and(|trap| {
            crate::dungeon::trap::is_pit(i32::from(self.level.traps[trap].kind))
        });
        if in_pit && self.object_kind_at(BOULDER, x, y) {
            // Can't swap places with pet pinned in a pit by a boulder.
            return false;
        }
        let diagonal = old_x != x && old_y != y;
        let load = self.monster_load(monster);
        let species = t.index as i16;
        let peaceful = self.monsters.get(monster).peaceful;
        let why = if diagonal && species == crate::tables::ids::PM_GRID_BUG {
            Some("can't move diagonally.".to_owned())
        } else if with_boulder
            && !(t.is_very_small()
                && (self.monsters.get(monster).inventory.is_none() || load <= TOO_HEAVY))
        {
            Some("won't fit into the same spot that you're at.".to_owned())
        } else if diagonal
            && self.bad_rock(species, x, old_y)
            && self.bad_rock(species, old_x, y)
            && (t.is_big() || load > TOO_HEAVY)
        {
            Some("won't fit through.".to_owned())
        } else if peaceful && let Some(trap) = trap {
            // All mtame are also mpeaceful, so this affects pets too.
            let kind = self.level.traps[trap].kind;
            let what = self.trap_name(kind, false);
            let what = if self.level.traps[trap].seen {
                format!("that {what}")
            } else {
                self.feel_trap(trap); // Show on map once mtmp is out of the way.
                crate::object::names::grammar::an(&what)
            };
            Some(format!("can't move out of {what}."))
        } else if peaceful && {
            let m = self.monsters.get(monster);
            let fixed = m.is_priest
                || m.is_shopkeeper
                || m.is_guard
                || species == crate::tables::ids::PM_ORACLE
                || m.id == self.quest_status.leader_id; // These stay where they are.
            let m = m.clone();
            !self.good_position(old_x, old_y, Some(&m), 0)
                || self
                    .trap_at(crate::dungeon::level::Coord { x: old_x, y: old_y })
                    .is_some()
                || fixed
        } {
            // Displacing peaceful into unsafe or trapped space, or trying to
            // displace quest leader, Oracle, shk, priest, or vault guard.
            Some("doesn't want to swap places.".to_owned())
        } else {
            None
        };
        if let Some(why) = why {
            let name = self.monster_name_your_upper(monster);
            self.you(&format!("stop.  {name} {why}"));
            if trapped && peaceful && why.starts_with("can't move out") {
                self.handle_tip(crate::interface::pick_position::TIP_UNTRAP_MONSTER);
            }
            return false;
        }
        self.monsters.get_mut(monster).trapped = false;
        self.take_monster_off_map(x, y);
        self.place_monster(monster, old_x, old_y);
        self.update_location(x, y);
        self.update_location(old_x, old_y);
        let m = self.monsters.get(monster);
        let tame = m.tameness != 0;
        let named = self.monster_given_name(monster).is_some();
        let article = if tame {
            Article::Your
        } else if !named && !t.type_is_proper_name() {
            Article::The
        } else {
            Article::None
        };
        let name = self.monster_name_with(
            monster,
            article,
            (peaceful && !tame).then_some("peaceful"),
            if named { SUPPRESS_SADDLE } else { 0 },
            false,
        );
        let how = if peaceful {
            "swap places with"
        } else {
            "frighten"
        };
        self.you(&format!("{how} {name}."));
        // Check for displacing it into pools and traps.
        let result = if self.monster_in_liquid(monster) {
            TrapResult::Killed
        } else {
            self.trigger_monster_trap(monster, NO_TRAP_FLAGS)
        };
        match result {
            TrapResult::Finished => {}
            TrapResult::Caught | TrapResult::Moved => {
                // There's already been a trap message, reinforce it.
                self.abuse_pet(monster);
                self.adjust_alignment(-3);
            }
            TrapResult::Killed => {
                // You killed your pet by direct action, so get experience and
                // possibly penalties.
                if self.first_breach(|c| &mut c.kills) {
                    self.live_log(
                        crate::command::chronicle::LOG_CONDUCT,
                        "killed for the first time",
                    );
                }
                let dead = self.monsters.get(monster).clone();
                let killed = i32::from(self.monster_vitals[dead.species as usize].died);
                let experience = self.experience_for_kill(&dead, killed);
                self.more_experienced(experience, 0);
                self.check_new_experience_level(); // Will decide if you go up.
                // That's no way to treat a pet! Your god gets angry.
                if self.rng.below(4) != 0 {
                    self.you_feel("guilty about losing your pet like this.");
                    self.hero.god_anger += 1;
                    self.adjust_alignment(-15);
                }
            }
        }
        true
    }

    /// With `paranoid_confirm:trap`, whether the step into a visible gas
    /// cloud or a known trap needs confirming; true stops the move.
    /// C: hack.c:avoid_trap_andor_region()
    fn avoid_trap_or_region(&mut self, x: i16, y: i16) -> bool {
        let reckless = !self.action_context.no_pickup || self.action_context.run_mode != 0;
        if !self.blind()
            && !self.stunned()
            && !self.confusion()
            && !self.hallucination()
            && reckless
            && let Some(new_region) = self.visible_region_at(x, y)
            // From one cloud into another, only a poisonous one matters.
            && self
                .visible_region_at(self.hero.position.x, self.hero.position.y)
                .is_none_or(|old_region| self.region_damage(new_region) > 0 && self.region_damage(old_region) == 0)
        {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
            if self.test_move(hero_x, hero_y, dx, dy, TEST_MOVE) {
                let prompt = format!(
                    "{} into that {} cloud?",
                    self.hero_locomotion("step"),
                    self.cloud_kind(new_region)
                );
                let prompt = crate::object::names::grammar::capitalized(prompt);
                if !self.ask_if(crate::flags::PARANOID_CONFIRM, &prompt) {
                    self.set_multi_turn(0);
                    self.action_context.hero_moved = false;
                    return true;
                }
            }
        }
        if !self.stunned()
            && !self.confusion()
            && reckless
            && let Some(trap) = self
                .trap_at(crate::dungeon::level::Coord { x, y })
                .filter(|&t| self.level.traps[t].seen)
        {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
            if self.test_move(hero_x, hero_y, dx, dy, TEST_MOVE) {
                return self.declines_to_enter_trap(trap);
            }
        }
        false
    }

    /// C: hack.c:slippery_ice_fumbling()
    fn slippery_ice_fumbling(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let on_ice = !self.levitation() && self.is_ice(hero_x, hero_y);
        use crate::hero::attributes::TIMEOUT;
        use crate::monster::traits::Creature;
        use crate::tables::ids::{FROMOUTSIDE, FUMBLING};
        let skater = self.hero.steed.map_or(Creature::Hero, Creature::Monster);
        let t = self.creature_type(skater);
        let sure_footed = || {
            self.worn
                .boots
                .is_some_and(|b| self.looks_like(b, "snow boots"))
                || self.resists_cold(skater)
                || self.flying()
                || t.is_floater()
                || t.is_clinger()
                || t.is_whirly()
        };
        if on_ice && !sure_footed() {
            let cold_resistant = self.has_property(crate::tables::ids::COLD_RES);
            if self.rng.below(if cold_resistant { 3 } else { 2 }) == 0 {
                let fumbling = &mut self.hero.properties[FUMBLING].intrinsic;
                // Slip on next move.
                *fumbling = ((*fumbling | FROMOUTSIDE) & !TIMEOUT) + 1;
            }
        } else {
            self.hero.properties[FUMBLING].intrinsic &= !FROMOUTSIDE;
        }
    }

    /// Whether running stops before a trap, or water or lava when blind.
    /// C: hack.c:avoid_running_into_trap_or_liquid()
    fn avoid_running_into_trap_or_liquid(&mut self, x: i16, y: i16) -> bool {
        let would_stop = self.action_context.run_mode >= 2;
        if self.action_context.run_mode == 0 {
            return false;
        }
        if self.avoid_moving_on_trap(x, y, would_stop)
            || (self.blind() && self.avoid_moving_on_liquid(x, y, would_stop))
        {
            self.set_multi_turn(0);
            if would_stop {
                self.action_context.hero_moved = false;
            }
            return would_stop;
        }
        false
    }

    /// Whether to stop before a known trap at (`x`, `y`), saying so with
    /// `msg`.
    /// C: hack.c:avoid_moving_on_trap()
    fn avoid_moving_on_trap(&mut self, x: i16, y: i16, msg: bool) -> bool {
        let Some(t) = self.trap_at(crate::dungeon::level::Coord { x, y }) else {
            return false;
        };
        let trap = &self.level.traps[t];
        if trap.seen && i32::from(trap.kind) != crate::tables::ids::VIBRATING_SQUARE {
            if msg && self.flags.mention_walls {
                let name = self.trap_name(trap.kind, false);
                self.set_message_location(x, y);
                self.you(&format!(
                    "stop in front of {}.",
                    crate::object::names::grammar::an(&name)
                ));
            }
            return true;
        }
        false
    }

    /// Whether to stop before known water or lava at (`x`, `y`).
    /// C: hack.c:avoid_moving_on_liquid()
    fn avoid_moving_on_liquid(&mut self, x: i16, y: i16, msg: bool) -> bool {
        let in_air = self.levitation() || self.flying();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.terrain_at(x, y);
        let (pool, lava) = (self.is_pool(x, y), self.is_lava(x, y));
        // Not between kinds of terrain, or not dangerous enough to stop for.
        if (terrain == self.terrain_at(hero_x, hero_y)
            || (self.action_context.run_mode < 2 && (!lava || in_air))
            || self.action_context.travel)
            && (in_air || self.known_lava_walking() || (pool && self.known_water_walking()))
            && !matches!(terrain, Terrain::Water | Terrain::LavaWall)
        {
            return false;
        }
        let at = crate::dungeon::level::Coord { x, y };
        if !(pool || lava) || self.level.seen_angles_at(at) == 0 {
            return false;
        }
        if msg && self.flags.mention_walls {
            self.set_message_location(x, y);
            let liquid = self.hallucination_liquid(if pool { "water" } else { "lava" });
            self.you(&format!("stop at the edge of the {liquid}."));
        }
        true
    }

    /// Whether stepping into water or lava needs refusing.
    /// C: hack.c:swim_move_danger()
    fn swim_move_danger(&mut self, x: i16, y: i16) -> bool {
        let new_terrain = self.hero_simple_floor_type(x, y);
        let liquid_wall = new_terrain == Terrain::Water || new_terrain == Terrain::LavaWall;
        if self.underwater() && (self.is_pool(x, y) || new_terrain == Terrain::Water) {
            return false;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if new_terrain != self.hero_simple_floor_type(hero_x, hero_y)
            && !self.stunned()
            && !self.confusion()
            && self
                .level
                .seen_angles_at(crate::dungeon::level::Coord { x, y })
                != 0
            && (self.is_pool(x, y) || self.is_lava(x, y) || liquid_wall)
            && ((self.is_pool(x, y) && !self.known_water_walking())
                || (self.is_lava(x, y)
                    && !self.known_lava_walking()
                    && !self.is_lava(hero_x, hero_y))
                || liquid_wall)
        {
            if self.action_context.no_pickup {
                // Moving with the m prefix.
                self.action_context.tips |= 1 << crate::interface::pick_position::TIP_SWIM;
                return false;
            } else if self.is_careful(crate::flags::PARANOID_SWIM) || liquid_wall {
                let step = self.hero_locomotion("step");
                let step = crate::support::util::ing_suffix(step.as_bytes());
                let step = String::from_utf8_lossy(&step).into_owned();
                let what = self.water_body_name(x, y);
                self.you(&format!("avoid {step} into the {what}."));
                self.handle_tip(crate::interface::pick_position::TIP_SWIM);
                return true;
            }
        }
        false
    }

    /// The terrain (`x`, `y`) is to the hero: water, lava, a wall of either,
    /// or floor, which is also what liquid is to a hero in the air.
    /// C: hack.c:u_simple_floortyp()
    fn hero_simple_floor_type(&self, x: i16, y: i16) -> Terrain {
        if self.is_water_wall(x, y) {
            return Terrain::Water;
        }
        if self.terrain_at(x, y) == Terrain::LavaWall {
            return Terrain::LavaWall;
        }
        let in_air = self.levitation() || self.flying() || !self.grounded_hero();
        if !in_air && self.is_pool(x, y) {
            Terrain::Pool
        } else if !in_air && self.is_lava(x, y) {
            Terrain::LavaPool
        } else {
            Terrain::Room
        }
    }

    /// C macro: mondata.h:grounded()
    fn grounded_hero(&self) -> bool {
        self.monster_types[self.hero.current_species as usize]
            .grounded(self.has_ceiling(self.hero.level))
    }

    /// Checks entering and leaving regions; false if a region refuses.
    /// C: region.c:in_out_region()
    pub(crate) fn in_out_region(&mut self, x: i16, y: i16) -> bool {
        for region in &self.level.regions {
            if region.attached_to_hero {
                continue;
            }
            let inside = region.contains(x, y);
            let hero_inside = region.player_flags & crate::dungeon::region::REG_HERO_INSIDE != 0;
            assert!(
                (inside
                    && !hero_inside
                    && region.can_enter_callback == crate::dungeon::region::NO_CALLBACK)
                    || (!inside
                        && hero_inside
                        && region.can_leave_callback == crate::dungeon::region::NO_CALLBACK)
                    || inside == hero_inside,
                "no region checks who enters or leaves"
            );
        }
        for region in &mut self.level.regions {
            if region.attached_to_hero {
                continue;
            }
            let inside = region.contains(x, y);
            let hero_inside = region.player_flags & crate::dungeon::region::REG_HERO_INSIDE != 0;
            if hero_inside && !inside {
                region.player_flags &= !crate::dungeon::region::REG_HERO_INSIDE;
                assert!(
                    region.leave_callback == crate::dungeon::region::NO_CALLBACK,
                    "no region acts on who leaves"
                );
            }
        }
        for region in &mut self.level.regions {
            if region.attached_to_hero {
                continue;
            }
            let inside = region.contains(x, y);
            let hero_inside = region.player_flags & crate::dungeon::region::REG_HERO_INSIDE != 0;
            if !hero_inside && inside {
                region.player_flags |= crate::dungeon::region::REG_HERO_INSIDE;
                assert!(
                    region.enter_callback == crate::dungeon::region::NO_CALLBACK,
                    "no region acts on who enters"
                );
            }
        }
        true
    }

    /// Ends what moving away from something interrupts.
    /// C: cmd.c:reset_occupations()
    /// C: do_wear.c:reset_remarm()
    /// C: apply.c:reset_trapset()
    pub fn reset_occupations(&mut self) {
        self.action_context.takeoff.what = 0;
        self.action_context.takeoff.mask = 0;
        self.action_context.takeoff.disrobing[0] = 0;
        self.loop_state.trap_setting.object = None;
        self.reset_lock_work();
    }

    /// Stepping near buried zombie corpses hurries them.
    /// C: hack.c:disturb_buried_zombies()
    pub fn disturb_buried_zombies(&mut self, x: i16, y: i16) {
        let mut object = self.level.buried_objects;
        while let Some(o) = object {
            let item = self.objects.get(o);
            if item.kind == crate::tables::ids::CORPSE
                && item.timer_count != 0
                && (x - 1..=x + 1).contains(&item.x)
                && (y - 1..=y + 1).contains(&item.y)
                && self.peek_timer(crate::timer::ZOMBIFY_MON, crate::timer::TimerArg::Object(o)) > 0
            {
                let arg = crate::timer::TimerArg::Object(o);
                let t = self.stop_timer(crate::timer::ZOMBIFY_MON, arg);
                self.start_timer(
                    (t * 2 / 3).max(1),
                    crate::timer::TIMER_OBJECT,
                    crate::timer::ZOMBIFY_MON,
                    arg,
                );
            }
            object = self.objects.get(o).next;
        }
    }

    /// The hero hides under an object, if the hero's form can.
    /// C: mon.c:hideunder()
    pub(crate) fn hero_hide_under(&mut self) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let you = &self.monster_types[self.hero.current_species as usize];
        let at = crate::dungeon::level::Coord { x, y };
        // Not while holding or held, trapped, or at a trap that isn't a
        // pit.
        // Holding or being held does not matter to the hero.
        let undetected = if self.hero.trap_turns != 0
            || self
                .trap_at(at)
                .is_some_and(|t| !crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)))
        {
            false
        } else if you.symbol == crate::tables::ids::S_EEL {
            // Aquatic creatures only hide under water, not under objects.
            self.is_pool(x, y)
                && !self.topology.is_named(self.hero.level, "water")
                && (!self.underwater() || !self.vision.could_see(x, y))
        } else if you.hides_under()
            && let Some(top) = self.level.objects_at[crate::dungeon::level::cell_index(x, y)]
            && self.can_hide_under_object(top)
            && !(self.is_pool(x, y) || self.is_lava(x, y))
        {
            // Can't hide under cockatrice corpses alone.
            self.resists_stoning(crate::monster::traits::Creature::Hero)
                || self
                    .objects
                    .next_here_chain(Some(top))
                    .into_iter()
                    .any(|o| !self.is_petrifying_corpse(o))
        } else {
            false
        };
        let old_undetected = self.hero.undetected;
        self.hero.undetected = undetected;
        if undetected != old_undetected {
            self.update_location(x, y);
        }
        undetected
    }

    /// What arriving at a spot does: water, rooms, traps and autopickup.
    /// C: hack.c:spoteffects()
    pub fn spot_effects(&mut self, pick: bool) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let at = crate::dungeon::level::Coord {
            x: hero_x,
            y: hero_y,
        };
        let trap = self.trap_at(at);
        let kind_of = |g: &Self, t: usize| g.level.traps[t].kind;
        let spot_terrain = self.terrain_at(hero_x, hero_y);
        // Prevent recursion from affecting 'u.ux,u.uy' more than once, except
        // when reason is transformed terrain (ice -> water) or transformed
        // trap (land mine -> pit).
        let guard = self.loop_state.arriving;
        if guard.depth != 0
            && guard.at == at
            && guard.terrain == Some(spot_terrain)
            && guard
                .trap
                .zip(trap)
                .is_none_or(|(old, trap)| kind_of(self, trap) == old)
        {
            return;
        }
        // Being in lava already has its own recursion.
        if self.instance_flags.in_lava_effects != 0 {
            return;
        }
        let arriving = &mut self.loop_state.arriving;
        arriving.depth += 1;
        arriving.terrain = Some(spot_terrain);
        arriving.at = at;
        self.arrive_at_spot(pick, trap, spot_terrain);
        let arriving = &mut self.loop_state.arriving;
        arriving.depth -= 1;
        if arriving.depth == 0 {
            arriving.terrain = None;
            arriving.at = crate::dungeon::level::Coord::default();
        }
    }

    /// C: hack.c:spoteffects()
    fn arrive_at_spot(&mut self, pick: bool, trap: Option<usize>, spot_terrain: Terrain) {
        use crate::hero::attributes::TIMEOUT;
        use crate::tables::ids::{I_SPECIAL, LEVITATION};
        let (mut pick, mut trap) = (pick, trap);
        let (x0, y0) = (self.hero.previous_x, self.hero.previous_y);
        if spot_terrain != self.terrain_at(x0, y0) || self.instance_flags.terrain_type == MAX_TYPE {
            self.switch_terrain();
        }
        if self.pool_effects(true) {
            return;
        }
        self.check_special_room(false);
        let hero = self.hero.position;
        if self.terrain_at(hero.x, hero.y) == Terrain::Sink && self.levitation() {
            self.hero_falls_into_sink();
        }
        if !self.loop_state.dismounting {
            // If dismounting, check again later. If levitation is due to time
            // out at the end of this turn, allowing it to do so could give the
            // perception that a trap here is being triggered twice, so adjust
            // the timeout to prevent that.
            let p = self.hero.properties[LEVITATION];
            if trap.is_some()
                && p.intrinsic & TIMEOUT == 1
                && p.extrinsic == 0
                && p.intrinsic & !(I_SPECIAL | TIMEOUT) == 0
            {
                if self.rng.below(2) != 0 {
                    self.increment_intrinsic_timeout(LEVITATION, 1); // Defer timeout.
                } else if self.float_down(I_SPECIAL | TIMEOUT, 0) {
                    // Timeout early; levitation has ended, and float_down()
                    // has already set off the trap and picked things up.
                    trap = None;
                    pick = false;
                }
            }
            let kind = trap.map(|t| self.level.traps[t].kind);
            // If not a pit, pick up before triggering trap. If pit, trigger
            // trap before picking up.
            let pit = kind.is_some_and(|k| crate::dungeon::trap::is_pit(i32::from(k)));
            if pick && !pit {
                self.pickup(1);
            }
            if let (Some(trap), Some(kind)) = (trap, kind)
                && self.loop_state.arriving.trap != Some(kind)
            {
                self.loop_state.arriving.trap = Some(kind);
                let flags = if self.instance_flags.failing_untrap != 0 {
                    crate::monster::trap::FAILEDUNTRAP
                } else {
                    0
                };
                self.trigger_trap(trap, flags); // Fall into arrow trap, etc.
                self.loop_state.arriving.trap = None;
            }
            if pick && pit {
                self.pickup(1);
            }
        }
        // Warning alerts you to ice danger.
        let hero = self.hero.position;
        if self.warning() && self.is_ice(hero.x, hero.y) {
            match self.spot_time_left(hero.x, hero.y, crate::timer::MELT_ICE_AWAY) {
                0 | 15.. => {}
                10.. => self.print_message("The ice seems very soft and slushy."),
                5.. => self.print_message("You feel the ice shift beneath you!"),
                _ => self.print_message("The ice, is gonna BREAK!"), // The Dead Zone.
            }
        }
        let at = self.hero.position;
        self.monster_surprises_hero(at);
    }

    /// The levitating hero crashes onto a sink.
    /// C: hack.c:dosinkfall()
    fn hero_falls_into_sink(&mut self) {
        use crate::end_of_game::Killer;
        use crate::hero::attributes::TIMEOUT;
        use crate::tables::ids::*;
        const FELL: Killer = Killer::Plain("fell onto a sink");
        let wears_boots = |g: &Self| {
            g.worn
                .boots
                .filter(|&b| g.objects.get(b).kind == LEVITATION_BOOTS)
        };
        let boots = wears_boots(self);
        let saved = self.hero.properties[LEVITATION];
        let innate = saved.intrinsic & (FROMOUTSIDE | FROMFORM) != 0;
        let blocked = saved.blocked == I_SPECIAL;
        let falls = !innate && !blocked && !self.has_property(FLYING);
        if !falls {
            self.you(if innate || blocked {
                "wobble unsteadily for a moment."
            } else {
                "gain control of your flight."
            });
        } else {
            let p = &mut self.hero.properties[LEVITATION];
            p.extrinsic = 0;
            p.intrinsic = 0;
            self.you("crash to the floor!");
            let most = 25 - i32::from(self.current_attribute(A_CON));
            let damage = self.rng.range(8, most);
            let damage = self.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, FELL);
            self.exercise(A_DEX, false);
            self.self_touch(); // "Falling, you"
            let hero = self.hero.position;
            let pile = self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
            for object in self.objects.next_here_chain(pile) {
                if self.is_weapon_or_tool(object) {
                    let name = self.full_object_name(object);
                    self.you(&format!("fell on {name}."));
                    let damage = self.rng.roll(3);
                    let damage = self.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, FELL);
                    self.exercise(A_CON, false);
                }
            }
            let p = &mut self.hero.properties[LEVITATION];
            p.extrinsic = saved.extrinsic;
            p.intrinsic = saved.intrinsic;
        }
        if falls || boots.is_some() {
            // Interrupt (if any) donning of armor.
            self.stop_dressing(boots);
        }
        // Remove worn levitation items, without float_down() having any
        // effect.
        let p = &mut self.hero.properties[LEVITATION];
        p.extrinsic &= !W_ARTI;
        p.intrinsic &= !(I_SPECIAL | TIMEOUT);
        p.intrinsic += 1;
        for left in [true, false] {
            let ring = if left {
                self.worn.left_ring
            } else {
                self.worn.right_ring
            };
            if let Some(ring) = ring.filter(|&r| self.objects.get(r).kind == RIN_LEVITATION) {
                self.ring_off(ring, false);
                self.off_message(ring);
            }
        }
        // Recalculate in case the boots have come off.
        if let Some(boots) = wears_boots(self) {
            self.armor_off(crate::action::wear::ArmorSlot::Boots);
            self.off_message(boots);
        }
        self.hero.properties[LEVITATION].intrinsic -= 1;
        // Levitation's reign might have ended, so flying might resume.
        self.float_vs_flight();
    }

    /// Levitation and flight stop or resume as the terrain allows.
    /// C: hack.c:switch_terrain()
    pub(crate) fn switch_terrain(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.terrain_at(hero_x, hero_y);
        let blocks_levitation = terrain.is_obstructed()
            || self.closed_door(hero_x, hero_y)
            || terrain == Terrain::Water
            || terrain == Terrain::LavaWall;
        let (was_levitating, was_flying) = (self.levitation(), self.flying());
        use crate::tables::ids::{FLYING, FROMOUTSIDE, LEVITATION};
        if blocks_levitation {
            if self.levitation() {
                self.you_cant("levitate in here.");
            }
            self.hero.properties[LEVITATION].blocked |= FROMOUTSIDE;
        } else if self.hero.properties[LEVITATION].blocked != 0 {
            self.hero.properties[LEVITATION].blocked &= !FROMOUTSIDE;
            if self.levitation() || self.hero.properties[LEVITATION].blocked != 0 {
                self.float_up();
            }
        }
        if blocks_levitation {
            if self.flying() {
                self.you_cant("fly in here.");
            }
            self.hero.properties[FLYING].blocked |= FROMOUTSIDE;
        } else if self.hero.properties[FLYING].blocked != 0 {
            self.hero.properties[FLYING].blocked &= !FROMOUTSIDE;
            self.float_vs_flight();
            if self.flying() {
                self.you("start flying.");
            }
        }
        if self.levitation() != was_levitating || self.flying() != was_flying {
            self.display_state.update_status = true;
        }
        if self.flags.terrainstatus {
            self.classify_terrain();
        }
    }

    /// Finds out what terrain the status line names, and has it shown if that
    /// changed and the hero is not running.
    /// C: hack.c:classify_terrain()
    pub(crate) fn classify_terrain(&mut self) {
        // After the types of terrain: what the status line tells apart.
        const FLOOR: i32 = 39;
        const GROUND: i32 = 40;
        const OPEN_DOOR: i32 = 41;
        const SHUT_DOOR: i32 = 42;
        const SWAMP: i32 = 43;
        const SUBMERGED: i32 = 44;
        const SEA: i32 = 45;
        const WATER_WALL: i32 = 46;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let is_at = |name| self.topology.is_named(self.hero.level, name);
        let at = crate::dungeon::level::cell_index(x, y);
        let seen = self.level.memory[at].last_seen_terrain;
        let kind = if self.underwater() {
            SUBMERGED
        } else {
            match seen {
                Terrain::Stone if self.level.arboreal => Terrain::Tree as i32,
                Terrain::Corridor | Terrain::Room if is_at("earth") => GROUND,
                Terrain::Corridor | Terrain::Room => FLOOR,
                Terrain::Door => {
                    let door = self.cell_flags(x, y);
                    const SHUT: u8 = crate::action::lock::D_CLOSED
                        | crate::action::lock::D_LOCKED
                        | crate::action::lock::D_TRAPPED;
                    if door & crate::action::lock::D_ISOPEN != 0 {
                        OPEN_DOOR
                    } else if door & SHUT != 0 {
                        SHUT_DOOR
                    } else {
                        seen as i32
                    }
                }
                Terrain::DrawbridgeUp => match self.surface_at(x, y) {
                    Terrain::Stone | Terrain::Room => GROUND,
                    under => under as i32,
                },
                Terrain::Moat if is_at("medusa") => SEA,
                Terrain::Moat if is_at("juiblex") => SWAMP,
                Terrain::Water if !is_at("water") => WATER_WALL,
                _ => seen as i32,
            }
        };
        if kind != self.instance_flags.terrain_type {
            self.instance_flags.terrain_type = kind;
            if self.flags.terrainstatus && self.action_context.run_mode == 0 {
                self.display_state.update_status = true;
            }
        }
    }

    /// Looks around while running: stops for interesting things, and
    /// follows corridors.
    /// C: hack.c:lookaround()
    pub fn look_around(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        // Grid bugs stop trying to move diagonally.
        if self.hero_moves_like_grid_bug() && dx != 0 && dy != 0 {
            self.you("cannot move diagonally.");
            self.set_multi_turn(0);
            return;
        }
        if self.blind() || self.action_context.run_mode == 0 {
            return;
        }
        let run = self.action_context.run_mode;
        let (mut x0, mut y0, mut m0, mut i0) = (0i16, 0i16, 1, 9);
        let (mut boulder_corridors, mut no_turn) = (0, 0);
        let mut stop = false;
        'outer: for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                let in_front = x == hero_x + dx && y == hero_y + dy;
                if !crate::dungeon::teleport::is_on_map(x, y) || self.hero_at(x, y) {
                    continue;
                }
                // Grid bugs ignore diagonals.
                if self.hero_moves_like_grid_bug() && x != hero_x && y != hero_y {
                    continue;
                }
                let monster = self.monster_at_position(x, y);
                // Can we see a monster there?
                if let Some(monster) = monster
                    && !matches!(
                        self.monsters.get(monster).appearance_kind(),
                        crate::monster::creation::APPEARANCE_FURNITURE
                            | crate::monster::creation::APPEARANCE_OBJECT
                    )
                    && self.monster_visible(monster)
                    // Running movement and not a hostile monster, or it blocks
                    // our move direction and we're not traveling.
                    && ((run != 1 && !self.is_safe_monster(monster))
                        || (in_front && !self.action_context.travel))
                {
                    if self.flags.mention_walls {
                        let name = self.a_monster_name_upper(monster);
                        self.print_message_at(x, y, &format!("{name} blocks your path."));
                    }
                    stop = true;
                    break 'outer;
                }
                let terrain = self.terrain_at(x, y);
                // Stone is never interesting.
                if terrain == Terrain::Stone {
                    continue;
                }
                // Ignore the square being left.
                if x == hero_x - dx && y == hero_y - dy {
                    continue;
                }
                let mut at_boulder_corridor = false;
                // Stop for traps, sometimes.
                if self.avoid_moving_on_trap(x, y, in_front && run > 1) {
                    if run == 1 {
                        at_boulder_corridor = true;
                    } else if in_front {
                        stop = true;
                        break 'outer;
                    }
                }
                if !at_boulder_corridor {
                    if terrain.is_obstructed()
                        || terrain == Terrain::Room
                        || matches!(terrain, Terrain::Air | Terrain::Cloud)
                        || terrain == Terrain::Ice
                    {
                        continue;
                    } else if self.closed_door(x, y)
                        || monster.is_some_and(|m| self.looks_like_door(m))
                    {
                        // Ignore it if diagonal.
                        if x != hero_x && y != hero_y {
                            continue;
                        }
                        if run != 1 && !self.action_context.travel {
                            if self.flags.mention_walls {
                                self.set_message_location(x, y);
                                self.you("stop in front of the door.");
                            }
                            stop = true;
                            break 'outer;
                        }
                        // Orthogonal to a closed door, it is a corridor.
                        at_boulder_corridor = true;
                    } else if terrain == Terrain::Corridor {
                        at_boulder_corridor = true;
                    } else if self.is_pool(x, y) || self.is_lava(x, y) {
                        if in_front && self.avoid_moving_on_liquid(x, y, true) {
                            stop = true;
                            break 'outer;
                        }
                        continue;
                    } else {
                        // Objects, a trap, stairs and so on.
                        if run == 1 {
                            at_boulder_corridor = true;
                        } else if run == 8
                            || monster.is_some()
                            || (x == hero_x - dx && y != hero_y + dy)
                            || (y == hero_y - dy && x != hero_x + dx)
                        {
                            continue;
                        } else {
                            stop = true;
                            break 'outer;
                        }
                    }
                }
                if at_boulder_corridor {
                    if self.terrain_at(hero_x, hero_y) != Terrain::Room {
                        if run == 1 || run == 3 || run == 8 {
                            // Distance to the spot being moved to.
                            let i = crate::support::util::distance_squared(
                                x,
                                y,
                                hero_x + dx,
                                hero_y + dy,
                            );
                            if i > 2 {
                                continue;
                            }
                            if boulder_corridors == 1
                                && crate::support::util::distance_squared(x, y, x0, y0) != 1
                            {
                                no_turn = 1;
                            }
                            if i < i0 {
                                i0 = i;
                                x0 = x;
                                y0 = y;
                                m0 = i32::from(monster.is_some());
                            }
                        }
                        boulder_corridors += 1;
                    }
                    continue;
                }
            }
        }
        if !stop && boulder_corridors > 1 && run == 2 {
            if self.flags.mention_walls {
                self.print_message_the("corridor widens here.");
            }
            stop = true;
        }
        if stop {
            self.set_multi_turn(0);
            return;
        }
        if (run == 1 || run == 3 || run == 8)
            && no_turn == 0
            && m0 == 0
            && i0 != 0
            && (boulder_corridors == 1 || (boulder_corridors == 2 && i0 == 1))
        {
            // Make sure not to turn too far.
            let (dx, dy) = (self.hero.dx, self.hero.dy);
            let (hero_x, hero_y) = (i32::from(hero_x), i32::from(hero_y));
            let (x0, y0) = (i32::from(x0), i32::from(y0));
            let i = if i0 == 2 {
                if dx == y0 - hero_y && dy == hero_x - x0 {
                    2 // straight turn right
                } else {
                    -2 // straight turn left
                }
            } else if dx != 0 && dy != 0 {
                if (dx == dy && y0 == hero_y) || (dx != dy && y0 != hero_y) {
                    -1 // half turn left
                } else {
                    1 // half turn right
                }
            } else if (x0 - hero_x == y0 - hero_y && dy == 0)
                || (x0 - hero_x != y0 - hero_y && dy != 0)
            {
                1 // half turn right
            } else {
                -1 // half turn left
            };
            let i = i + self.hero.running_turn;
            if (-2..=2).contains(&i) {
                self.hero.running_turn = i;
                self.hero.dx = x0 - hero_x;
                self.hero.dy = y0 - hero_y;
            }
        }
    }
}

/// C: WT_ELF
const WT_ELF: i32 = 800;
/// No terrain type.
/// C: MAX_TYPE
const MAX_TYPE: i32 = 37;

impl Game {
    /// Pushes the boulders in the hero's way; negative if the hero cannot
    /// move there.
    /// C: hack.c:moverock()
    /// C: hack.c:moverock_done()
    fn move_boulder(&mut self) -> i32 {
        let boulder_x = self.hero.position.x + self.hero.dx as i16;
        let boulder_y = self.hero.position.y + self.hero.dy as i16;
        let result = self.move_boulder_core(boulder_x, boulder_y);
        // As C's `moverock_done()`: normal xname() for the boulders again.
        let head = self.level.objects_at
            [boulder_x as usize * crate::dungeon::level::ROWNO + boulder_y as usize];
        for o in self.objects.next_here_chain(head) {
            if self.objects.get(o).kind == crate::tables::ids::BOULDER {
                // C `next_boulder`, which shares `corpse_species`.
                self.objects.get_mut(o).corpse_species = 0;
            }
        }
        result
    }

    /// The first boulder at (`boulder_x`, `boulder_y`).
    pub(crate) fn boulder_at(
        &self,
        boulder_x: i16,
        boulder_y: i16,
    ) -> Option<crate::game::ObjectId> {
        let head = self.level.objects_at
            [boulder_x as usize * crate::dungeon::level::ROWNO + boulder_y as usize];
        self.objects
            .next_here_chain(head)
            .into_iter()
            .find(|&o| self.objects.get(o).kind == crate::tables::ids::BOULDER)
    }

    /// C: hack.c:moverock_core()
    fn move_boulder_core(&mut self, boulder_x: i16, boulder_y: i16) -> i32 {
        use crate::tables::ids::BOULDER;
        let mut first_boulder = true;
        while let Some(object) = self.boulder_at(boulder_x, boulder_y) {
            if self.blind()
                && crate::command::look::glyph_object(self.glyph_at(boulder_x, boulder_y))
                    != BOULDER
            {
                self.print_message("That feels like a boulder.");
                self.map_object(object, true);
                self.set_multi_turn(0);
                return -1;
            }
            // "next boulder" in xname() for all but the first.
            self.objects.get_mut(object).corpse_species = i32::from(!first_boulder);
            first_boulder = false;
            // Make sure the boulder shows as the top object.
            if Some(object)
                != self.level.objects_at
                    [boulder_x as usize * crate::dungeon::level::ROWNO + boulder_y as usize]
            {
                self.move_object(object, boulder_x, boulder_y);
            }
            let beyond_x = self.hero.position.x + 2 * self.hero.dx as i16;
            let beyond_y = self.hero.position.y + 2 * self.hero.dy as i16;
            self.set_multi_turn(0);
            if self.action_context.no_pickup {
                let old_glyph = self.glyph_at(boulder_x, boulder_y);
                self.feel_location(boulder_x, boulder_y);
                if self.monster_types[self.hero.current_species as usize].throws_rocks() {
                    let how = self.hero_locomotion("step");
                    self.you(&format!("{how} over a boulder here."));
                    self.sokoban_guilt();
                    return 0;
                }
                if self.could_move_onto_boulder(boulder_x, boulder_y) {
                    let how = if self.flying() { "over" } else { "against" };
                    self.you(&format!("squeeze yourself {how} the boulder."));
                    self.sokoban_guilt();
                    return 0;
                }
                self.print_message("There is a boulder in your way.");
                if self.glyph_at(boulder_x, boulder_y) != old_glyph {
                    // Learning something takes the move.
                    self.action_context.door_opened = true;
                    self.action_context.hero_moved = true;
                }
                return -1;
            }
            if self.levitation() || self.topology.is_named(self.hero.level, "air") {
                if self.blind() {
                    self.feel_location(boulder_x, boulder_y);
                }
                let what = self.object_name(object);
                let what = self.the(&what);
                self.you(&format!("don't have enough leverage to push {what}."));
                return -1;
            }
            if self.monster_types[self.hero.current_species as usize].is_very_small()
                && self.hero.steed.is_none()
            {
                if self.blind() {
                    self.feel_location(boulder_x, boulder_y);
                }
                let what = self.object_name(object);
                self.print_message(&format!("You're too small to push that {what}."));
                return self.cannot_push(object, boulder_x, boulder_y);
            }
            let (dx, dy) = (self.hero.dx, self.hero.dy);
            if crate::dungeon::teleport::is_on_map(beyond_x, beyond_y)
                && !self.terrain_at(beyond_x, beyond_y).is_obstructed()
                && self.terrain_at(beyond_x, beyond_y) != Terrain::IronBars
                && (self.terrain_at(beyond_x, beyond_y) != Terrain::Door
                    || !(dx != 0 && dy != 0)
                    || self.doorless_door(beyond_x, beyond_y))
                && !self.object_kind_at(BOULDER, beyond_x, beyond_y)
            {
                let beyond_trap = self.trap_at(crate::dungeon::level::Coord {
                    x: beyond_x,
                    y: beyond_y,
                });
                let monster = self.monster_at_position(beyond_x, beyond_y);
                let costly = self.is_costly_spot(boulder_x, boulder_y);
                // Sokoban boulders don't roll diagonally.
                if self.topology.in_sokoban(self.hero.level) && dx != 0 && dy != 0 {
                    if self.blind() {
                        self.feel_location(boulder_x, boulder_y);
                    }
                    let what = self.object_name(object);
                    let what = self.the_upper(&what);
                    let floor = self.surface(boulder_x, boulder_y);
                    self.print_message(&format!("{what} won't roll diagonally on this {floor}."));
                    return self.cannot_push(object, boulder_x, boulder_y);
                }
                let message = "You sense movement on the other side.";
                if self.revive_nasty(beyond_x, beyond_y, Some(message)) {
                    return -1;
                }
                if let Some(monster) = monster
                    && self.monster_blocks_boulder(monster, beyond_trap)
                {
                    self.report_monster_behind_boulder(
                        monster, object, boulder_x, boulder_y, beyond_x, beyond_y,
                    );
                    return self.cannot_push(object, boulder_x, boulder_y);
                }
                if self.closed_door(beyond_x, beyond_y) {
                    self.cannot_push_message(object, boulder_x, boulder_y);
                    return self.cannot_push(object, boulder_x, boulder_y);
                }
                // The boulder can move. Rumbling disturbs buried zombies.
                self.disturb_buried_zombies(boulder_x, boulder_y);
                if let Some(trap) = beyond_trap {
                    match self.boulder_enters_trap(object, trap, (boulder_x, boulder_y), costly) {
                        BoulderInTrap::Unaffected => {}
                        BoulderInTrap::Pushed => continue,
                        BoulderInTrap::Stopped => {
                            let more = self.object_kind_at(BOULDER, boulder_x, boulder_y);
                            return if more { -1 } else { 0 };
                        }
                    }
                }
                if self.boulder_hits_pool(object, beyond_x, beyond_y, true) {
                    continue;
                }
                // Relink at the top of the floor list so that the pile
                // order is kept when the level is restored.
                if Some(object) != self.level.floor_objects {
                    self.remove_object(object);
                    let (object_x, object_y) =
                        (self.objects.get(object).x, self.objects.get(object).y);
                    self.place_object(object, object_x, object_y);
                }
                self.push_command(boulder_x, boulder_y, beyond_x, beyond_y, object, costly);
            } else {
                self.cannot_push_message(object, boulder_x, boulder_y);
                return self.cannot_push(object, boulder_x, boulder_y);
            }
        }
        0
    }

    /// Whether `monster` is in the way of a boulder pushed onto trap `trap`.
    /// C: hack.c:moverock_core()
    fn monster_blocks_boulder(&self, monster: MonsterId, trap: Option<usize>) -> bool {
        let in_pit = self.monsters.get(monster).trapped
            && trap
                .is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
        !self.monster_type_of(monster).noncorporeal() && !in_pit
    }

    /// C: hack.c:moverock_core()
    fn report_monster_behind_boulder(
        &mut self,
        monster: MonsterId,
        boulder: crate::game::ObjectId,
        boulder_x: i16,
        boulder_y: i16,
        beyond_x: i16,
        beyond_y: i16,
    ) {
        if self.blind() {
            self.feel_location(boulder_x, boulder_y);
        }
        let what = self.object_name(boulder);
        let what = self.the(&what);
        let mut told = true;
        if self.can_spot_monster(monster) {
            let who = self.a_monster_name(monster);
            self.print_message(&format!("There's {who} on the other side."));
        } else {
            self.you_hear(&format!("a monster behind {what}."));
            told = !self.deaf();
            self.map_invisible(beyond_x, beyond_y);
        }
        if self.flags.verbose {
            let who = match self.hero.steed {
                Some(steed) => self.monster_name_your(steed),
                None => "you".to_owned(),
            };
            self.print_message(&if told {
                format!("Perhaps that's why {who} cannot move it.")
            } else {
                format!(
                    "{} cannot move {what}.",
                    crate::object::names::grammar::capitalized(who)
                )
            });
        }
    }

    /// Boulder `boulder`, pushed from `from`, enters trap `trap`; `costly` if
    /// it leaves a shop's floor.
    /// C: hack.c:moverock_core()
    /// C: hack.c:rock_disappear_msg()
    fn boulder_enters_trap(
        &mut self,
        boulder: crate::game::ObjectId,
        trap: usize,
        from: (i16, i16),
        costly: bool,
    ) -> BoulderInTrap {
        use crate::dungeon::mines_and_boulders::Launch;
        use crate::tables::ids::*;
        let crate::dungeon::level::Coord { x, y } = self.level.traps[trap].position;
        match i32::from(self.level.traps[trap].kind) {
            LANDMINE => {
                if self.rng.below(10) == 0 {
                    return BoulderInTrap::Unaffected;
                }
                self.extract_object(boulder);
                self.place_object(boulder, x, y);
                self.update_location(from.0, from.1);
                let bang = if !self.deaf() || !self.blind() {
                    "KAABLAMM!!"
                } else {
                    "Gadzooks"
                };
                let what = self.the_object_with_verb(boulder, Some("trigger"));
                let whose = if self.level.traps[trap].made_by_hero {
                    "your"
                } else {
                    "a"
                };
                self.print_message(&format!("{bang}!  {what} {whose} land mine."));
                self.blow_up_mine(trap);
                // If the boulder remains, it should fill the pit.
                let hero = self.hero.position;
                self.fill_pit(hero.x, hero.y);
                if self.vision.can_see_location(x, y) {
                    self.update_location(x, y);
                }
            }
            SPIKED_PIT | PIT => {
                self.extract_object(boulder);
                // To get the messages right, the pit is seen for now.
                if !self.blind() {
                    let seen = self.vision.vision_array(x, y) | crate::display::vision::IN_SIGHT;
                    self.vision.set_vision_array(x, y, seen);
                }
                if !self.floor_effects_with(boulder, x, y, "fall") {
                    self.place_object(boulder, x, y);
                }
                if self.monster_at_position(x, y).is_some() && !self.blind() {
                    self.update_location(x, y);
                }
            }
            kind @ (HOLE | TRAPDOOR) => {
                if self.blind() {
                    let what = self.object_name(boulder);
                    let what = self.the(&what);
                    self.print_message(&format!("Kerplunk!  You no longer feel {what}."));
                } else {
                    let (verb, into, hole) = if kind == TRAPDOOR {
                        ("trigger", "", "trap door")
                    } else {
                        ("fall", " into", "hole")
                    };
                    let what = self.the_object_with_verb(boulder, Some(verb));
                    let plugs = self.object_tense(boulder, "plug");
                    let surface = self.surface(x, y);
                    self.print_message(&format!(
                        "{what}{into} and {plugs} a {hole} in the {surface}!"
                    ));
                }
                self.delete_trap(trap);
                self.use_up_count(boulder, 1);
                self.bury_objects(x, y);
                let cell = self
                    .level
                    .cell_mut(crate::dungeon::level::Coord { x, y })
                    .expect("on the map");
                cell.door_flags &= !crate::dungeon::level::W_NONDIGGABLE;
                cell.can_dig = true;
                if self.vision.can_see_location(x, y) {
                    self.update_location(x, y);
                }
            }
            kind @ (LEVEL_TELEP | TELEP_TRAP) => {
                let here = self.hero.level;
                let mut depth = None;
                if kind == LEVEL_TELEP {
                    // If the trap doesn't work, skip the "disappears" message.
                    let to = self.random_teleport_level();
                    if to == self.topology.depth(here) {
                        self.push_command(from.0, from.1, x, y, boulder, costly);
                        return BoulderInTrap::Pushed;
                    }
                    depth = Some(to);
                }
                let what = self.object_name(boulder);
                let what = self.the(&what);
                if let Some(steed) = self.hero.steed {
                    let name = self.monster_name_your_upper(steed);
                    self.print_message(&format!(
                        "{name} pushes {what} and suddenly it disappears!"
                    ));
                } else {
                    self.you(&format!("push {what} and suddenly it disappears!"));
                }
                // C `next_boulder`, reset before moving it.
                self.objects.get_mut(boulder).corpse_species = 0;
                if let Some(depth) = depth {
                    if costly {
                        let peaceful = !self.level.traps[trap].seen;
                        self.steal_from_shop(boulder, x, y, peaceful, false);
                    }
                    self.extract_object(boulder);
                    self.add_to_migration(boulder);
                    let to = self.topology.get_level(here, depth);
                    let o = self.objects.get_mut(boulder);
                    (o.x, o.y) = (to.dungeon, to.level);
                    o.worn_mask = i64::from(crate::monster::items::MIGR_RANDOM);
                } else {
                    self.relocate_object(boulder);
                }
                self.see_trap(trap);
            }
            ROLLING_BOULDER_TRAP => {
                // The boulder continues until it reaches one of the trap's
                // launch spots or the edge of the map.
                let t = &self.level.traps[trap];
                let first = (t.launch.x, t.launch.y);
                let info = t.launch_info;
                let second = (
                    i16::from_le_bytes([info[0], info[1]]),
                    i16::from_le_bytes([info[2], info[3]]),
                );
                let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
                let mut to = (x, y);
                while crate::dungeon::teleport::is_on_map(to.0 + dx, to.1 + dy) {
                    to = (to.0 + dx, to.1 + dy);
                    if to == first || to == second {
                        break;
                    }
                }
                let what = self.the_object_with_verb(boulder, Some("suddenly roll"));
                self.print_message(&format!("{what} away from you!"));
                self.feel_trap(trap);
                let at = |(x, y)| crate::dungeon::level::Coord { x, y };
                self.roll_boulder(at(from), at(to), Launch::Known);
            }
            _ => return BoulderInTrap::Unaffected,
        }
        BoulderInTrap::Stopped
    }

    /// Moves the boulder `object` from (`boulder_x`, `boulder_y`) to (`beyond_x`, `beyond_y`).
    /// C: hack.c:dopush()
    fn push_command(
        &mut self,
        boulder_x: i16,
        boulder_y: i16,
        beyond_x: i16,
        beyond_y: i16,
        object: crate::game::ObjectId,
        costly: bool,
    ) {
        let o_id = self.objects.get(object).id;
        if o_id != self.loop_state.pushed_boulder_id {
            self.loop_state.boulder_push_time = self.moves + 1;
            self.loop_state.pushed_boulder_id = o_id;
        }
        let give_message = self.moves > self.loop_state.boulder_push_time + 2
            || self.moves < self.loop_state.boulder_push_time;
        let what = if give_message {
            let x = self.object_name(object);
            self.the(&x)
        } else {
            String::new()
        };
        let easy_push = self.monster_types[self.hero.current_species as usize].throws_rocks()
            || self.hero.steed.is_some();
        if let Some(steed) = self.hero.steed {
            if give_message {
                let name = self.monster_name_your_upper(steed);
                self.print_message(&format!("{name} moves {what}."));
            }
        } else if give_message {
            self.print_message(&format!(
                "With {} effort you move {what}.",
                if easy_push { "little" } else { "great" }
            ));
        }
        if !easy_push {
            self.exercise(crate::tables::ids::A_STR, true);
        }
        self.loop_state.boulder_push_time = self.moves;
        // Move the boulder after the message.
        if crate::display::glyph_is_invisible(
            self.level.memory[crate::dungeon::level::cell_index(beyond_x, beyond_y)].glyph,
        ) {
            self.unmap_object(beyond_x, beyond_y);
        }
        self.objects.get_mut(object).corpse_species = 0;
        self.move_object(object, beyond_x, beyond_y);
        if self.blind() {
            self.feel_location(beyond_x, beyond_y);
            self.feel_location(boulder_x, boulder_y);
        } else {
            self.update_location(boulder_x, boulder_y);
        }
        // Maybe adjust bill if boulder was pushed across shop boundary.
        let unpaid = self.objects.get(object).unpaid;
        let now_costly = self.is_costly_spot(beyond_x, beyond_y);
        if costly && !now_costly {
            // Pushing from inside shop to its boundary (or free spot).
            self.add_to_bill(object, false, false, false);
        } else if !unpaid {
            // Nobody's business.
        } else if !costly
            && now_costly
            && let Some(shopkeeper) = self.shopkeeper_of(self.shop_room_at(beyond_x, beyond_y))
            && self.bill_index(object, shopkeeper).is_some()
        {
            self.take_off_bill(object, shopkeeper);
        } else if let Some(shopkeeper) = self.owner_of(object, boulder_x, boulder_y)
            && !self
                .level
                .in_rooms(beyond_x, beyond_y, Some(RoomKind::Shop))
                .contains(&(self.shop_of(shopkeeper).shop_room as u8))
        {
            // Once the boulder is fully out of the shop, switch it to
            // stolen.
            self.steal_from_shop(object, boulder_x, boulder_y, true, false);
        }
    }

    /// C: hack.c:cannot_push_msg()
    fn cannot_push_message(
        &mut self,
        object: crate::game::ObjectId,
        boulder_x: i16,
        boulder_y: i16,
    ) {
        let x = self.object_name(object);
        let what = self.the(&x);
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name_your_upper(steed);
            self.print_message(&format!("{name} tries to move {what}, but cannot."));
        } else {
            self.you(&format!("try to move {what}, but in vain."));
        }
        if self.blind() {
            self.feel_location(boulder_x, boulder_y);
        }
    }

    /// The boulder won't move: maybe the hero can get past it anyway.
    /// C: hack.c:cannot_push()
    fn cannot_push(
        &mut self,
        object: crate::game::ObjectId,
        boulder_x: i16,
        boulder_y: i16,
    ) -> i32 {
        if self.monster_types[self.hero.current_species as usize].throws_rocks() {
            // Similar exception as when lifting one.
            let can_pick_up = !self.topology.in_sokoban(self.hero.level)
                && (self.inventory_count(false) < 52
                    || self.carrying(crate::tables::ids::BOULDER).is_none());
            let will_pick_up = can_pick_up
                && self.flags.autopickup
                && !self.action_context.no_pickup
                && self.autopickup_test_object(object);
            if let Some(steed) = self.hero.steed
                && self.hero.weapon_skills[crate::tables::ids::P_RIDING as usize].skill
                    < crate::tables::ids::P_BASIC.into()
            {
                let verb = if will_pick_up {
                    "pick up"
                } else {
                    "push aside"
                };
                let boulder = self.object_name(object);
                let boulder = self.the(&boulder);
                let steed = self.monster_name_your(steed);
                self.you(&format!(
                    "aren't skilled enough to {verb} {boulder} from {steed}."
                ));
                return 0;
            }
            let how = if will_pick_up {
                "easily pick it up"
            } else {
                "maneuver over it"
            };
            let could = if can_pick_up && !will_pick_up {
                " and could pick it up"
            } else {
                ""
            };
            self.print_message(&format!("However, you {how}{could}."));
            self.sokoban_guilt();
            return 0;
        }
        if self.could_move_onto_boulder(boulder_x, boulder_y) {
            self.print_message("However, you can squeeze yourself into a small opening.");
            self.sokoban_guilt();
            0
        } else {
            -1
        }
    }

    /// Breaking Sokoban's rules costs luck.
    /// C: trap.c:sokoban_guilt()
    pub(crate) fn sokoban_guilt(&mut self) {
        if self.topology.in_sokoban(self.hero.level) {
            self.hero.conduct.sokoban_cheats += 1;
            self.change_luck(-1);
        }
    }

    /// Revives Riders' corpses at (`x`, `y`) when a boulder would land on them,
    /// with `message`: whether any were.
    /// C: hack.c:revive_nasty()
    pub(crate) fn revive_nasty(&mut self, x: i16, y: i16, message: Option<&str>) -> bool {
        use crate::tables::ids::{CORPSE, PM_WIZARD_OF_YENDOR};
        let mut revived = false;
        let head = self.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
        for corpse in self.objects.next_here_chain(head) {
            let object = self.objects.get(corpse);
            let species = object.corpse_species;
            if object.kind != CORPSE
                || !(self.monster_types[species as usize].is_rider()
                    || species == i32::from(PM_WIZARD_OF_YENDOR))
            {
                continue;
            }
            // Move any living monster already at that location.
            if let Some(monster) = self.monster_at_position(x, y) {
                self.move_monster_aside(monster, x, y);
            }
            if let Some(message) = message {
                self.message_no_repeat(message);
            }
            revived = self.revive_corpse(corpse);
        }
        // This location might not be safe; if not, move revived monster.
        if revived
            && let Some(monster) = self.monster_at_position(x, y)
            && {
                let m = self.monsters.get(monster).clone();
                !self.good_position(x, y, Some(&m), 0)
            }
        {
            self.move_monster_aside(monster, x, y);
        }
        revived
    }

    /// `monster` goes from (`x`, `y`) to a place near it.
    fn move_monster_aside(&mut self, monster: MonsterId, x: i16, y: i16) {
        let species = self.monsters.get(monster).species;
        if let Some(at) = self.nearby_position(x, y, species) {
            self.relocate_monster_to(monster, at.x, at.y);
        }
    }

    /// Moves object `object` on the floor to (`old_x`, `old_y`).
    /// C: hack.c:movobj()
    pub fn move_object(&mut self, object: crate::game::ObjectId, old_x: i16, old_y: i16) {
        self.remove_object(object);
        let (x, y) = (self.objects.get(object).x, self.objects.get(object).y);
        self.maybe_unhide_at(x, y);
        self.update_location(x, y);
        self.place_object(object, old_x, old_y);
        self.update_location(old_x, old_y);
    }
}

/// Keeps the effects of arriving at a spot from coming about twice.
/// C: hack.c:spoteffects(), its static variables
#[derive(Clone, Copy, Debug, Default)]
pub struct ArrivalGuard {
    depth: i32,
    at: crate::dungeon::level::Coord,
    terrain: Option<Terrain>,
    /// The kind of the trap that is going off.
    trap: Option<u8>,
}

/// Modes of `find_travel_path()`.
/// C: TRAVP_TRAVEL, TRAVP_GUESS, TRAVP_VALID
const TRAVP_TRAVEL: i32 = 0;
const TRAVP_GUESS: i32 = 1;
const TRAVP_VALID: i32 = 2;

/// The order travel tries directions in.
/// C: dirs_ord[]
const DIRS_ORD: [usize; 8] = [0, 2, 4, 6, 1, 3, 5, 7];

impl Game {
    /// Whether the hero could stand at (`x`, `y`), or fly over it if
    /// `over_liquid`.
    /// C: teleport.c:goodpos(), for the hero.
    pub(crate) fn hero_good_position(&mut self, x: i16, y: i16, over_liquid: bool) -> bool {
        if !crate::dungeon::teleport::is_on_map(x, y) {
            return false;
        }
        if self.monster_at_position(x, y).is_some() {
            return false;
        }
        let you = self.monster_types[self.hero.current_species as usize];
        let hero_level = self.hero.level;
        if self.is_pool(x, y) && !over_liquid {
            return self.swimming()
                || self.hero_amphibious()
                || (!self.topology.is_named(hero_level, "water")
                    && !self.is_water_wall(x, y)
                    && (self.levitation() || self.flying() || self.water_walking()));
        } else if you.symbol == crate::tables::ids::S_EEL && self.rng.below(13) != 0 && !over_liquid
        {
            return false;
        } else if self.is_lava(x, y) && !over_liquid {
            let fire = self.hero.properties[crate::tables::ids::FIRE_RES];
            return self.levitation()
                || self.flying()
                || ((fire.intrinsic != 0 || fire.extrinsic != 0)
                    && self.water_walking()
                    && self
                        .worn
                        .boots
                        .is_some_and(|o| self.objects.get(o).erosion_proof))
                || (self.hero_polymorphed() && you.likes_lava());
        }
        if you.passes_walls() && self.may_pass_wall(x, y) {
            return true;
        }
        if you.amorphous() && self.closed_door(x, y) {
            return true;
        }
        let liquid = self.is_pool(x, y) || self.is_lava(x, y);
        if !self.accessible(x, y) && !(over_liquid && liquid) {
            return false;
        }
        // Boulders block most creatures.
        !(self.object_kind_at(crate::tables::ids::BOULDER, x, y) && !you.throws_rocks())
    }

    /// Whether the hero may step diagonally (or straight) to (`x`, `y`)
    /// next to it, for travel.
    /// C: hack.c:crawl_destination()
    pub(crate) fn crawl_destination(&mut self, x: i16, y: i16) -> bool {
        if !self.hero_good_position(x, y, false) {
            return false;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        // Orthogonal movement is unrestricted when the spot is fine.
        if x == hero_x || y == hero_y {
            return true;
        }
        if self.hero.current_species == crate::tables::ids::PM_GRID_BUG {
            return false;
        }
        if self.hero_passes_walls() {
            return true;
        }
        if self.terrain_at(x, y) == Terrain::Door
            && (!self.doorless_door(x, y) || self.block_door(x, y))
        {
            return false;
        }
        let you = self.hero.current_species;
        !(self.bad_rock(you, hero_x, y)
            && self.bad_rock(you, x, hero_y)
            && self.hero_cant_squeeze_through() != 0)
    }

    /// Finds the first step of a shortest path from the hero to the
    /// travel destination (`u.tx`, `u.ty`), searching back from the
    /// destination; with `TRAVP_GUESS`, toward the closest spot the hero
    /// knows of. True if a path was found.
    /// C: hack.c:findtravelpath()
    fn find_travel_path(&mut self, mode: i32) -> bool {
        use crate::dungeon::level::{COLNO, ROWNO};
        if self.loop_state.travel_map.is_none() {
            self.loop_state.travel_map = Some(vec![false; COLNO * ROWNO]);
        }
        let (here_x, here_y) = (self.hero.position.x, self.hero.position.y);
        let (travel_x, travel_y) = (self.hero.travel_x, self.hero.travel_y);
        // Travel to a reachable spot next to the hero uses normal moves.
        if (mode == TRAVP_TRAVEL || mode == TRAVP_VALID)
            && self.action_context.travel_first_step
            && crate::support::util::distance_squared(here_x, here_y, travel_x, travel_y) <= 2
            && self.crawl_destination(travel_x, travel_y)
        {
            self.end_running(false);
            if self.test_move(
                here_x,
                here_y,
                travel_x - here_x,
                travel_y - here_y,
                TEST_MOVE,
            ) {
                if mode == TRAVP_TRAVEL {
                    self.hero.dx = i32::from(travel_x - here_x);
                    self.hero.dy = i32::from(travel_y - here_y);
                    self.set_multi_turn(0);
                    self.instance_flags.travel_destination =
                        crate::dungeon::level::Coord { x: 0, y: 0 };
                }
                return true;
            }
            if mode == TRAVP_TRAVEL {
                self.action_context.run_mode = 8;
            }
        }
        if travel_x == here_x && travel_y == here_y {
            // found:
            self.hero.dx = 0;
            self.hero.dy = 0;
            self.set_multi_turn(0);
            return false;
        }
        let mut mode = mode;
        // Guessing first finds the "obvious" goal: the known spot nearest
        // the target.
        let (mut target_x, mut target_y, mut hero_x, mut hero_y) =
            if mode == TRAVP_GUESS || mode == TRAVP_VALID {
                (here_x, here_y, travel_x, travel_y)
            } else {
                (travel_x, travel_y, here_x, here_y)
            };
        let index = |x: i16, y: i16| x as usize * ROWNO + y as usize;
        let mut travel = vec![0i32; COLNO * ROWNO];
        loop {
            // noguess:
            travel.iter_mut().for_each(|t| *t = 0);
            let mut steps: [Vec<(i16, i16)>; 2] = [vec![(target_x, target_y)], Vec::new()];
            let mut set = 0;
            let mut radius = 1;
            while !steps[set].is_empty() {
                let mut next = Vec::new();
                let current = std::mem::take(&mut steps[set]);
                for &(x, y) in &current {
                    let direction_count =
                        if self.hero.current_species == crate::tables::ids::PM_GRID_BUG {
                            4
                        } else {
                            8
                        };
                    let mut already_repeated = false;
                    for &d in DIRS_ORD.iter().take(direction_count) {
                        let next_x = x + i16::from(crate::command::XDIR[d]);
                        let next_y = y + i16::from(crate::command::YDIR[d]);
                        // Guessing leaves out spots that would never be
                        // picked as a guess, so travel doesn't dither.
                        if !crate::dungeon::teleport::is_on_map(next_x, next_y)
                            || (mode == TRAVP_GUESS && !self.vision.could_see(next_x, next_y))
                        {
                            continue;
                        }
                        if (!self.hero_passes_walls() && self.closed_door(x, y))
                            || (self.object_kind_at(crate::tables::ids::BOULDER, x, y)
                                && !self.could_move_onto_boulder(x, y))
                            || self.test_move(x, y, next_x - x, next_y - y, TEST_TRAP)
                        {
                            // Closed doors and boulders usually delay, so
                            // prefer another path.
                            if travel[index(x, y)] > radius - 3 {
                                if !already_repeated {
                                    next.push((x, y));
                                    already_repeated = true;
                                }
                                continue;
                            }
                        }
                        if self.test_move(x, y, next_x - x, next_y - y, TEST_TRAV)
                            && (self.level.seen_angles_at(crate::dungeon::level::Coord {
                                x: next_x,
                                y: next_y,
                            }) != 0
                                || (!self.blind() && self.vision.could_see(next_x, next_y)))
                        {
                            if next_x == hero_x && next_y == hero_y {
                                if mode == TRAVP_TRAVEL || mode == TRAVP_VALID {
                                    let visited = self
                                        .loop_state
                                        .travel_map
                                        .as_ref()
                                        .is_some_and(|m| m[index(x, y)]);
                                    self.hero.dx = i32::from(x - hero_x);
                                    self.hero.dy = i32::from(y - hero_y);
                                    if mode == TRAVP_TRAVEL
                                        && ((x == self.hero.travel_x && y == self.hero.travel_y)
                                            || visited)
                                    {
                                        self.set_multi_turn(0);
                                        // Reset run so domove's run checks
                                        // work.
                                        self.action_context.run_mode = 8;
                                        if visited {
                                            self.you("stop, unsure which way to go.");
                                        } else {
                                            self.instance_flags.travel_destination =
                                                crate::dungeon::level::Coord { x: 0, y: 0 };
                                        }
                                    }
                                    let (path_x, path_y) =
                                        (self.hero.position.x, self.hero.position.y);
                                    if let Some(map) = self.loop_state.travel_map.as_mut() {
                                        map[index(path_x, path_y)] = true;
                                    }
                                    return true;
                                }
                            } else if travel[index(next_x, next_y)] == 0 {
                                next.push((next_x, next_y));
                                travel[index(next_x, next_y)] = radius;
                            }
                        }
                    }
                }
                steps[1 - set] = next;
                set = 1 - set;
                radius += 1;
            }
            // Guessing: go to the best spot in the travel matrix.
            if mode == TRAVP_GUESS {
                let (mut path_x, mut path_y) = (target_x, target_y);
                let mut distance =
                    crate::support::util::chebyshev_distance(hero_x, hero_y, target_x, target_y);
                let mut best_distance =
                    crate::support::util::distance_squared(hero_x, hero_y, target_x, target_y);
                let mut previous_travel = (COLNO * ROWNO) as i32;
                for candidate_x in 1..COLNO as i16 {
                    for candidate_y in 0..ROWNO as i16 {
                        let travel_distance = travel[index(candidate_x, candidate_y)];
                        if self.vision.could_see(candidate_x, candidate_y) && travel_distance > 0 {
                            let next_distance = crate::support::util::chebyshev_distance(
                                hero_x,
                                hero_y,
                                candidate_x,
                                candidate_y,
                            );
                            if next_distance == distance && travel_distance < previous_travel {
                                let new_distance = crate::support::util::distance_squared(
                                    hero_x,
                                    hero_y,
                                    candidate_x,
                                    candidate_y,
                                );
                                if new_distance < best_distance {
                                    // Prefer a non-zigzag path.
                                    path_x = candidate_x;
                                    path_y = candidate_y;
                                    best_distance = new_distance;
                                    previous_travel = travel_distance;
                                }
                            } else if next_distance < distance {
                                path_x = candidate_x;
                                path_y = candidate_y;
                                distance = next_distance;
                                best_distance = crate::support::util::distance_squared(
                                    hero_x,
                                    hero_y,
                                    candidate_x,
                                    candidate_y,
                                );
                                previous_travel = travel_distance;
                            }
                        }
                    }
                }
                if self.hero_at(path_x, path_y) {
                    // No guesses: just go in the general direction.
                    let (current_x, current_y) = (self.hero.position.x, self.hero.position.y);
                    self.hero.dx = i32::from((self.hero.travel_x - current_x).signum());
                    self.hero.dy = i32::from((self.hero.travel_y - current_y).signum());
                    let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
                    if self.test_move(current_x, current_y, dx, dy, TEST_MOVE) {
                        if let Some(map) = self.loop_state.travel_map.as_mut() {
                            map[index(current_x, current_y)] = true;
                        }
                        return true;
                    }
                    // found:
                    self.hero.dx = 0;
                    self.hero.dy = 0;
                    self.set_multi_turn(0);
                    return false;
                }
                target_x = path_x;
                target_y = path_y;
                hero_x = self.hero.position.x;
                hero_y = self.hero.position.y;
                mode = TRAVP_TRAVEL;
                continue;
            }
            return false;
        }
    }

    /// Whether travel could reach (`x`, `y`).
    /// C: hack.c:is_valid_travelpt()
    pub fn is_valid_travel_point(&mut self, x: i16, y: i16) -> bool {
        let (target_x, target_y) = (self.hero.travel_x, self.hero.travel_y);
        let glyph = self.glyph_at(x, y);
        if self.hero_at(x, y) {
            return true;
        }
        if crate::dungeon::teleport::is_on_map(x, y)
            && crate::display::glyph_is_map_symbol(glyph)
            && crate::display::glyph_map_symbol(glyph) == crate::tables::ids::S_stone
            && self
                .level
                .seen_angles_at(crate::dungeon::level::Coord { x, y })
                == 0
        {
            return false;
        }
        self.hero.travel_x = x;
        self.hero.travel_y = y;
        let result = self.find_travel_path(TRAVP_VALID);
        self.hero.travel_x = target_x;
        self.hero.travel_y = target_y;
        result
    }
}

impl Game {
    /// Whether option `paranoid_confirmation` has `bit`, one of `PARANOID_*`.
    pub(crate) fn is_careful(&self, bit: u32) -> bool {
        self.flags.paranoia_bits & bit != 0
    }

    /// Asks a question, which the player has to answer in full if option
    /// `paranoid_confirmation` has `bit`.
    /// C: cmd.c:paranoid_query()
    pub(crate) fn ask_if(&mut self, bit: u32, question: &str) -> bool {
        self.ask_carefully(self.is_careful(bit), question)
    }

    /// Asks a question, which the player has to answer in full if `careful`.
    /// C: cmd.c:paranoid_query()
    pub(crate) fn ask_carefully(&mut self, careful: bool, question: &str) -> bool {
        self.ask_or_quit(careful, question, false) == b'y'
    }

    /// Asks a question, which the player has to answer in full if `careful`:
    /// `y`, `n` or, with `can_quit`, `q`.
    /// C: cmd.c:paranoid_ynq()
    pub(crate) fn ask_or_quit(&mut self, careful: bool, question: &str, can_quit: bool) -> u8 {
        use crate::interface::window_helpers::QBUFSZ;
        if !careful {
            let choices = if can_quit { "ynq" } else { "yn" };
            let answer = self.ask_yes_no(question, choices, b'n', false);
            return if answer == b'y' || (answer == b'q' && can_quit) {
                answer
            } else {
                b'n'
            };
        }
        // Then "no" has to be in full as well.
        let insists = self.is_careful(crate::flags::PARANOID_CONFIRM);
        let answers = match (insists, can_quit) {
            (true, true) => "[yes|no|quit]",
            (true, false) => "[yes|no]",
            (false, true) => "[yes|n|q] (n)",
            (false, false) => "[yes|n] (n)",
        };
        let mut question = question.to_owned();
        let mut start = "";
        for _ in 0..6 {
            let used = start.len() + 1 + answers.len();
            if question.len() + used > QBUFSZ - 1 {
                let end = question.floor_char_boundary(QBUFSZ - 1 - used - 4);
                question.truncate(end);
                question.push_str("...?");
            }
            let answer = self.ask_line(&format!("{start}{question} {answers}"));
            let answer = crate::support::util::collapse_spaces(answer.as_ref());
            if answer.eq_ignore_ascii_case(b"yes") {
                return b'y';
            }
            if answer.eq_ignore_ascii_case(b"quit") || answer.first() == Some(&0x1b) {
                return if can_quit { b'q' } else { b'n' };
            }
            if !insists || answer.eq_ignore_ascii_case(b"no") {
                break;
            }
            start = "\"Yes\" or \"No\": ";
        }
        b'n'
    }
}

impl Game {
    /// Attacks (`x`, `y`) where no monster is: with the `F` prefix, or
    /// moving onto a remembered unseen monster. False if neither applies.
    /// C: hack.c:domove_fight_empty()
    fn move_fight_empty(&mut self, x: i16, y: i16) -> bool {
        use crate::tables::ids::{BOULDER, STATUE};
        let off_edge = !crate::dungeon::teleport::is_on_map(x, y);
        let glyph = if off_edge {
            crate::display::GLYPH_UNEXPLORED
        } else {
            self.glyph_at(x, y)
        };
        let invisible = crate::display::glyph_is_invisible(glyph);
        let remembered = !off_edge && invisible && self.monster_at_position(x, y).is_none();
        if !self.action_context.force_fight && !(remembered && !self.action_context.no_pickup) {
            return false;
        }
        let form = self.monster_types[self.hero.current_species as usize];
        let explosion = form
            .attacks
            .iter()
            .find(|a| i32::from(a.kind) == crate::tables::ids::AT_EXPL)
            .filter(|_| self.hero_polymorphed());
        let mut boulder = None;
        let solid;
        let target;
        if off_edge {
            solid = true;
            target = "an unknown obstacle".to_owned();
        } else {
            solid = !self.accessible(x, y) || self.terrain_at(x, y).is_furniture();
            let at = |g: &Self, object_type: i16| {
                let head =
                    g.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
                g.objects
                    .next_here_chain(head)
                    .into_iter()
                    .find(|&o| g.objects.get(o).kind == object_type)
            };
            let underwater = self.underwater();
            if !underwater {
                boulder = at(self, BOULDER);
                if crate::command::look::glyph_is_statue(glyph)
                    || (self.hallucination() && crate::display::glyph_is_monster(glyph))
                {
                    boulder = at(self, STATUE);
                }
            }
            // Force fight at a boulder, statue, wall or door while wielding a
            // pick: start digging.
            if !underwater
                && self.action_context.force_fight
                && let Some(tool) = self.worn.weapon
                && self.can_dig_at(tool, x, y)
                && !crate::display::glyph_is_invisible(glyph)
                && !crate::display::glyph_is_monster(glyph)
            {
                self.use_digging_tool(tool);
                return true;
            }
            // The spot is about to be known empty: forget an 'I' there.
            self.unmap_object(x, y);
            if let Some(b) = boulder {
                self.map_object(b, true);
            }
            self.update_location(x, y);
            let terrain = self.terrain_at(x, y);
            target = if let Some(b) = boulder {
                self.a_simple_object_name(b)
            } else if underwater && !self.is_pool(x, y) {
                if self.is_water_plane(self.hero.level) && terrain == Terrain::Air {
                    "an air bubble".to_owned()
                } else {
                    "nothing".to_owned()
                }
            } else if solid {
                if self
                    .level
                    .seen_angles_at(crate::dungeon::level::Coord { x, y })
                    != 0
                    || terrain <= Terrain::DrawbridgeWall
                    || matches!(terrain, Terrain::SecretDoor | Terrain::SecretCorridor)
                {
                    let symbol = crate::display::glyph_map_symbol(self.back_to_glyph(x, y));
                    let name = crate::tables::DEFSYMS[symbol as usize]
                        .explanation
                        .unwrap_or_default();
                    self.the(name)
                } else {
                    "an unknown obstacle".to_owned()
                }
            } else {
                "thin air".to_owned()
            };
        }
        let how = match (boulder.is_some() || solid, explosion) {
            (false, _) => "",
            (true, None) => "harmlessly ",
            (true, Some(_)) => "futilely ",
        };
        let attack = if explosion.is_some() {
            "explode at"
        } else {
            "attack"
        };
        self.you(&format!("{how}{attack} {target}."));
        self.set_multi_turn(0);
        if let Some(explosion) = explosion {
            // No monster has been attacked.
            let hero = self.hero.position;
            self.wake_monsters_near(hero.x, hero.y, 7 * 7);
            self.hero_form_explodes(None, explosion);
            self.hero.polymorph_hit_points = -1; // Dead in the current form.
            self.return_to_own_form();
        }
        true
    }
}

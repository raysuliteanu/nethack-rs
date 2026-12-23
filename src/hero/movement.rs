// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from hack.c, monmove.c, pickup.c, shk.c and
// cmd.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The hero's position and load (`hack.c`), and what arriving at a spot
//! does (`pickup.c`'s autopickup); moving, running and travel.
//!
//! C: hack.c

use crate::dungeon::level::{ROOM_OFFSET, RoomKind, Terrain};
use crate::game::{Game, MonsterId};

pub(crate) mod arrival;
mod boulders;
mod move_checks;
mod steps;
mod travel;

/// The hero's load, from none to too much to move.
/// C: UNENCUMBERED, OVERLOADED
pub(crate) const UNENCUMBERED: i32 = 0;
pub(crate) const SLT_ENCUMBER: i32 = 1;
pub(crate) const MOD_ENCUMBER: i32 = 2;
pub(crate) const HVY_ENCUMBER: i32 = 3;
pub(crate) const EXT_ENCUMBER: i32 = 4;
const OVERLOADED: i32 = 5;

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
    fn move_update(&mut self, new_level: bool) {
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
    pub(crate) fn check_special_room(&mut self, new_level: bool) {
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
    pub(crate) fn calculate_capacity(&mut self, extra_weight: i32) -> i32 {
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
    pub(crate) fn near_capacity(&mut self) -> i32 {
        self.calculate_capacity(0)
    }

    /// Notes a change in the hero's load.
    /// C: pickup.c:encumber_msg()
    pub(crate) fn encumbrance_message(&mut self) {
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
pub(crate) const DOMOVE_WALK: i64 = 0x01;
pub(crate) const DOMOVE_RUSH: i64 = 0x02;

/// Modes of `test_move()`.
/// C: DO_MOVE, TEST_MOVE, TEST_TRAV, TEST_TRAP
const DO_MOVE: i32 = 0;
pub(crate) const TEST_MOVE: i32 = 1;
const TEST_TRAV: i32 = 2;
const TEST_TRAP: i32 = 3;

/// Door states.
/// C: D_NODOOR, D_BROKEN, D_ISOPEN, D_CLOSED
const D_NODOOR: u8 = 0;
const D_BROKEN: u8 = 1;

impl Game {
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

    /// Whether a shopkeeper blocks the hero leaving diagonally through
    /// the shop door at (`x`, `y`).
    /// C: shk.c:block_door()
    fn block_door(&mut self, x: i16, y: i16) -> bool {
        self.shopkeeper_blocks_door(x, y)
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

/// Modes of `find_travel_path()`.
/// C: TRAVP_TRAVEL, TRAVP_GUESS, TRAVP_VALID
const TRAVP_TRAVEL: i32 = 0;
const TRAVP_GUESS: i32 = 1;
const TRAVP_VALID: i32 = 2;

/// The order travel tries directions in.
/// C: dirs_ord[]
const DIRS_ORD: [usize; 8] = [0, 2, 4, 6, 1, 3, 5, 7];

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

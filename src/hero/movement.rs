// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from hack.c, trap.c, monmove.c, pickup.c,
// shk.c and cmd.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The hero's position and load (`hack.c`), and what arriving at a spot
//! does (`pickup.c`'s autopickup); moving, running and travel.
//!
//! C: hack.c
//! C: trap.c

use crate::dungeon::level::{Level, ROOM_OFFSET, RoomKind, Terrain};
use crate::flags::Flags;
use crate::game::Hero;
use crate::game::{Game, MonsterId};
use crate::game_loop::AfterMove;
use crate::monster::MonsterStore;
use crate::monster::traits::Creature;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::A_CON;
use nethack_data::tables::ids::BOULDER;
use nethack_data::tables::ids::COIN_CLASS;
use nethack_data::tables::ids::FLYING;
use nethack_data::tables::ids::LEVITATION;
use nethack_data::tables::ids::MZ_HUMAN;
use nethack_data::tables::ids::PIT;
use nethack_data::tables::ids::S_NYMPH;
use nethack_data::tables::ids::STATUE_TRAP;
use nethack_data::tables::ids::W_ARMF;
use nethack_data::tables::ids::W_RINGL;
use nethack_data::tables::ids::W_RINGR;
use nethack_data::tables::ids::W_SADDLE;
use nethack_data::tables::ids::WOUNDED_LEGS;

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
pub(crate) const OVERLOADED: i32 = 5;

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
        use crate::monster::names::{Article, NameSuppression, SUPPRESS_SADDLE};
        let state = self.options.accessibility;
        if !state.monster_notices || state.notices_blocked != 0 {
            return;
        }
        let spots = self.can_spot_monster(monster);
        let m = self.monsters.get(monster);
        let species = self.catalog.monster_types[m.species.index()];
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
        let (x, y) = (m.position.x, m.position.y);
        let has_name = self.monsters.monster_has_given_name(monster);
        let is_tame = m.tameness != 0;
        let is_peaceful = m.peaceful && !is_tame;
        let article = if is_tame && !self.hero.hallucination() {
            Article::Your
        } else if !has_name && !species.type_is_proper_name() {
            Article::A
        } else {
            Article::None
        };
        self.monsters.get_mut(monster).spotted = true;
        self.interface.set_message_location(x, y);
        let verb = if self.can_see_monster(monster) {
            "see"
        } else {
            "notice"
        };
        let adjective = is_peaceful.then_some("peaceful");
        let suppress = if has_name {
            SUPPRESS_SADDLE
        } else {
            NameSuppression::empty()
        };
        let name = self.monster_name_with(monster, article, adjective, suppress, false);
        self.you(&format!("{verb} {name}."));
    }

    /// Tells of all monsters that the hero newly notices, the nearest first, and
    /// with `resets` forgets those out of sight.
    /// C: hack.c:notice_all_mons()
    /// C: hack.c:notice_mons_cmp()
    pub(crate) fn notice_all_monsters(&mut self, resets: bool) {
        let state = self.options.accessibility;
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
        nethack_data::support::c_qsort::c_qsort(
            &mut spotted,
            size_of::<usize>(),
            |&one, &other| {
                let distance = |monster| {
                    let m = self.monsters.get(monster);
                    self.hero.distance_to(m.position.x, m.position.y)
                };
                distance(one) - distance(other)
            },
        );
        for monster in spotted {
            self.notice_monster(monster);
        }
    }

    /// Tells that `monster`, which the hero has noticed, moved from (`old_x`,
    /// `old_y`), if option `mon_movement` is on.
    /// C: monmove.c:msg_mon_movement()
    pub(crate) fn report_monster_movement(&mut self, monster: MonsterId, old_x: i16, old_y: i16) {
        use nethack_data::tables::ids::BOLT_LIM;
        if !self.options.accessibility.monster_movement
            || !self.can_spot_monster(monster)
            || !self.monsters.get(monster).spotted
        {
            return;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let distance = self.hero.distance_to(x, y);
        let is_closer = distance <= self.hero.distance_to(old_x, old_y);
        let how = if distance < 3 {
            " next to you"
        } else if distance > BOLT_LIM * BOLT_LIM {
            " in the distance"
        } else if is_closer {
            " closer"
        } else {
            " further away"
        };
        let verb = self.catalog.monster_types[m.species.index()].locomotion("move");
        let verb = crate::object::names::grammar::verb_tense(None, verb);
        let name = self.monster_name_upper(monster);
        self.interface.set_message_location(x, y);
        self.print_message(&format!("{name} {verb}{how}."));
    }

    /// Updates the rooms the hero is in and reacts to entering one: shops,
    /// special rooms and Minetown. Entering an ordinary or themed room
    /// does nothing; the rest says something, which needs messages
    /// (Phase 5.5.6), and panics until then.
    /// C: hack.c:check_special_room()
    pub(crate) fn check_special_room(&mut self, new_level: bool) {
        self.hero.move_update(&self.level, new_level);
        if self.hero.previous_shops[0] != 0 {
            let left = room_chars(&self.hero.left_shops).to_vec();
            self.hero_left_shop(&left, new_level);
        }
        // The rest only happens on entering; C checks `u.ushops_entered` here.
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if self.level.has_town
            && !self.context.action.achievements.minetown_reached
            && self.topology.in_mines(self.hero.level)
            && self.level.in_town(nethack_data::support::coord::Coord {
                x: hero_x,
                y: hero_y,
            })
        {
            /// C: ACH_TOWN
            const ACHIEVEMENT_MINETOWN: i8 = 16;
            self.record_achievement(ACHIEVEMENT_MINETOWN);
            self.context.action.achievements.minetown_reached = true;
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
                    let msg = if self.hero.blind() {
                        "It feels rather humid down here."
                    } else {
                        "It looks rather muddy down here."
                    };
                    self.print_message(msg);
                }
                RoomKind::Court => {
                    // Samuel's quest home has a throne room with none.
                    let throne = if self.level.furniture_present(Terrain::Throne, room_number) {
                        " throne"
                    } else {
                        ""
                    };
                    self.you(&format!("enter an opulent{throne} room!"));
                }
                RoomKind::Leprehall => self.you("enter a leprechaun hall!"),
                RoomKind::Morgue => {
                    let now =
                        nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now);
                    if nethack_data::support::calendar::midnight(&now) {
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
                    use nethack_data::tables::ids::{
                        PM_CAPTAIN, PM_LIEUTENANT, PM_SERGEANT, PM_SOLDIER,
                    };
                    let manned = [PM_SOLDIER, PM_SERGEANT, PM_LIEUTENANT, PM_CAPTAIN]
                        .iter()
                        .any(|&s| {
                            self.monsters
                                .monster_of_type_in_room(&self.level, s, room_number)
                                .is_some()
                        });
                    self.you(if manned {
                        "enter a military barracks!"
                    } else {
                        "enter an abandoned barracks."
                    });
                }
                RoomKind::Delphi => {
                    if let Some(oracle) = self.monsters.monster_of_type_in_room(
                        &self.level,
                        nethack_data::tables::ids::PM_ORACLE,
                        room_number,
                    ) {
                        let name = self.hero_extras.player_name.clone();
                        let welcome = if self.monsters.get(oracle).peaceful {
                            let hello = self.hero_extras.hello(&self.monsters, None);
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
            if self.level.search_special(Some(room_kind)).is_none() {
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
                            .cell(m.position)
                            .map_or(true, |cell| usize::from(cell.room_no) != room_number)
                    {
                        continue;
                    }
                    if !self.hero.stealth() && self.rng.below(3) == 0 {
                        self.wake_message(monster, false);
                        self.monsters.get_mut(monster).sleeping = false;
                    }
                }
            }
        }
    }

    /// The hero's load level, from `UNENCUMBERED` to `OVERLOADED`, with
    /// `extra_weight` more carried.
    /// C: hack.c:calc_capacity()
    pub(crate) fn calculate_capacity(&mut self, extra_weight: i32) -> i32 {
        let weight = self.inventory_weight() + extra_weight;
        if weight <= 0 {
            return UNENCUMBERED;
        }
        if self.hero_extras.weight_capacity <= 1 {
            return OVERLOADED;
        }
        // In 64 bits: a damaged save file can hold a load whose double does
        // not fit C's int, where C's result is undefined.
        let cap = i64::from(weight) * 2 / i64::from(self.hero_extras.weight_capacity) + 1;
        cap.min(i64::from(OVERLOADED)) as i32
    }

    /// C: hack.c:near_capacity()
    pub(crate) fn near_capacity(&mut self) -> i32 {
        self.calculate_capacity(0)
    }

    /// Notes a change in the hero's load.
    /// C: pickup.c:encumber_msg()
    pub(crate) fn encumbrance_message(&mut self) {
        let new_load = self.near_capacity();
        if self.hero_extras.last_encumbrance < new_load {
            match new_load {
                1 => self.your("movements are slowed slightly because of your load."),
                2 => self.you("rebalance your load.  Movement is difficult."),
                3 => {
                    let verb = self.catalog.monster_types[self.hero.current_species.index()]
                        .stagger("stagger");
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
            self.display.state.update_status = true;
        } else if self.hero_extras.last_encumbrance > new_load {
            match new_load {
                0 => self.your("movements are now unencumbered."),
                1 => self.your("movements are only slowed slightly by your load."),
                2 => self.you("rebalance your load.  Movement is still difficult."),
                3 => {
                    let verb = self.catalog.monster_types[self.hero.current_species.index()]
                        .stagger("stagger");
                    self.you(&format!(
                        "{verb} under your load.  Movement is still very hard."
                    ));
                }
                _ => {}
            }
            self.display.state.update_status = true;
        }
        self.hero_extras.last_encumbrance = new_load;
    }
}

impl MonsterStore {
    /// The monster of type `species` in room `room_number`, if any.
    /// C: hack.c:monstinroom()
    fn monster_of_type_in_room(
        &self,
        level: &Level,
        species: Species,
        room_number: usize,
    ) -> Option<MonsterId> {
        let wanted = room_number as u8 + ROOM_OFFSET;
        self.monster_chain(level.monsters)
            .into_iter()
            .find(|&monster| {
                let m = self.get(monster);
                !m.is_dead()
                    && m.species == species
                    && level
                        .in_rooms(m.position.x, m.position.y, None)
                        .contains(&wanted)
            })
    }
}

impl Hero {
    /// Records which rooms and shops the hero is in, has just entered and
    /// has just left; `new_level` clears them for a new level.
    /// C: hack.c:move_update()
    fn move_update(&mut self, level: &Level, new_level: bool) {
        self.previous_rooms = self.rooms;
        self.previous_shops = self.shops;
        if new_level {
            self.rooms = [0; 5];
            self.entered_rooms = [0; 5];
            self.shops = [0; 5];
            self.entered_shops = [0; 5];
            self.left_shops = self.previous_shops;
            return;
        }
        let (hero_x, hero_y) = (self.position.x, self.position.y);
        let hero_rooms = level.in_rooms(hero_x, hero_y, None);
        let previous_rooms = self.previous_rooms;
        let previous_shops = self.previous_shops;
        let (mut entered, mut shops, mut shops_entered) = (Vec::new(), Vec::new(), Vec::new());
        for &c in &hero_rooms {
            if !room_chars(&previous_rooms).contains(&c) {
                entered.push(c);
            }
            let is_shop = level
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
        self.rooms = to_room_string(&hero_rooms);
        self.entered_rooms = to_room_string(&entered);
        self.shops = to_room_string(&shops);
        self.entered_shops = to_room_string(&shops_entered);
        self.left_shops = to_room_string(&left);
    }
}

impl Level {
    /// Whether room `room_number` has terrain `furniture`.
    /// C: hack.c:furniture_present()
    fn furniture_present(&self, furniture: Terrain, room_number: usize) -> bool {
        let Some(room) = self.room_by_c_index(room_number) else {
            return false;
        };
        (room.low_y..=room.high_y).any(|y| {
            (room.low_x..=room.high_x).any(|x| {
                self.terrain_at(x, y) == furniture
                    && (!room.irregular
                        || self
                            .cell(nethack_data::support::coord::Coord { x, y })
                            .is_ok_and(|c| {
                                !c.edge
                                    && usize::from(c.room_no)
                                        == room_number + usize::from(ROOM_OFFSET)
                            }))
            })
        })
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

impl Game {
    /// Whether the hero could step onto the boulders at (`boulder_x`, `boulder_y`).
    /// C: hack.c:could_move_onto_boulder()
    /// C macro: hack.c:squeezeablylightinvent()
    fn could_move_onto_boulder(&mut self, boulder_x: i16, boulder_y: i16) -> bool {
        if self.hero.passes_walls() {
            return true;
        }
        if self.hero.steed.is_some() {
            return false;
        }
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        if you.throws_rocks() {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            return self.hero.dx == 0
                || self.hero.dy == 0
                || !(self.level.terrain_at(hero_x, boulder_y).is_obstructed()
                    && self.level.terrain_at(boulder_x, hero_y).is_obstructed());
        }
        if you.is_very_small() {
            return true;
        }
        self.hero_extras.inventory.is_none() || self.inventory_weight() <= -WT_SQUEEZABLE_INV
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
        if self.hero.passes_walls() {
            return 0;
        }
        let monster_type = &self.catalog.monster_types[self.hero.current_species.index()];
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
        let boots = self
            .hero_extras
            .worn
            .boots
            .map(|o| self.objects.get(o).kind);
        boots == Some(nethack_data::tables::ids::WATER_WALKING_BOOTS)
            && self.catalog.object_types.types
                [nethack_data::tables::ids::WATER_WALKING_BOOTS.index()]
            .name_known
            && self.hero.steed.is_none()
    }

    /// Lava walking the hero knows about.
    /// C macro: hack.c:Known_lwalking
    fn known_lava_walking(&self) -> bool {
        let fire = self.hero.properties[nethack_data::tables::ids::FIRE_RES];
        self.known_water_walking()
            && (fire.intrinsic != 0 || !fire.extrinsic.is_empty())
            && self
                .hero_extras
                .worn
                .boots
                .is_some_and(|o| self.objects.get(o).erosion_proof)
            && self
                .objects
                .get(
                    self.hero_extras
                        .worn
                        .boots
                        .expect("the boots were checked above"),
                )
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
        let insists = self.flags.is_careful(crate::flags::PARANOID_CONFIRM);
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
            let answer = nethack_data::support::util::collapse_spaces(answer.as_ref());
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

    /// Whether the hero carries too much to do something.
    /// C: hack.c:check_capacity()
    pub(crate) fn check_capacity(&mut self, msg: Option<&str>) -> bool {
        if self.near_capacity() < crate::hero::movement::EXT_ENCUMBER {
            return false;
        }
        match msg {
            Some(msg) => self.print_message(msg),
            None => self.you_cant("do that while carrying so much stuff."),
        }
        true
    }

    /// The hero stops levitating from sources `intrinsic_mask` (intrinsic) and
    /// `extrinsic_mask` (extrinsic): whether the hero came down.
    /// C: trap.c:float_down()
    pub(crate) fn float_down(&mut self, intrinsic_mask: i64, extrinsic_mask: WornSlots) -> bool {
        use crate::dungeon::trap::{
            HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_LAVA, HOLD_WEB, is_hole, is_pit,
        };
        use crate::monster::movement::NO_TRAP_FLAGS;
        self.hero.properties[LEVITATION].intrinsic &= !intrinsic_mask;
        self.hero.properties[LEVITATION].extrinsic &= !extrinsic_mask;
        if self.hero.levitation() {
            return false; // Maybe another ring/potion/boots.
        }
        if !self.hero.properties[LEVITATION].blocked.is_empty() {
            // If blocked by terrain, we haven't actually been levitating so we
            // don't give any end-of-levitation feedback or side-effects, but if
            // blocking is solely due to being trapped in/on floor, do give some
            // feedback but skip other float_down() effects.
            let trapped = self.hero.properties[LEVITATION].blocked == WornSlots::SPECIAL;
            self.float_vs_flight();
            if trapped && self.hero.trap_turns != 0 {
                let what = match self.hero.trap_type {
                    HOLD_BEAR_TRAP => "trap's jaws",
                    HOLD_WEB => "web",
                    HOLD_BURIED_BALL => "chain",
                    HOLD_LAVA => "lava",
                    _ => "ground",
                };
                self.you(&format!(
                    "are no longer trying to float up from the {what}."
                ));
            }
            self.encumbrance_message(); // Carrying capacity might have changed.
            return false;
        }
        self.display.state.update_status = true;
        self.set_multi_turn(0); // Stop running or resting.
        if !self.hero.properties[FLYING].blocked.is_empty() {
            // Controlled flight no longer overridden by levitation.
            self.float_vs_flight();
            if self.flying() {
                self.you("have stopped levitating and are now flying.");
                self.encumbrance_message();
                return true;
            }
        }
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let how = if self
                .monsters
                .monster_type_of(&self.catalog, engulfer)
                .digests()
            {
                "swallowed"
            } else {
                "engulfed"
            };
            self.you(&format!("float down, but you are still {how}."));
            self.encumbrance_message();
            return true;
        }
        // The ball pulls the hero into what it hangs over.
        let ball_place = self
            .hero_extras
            .worn
            .ball
            .filter(|&ball| !self.objects.carried(ball))
            .map(|ball| {
                let o = self.objects.get(ball);
                o.position
            })
            .filter(|at| self.level.monster_at_position(at.x, at.y).is_none());
        let mut trap = None;
        if let Some(at) = ball_place {
            let pool = self.is_pool(at.x, at.y);
            if !pool {
                trap = self.level.trap_at(at);
            }
            let hole = trap.is_some_and(|t| {
                let kind = i32::from(self.level.traps[t].kind);
                is_pit(kind) || is_hole(kind)
            });
            if pool || hole {
                let hero = self.hero.position;
                self.hero.previous_position.x = hero.x;
                self.hero.previous_position.y = hero.y;
                self.hero.position = at;
                if let Some(chain) = self.hero_extras.worn.chain {
                    self.move_object(chain, at);
                }
                self.update_location(hero.x, hero.y);
                self.display.vision.full_recalc = true; // In case the hero moved.
            }
        }
        let mut told = false;
        // Check for falling into pool - added by GAN 10/20/86.
        if !self.flying() {
            if let Some(holder) = self.hero.stuck_to.filter(|_| !self.hero.swallowed) {
                let name = self.monster_name(holder);
                if self.creature_type(Creature::Hero).sticks() {
                    self.you(&format!("aren't able to maintain your hold on {name}."));
                } else {
                    self.print_message(&format!("Startled, {name} can no longer hold you!"));
                }
                self.hero.set_stuck_to(&mut self.display, None);
            }
            // Kludge alert: drown() and lava_effects() print various messages
            // almost every time they're called which conflict with the "fall
            // into" message below. Thus, we want to avoid printing confusing,
            // duplicate or out-of-order messages. Use knowledge of the two
            // routines as a hack.
            let hero = self.hero.position;
            if self.is_pool(hero.x, hero.y)
                && !self.hero.water_walking(&self.topology)
                && !self.swimming()
                && !self.hero.underwater
            {
                told = self.hero_enters_water();
            }
            let hero = self.hero.position;
            if self.level.is_lava(hero.x, hero.y)
                && self.options.instance_flags.in_lava_effects == 0
            {
                self.lava_burns_hero();
                told = true;
            }
        }
        if trap.is_none() {
            trap = self.level.trap_at(self.hero.position);
            self.hero_lands(trap, told, extrinsic_mask);
        }
        self.encumbrance_message();
        // Levelport might be triggered by trap.
        let level = self.hero.level;
        if let Some(trap) = trap {
            let kind = i32::from(self.level.traps[trap].kind);
            let inert = kind == STATUE_TRAP
                || (is_hole(kind)
                    && (!self.level.can_fall_through(&self.topology, level)
                        || self.hero.stuck_to.is_some()));
            if !inert && self.hero.trap_turns == 0 {
                self.trigger_trap(trap, NO_TRAP_FLAGS);
            }
        }
        let here = self.hero.level;
        if !self.topology.is_air_plane(here)
            && !self.topology.is_water_plane(here)
            && !self.hero.swallowed
            // Falling through trap door calls goto_level, and goto_level does
            // its own pickup() call.
            && here == level
        {
            self.pickup(1);
        }
        true
    }

    /// The hero starts to levitate.
    /// C: trap.c:float_up()
    pub(crate) fn float_up(&mut self) {
        self.display.state.update_status = true;
        if self.hero.trap_turns != 0 {
            self.trap_holds_floating_hero();
            // When still trapped, float_vs_flight() below will block
            // levitation.
        } else if self.hero.underwater {
            self.spot_effects(true);
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            if self
                .monsters
                .monster_type_of(&self.catalog, engulfer)
                .is_animal()
            {
                let hero = self.hero.position;
                let surface = self.surface(hero.x, hero.y);
                self.you(&format!("float away from the {surface}."));
            } else {
                let name = self.monster_name(engulfer);
                self.you(&format!("spiral up into {name}."));
            }
        } else if self.hero.hallucination() {
            self.print_message("Up, up, and awaaaay!  You're walking on air!");
        } else if self.topology.is_named(self.hero.level, "air") {
            self.you("gain control over your movements.");
        } else {
            self.you("start to float in the air!");
        }
        if let Some(steed) = self.hero.steed {
            let t = self.monsters.monster_type_of(&self.catalog, steed);
            if !t.is_floater() && !t.is_flyer() {
                if self.hero.levitates_at_will() {
                    let name = self.monster_name_upper(steed);
                    self.print_message(&format!("{name} magically floats up!"));
                } else {
                    let name = self.monster_name(steed);
                    self.you(&format!("cannot stay on {name}."));
                    self.dismount(crate::monster::death::DismountReason::Generic);
                }
            }
        }
        if self.flying() {
            self.you("are no longer able to control your flight.");
        }
        self.float_vs_flight();
        self.encumbrance_message();
    }

    /// How the hero moves: "climb" and the like, or flying or a form's
    /// own locomotion.
    /// C: hack.c:u_locomotion()
    pub(crate) fn hero_locomotion(&self, default: &'static str) -> String {
        let capital = default.starts_with(|c: char| c.is_ascii_uppercase());
        if self.hero.levitation() {
            if capital { "Float" } else { "float" }.to_owned()
        } else if self.flying() {
            if capital { "Fly" } else { "fly" }.to_owned()
        } else {
            self.catalog.monster_types[self.hero.current_species.index()]
                .locomotion(default)
                .to_owned()
        }
    }

    /// How much more the hero carries than they can.
    /// C: hack.c:inv_weight()
    pub(crate) fn inventory_weight(&mut self) -> i32 {
        let mut weight = 0;
        let throws_rocks =
            self.catalog.monster_types[self.hero.current_species.index()].throws_rocks();
        for o in self.objects.object_chain(self.hero_extras.inventory) {
            let item = self.objects.get(o);
            if item.class == COIN_CLASS {
                weight += ((item.quantity + 50) / 100) as i32;
            } else if item.kind != BOULDER || !throws_rocks {
                weight += item.weight as i32;
            }
        }
        self.hero_extras.weight_capacity = self.weight_cap();
        weight - self.hero_extras.weight_capacity
    }

    /// How much the hero can carry.
    /// C: hack.c:weight_cap()
    pub(crate) fn weight_cap(&mut self) -> i32 {
        const WT_WEIGHTCAP_STRCON: i64 = 25;
        const WT_WEIGHTCAP_SPARE: i64 = 50;
        const MAX_CARR_CAP: i64 = 1000;
        const WT_HUMAN: i64 = 1450;
        const WT_WOUNDEDLEG_REDUCT: i64 = 100;
        // Boots of levitation do not help until they are fully on.
        let saved_extrinsic = self.hero.properties[LEVITATION].extrinsic;
        let boots_on = AfterMove::ArmorOn(crate::action::wear::ArmorSlot::Boots);
        if self.context.loop_state.after_move == Some(boots_on) && saved_extrinsic.contains(W_ARMF)
        {
            self.hero.properties[LEVITATION].extrinsic &= !W_ARMF;
            self.float_vs_flight();
        }
        let saved_blocked = self.hero.properties[LEVITATION].blocked;
        self.hero.properties[LEVITATION].blocked &= !WornSlots::SPECIAL;
        let mut carrying_capacity = WT_WEIGHTCAP_STRCON
            * (i64::from(self.condensed_strength()) + i64::from(self.current_attribute(A_CON)))
            + WT_WEIGHTCAP_SPARE;
        if self.hero.is_polymorphed() {
            // Consistent with what monsters can carry.
            let t = &self.catalog.monster_types[self.hero.current_species.index()];
            let weight = i64::from(t.corpse_weight);
            if t.symbol == S_NYMPH {
                carrying_capacity = MAX_CARR_CAP;
            } else if weight == 0 {
                carrying_capacity = carrying_capacity * i64::from(t.size) / i64::from(MZ_HUMAN);
            } else if !t.is_strong() || weight > WT_HUMAN {
                carrying_capacity = carrying_capacity * weight / WT_HUMAN;
            }
        }
        let level = self.hero.properties[LEVITATION];
        let levitation =
            (level.intrinsic != 0 || !level.extrinsic.is_empty()) && level.blocked.is_empty();
        let on_air = self
            .topology
            .is_special(self.hero.level)
            .is_some_and(|l| l.definition.name == "air");
        let steed_carries = self.hero.steed.is_some_and(|steed| {
            self.monsters
                .monster_type_of(&self.catalog, steed)
                .is_strong()
        });
        if levitation || on_air || steed_carries {
            carrying_capacity = MAX_CARR_CAP;
        } else {
            carrying_capacity = carrying_capacity.min(MAX_CARR_CAP);
            let flying_property = self.hero.properties[FLYING];
            let flying = (flying_property.intrinsic != 0 || !flying_property.extrinsic.is_empty())
                && flying_property.blocked.is_empty();
            if !flying {
                let legs = self.hero.properties[WOUNDED_LEGS].extrinsic;
                if legs.contains(W_RINGL) {
                    carrying_capacity -= WT_WOUNDEDLEG_REDUCT;
                }
                if legs.contains(W_RINGR) {
                    carrying_capacity -= WT_WOUNDEDLEG_REDUCT;
                }
            }
        }
        let now = self.hero.properties[LEVITATION];
        if now.extrinsic != saved_extrinsic || now.blocked != saved_blocked {
            self.hero.properties[LEVITATION].extrinsic = saved_extrinsic;
            self.hero.properties[LEVITATION].blocked = saved_blocked;
            self.float_vs_flight();
        }
        carrying_capacity.max(1) as i32
    }

    /// The hero, held by a trap, starts to levitate.
    /// C: trap.c:float_up()
    fn trap_holds_floating_hero(&mut self) {
        use crate::dungeon::trap::{HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_PIT};
        use crate::monster::body_parts::LEG;
        let leg = self.hero.body_part(&self.catalog, LEG);
        match self.hero.trap_type {
            HOLD_PIT => {
                self.free_hero_from_trap(false);
                let pit = self.trap_name(PIT as u8, false);
                self.you(&format!("float up, out of the {pit}!"));
                self.display.vision.full_recalc = true; // Vision limits change.
                let hero = self.hero.position;
                self.fill_pit(hero.x, hero.y);
            }
            // Molten or solidified lava.
            HOLD_LAVA | HOLD_IN_FLOOR => {
                let legs = crate::object::names::grammar::plural(leg);
                self.your(&format!(
                    "body pulls upward, but your {legs} are still stuck."
                ));
            }
            HOLD_BURIED_BALL => {
                // Tethered.
                let at =
                    self.buried_ball_near(self.hero.position)
                        .map_or(self.hero.position, |ball| {
                            let o = self.objects.get(ball);
                            o.position
                        });
                let what = if self.level.terrain_at(at.x, at.y).is_room() {
                    "floor"
                } else {
                    "ground"
                };
                self.you(&format!(
                    "feel lighter, but your {leg} is still chained to the {what}."
                ));
            }
            // C compares the kind of hold with a kind of trap here, which it
            // never is, so a web counts as a bear trap (UB-052,
            // bug-compatible with C).
            _ => self.you(&format!(
                "float up slightly, but your {leg} is still stuck."
            )),
        }
    }

    /// Tells how the hero comes down, perhaps onto `trap`, unless what
    /// happened was `told`.
    /// C: trap.c:float_down()
    fn hero_lands(&mut self, trap: Option<usize>, told: bool, extrinsic_mask: WornSlots) {
        let level = self.hero.level;
        if self.topology.is_air_plane(level) {
            self.you("begin to tumble in place.");
            return;
        }
        if told {
            return;
        }
        if self.topology.is_water_plane(level) {
            self.you_feel("heavier.");
            return;
        }
        // Being in water was told of already, and getting off a steed tells its
        // own story.
        if self.hero.underwater || extrinsic_mask.contains(W_SADDLE) {
            return;
        }
        let hallucinating = self.hero.hallucination();
        let hero = self.hero.position;
        if self.sokoban_rules() && trap.is_some() {
            // Justification elsewhere for Sokoban traps is based on air
            // currents. This is consistent with that. The unexpected additional
            // force of the air currents once levitation ceases knocks you off
            // your feet.
            if hallucinating {
                self.print_message("Bummer!  You've crashed.");
            } else {
                self.you("fall over.");
            }
            let damage = self.rng.roll(2);
            self.lose_hit_points(damage, crate::end_of_game::Killer::By("dangerous winds"));
            if self.hero.steed.is_some() {
                self.dismount(crate::monster::death::DismountReason::Fell);
            }
            self.self_touch_as("As you fall, you");
        } else if self.hero.steed.is_some_and(|steed| {
            let t = self.monsters.monster_type_of(&self.catalog, steed);
            t.is_floater() || t.is_flyer()
        }) {
            self.you("settle more firmly in the saddle.");
        } else if hallucinating {
            let what = if self.is_pool(hero.x, hero.y) {
                "splashed down"
            } else {
                "hit the ground"
            };
            self.print_message(&format!("Bummer!  You've {what}."));
        } else {
            let what = self.surface(hero.x, hero.y);
            self.you(&format!("float gently to the {what}."));
        }
    }
}

impl Flags {
    /// Whether option `paranoid_confirmation` has `bit`, one of `PARANOID_*`.
    pub(crate) fn is_careful(&self, bit: crate::flags::ParanoidConfirmations) -> bool {
        self.paranoia_bits.contains(bit)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::OVERLOADED;
    use crate::interface::window::HeadlessWindowPort;
    use crate::program::startup::StartupOptions;

    #[test]
    fn a_load_too_heavy_to_double_is_overloaded() {
        let options = StartupOptions {
            seed: 1,
            role: "Val".to_owned(),
            player_name: "tester".to_owned(),
            ..StartupOptions::default()
        };
        let mut window = HeadlessWindowPort::new();
        window.scripted_prompts = true;
        let mut game = options.game_with_window(Box::new(window), None);
        game.init_windows();
        game.init_sound_display_windows();
        game.new_game(Path::new(crate::REFERENCE_DAT_DIR), false, Some(1))
            .expect("seed 1 makes a game");
        let first = game.hero_extras.inventory.expect("a Valkyrie has things");
        // Only a damaged save file has such a weight.
        game.objects.get_mut(first).weight = 0x6000_0000;
        assert_eq!(game.near_capacity(), OVERLOADED);
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from vault.c, sp_lev.c and apply.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The vault guard: who comes to ask what the hero does in the vault, leads
//! them out through a temporary corridor, and removes it afterwards.
//!
//! C: vault.c

use crate::dungeon::LevelAddress;
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{D_NODOOR, Level, ROOM_OFFSET, RoomKind, Terrain};
use crate::dungeon::teleport::{RLOC_ERR, RLOC_MSG, RLOC_NOMSG};
use crate::end_of_game::game_panic;
use crate::game::HeroExtras;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::hero::movement::RoomString;
use crate::monster::MonsterStore;
use crate::monster::creation::{APPEARANCE_NOTHING, APPEARANCE_OBJECT};
use crate::monster::priest::SpecialMove;
use crate::object::ObjectStore;
use crate::object::names::grammar::{an, capitalized};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// Turns in a vault before a guard comes.
/// C: VAULT_GUARD_TIME
const GUARD_TIME: i32 = 30;
/// The longest corridor.
/// C: FCSIZ
pub(crate) const MAX_CORRIDOR: usize = 21 + 80;

/// One spot of the temporary corridor, and what was there before.
/// C: struct fakecorridor
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CorridorSpot {
    /// C: fx
    pub(crate) position: Coord,
    /// C: ftyp
    pub(crate) terrain: Terrain,
    pub(crate) flags: u8,
}

/// What the hero did to a vault's gold in view of the guard.
/// C: vault_gd_watching()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GoldCrime {
    /// C: GD_EATGOLD
    Eaten,
    /// C: GD_DESTROYGOLD
    Destroyed,
}

/// What a vault guard knows.
/// C: struct egd
#[derive(Clone, Debug, PartialEq)]
pub struct GuardInfo {
    /// C: parentmid
    pub(crate) owner_id: u32,
    /// The first spot of `corridor` that is still there.
    /// C: fcbeg
    pub(crate) corridor_start: usize,
    /// C: fakecorr
    pub(crate) corridor: Vec<CorridorSpot>,
    /// The index of the vault among the level's rooms.
    /// C: vroom
    pub(crate) vault_room: usize,
    /// Where the guard leads the hero.
    /// C: gdx
    pub(crate) goal: Coord,
    /// The guard's last position.
    /// C: ogx
    pub(crate) last_position: Coord,
    /// The level the guard was created on.
    /// C: gdlevel
    pub(crate) level: LevelAddress,
    /// C: warncnt
    pub(crate) warnings: i32,
    /// How often the guard asked for the gold.
    /// C: dropgoldcnt
    pub(crate) gold_demands: i32,
    /// The guard has released the hero.
    /// C: gddone
    pub(crate) done: bool,
    pub(crate) witness: Option<GoldCrime>,
}

impl crate::monster::Monster {
    /// Where a guard remembers things to be changes as `flip` does.
    /// C: sp_lev.c:flip_vault_guard()
    pub(crate) fn flip_guard_memory(&mut self, flip: &dyn Fn(&mut Coord)) {
        let Some(guard) = self.extensions.as_mut().and_then(|x| x.guard.as_mut()) else {
            return;
        };
        flip(&mut guard.goal);
        flip(&mut guard.last_position);
        for spot in &mut guard.corridor[guard.corridor_start..] {
            flip(&mut spot.position);
        }
    }
}

impl Default for GuardInfo {
    fn default() -> Self {
        let nowhere = Coord { x: 0, y: 0 };
        Self {
            owner_id: 0,
            corridor_start: 0,
            corridor: Vec::new(),
            vault_room: 0,
            goal: nowhere,
            last_position: nowhere,
            level: LevelAddress {
                dungeon: 0,
                level: 0,
            },
            warnings: 0,
            gold_demands: 0,
            done: false,
            witness: None,
        }
    }
}

impl Game {
    /// Moves `monster`, in the way of the vault's walls, elsewhere.
    fn clear_monster_from_vault_spot(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).tameness != 0 {
            self.pet_yelps(monster);
        }
        if !self.relocate_monster_with(monster, RLOC_MSG) {
            self.monster_into_limbo(monster);
        }
    }

    /// Tries to remove the temporary corridor kept by `guard`, all of it if
    /// `force_show`, else only what is out of view; false if the guard or hero
    /// is still in it, to be tried again later.
    /// C: vault.c:clear_fcorr()
    fn clear_guard_corridor(&mut self, guard: MonsterId, force_show: bool) -> bool {
        let mut force_show = force_show;
        let mut saw_corridor = false;
        if self.monsters.guard_info(guard).level != self.hero.level {
            return true;
        }
        // The guard remains on the level's list (alive or dead, off the map)
        // until the corridor has been removed.
        loop {
            let info = self.monsters.guard_info(guard);
            let Some(&spot) = info.corridor.get(info.corridor_start) else {
                break;
            };
            let Coord { x, y } = spot.position;
            let hero = self.hero.position;
            let dead = self.monsters.get(guard).is_dead();
            if (dead || !self.monsters.in_guard_corridor(guard, hero)) && info.done {
                force_show = true;
            }
            let ball_here = self.hero_extras.worn.ball.is_some_and(|ball| {
                let o = self.objects.get(ball);
                !self.objects.carried(ball) && o.position == (Coord { x, y })
            });
            if (self.hero.is_at(x, y) && !dead)
                || (!force_show && self.display.vision.could_see(x, y))
                || ball_here
            {
                return false;
            }
            if let Some(monster) = self.level.monster_at_position(x, y) {
                if self.monsters.get(monster).is_guard {
                    return false;
                }
                self.clear_monster_from_vault_spot(monster);
            }
            if self.level.terrain_at(x, y) == Terrain::Corridor
                && self.display.vision.can_see_location(x, y)
            {
                saw_corridor = true;
            }
            self.level
                .set_vault_terrain(spot.position, spot.terrain, spot.flags);
            if spot.terrain == Terrain::Stone || spot.terrain.is_wall() {
                // Destroy any trap here when the spot reverts to stone.
                if let Some(trap) = self.level.trap_at(spot.position) {
                    self.delete_trap(trap);
                }
                // Undo magical light affecting this spot.
                if spot.terrain == Terrain::Stone {
                    self.level.black_out(x, y);
                }
            }
            self.level.delete_engraving_at(x, y);
            self.map_location(x, y, true); // Bypass vision.
            self.recalculate_block_point(x, y);
            self.display.vision.full_recalc = true;
            self.monsters.guard_info_mut(guard).corridor_start += 1;
        }
        if saw_corridor {
            self.print_message_the("corridor disappears.");
        }
        // Only if the hero is still alive: this might get here when the game
        // is over.
        let hero = self.hero.position;
        let hit_points = if self.hero.is_polymorphed() {
            self.hero.polymorph_hit_points
        } else {
            self.hero.hit_points
        };
        if self.level.terrain_at(hero.x, hero.y).is_obstructed() && hit_points > 0 {
            self.you("are encased in rock.");
        }
        true
    }

    /// It seems the hero left the corridor: lets `guard` disappear.
    /// C: vault.c:restfakecorr()
    fn remove_corridor_and_guard(&mut self, guard: MonsterId) {
        if self.clear_guard_corridor(guard, false) {
            let m = self.monsters.get_mut(guard);
            m.is_guard = false;
            m.state &= !crate::monster::MON_PARKED;
            self.remove_monster(guard);
        }
    }

    /// Moves `guard`, dead or alive, off the map until the temporary corridor
    /// is removed.
    /// C: vault.c:parkguard()
    fn park_guard(&mut self, guard: MonsterId) {
        // C also forgets a guard hit by a polearm, which the port looks up.
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        if x != 0 {
            self.level.take_monster_off_map(x, y);
            self.update_location(x, y);
        }
        if self.level.monster_at_position(0, 0) != Some(guard) {
            let m = self.monsters.get_mut(guard);
            m.state &= !crate::monster::TERRAIN_FALLOUT_MASK;
            m.state |= crate::monster::MON_PARKED;
            self.monsters.place_monster(&mut self.level, guard, 0, 0);
        }
        self.monsters.guard_info_mut(guard).last_position = Coord { x: 0, y: 0 };
    }

    /// Dead `guard` can be removed, with the corridor; else it is kept off the
    /// map until that is possible.
    /// C: vault.c:grddead()
    pub(super) fn guard_dies(&mut self, guard: MonsterId) -> bool {
        let mut dispose = self.clear_guard_corridor(guard, true);
        if !dispose {
            // Destroy the guard's gold; drop any other inventory.
            self.monster_drops_all(guard, false, false);
            self.monsters.get_mut(guard).hit_points = 0;
            self.park_guard(guard);
            dispose = self.clear_guard_corridor(guard, true);
        }
        if dispose {
            self.monsters.get_mut(guard).is_guard = false;
        }
        dispose
    }

    /// The vault guard of this level, perhaps parked off the map, or brought
    /// back from going to another level.
    /// C: vault.c:findgd()
    pub(crate) fn find_vault_guard(&mut self) -> Option<MonsterId> {
        let here = self.hero.level;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if self.monsters.get(monster).is_guard
                && self.monsters.guard_info(monster).level == here
            {
                let done = self.monsters.guard_info(monster).done;
                let m = self.monsters.get_mut(monster);
                if m.position.x == 0 && !done {
                    m.hit_points = m.max_hit_points;
                }
                return Some(monster);
            }
        }
        // Look for a guard waiting to migrate to this level.
        let mut previous: Option<MonsterId> = None;
        for monster in self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters)
        {
            if self.monsters.get(monster).is_guard
                && self.monsters.guard_info(monster).level == here
            {
                let next = self.monsters.get(monster).next;
                match previous {
                    None => self.off_level_lists.migrating_monsters = next,
                    Some(previous) => self.monsters.get_mut(previous).next = next,
                }
                let first = self.level.monsters.replace(monster);
                self.monsters.clear_monster_track(monster);
                let hero = self.hero.position;
                let m = self.monsters.get_mut(monster);
                m.next = first;
                m.believed_hero_position = Coord {
                    x: hero.x,
                    y: hero.y,
                };
                m.position = Coord { x: 0, y: 0 }; // Not on map.
                self.park_guard(monster);
                return Some(monster);
            }
            previous = Some(monster);
        }
        None
    }

    /// A shrill whistle in a vault calls the guard.
    /// C: vault.c:vault_summon_gd()
    pub(crate) fn summon_vault_guard(&mut self) {
        let rooms = self.hero.rooms;
        if self.level.vault_occupied(&rooms) != 0 && self.find_vault_guard().is_none() {
            self.hero.vault_turns = GUARD_TIME - 1;
        }
    }

    /// The hero has teleported out of the vault while `guard` is active.
    /// C: vault.c:uleftvault()
    pub(crate) fn hero_left_vault(&mut self, guard: MonsterId) {
        let m = self.monsters.get(guard);
        if !m.is_guard || m.is_dead() {
            return; // Should not happen.
        }
        let (x, y) = (m.position.x, m.position.y);
        // Arriving with gold anywhere but next to the guard sets it loose.
        if (self.hero_extras.money_count(&self.objects) != 0
            || self.hero_extras.hidden_gold(&self.objects, true) != 0)
            && self.hero.is_farther_than(x, y, 1)
        {
            if self.monsters.get(guard).peaceful {
                if self.can_spot_monster(guard) {
                    let name = self.monster_name_upper(guard);
                    self.print_message(&format!("{name} becomes irate."));
                }
                self.monsters.get_mut(guard).peaceful = false;
            }
            // Outside the corridor, the guard has an extra move to deliver
            // messages and to teleport out of the corridor and remove it.
            let hero = self.hero.position;
            if !self.monsters.in_guard_corridor(guard, hero) {
                self.move_guard(guard);
            }
        }
    }

    /// The nearest corridor spot to the hero that a guard can lead them to.
    /// C: vault.c:find_guard_dest()
    fn find_guard_goal(&mut self, guard: Option<MonsterId>) -> Option<Coord> {
        const COLNO: i16 = 80;
        const ROWNO: i16 = 21;
        let hero = self.hero.position;
        'radius: for distance in 2..COLNO {
            for y in hero.y - distance..=hero.y + distance {
                if !(0..ROWNO).contains(&y) {
                    continue;
                }
                let mut x = hero.x - distance - 1;
                while x < hero.x + distance {
                    x += 1;
                    if y != hero.y - distance && y != hero.y + distance && x != hero.x - distance {
                        x = hero.x + distance;
                    }
                    if !(1..COLNO).contains(&x) {
                        continue;
                    }
                    if let Some(guard) = guard {
                        let m = self.monsters.get(guard);
                        if (x, y) == (m.position.x, m.position.y)
                            || (m.is_guard
                                && self.monsters.in_guard_corridor(guard, Coord { x, y }))
                        {
                            continue;
                        }
                    }
                    if self.level.terrain_at(x, y) == Terrain::Corridor {
                        let inwards = self
                            .level
                            .terrain_at(x + (hero.x - x).signum(), y + (hero.y - y).signum());
                        if !matches!(inwards, Terrain::Stone | Terrain::Corridor) {
                            continue 'radius;
                        }
                        return Some(Coord { x, y });
                    }
                }
            }
        }
        // Should not happen: not a single corridor on this level.
        self.teleport_hero(None);
        None
    }

    /// Counts the hero's turns in a vault, and sends a guard after a while.
    /// C: vault.c:invault()
    pub(crate) fn in_vault(&mut self) {
        let rooms = self.hero.rooms;
        let vault = self.level.vault_occupied(&rooms);
        if vault == 0 {
            self.hero.vault_turns = 0;
            return;
        }
        // After a couple of guards don't come back from their trips to the
        // vault, future guards become more reluctant to turn up.
        let deaths = i32::from(self.catalog.monster_vitals[PM_GUARD.index()].died);
        if deaths < 2 || (deaths < 50 && self.rng.below(deaths * deaths) == 0) {
            self.hero.vault_turns += 1;
        }
        let turns = self.hero.vault_turns;
        if turns < GUARD_TIME || turns % (GUARD_TIME / 2) != 0 {
            return;
        }
        if self.find_vault_guard().is_some() {
            return;
        }
        // First find the goal for the guard.
        let Some(goal) = self.find_guard_goal(None) else {
            return;
        };
        let Some(door) = self.level.guard_entrance(&self.hero, goal) else {
            return;
        };
        // Make something interesting happen.
        let Some(guard) = self.make_monster(Some(PM_GUARD), door, MM_EGD | MM_NOMSG) else {
            return;
        };
        let here = self.hero.level;
        let m = self.monsters.get_mut(guard);
        m.is_guard = true;
        m.peaceful = true;
        self.set_malign(guard);
        let info = self.monsters.guard_info_mut(guard);
        info.last_position = door;
        info.level = here;
        info.vault_room = usize::from(vault - ROOM_OFFSET);
        // Ensure that the guard doesn't respawn again next turn if killed
        // immediately.
        self.hero.vault_turns += 1;
        self.revive_if_fainted();
        self.guard_shatters_boulders(guard);
        let spotted = self.can_spot_monster(guard);
        let m = self.monsters.get(guard);
        let (x, y, female) = (m.position.x, m.position.y, m.female);
        if spotted {
            let t = self.monsters.monster_type_of(&self.catalog, guard);
            let name = crate::monster::names::species_name(&t, female);
            let names = crate::object::names::grammar::plural(name);
            self.print_message(&format!("Suddenly one of the Vault's {names} enters!"));
            self.update_location(x, y);
        } else {
            self.print_message("Someone else has entered the Vault.");
            // So that the hero knows where the wall is breached.
            self.map_invisible(x, y);
        }
        if !self.guard_can_question_hero(guard, spotted) {
            self.remove_monster(guard);
            return;
        }
        self.guard_questions_hero(guard, door, goal);
    }

    /// Destroys any boulders in the way of `guard`, who would otherwise keep
    /// the hero from pushing one out of the vault.
    /// C: vault.c:invault()
    fn guard_shatters_boulders(&mut self, guard: MonsterId) {
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        let Some(first) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) else {
            return;
        };
        let name = self.simple_object_names(first);
        let mut count = 0;
        while let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
            count += 1;
            self.fracture_rock(boulder);
        }
        let what = if count == 1 {
            an(&name)
        } else {
            crate::object::names::grammar::plural(&name)
        };
        let line = format!("{what} shatter.");
        if self.hero.blind() {
            self.you_hear(&line);
        } else {
            self.you_see(&line);
        }
    }

    /// Says `line` unless the hero is deaf.
    fn guard_says(&mut self, line: &str) {
        if !self.hero.deaf() {
            self.verbalize(line);
        }
    }

    /// Whether `guard` can ask the hero for a name; says what happens if not.
    /// C: vault.c:invault()
    fn guard_can_question_hero(&mut self, guard: MonsterId, spotted: bool) -> bool {
        if self.hero.swallowed {
            self.guard_says("What's going on here?");
            if !spotted {
                self.print_message_the("other presence vanishes.");
            }
            return false;
        }
        let (posing, what) = (self.hero.appearance_type, self.hero.appearance);
        if posing == APPEARANCE_OBJECT || self.hero.undetected {
            debug_assert!(posing != APPEARANCE_NOTHING || self.hero.undetected);
            if posing == APPEARANCE_OBJECT && what != GOLD_PIECE.0 as u32 {
                let what = self
                    .catalog
                    .posing_object_name(&self.hero_extras, posing, what);
                self.guard_says(&format!("Hey!  Who left that {what} in here?"));
            }
            let he = self.monster_he(guard);
            self.print_message(&format!("Puzzled, {he} turns around and leaves."));
            return false;
        }
        if self.hero.properties[STRANGLED].intrinsic != 0
            || self
                .creature_type(crate::monster::traits::Creature::Hero)
                .is_silent()
            || self.context.multi_turn < 0
        {
            if self.hero.deaf() {
                let name = self.monster_name_never_it_upper(guard);
                self.print_message(&format!("{name} huffs and turns to leave."));
            } else {
                self.verbalize("I'll be back when you're ready to speak to me!");
            }
            return false;
        }
        true
    }

    /// `guard`, entering at `door`, asks the hero's name and what they do here,
    /// and gets ready to lead them to `goal`.
    /// C: vault.c:invault()
    fn guard_questions_hero(&mut self, guard: MonsterId, door: Coord, goal: Coord) {
        self.stop_occupation();
        if self.context.multi_turn > 0 {
            self.set_multi_turn(0);
            self.end_multi_turn(None);
        }
        let deaf = self.hero.deaf();
        let blind = self.hero.blind();
        let mut answer = Vec::new();
        for _ in 0..5 {
            let line = self.ask_line(if deaf {
                "You are required to supply your name. -"
            } else {
                "\"Hello stranger, who are you?\" -"
            });
            answer = nethack_data::support::util::collapse_spaces(line.as_bytes());
            if !answer.is_empty() {
                break;
            }
        }
        let is = |name: &[u8], length: i32| {
            nethack_data::support::util::compare_ignore_case_n(&answer, name, length) == 0
        };
        let name = self.hero_extras.player_name.clone().into_bytes();
        // Ignore trailing text, in case the player includes a rank.
        let liar = self.hero.alignment.kind == 1 && !is(&name, name.len() as i32);
        let croesus = is(b"Croesus", -1) || is(b"Kroisos", -1) || is(b"Creosote", -1);
        if liar {
            self.adjust_alignment(-1);
        }
        if croesus {
            if self.catalog.monster_vitals[PM_CROESUS.index()].died == 0 {
                if !deaf {
                    self.verbalize("Oh, yes, of course.  Sorry to have disturbed you.");
                } else if !blind {
                    let name = self.monster_name_never_it_upper(guard);
                    self.print_message(&format!("{name} waves goodbye."));
                }
                self.remove_monster(guard);
            } else {
                self.make_monster_angry(guard, false);
                if !deaf {
                    self.verbalize("Back from the dead, are you?  I'll remedy that!");
                } else if !blind {
                    let name = self.monster_name_never_it_upper(guard);
                    self.print_message(&format!("{name} mouths something and looks very angry!"));
                }
                // Don't want the guard to waste the next turn wielding a
                // weapon.
                if self.monsters.get(guard).weapon.is_none() {
                    self.monsters.get_mut(guard).weapon_check =
                        crate::monster::movement::NEED_HTH_WEAPON as _;
                    self.monster_wields_item(guard);
                }
            }
            return;
        }
        if deaf {
            let name = self.monster_name_never_it_upper(guard);
            let seems = if blind { "" } else { "appear to " };
            self.print_message(&format!("{name} doesn't {seems}recognize you."));
        } else {
            self.verbalize("I don't know you.");
        }
        let money = self.hero_extras.money_count(&self.objects);
        if money == 0 && self.hero_extras.hidden_gold(&self.objects, true) == 0 {
            if deaf {
                let name = self.monster_name_never_it_upper(guard);
                let beckons = if blind { "" } else { " and beckons" };
                self.print_message(&format!("{name} stomps{beckons}."));
            } else {
                self.verbalize("Please follow me.");
            }
        } else {
            if money == 0 {
                if !deaf {
                    self.verbalize("You have hidden gold.");
                } else if !blind {
                    let name = self.monster_name_never_it_upper(guard);
                    let stuff = if self.hero_extras.inventory.is_some() {
                        "r stuff"
                    } else {
                        ""
                    };
                    self.print_message(&format!("{name} glares at you{stuff}."));
                }
            }
            if !deaf {
                self.verbalize("Most likely all your gold was stolen from this vault.");
                self.verbalize("Please drop that gold and follow me.");
            } else if !blind {
                let name = self.monster_name_never_it_upper(guard);
                // Both may draw when hallucinating, in the C compiler's order
                // (UB-022): bug-compatible per lane.
                let first = self.monster_his_never_it(guard);
                let second = self.monster_his_never_it(guard);
                let (his, other) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    (second, first)
                } else {
                    (first, second)
                };
                self.print_message(&format!(
                    "{name} holds out {his} palm and beckons with {other} other hand."
                ));
            }
            self.monsters.guard_info_mut(guard).gold_demands += 1;
        }
        let Coord { x, y } = door;
        let mut terrain = self.level.terrain_at(x, y);
        if !terrain.is_wall() {
            // A guard arriving at non-wall implies a door: the vault's wall
            // was dug into an empty doorway.
            let vault = self.monsters.guard_info(guard).vault_room;
            let room = self
                .level
                .room_by_c_index(vault)
                .expect("a guard's vault is a room of the level");
            let (left, right) = (x == room.low_x - 1, x == room.high_x + 1);
            let (top, bottom) = (y == room.low_y - 1, y == room.high_y + 1);
            terrain = match (left, right, top, bottom) {
                (true, _, true, _) => Terrain::TopLeftCorner,
                (_, true, true, _) => Terrain::TopRightCorner,
                (true, _, _, true) => Terrain::BottomLeftCorner,
                (_, true, _, true) => Terrain::BottomRightCorner,
                (_, _, true, _) | (_, _, _, true) => Terrain::HorizontalWall,
                (true, ..) | (_, true, ..) => Terrain::VerticalWall,
                _ => terrain,
            };
            self.level.set_vault_terrain(door, terrain, 0);
            self.level.set_wall_state_at(x, y);
        }
        let flags = self
            .level
            .cell(door)
            .expect("the guard's door is beside the hero in the vault, on the map")
            .door_flags;
        let info = self.monsters.guard_info_mut(guard);
        info.goal = goal;
        info.corridor_start = 0;
        info.corridor = vec![CorridorSpot {
            position: door,
            terrain,
            flags,
        }];
        info.warnings = 1;
        // The guard's entry point, where the confrontation takes place.
        self.level_extras
            .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
        self.level.set_vault_terrain(door, Terrain::Door, D_NODOOR);
        self.display.unblock_point(x, y); // Empty doorway doesn't block light.
    }

    /// Moves `gold` from the wall of vault `room` into it.
    /// C: vault.c:move_gold()
    fn move_gold_into_vault(&mut self, gold: ObjectId, room: usize) {
        let o = self.objects.get(gold);
        let (x, y) = (o.position.x, o.position.y);
        self.remove_object(gold);
        self.update_location(x, y);
        let to = self.level.random_vault_spot(&mut self.rng, room);
        let to = to.expect("restore_vault_walls() moves gold only into a vault it found");
        self.place_object(gold, to.x, to.y);
        self.stack_object(gold);
        self.update_location(to.x, to.y);
    }

    /// `guard` restores the vault's walls.
    /// C: vault.c:wallify_vault()
    fn restore_vault_walls(&mut self, guard: MonsterId) {
        let vault = self.monsters.guard_info(guard).vault_room;
        // A guard's vault is a room of its level, which C indexes its rooms
        // with; from a damaged file it may name none, and then there are no
        // walls to restore.
        let Some(room) = self.level.room_by_c_index(vault) else {
            return;
        };
        let (low_x, high_x) = (room.low_x - 1, room.high_x + 1);
        let (low_y, high_y) = (room.low_y - 1, room.high_y + 1);
        let mut fixed = false;
        let mut moved_gold = false;
        for x in low_x..=high_x {
            for y in low_y..=high_y {
                // If not on the room's boundary, skip ahead.
                if x != low_x && x != high_x && y != low_y && y != high_y {
                    continue;
                }
                let intact = self.level.terrain_at(x, y).is_wall()
                    && self.level.gold_at(&self.objects, x, y).is_none()
                    && !self.level.object_kind_at(&self.objects, ROCK, x, y)
                    && !self.level.object_kind_at(&self.objects, BOULDER, x, y);
                if intact || self.monsters.in_guard_corridor(guard, Coord { x, y }) {
                    continue;
                }
                if let Some(monster) = self.level.monster_at_position(x, y)
                    && monster != guard
                {
                    self.clear_monster_from_vault_spot(monster);
                }
                // Move gold at wall locations into the vault.
                if let Some(gold) = self.level.gold_at(&self.objects, x, y) {
                    self.move_gold_into_vault(gold, vault);
                    moved_gold = true;
                }
                // Destroy rocks and boulders; other objects become embedded.
                for kind in [ROCK, BOULDER] {
                    while let Some(rocks) = self.level.object_kind_id_at(&self.objects, kind, x, y)
                    {
                        self.extract_object(rocks);
                        self.free_object_tree(rocks);
                    }
                }
                let at = Coord { x, y };
                if let Some(trap) = self.level.trap_at(at) {
                    self.delete_trap(trap);
                }
                let terrain = match (x == low_x, x == high_x, y == low_y, y == high_y) {
                    (true, _, true, _) => Terrain::TopLeftCorner,
                    (true, _, _, true) => Terrain::BottomLeftCorner,
                    (_, true, true, _) => Terrain::TopRightCorner,
                    (_, true, _, true) => Terrain::BottomRightCorner,
                    (true, ..) | (_, true, ..) => Terrain::VerticalWall,
                    _ => Terrain::HorizontalWall,
                };
                self.level.set_vault_terrain(at, terrain, 0);
                self.level.set_wall_state_at(x, y);
                self.level.delete_engraving_at(x, y);
                // The message below tells that the walls are restored, so show
                // it on the screen.
                let seen = self.display.vision.could_see_bits_at(x, y);
                let all = crate::display::vision::IN_SIGHT | crate::display::vision::COULD_SEE;
                self.display.vision.set_could_see_bits_at(x, y, all);
                self.update_location(x, y);
                self.display.vision.set_could_see_bits_at(x, y, seen);
                self.display.block_point(x, y);
                fixed = true;
            }
        }
        if moved_gold || fixed {
            let m = self.monsters.get(guard);
            let (x, y) = (m.position.x, m.position.y);
            if self.monsters.in_guard_corridor(guard, Coord { x, y })
                || self.display.vision.can_see_location(x, y)
            {
                let name = self.monster_name_never_it_upper(guard);
                self.print_message(&format!("{name} whispers an incantation."));
            } else {
                self.you_hear("a distant chant.");
            }
            if moved_gold {
                self.print_message("A mysterious force moves the gold into the vault.");
            }
            if fixed {
                self.print_message_the("damaged vault's walls are magically restored!");
            }
        }
    }

    /// `guard` moves whoever is at `at` out of the way.
    /// C: vault.c:gd_mv_monaway()
    fn guard_clears_way(&mut self, guard: MonsterId, at: Coord) {
        let Coord { x, y } = at;
        let Some(monster) = self.level.monster_at_position(x, y).filter(|&m| m != guard) else {
            return;
        };
        self.guard_says("Out of my way, scum!");
        if !self.relocate_monster_with(monster, RLOC_ERR | RLOC_MSG)
            || self.level.monster_at_position(x, y).is_some()
        {
            self.monster_into_limbo(monster);
        }
        self.recalculate_block_point(x, y);
    }

    /// Puts `guard` at `to`, showing it.
    fn shift_guard(&mut self, guard: MonsterId, to: Coord) {
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        self.level.take_monster_off_map(x, y);
        self.update_location(x, y);
        self.monsters
            .place_monster(&mut self.level, guard, to.x, to.y);
    }

    /// `guard` picks gold off the floor at `at`, perhaps moving there before
    /// the message and back after it.
    /// C: vault.c:gd_pick_corridor_gold()
    fn guard_picks_corridor_gold(&mut self, guard: MonsterId, at: Coord) {
        let m = self.monsters.get(guard);
        let from = m.position;
        let species = m.species;
        let under_hero = self.hero.is_at(at.x, at.y);
        let seen = self.display.vision.can_see_location(at.x, at.y);
        if under_hero {
            // Grab the gold from between the hero's feet. If the guard is two
            // or more steps away, bring him closer first.
            let Some(gold) = self.level.gold_at(&self.objects, at.x, at.y) else {
                return; // Should not happen.
            };
            let distance = self.hero.distance_to(from.x, from.y);
            if distance > 2 && seen {
                let (mut best, mut best_distance) = (from, distance);
                for _ in 0..10 {
                    // Pick an available spot nearest the hero, and of those
                    // the one nearest the guard.
                    let Some(spot) = self.nearby_position(at, species) else {
                        continue;
                    };
                    let distance = self.hero.distance_to(spot.x, spot.y);
                    let walk = |c: Coord| nethack_data::support::util::distance_squared(c, from);
                    if distance < best_distance
                        || (distance == best_distance && walk(spot) < walk(best))
                    {
                        (best, best_distance) = (spot, distance);
                    }
                }
                if best_distance < distance {
                    self.shift_guard(guard, best);
                    self.update_location(best.x, best.y);
                }
            }
            self.extract_object(gold);
            self.add_to_monster_inventory(guard, gold);
            self.update_location(at.x, at.y);
        } else if at == from {
            self.monster_picks_up_gold(guard);
        } else {
            // Just for insurance: make room for the guard.
            self.guard_clears_way(guard, at);
            if seen {
                self.shift_guard(guard, at);
            }
            self.monster_picks_up_gold(guard);
        }
        if seen {
            let name = self.monster_name_or_someone_upper(guard);
            let calms =
                self.monsters.get(guard).peaceful && self.monsters.guard_info(guard).warnings > 5;
            let calms = if calms { " calms down and" } else { "" };
            let whence = if under_hero { " from beneath you" } else { "" };
            self.print_message(&format!("{name}{calms} picks up the gold{whence}."));
        }
        // If the guard was moved to get the gold, move him back.
        let m = self.monsters.get(guard);
        if m.position
            != (Coord {
                x: from.x,
                y: from.y,
            })
        {
            self.shift_guard(guard, from);
            self.update_location(from.x, from.y);
        }
    }

    /// `guard` leaves: the vault's walls are restored and the corridor goes
    /// once the hero is out of it, which then ends the guard too.
    /// C: vault.c:gd_move_cleanup()
    fn guard_leaves(&mut self, guard: MonsterId, dead: bool, told: bool) -> SpecialMove {
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        let sees_guard = self.can_spot_monster(guard);
        self.park_guard(guard);
        self.restore_vault_walls(guard);
        self.remove_corridor_and_guard(guard);
        let hero = self.hero.position;
        if !dead
            && (self.monsters.in_guard_corridor(guard, hero)
                || self.display.vision.can_see_location(x, y))
        {
            if !told && sees_guard {
                let name = self.monster_name_never_it(guard);
                self.print_message(&format!("Suddenly, {name} disappears."));
            }
            return SpecialMove::Moved;
        }
        SpecialMove::Died
    }

    /// Lets the hero know that angry `guard` comes.
    /// C: vault.c:gd_letknow()
    fn announce_angry_guard(&mut self, guard: MonsterId) {
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        if !self.display.vision.can_see_location(x, y)
            || !self.monsters.monster_visible(&self.hero, guard)
        {
            let what = if self
                .monsters
                .monster_carries(&self.objects, guard, TIN_WHISTLE)
                .is_some()
            {
                "the shrill sound of a guard's whistle"
            } else {
                "angry shouting"
            };
            self.you_hear(&format!("{what}."));
            return;
        }
        let name = self.monster_name_with(
            guard,
            crate::monster::names::Article::A,
            Some("angry"),
            crate::monster::names::NameSuppression::empty(),
            false,
        );
        self.you(&if self.hero.is_farther_than(x, y, 2) {
            format!("see {name} approaching.")
        } else {
            format!("are confronted by {name}.")
        });
    }

    /// Closes the guard's entrance at (`x`, `y`) again.
    fn close_guard_entrance(&mut self, guard: MonsterId, x: i16, y: i16) {
        let first = self.monsters.guard_info(guard).corridor[0];
        self.level
            .set_vault_terrain(Coord { x, y }, first.terrain, first.flags);
        self.recalculate_block_point(x, y);
        self.level.delete_engraving_at(x, y);
        self.update_location(x, y);
    }

    /// `guard`'s move.
    /// C: vault.c:gd_move()
    pub(super) fn move_guard(&mut self, guard: MonsterId) -> SpecialMove {
        if self.monsters.guard_info(guard).level != self.hero.level {
            return SpecialMove::Ordinary;
        }
        let m = self.monsters.get(guard);
        let (x, y, dead, peaceful) = (m.position.x, m.position.y, m.is_dead(), m.peaceful);
        if dead || x == 0 || self.monsters.guard_info(guard).done {
            self.monsters.guard_info_mut(guard).done = true;
            return self.guard_leaves(guard, dead, false);
        }
        let rooms = self.hero.rooms;
        let hero_in_vault = self.level.vault_occupied(&rooms) != 0;
        let guard_in_vault = !self.level.in_rooms(x, y, Some(RoomKind::Vault)).is_empty();
        if !hero_in_vault && !guard_in_vault {
            self.restore_vault_walls(guard);
        }
        let hero = self.hero.position;
        if !peaceful {
            if !hero_in_vault
                && (guard_in_vault
                    || (self.monsters.in_guard_corridor(guard, Coord { x, y })
                        && !self.monsters.in_guard_corridor(guard, hero)))
            {
                self.relocate_monster_with(guard, RLOC_MSG);
                self.restore_vault_walls(guard);
                let m = self.monsters.get(guard);
                if !self.monsters.in_guard_corridor(guard, m.position) {
                    self.clear_guard_corridor(guard, true);
                }
                self.announce_angry_guard(guard);
            } else if !self.monsters.in_guard_corridor(guard, Coord { x, y }) {
                self.clear_guard_corridor(guard, true);
            }
            return SpecialMove::Ordinary;
        }
        let last = self.monsters.guard_info(guard).last_position;
        if (last.x - x).abs() > 1 || (last.y - y).abs() > 1 {
            return SpecialMove::Ordinary; // Teleported guard: treat as monster.
        }
        if let Some(crime) = self.monsters.guard_info_mut(guard).witness.take() {
            let verb = match crime {
                GoldCrime::Eaten => "consume",
                GoldCrime::Destroyed => "destroy",
            };
            self.guard_says(&format!("How dare you {verb} that gold, scoundrel!"));
            self.monsters.get_mut(guard).peaceful = false;
            return SpecialMove::Ordinary;
        }
        let money = self.hero_extras.money_count(&self.objects);
        let carries_gold = money > 0 || self.hero_extras.hidden_gold(&self.objects, true) > 0;
        if self.monsters.guard_info(guard).corridor.len() == 1
            && let Some(result) = self.guard_waits(guard, hero_in_vault, money, carries_gold)
        {
            return result;
        }
        if self.monsters.guard_info(guard).corridor.len() > 1
            && let Some(result) = self.guard_leads(guard, hero_in_vault, carries_gold)
        {
            return result;
        }
        let info = self.monsters.guard_info(guard);
        // New gold can appear if it was embedded in stone and the hero kicks
        // it, so don't assume that the hero has been warned.
        let gold = info.corridor[info.corridor_start..]
            .iter()
            .map(|spot| spot.position)
            .find(|at| self.level.gold_at(&self.objects, at.x, at.y).is_some());
        if let Some(at) = gold.filter(|_| !info.done) {
            self.guard_picks_corridor_gold(guard, at);
            if !self.monsters.get(guard).peaceful {
                return SpecialMove::Ordinary;
            }
            self.monsters.guard_info_mut(guard).warnings = 5;
            return SpecialMove::Stayed;
        }
        let done = self.monsters.guard_info(guard).done;
        if self.hero.is_farther_than(x, y, 1) || done {
            if !done && self.rng.below(10) == 0 {
                let held = self.hero.stuck_to.is_some()
                    && !self
                        .creature_type(crate::monster::traits::Creature::Hero)
                        .sticks();
                if !self.hero.swallowed && !held {
                    self.guard_says("Move along!");
                }
            }
            self.remove_corridor_and_guard(guard);
            return SpecialMove::Stayed;
        }
        self.guard_digs_on(guard, hero_in_vault)
    }

    /// `guard` stands in the vault's wall and waits for the hero to drop the
    /// gold and come: `None` once the hero is ready to follow.
    /// C: vault.c:gd_move()
    fn guard_waits(
        &mut self,
        guard: MonsterId,
        hero_in_vault: bool,
        money: i64,
        carries_gold: bool,
    ) -> Option<SpecialMove> {
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        if hero_in_vault && (carries_gold || self.hero.is_farther_than(x, y, 1)) {
            let warnings = self.monsters.guard_info(guard).warnings;
            if warnings == 3 && !self.hero.deaf() {
                let what = match (carries_gold, money) {
                    (false, _) => "",
                    (true, 0) => "drop that hidden gold and ",
                    (true, _) => "drop that gold and ",
                };
                let what = format!("{what}follow me!");
                let line = if self.monsters.guard_info(guard).gold_demands != 0 || !carries_gold {
                    format!("I repeat, {what}")
                } else {
                    capitalized(what)
                };
                self.verbalize(&line);
                if carries_gold {
                    self.monsters.guard_info_mut(guard).gold_demands += 1;
                }
            }
            if warnings == 7 {
                self.guard_says("You've been warned, knave!");
                self.monsters.get_mut(guard).peaceful = false;
                self.move_monster_next_to_with(guard, RLOC_NOMSG);
                self.close_guard_entrance(guard, x, y);
                return Some(SpecialMove::Ordinary);
            }
            // Not fair to get mad when the hero has fainted or is paralyzed.
            if self.hero.hunger_state != FAINTED && self.context.multi_turn >= 0 {
                self.monsters.guard_info_mut(guard).warnings += 1;
            }
            return Some(SpecialMove::Stayed);
        }
        if hero_in_vault {
            return None;
        }
        if carries_gold {
            // The hero teleported; the guard's corridor goes away.
            self.relocate_monster_with(guard, RLOC_MSG);
            self.close_guard_entrance(guard, x, y);
            self.monsters.get_mut(guard).peaceful = false;
            self.announce_angry_guard(guard);
            return Some(SpecialMove::Ordinary);
        }
        if self.monsters.monster_distance_to_hero(&self.hero, guard) <= 10 * 10 {
            self.guard_says("Well, begone.");
        }
        self.monsters.guard_info_mut(guard).done = true;
        Some(self.guard_leaves(guard, false, false))
    }

    /// `guard` watches the hero follow through the corridor: `None` if they
    /// behave.
    /// C: vault.c:gd_move()
    fn guard_leads(
        &mut self,
        guard: MonsterId,
        hero_in_vault: bool,
        carries_gold: bool,
    ) -> Option<SpecialMove> {
        let m = self.monsters.get(guard);
        let (x, y) = (m.position.x, m.position.y);
        let hero = self.hero.position;
        let hero_in_corridor = self.monsters.in_guard_corridor(guard, hero);
        let info = self.monsters.guard_info(guard);
        let first = info.corridor[0];
        if info.corridor.len() > 2
            && self.monsters.in_guard_corridor(guard, Coord { x, y })
            && !info.done
            && !hero_in_corridor
            && self.level.terrain_at(first.position.x, first.position.y) == first.terrain
        {
            let name = self.monster_name_never_it_upper(guard);
            self.print_message(&format!("{name}, confused, disappears."));
            return Some(self.guard_leaves(guard, false, true));
        }
        if !carries_gold || !(hero_in_corridor || hero_in_vault) {
            return None;
        }
        let warn = info.warnings < 6;
        let deaf = self.hero.deaf();
        if deaf && !self.hero.blind() {
            let name = self.monster_name_never_it_upper(guard);
            let his = self.monster_his_never_it(guard);
            self.print_message(&if warn {
                format!("{name} holds out {his} palm demandingly!")
            } else {
                format!("{name} rubs {his} hands with enraged delight!")
            });
        } else if !deaf {
            self.verbalize(if warn {
                "Drop all your gold, scoundrel!"
            } else {
                "So be it, rogue!"
            });
        }
        if warn {
            self.monsters.guard_info_mut(guard).warnings = 6;
            return Some(SpecialMove::Stayed);
        }
        self.monsters.get_mut(guard).peaceful = false;
        Some(SpecialMove::Ordinary)
    }

    /// `guard` extends the corridor by a step towards the goal, or leaves the
    /// hero at a good place.
    /// C: vault.c:gd_move()
    fn guard_digs_on(&mut self, guard: MonsterId, hero_in_vault: bool) -> SpecialMove {
        let m = self.monsters.get(guard);
        let from = m.position;
        let Coord { x, y } = from;
        if !hero_in_vault {
            // Look around (horizontally and vertically only) for accessible
            // places.
            for (near_x, near_y) in [(x - 1, y), (x, y - 1), (x, y + 1), (x + 1, y)] {
                if !is_on_map(near_x, near_y) {
                    continue;
                }
                let terrain = self.level.terrain_at(near_x, near_y);
                if terrain == Terrain::Stone
                    || terrain.is_wall()
                    || terrain.is_pool_type()
                    || self.monsters.in_guard_corridor(
                        guard,
                        Coord {
                            x: near_x,
                            y: near_y,
                        },
                    )
                    || !self
                        .level
                        .in_rooms(near_x, near_y, Some(RoomKind::Vault))
                        .is_empty()
                {
                    continue;
                }
                // Seems we found a good place to leave the hero alone.
                let to = Coord {
                    x: near_x,
                    y: near_y,
                };
                self.monsters.guard_info_mut(guard).done = true;
                if terrain < Terrain::Door {
                    let now = if terrain == Terrain::SecretCorridor {
                        Terrain::Corridor
                    } else {
                        Terrain::Door
                    };
                    self.level.set_vault_terrain(to, now, 0);
                    self.level.delete_engraving_at(near_x, near_y);
                    self.guard_opens_spot(guard, to, terrain);
                }
                self.guard_clears_way(
                    guard,
                    Coord {
                        x: near_x,
                        y: near_y,
                    },
                );
                return self.guard_leaves(guard, false, false);
            }
        }
        let to = loop {
            let goal = self.monsters.guard_info(guard).goal;
            let (to, terrain) = self.level.guard_breaks_through(from, goal);
            if self.guard_opens_spot(guard, to, terrain) {
                break to;
            }
            // Stuck, so try to find a new destination.
            if let Some(new_goal) = self.find_guard_goal(Some(guard)) {
                self.monsters.guard_info_mut(guard).goal = new_goal;
                if new_goal != goal {
                    continue;
                }
            }
            let name = self.monster_name_upper(guard);
            self.print_message(&format!("{name}, confused, disappears."));
            return self.guard_leaves(guard, false, true);
        };
        self.guard_clears_way(guard, to);
        self.monsters.guard_info_mut(guard).last_position = from;
        self.level.take_monster_off_map(x, y);
        self.monsters
            .place_monster(&mut self.level, guard, to.x, to.y);
        if self.level.gold_at(&self.objects, to.x, to.y).is_some() {
            // Pick gold that is already here up now, so that the guard doesn't
            // later think that the hero dropped it.
            self.monster_picks_up_gold(guard);
            if self.can_spot_monster(guard) {
                let name = self.monster_name_upper(guard);
                self.print_message(&format!("{name} picks up some gold."));
            }
        } else {
            self.update_location(to.x, to.y);
        }
        self.remove_corridor_and_guard(guard);
        SpecialMove::Moved
    }

    /// Adds the spot `to`, which was `terrain`, to `guard`'s corridor; false if
    /// the guard is stuck where they are.
    /// C: vault.c:gd_move()
    fn guard_opens_spot(&mut self, guard: MonsterId, to: Coord, terrain: Terrain) -> bool {
        self.display.unblock_point(to.x, to.y); // Doesn't block light.
        if self.display.vision.can_see_location(to.x, to.y) {
            self.update_location(to.x, to.y);
        }
        let flags = self
            .level
            .cell(to)
            .expect("the guard's next spot is beside it, on the map")
            .door_flags;
        let m = self.monsters.get(guard);
        let at = m.position;
        let info = self.monsters.guard_info_mut(guard);
        if to != info.goal || at != info.goal {
            if info.corridor.len() >= MAX_CORRIDOR {
                game_panic("fakecorr overflow");
            }
            info.corridor.push(CorridorSpot {
                position: to,
                terrain,
                flags,
            });
            return true;
        }
        info.done
    }

    /// The hero dies or quits with a vault guard around, who takes the gold.
    /// C: vault.c:paygd()
    pub(crate) fn pay_vault_guard(&mut self) {
        let guard = self.find_vault_guard();
        let money = self.hero_extras.money_count(&self.objects);
        let Some(guard) = guard.filter(|_| money != 0) else {
            return;
        };
        let quiet = self.program.state.output_stopped;
        let to = if self.hero.vault_turns != 0 {
            if !quiet {
                let currency = self.hero.currency(&mut self.rng, money);
                self.your(&format!(
                    "{money} {currency} goes into the Magic Memory Vault."
                ));
            }
            self.hero.position
        } else {
            // A peaceful guard has no "right" to the hero's gold.
            if self.monsters.get(guard).peaceful {
                self.remove_monster(guard);
                return;
            }
            self.move_monster_next_to_with(guard, RLOC_NOMSG);
            if !quiet {
                let name = self.monster_name_upper(guard);
                self.print_message(&format!("{name} remits your gold to the vault."));
            }
            let vault = self.monsters.guard_info(guard).vault_room;
            // From a damaged file the vault may name no room of the level;
            // the gold then stays where the hero is.
            match self.level.random_vault_spot(&mut self.rng, vault) {
                None => self.hero.position,
                Some(to) => {
                    let t = self.catalog.monster_types[self.hero.original_species.index()];
                    let text = format!(
                        "To Croesus: here's the gold recovered from {} the {}.",
                        self.hero_extras.player_name,
                        crate::monster::names::species_name(&t, self.flags.female)
                    );
                    self.make_grave_at(to, Some(&text));
                    to
                }
            }
        };
        for coins in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.get(coins).class == COIN_CLASS {
                self.remove_from_inventory(coins);
                self.place_object(coins, to.x, to.y);
                self.stack_object(coins);
            }
        }
        self.remove_monster(guard);
    }

    /// Whether to hear a guard's patrol: not when the hero is in the vault, or
    /// the guard is about.
    /// C: vault.c:gd_sound()
    pub(crate) fn guard_is_heard(&mut self) -> bool {
        let rooms = self.hero.rooms;
        self.level.vault_occupied(&rooms) == 0 && self.find_vault_guard().is_none()
    }

    /// A guard who sees the hero takes note of `crime`.
    /// C: vault.c:vault_gd_watching()
    pub(crate) fn guard_sees_crime(&mut self, crime: GoldCrime) {
        if let Some(guard) = self.find_vault_guard()
            && self.monsters.get(guard).position.x != 0
            && self.monsters.get(guard).can_see
            && self.monster_can_see_hero(guard)
        {
            self.monsters.guard_info_mut(guard).witness = Some(crime);
        }
    }
}

impl Level {
    /// Where in the vault's wall a guard enters, to lead the hero to `goal`.
    /// C: vault.c:invault()
    fn guard_entrance(&self, hero: &Hero, goal: Coord) -> Option<Coord> {
        let hero = hero.position;
        let Coord { mut x, mut y } = hero;
        let is_room = |x: i16, y: i16| self.terrain_at(x, y) == Terrain::Room;
        if !is_room(x, y) {
            // The hero dug a door and is in it.
            const AROUND: [(i16, i16); 8] = [
                (1, 0),
                (0, 1),
                (-1, 0),
                (0, -1),
                (1, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
            ];
            if let Some((dx, dy)) = AROUND.iter().find(|(dx, dy)| is_room(x + dx, y + dy)) {
                (x, y) = (x + dx, y + dy);
            }
        }
        while is_room(x, y) {
            if (goal.x - x).abs() >= (goal.y - y).abs() {
                x += (goal.x - x).signum();
            } else {
                y += (goal.y - y).signum();
            }
        }
        if (x, y) == (hero.x, hero.y) {
            let at = |dx: i16, dy: i16, wall: Terrain| {
                let terrain = self.terrain_at(x + dx, y + dy);
                (terrain == wall || terrain == Terrain::Door).then_some((x + dx, y + dy))
            };
            (x, y) = at(1, 0, Terrain::HorizontalWall)
                .or_else(|| at(-1, 0, Terrain::HorizontalWall))
                .or_else(|| at(0, 1, Terrain::VerticalWall))
                .or_else(|| at(0, -1, Terrain::VerticalWall))?;
        }
        Some(Coord { x, y })
    }
}

impl HeroExtras {
    /// The gold inside the containers the hero carries.
    /// C: vault.c:hidden_gold()
    pub(crate) fn hidden_gold(&self, objects: &ObjectStore, even_if_unknown: bool) -> i64 {
        let mut value = 0;
        for o in objects.object_chain(self.inventory) {
            let item = objects.get(o);
            if item.contents.is_some() && (item.contents_known || even_if_unknown) {
                value += objects.contained_gold(o, even_if_unknown);
            }
        }
        value
    }
}

impl MonsterStore {
    /// C macro: mextra.h:EGD()
    fn guard_info(&self, guard: MonsterId) -> &GuardInfo {
        self.get(guard)
            .extensions
            .as_ref()
            .and_then(|x| x.guard.as_ref())
            .expect("a vault guard has its extension")
    }

    fn guard_info_mut(&mut self, guard: MonsterId) -> &mut GuardInfo {
        self.get_mut(guard)
            .extensions
            .as_mut()
            .and_then(|x| x.guard.as_mut())
            .expect("a vault guard has its extension")
    }

    /// C: vault.c:in_fcorridor()
    fn in_guard_corridor(&self, guard: MonsterId, at: Coord) -> bool {
        let info = self.guard_info(guard);
        info.corridor[info.corridor_start.min(info.corridor.len())..]
            .iter()
            .any(|spot| spot.position == at)
    }
}

impl Level {
    /// Changes what is at (`x`, `y`).
    fn set_vault_terrain(&mut self, at: Coord, terrain: Terrain, flags: u8) {
        let cell = self
            .cell_mut(at)
            .expect("a spot the guard changes is on the map");
        cell.terrain = terrain;
        cell.door_flags = flags;
    }

    /// As a temporary corridor is removed, its spot (`x`, `y`) and what is
    /// next to it become dark, so that light does not reappear if a new tunnel
    /// goes through the same area.
    /// C: vault.c:blackout()
    fn black_out(&mut self, x: i16, y: i16) {
        for i in x - 1..=x + 1 {
            for j in y - 1..=y + 1 {
                if !is_on_map(i, j) {
                    continue;
                }
                let at = Coord { x: i, y: j };
                let cell = self.cell_mut(at).expect("is_on_map() was checked first");
                if cell.terrain == Terrain::Stone {
                    cell.lit = false;
                    self.set_was_lit(at, false);
                }
                self.unset_seen_angles(x, y, i, j);
            }
        }
    }

    /// The room, if a vault, among those that the hero is in; 0 if none is.
    /// C: vault.c:vault_occupied()
    pub(crate) fn vault_occupied(&self, rooms: &RoomString) -> u8 {
        rooms
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .find(|&c| {
                self.room_by_c_index(usize::from(c - ROOM_OFFSET))
                    .is_some_and(|room| room.kind == RoomKind::Vault)
            })
            .unwrap_or(0)
    }

    /// Makes a corridor or doorway next to `from` in the direction of `goal`;
    /// its position, and what was there.
    /// C: vault.c:gd_move()
    fn guard_breaks_through(&mut self, from: Coord, goal: Coord) -> (Coord, Terrain) {
        let Coord { x, y } = from;
        let dx = (goal.x - x).signum();
        let mut dy = (goal.y - y).signum();
        let (mut near_x, mut near_y) = (x, y);
        if (goal.x - x).abs() >= (goal.y - y).abs() {
            near_x += dx;
        } else {
            near_y += dy;
        }
        loop {
            let terrain = self.terrain_at(near_x, near_y);
            let to = Coord {
                x: near_x,
                y: near_y,
            };
            if terrain == Terrain::Stone {
                self.set_vault_terrain(to, Terrain::Corridor, 0);
                return (to, terrain);
            }
            let (beyond_x, beyond_y) = (near_x + near_x - x, near_y + near_y - y);
            // It must be a wall here.
            if is_on_map(beyond_x, beyond_y) && self.terrain_at(beyond_x, beyond_y).is_room() {
                self.set_vault_terrain(to, Terrain::Door, D_NODOOR);
                self.delete_engraving_at(beyond_x, beyond_y);
                return (to, terrain);
            }
            if dy != 0 && near_x != x {
                (near_x, near_y) = (x, y + dy);
                continue;
            }
            if dx != 0 && near_y != y {
                (near_x, near_y) = (x + dx, y);
                dy = 0;
                continue;
            }
            if terrain.is_room() {
                self.set_vault_terrain(to, Terrain::Door, D_NODOOR);
                self.delete_engraving_at(beyond_x, beyond_y);
            } else {
                self.set_vault_terrain(to, Terrain::Corridor, 0);
            }
            return (to, terrain);
        }
    }

    /// A spot in vault `room`, which is two squares wide and high.
    /// None if `room` is not a room of the level.
    fn random_vault_spot(&self, rng: &mut GameRng, room: usize) -> Option<Coord> {
        let room = self.room_by_c_index(room)?;
        let (low_x, low_y) = (room.low_x, room.low_y);
        let x = low_x + rng.below(2) as i16;
        let y = low_y + rng.below(2) as i16;
        Some(Coord { x, y })
    }
}

impl Hero {
    /// Whether the hero is more than `n` squares away from (`x`, `y`).
    /// C: apply.c:um_dist()
    pub(crate) fn is_farther_than(&self, x: i16, y: i16, n: i16) -> bool {
        let hero = self.position;
        (hero.x - x).abs() > n || (hero.y - y).abs() > n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's um_dist() in apply.c: farther than `n` along either axis.
    #[test]
    fn distance_is_counted_along_each_axis() {
        let hero = Hero {
            position: Coord { x: 10, y: 10 },
            ..Hero::default()
        };
        for (x, y, n, expected) in [
            (12, 10, 2, false),
            (13, 10, 2, true),
            (10, 7, 2, true),
            (8, 8, 2, false),
            (10, 10, 0, false),
            (11, 10, 0, true),
        ] {
            assert_eq!(hero.is_farther_than(x, y, n), expected, "{x},{y} {n}");
        }
    }
}

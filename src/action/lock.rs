// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from lock.c, trap.c, objnam.c, cmd.c,
// pickup.c, artifact.c and potion.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Doors, boxes and their locks: opening and closing, picking and forcing,
//! and the traps on them.
//!
//! C: lock.c
//! C: trap.c

use crate::command::CommandResult;
use crate::dungeon::level::{
    D_BROKEN, D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED, Level, Terrain,
};
use crate::flags::{AUTOUNLOCK_APPLY_KEY, AUTOUNLOCK_KICK, AUTOUNLOCK_UNTRAP};
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Context, Game, MonsterId, ObjectId};
use crate::game_loop::OccupationAction;
use crate::monster::MonsterStore;
use crate::monster::body_parts::FINGER;
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::object::OBJ_FLOOR;
use crate::object::ObjectStore;
use crate::object::names::grammar::{an, capitalized};
use crate::shop::goods::Alteration;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// The lock that the hero is picking or forcing.
/// C: struct xlock_s
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LockWork {
    pub(crate) door: Option<Coord>,
    /// C: box
    pub(crate) container: Option<ObjectId>,
    /// The type of tool; when forcing, 1 for a blade and 0 for something
    /// blunt.
    /// C: picktyp
    pub(crate) tool: i16,
    pub(crate) chance: i32,
    /// C: usedtime
    pub(crate) used_time: i32,
    /// The tool finds traps.
    /// C: magic_key
    pub(crate) finds_traps: bool,
}

impl Game {
    /// Asks `query`; `q` if the player answers with Escape.
    /// C macro: hack.h:ynq()
    pub(crate) fn ask_yes_no_quit(&mut self, query: &str) -> u8 {
        self.ask_yes_no(query, "ynq", b'q', true)
    }

    /// What the hero is doing to the lock.
    /// C: lock.c:lock_action()
    fn lock_action(&self) -> &'static str {
        let work = self.context.loop_state.lock_work;
        if let Some(door) = work.door {
            // Target is currently unlocked: trying to lock it.
            if self
                .level
                .cell(door)
                .expect("the lock work's door is next to the hero, on the map")
                .door_flags
                & D_LOCKED
                == 0
            {
                return "locking the door";
            }
        } else if let Some(container) = work.container {
            let o = self.objects.get(container);
            if !o.locked {
                return if o.kind == CHEST {
                    "locking the chest"
                } else {
                    "locking the box"
                };
            }
        }
        // Otherwise we're trying to unlock it.
        match (ObjectTypeId(work.tool), work.door, work.container) {
            (LOCK_PICK | CREDIT_CARD, ..) => "picking the lock",
            (_, Some(_), _) => "unlocking the door",
            (_, _, Some(container)) if self.objects.get(container).kind == CHEST => {
                "unlocking the chest"
            }
            (_, _, Some(_)) => "unlocking the box",
            _ => "picking the lock",
        }
    }

    /// The hero goes on with a lock, as an occupation: 1 if it is not done.
    /// C: lock.c:picklock()
    pub(crate) fn pick_at_lock(&mut self) -> i32 {
        let work = self.context.loop_state.lock_work;
        let hero = self.hero.position;
        let ahead = Coord {
            x: hero.x + self.hero.dx as i16,
            y: hero.y + self.hero.dy as i16,
        };
        if let Some(container) = work.container {
            let here = self.objects.contains(container) && {
                let o = self.objects.get(container);
                o.location == OBJ_FLOOR
                    && o.position
                        == (Coord {
                            x: hero.x,
                            y: hero.y,
                        })
            };
            if !here {
                self.context.loop_state.lock_work.used_time = 0; // You or it moved.
                return 0;
            }
        } else {
            let flags = work.door.filter(|&door| door == ahead).map(|door| {
                self.level
                    .cell(door)
                    .expect("the lock work's door is next to the hero, on the map")
                    .door_flags
            });
            let problem = match flags {
                None => Some(None), // You moved.
                Some(D_NODOOR) => Some(Some("This doorway has no door.")),
                Some(D_ISOPEN) => Some(Some("You cannot lock an open door.")),
                Some(D_BROKEN) => Some(Some("This door is broken.")),
                Some(_) => None,
            };
            if let Some(text) = problem {
                if let Some(text) = text {
                    self.print_message(text);
                }
                self.context.loop_state.lock_work.used_time = 0;
                return 0;
            }
        }
        self.context.loop_state.lock_work.used_time += 1;
        if work.used_time >= 50 || self.hero.has_no_hands(&self.catalog) {
            let action = self.lock_action();
            self.you(&format!("give up your attempt at {action}."));
            self.exercise(A_DEX, true); // Even if you don't succeed.
            self.context.loop_state.lock_work.used_time = 0;
            return 0;
        }
        if self.rng.below(100) >= work.chance {
            return 1; // Still busy.
        }
        self.lock_yields();
        self.context.loop_state.lock_work.used_time = 0;
        0
    }

    /// The lock that the hero works on turns.
    /// C: lock.c:picklock()
    fn lock_yields(&mut self) {
        let work = self.context.loop_state.lock_work;
        let door_flags = |g: &Game| {
            work.door.map_or(0, |door| {
                g.level
                    .cell(door)
                    .expect("the lock work's door is next to the hero, on the map")
                    .door_flags
            })
        };
        let trapped = match work.container {
            Some(container) => self.objects.get(container).trapped,
            None => door_flags(self) & D_TRAPPED != 0,
        };
        // Using the Master Key of Thievery finds traps if its bless/curse
        // state is adequate.
        if trapped && work.finds_traps {
            self.context.loop_state.lock_work.chance += 20; // Less effort needed next time.
            if let Some(container) = work.container {
                if !self.objects.get(container).trap_known {
                    self.you("find a trap!");
                }
                self.objects.get_mut(container).trap_known = true;
            }
            if self.ask_yes_or_no("Do you want to try to disarm it?") == b'y' {
                let (what, locked) = if let Some(container) = work.container {
                    let o = self.objects.get_mut(container);
                    o.trapped = false;
                    o.trap_known = true; // Known not to be trapped.
                    (if o.kind == CHEST { "chest" } else { "box" }, o.locked)
                } else {
                    let door = work
                        .door
                        .expect("lock work is on a container or else a door");
                    let cell = self
                        .level
                        .cell_mut(door)
                        .expect("the lock work's door is next to the hero, on the map");
                    cell.door_flags &= !D_TRAPPED;
                    ("door", cell.door_flags & D_LOCKED != 0)
                };
                let un = if locked { "" } else { "un" };
                self.you(&format!(
                    "succeed in disarming the trap.  The {what} is still {un}locked."
                ));
                self.exercise(A_WIS, true);
            } else {
                let action = self.lock_action();
                self.you(&format!("stop {action}."));
                self.exercise(A_WIS, false);
            }
            return;
        }
        let action = self.lock_action();
        self.you(&format!("succeed in {action}."));
        if let Some(door) = work.door {
            let flags = door_flags(self);
            if flags & D_TRAPPED != 0 {
                self.body_part_trapped("door", true);
                self.level
                    .cell_mut(door)
                    .expect("the lock work's door is next to the hero, on the map")
                    .door_flags = D_NODOOR;
                self.display.unblock_point(door.x, door.y);
                if self.level.shop_room_at(door.x, door.y) != 0 {
                    self.add_damage(door.x, door.y, crate::action::digging::SHOP_DOOR_COST);
                }
                self.update_location(door.x, door.y);
            } else {
                self.level
                    .cell_mut(door)
                    .expect("the lock work's door is next to the hero, on the map")
                    .door_flags = if flags & D_LOCKED != 0 {
                    D_CLOSED
                } else {
                    D_LOCKED
                };
            }
        } else if let Some(container) = work.container {
            let o = self.objects.get_mut(container);
            o.locked = !o.locked;
            o.lock_known = true;
            if o.trapped {
                self.chest_trap(container, FINGER, false);
            }
        }
        self.exercise(A_DEX, true);
    }

    /// The hero has broken the lock of `container`, and perhaps all of it.
    /// C: lock.c:breakchestlock()
    pub(super) fn break_container_lock(&mut self, container: ObjectId, destroy: bool) {
        if !destroy {
            // Bill for the box but not for its contents.
            let contents = self.objects.get_mut(container).contents.take();
            self.pay_for_alteration(container, Alteration::BreakLock);
            let o = self.objects.get_mut(container);
            o.contents = contents;
            o.locked = false;
            o.lock_broken = true;
            o.lock_known = true;
            return;
        }
        // Container has been destroyed.
        let Coord { x, y } = self.hero.position;
        let shopkeeper = if self.hero.shops[0] != 0 && self.is_costly_spot(x, y) {
            self.shopkeeper_of(self.hero.shops[0])
        } else {
            None
        };
        let peaceful = shopkeeper.is_some_and(|s| self.monsters.get(s).peaceful);
        let mut loss = 0;
        let name = self.object_name(container);
        let the = self.catalog.the(&mut self.program, &name);
        self.print_message(&format!("In fact, you've totally destroyed {the}."));
        // Put the contents on ground at the hero's feet.
        while let Some(object) = self.objects.get(container).contents {
            self.extract_object(object);
            if self.rng.below(3) == 0 || self.objects.get(object).class == POTION_CLASS {
                self.report_shattering(object);
                if shopkeeper.is_some() {
                    loss += self.steal_from_shop(object, x, y, peaceful, true);
                }
                if self.objects.get(object).quantity == 1 {
                    self.delete_object(object, None);
                    continue;
                }
                // This works because we're sure to have at least 1 left;
                // otherwise it would fail since object is not in inventory.
                self.use_up(object);
            }
            if self.objects.get(container).kind == ICE_BOX
                && self.objects.get(object).kind == CORPSE
            {
                let o = self.objects.get_mut(object);
                o.age = self.clock.moves - o.age; // Actual age.
                self.start_corpse_timeout(object);
            }
            self.place_object(object, x, y);
            self.stack_object(object);
        }
        if shopkeeper.is_some() {
            loss += self.steal_from_shop(container, x, y, peaceful, true);
        }
        if loss != 0 {
            let zorkmids = self.hero.currency(&mut self.rng, loss);
            self.you(&format!("owe {loss} {zorkmids} for objects destroyed."));
        }
        self.destroy_object(container);
    }

    /// The hero goes on forcing a lock, as an occupation: 1 if it is not done.
    /// C: lock.c:forcelock()
    pub(crate) fn force_at_lock(&mut self) -> i32 {
        let work = self.context.loop_state.lock_work;
        let hero = self.hero.position;
        let Some(container) = work.container.filter(|&c| {
            self.objects.contains(c) && {
                let o = self.objects.get(c);
                o.position
                    == (Coord {
                        x: hero.x,
                        y: hero.y,
                    })
            }
        }) else {
            self.context.loop_state.lock_work.used_time = 0; // You or it moved.
            return 0;
        };
        let pries = work.tool != 0;
        let skill = if pries { A_DEX } else { A_STR };
        self.context.loop_state.lock_work.used_time += 1;
        let weapon = self.hero_extras.worn.weapon;
        let Some(weapon) =
            weapon.filter(|_| work.used_time < 50 && !self.hero.has_no_hands(&self.catalog))
        else {
            self.you("give up your attempt to force the lock.");
            if work.used_time + 1 >= 50 {
                // You made the effort.
                self.exercise(skill, true);
            }
            self.context.loop_state.lock_work.used_time = 0;
            return 0;
        };
        if pries {
            // Blade.
            let o = self.objects.get(weapon);
            let (special, cursed, several) = (i32::from(o.special), o.cursed, o.quantity > 1);
            let erosion = i32::from(o.erosion.max(o.corrosion));
            // For a +0 weapon, probability that it survives an unsuccessful
            // attempt to force the lock is (.992)^50 = .67.
            if self.rng.below(1000 - special) > 992 - erosion * 10
                && !cursed
                && !self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, weapon, 0, 99)
            {
                let name = self.object_name(weapon);
                let your = if several { "One of your" } else { "Your" };
                self.print_message(&format!("{your} {name} broke!"));
                self.use_up(weapon);
                self.you("give up your attempt to force the lock.");
                self.exercise(A_DEX, true);
                self.context.loop_state.lock_work.used_time = 0;
                return 0;
            }
        } else {
            self.wake_nearby_monsters(false); // Due to hammering on the container.
        }
        if self.rng.below(100) >= work.chance {
            return 1; // Still busy.
        }
        self.you("succeed in forcing the lock.");
        self.exercise(skill, true);
        // Breakchestlock() might destroy the container; if so, the pick's
        // context will be cleared, but keep it simple.
        let destroy = !pries && self.rng.below(3) == 0;
        self.break_container_lock(container, destroy);
        self.context.reset_lock_work();
        0
    }

    /// Tells a lock being picked with artifact `object` whether it finds
    /// traps, now that `object` may have been blessed or cursed.
    /// C: lock.c:maybe_reset_magic_key()
    pub(crate) fn maybe_reset_magic_key(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.artifact != 0 && self.context.loop_state.lock_work.tool == o.kind.0 {
            self.context.loop_state.lock_work.finds_traps =
                self.objects.is_magic_key(&self.hero_extras, object);
        }
    }

    /// The hero uses `tool` on a lock: of `container` at their feet, of the
    /// door at `at`, or asks which. True if that took time or told them
    /// something.
    /// C: lock.c:pick_lock()
    pub(crate) fn pick_lock(
        &mut self,
        tool: Option<ObjectId>,
        at: Option<Coord>,
        container: Option<ObjectId>,
    ) -> bool {
        // Without a tool, a trap is looked for.
        let kind = tool.map_or(STRANGE_OBJECT, |tool| self.objects.get(tool).kind);
        let finds_traps = |game: &Self| {
            tool.is_some_and(|tool| game.objects.is_magic_key(&game.hero_extras, tool))
        };
        // Check whether we're resuming an interrupted previous attempt.
        let work = self.context.loop_state.lock_work;
        if work.used_time != 0 && kind.0 == work.tool {
            let reach = work.container.is_some() && !self.can_reach_floor(true);
            if self.hero.has_no_hands(&self.catalog) || self.hero.swallowed || reach {
                let what = if self.hero.has_no_hands(&self.catalog) {
                    match kind {
                        CREDIT_CARD => "hold the card",
                        LOCK_PICK => "hold the pick",
                        _ => "hold the key",
                    }
                } else {
                    "reach the lock"
                };
                self.print_message(&format!("Unfortunately, you can no longer {what}."));
                self.context.reset_lock_work();
                return true;
            }
            let action = self.lock_action();
            self.you(&format!("resume your attempt at {action}."));
            self.context.loop_state.lock_work.finds_traps = finds_traps(self);
            self.context
                .set_occupation(OccupationAction::PickLock, action, 0);
            return true;
        }
        if self.hero.has_no_hands(&self.catalog) {
            // Only a hero with hands gets here without a tool.
            let name = tool.map_or_else(String::new, |tool| self.full_object_name(tool));
            self.you_cant(&format!("hold {name} -- you have no hands!"));
            return false;
        }
        if self.hero.swallowed {
            let or = if kind == CREDIT_CARD { "" } else { "lock or " };
            let name = self.monster_name(
                self.hero
                    .stuck_to
                    .expect("a swallowed hero is held by the engulfer"),
            );
            self.you_cant(&format!("{or}unlock {name}."));
            return false;
        }
        let spot = match at {
            Some(at) => at,
            None => match self.ask_adjacent_location(None, Some("Invalid location!")) {
                Some(at) => at,
                None => return false,
            },
        };
        let automatic = at.is_some() || container.is_some();
        let chance = if self.hero.is_at(spot.x, spot.y) {
            match self.pick_container_lock(tool, automatic, container) {
                Ok(chance) => chance,
                Err(learned) => return learned,
            }
        } else {
            let tool = tool.expect("only containers are tried without a tool");
            match self.pick_door_lock(tool, spot, automatic) {
                Ok(chance) => chance,
                Err(learned) => return learned,
            }
        };
        if let Some(tool) = tool
            && self.objects.get(tool).artifact != 0
        {
            self.artifact_speaks(tool);
        }
        self.context.action.hero_moved = false;
        let finds_traps = finds_traps(self);
        let work = &mut self.context.loop_state.lock_work;
        work.chance = chance;
        work.tool = kind.0;
        work.finds_traps = finds_traps;
        work.used_time = 0;
        let action = self.lock_action();
        self.context
            .set_occupation(OccupationAction::PickLock, action, 0);
        true
    }

    /// Chooses a box at the hero's feet to use `tool` on: the chance that each
    /// try works, or if there is none, whether the hero learned something.
    /// C: lock.c:pick_lock()
    fn pick_container_lock(
        &mut self,
        tool: Option<ObjectId>,
        automatic: bool,
        wanted: Option<ObjectId>,
    ) -> Result<i32, bool> {
        let Coord { x, y } = self.hero.position;
        let kind = tool.map_or(STRANGE_OBJECT, |tool| self.objects.get(tool).kind);
        // Pick lock on a container.
        if self.hero.dz < 0 && !automatic {
            // Beware stale u.dz value.
            let there = if self.hero.levitation() {
                "here"
            } else {
                "there"
            };
            self.there(&format!("isn't any sort of lock up {there}."));
            return Err(true);
        } else if self.level.is_lava(x, y) {
            let name = tool.map_or_else(String::new, |tool| self.your_object_name(tool));
            self.print_message(&format!("Doing that would probably melt {name}."));
            return Err(true);
        } else if self.is_pool(x, y) && !self.underwater() {
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.print_message_the(&format!("{water} has no lock."));
            return Err(true);
        }
        let mut any = false;
        let index = crate::dungeon::level::cell_index(x, y);
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            // In case of automatic unlocking, act on the container directly.
            let o = self.objects.get(object);
            if (automatic && Some(object) != wanted) || !matches!(o.kind, LARGE_BOX | CHEST) {
                continue;
            }
            any = true;
            let (broken, locked) = (o.lock_broken, o.locked);
            if !self.can_reach_floor(true) {
                let name = self.object_name(object);
                let the = self.catalog.the(&mut self.program, &name);
                self.you_cant(&format!("reach {the} from up here."));
                return Err(true);
            }
            if automatic
                && self.flags.autounlock & AUTOUNLOCK_UNTRAP != 0
                && self.could_untrap(false, true)
            {
                let o = self.objects.get(object);
                let answer = if !o.trap_known {
                    let name = self.fit_name(
                        object,
                        "Check  for a trap?".len(),
                        Game::your_object_name,
                        Game::your_simple_name,
                    );
                    let name = name.as_deref().unwrap_or("this");
                    self.ask_yes_no_quit(&format!("Check {name} for a trap?"))
                } else if o.trapped {
                    b'y'
                } else {
                    b'n'
                };
                match answer {
                    b'n' => {}
                    b'q' => return Err(false),
                    _ => {
                        let sure = self.hero_extras.has_magic_key(&self.objects);
                        let confused =
                            self.hero.has_property(CONFUSION) || self.hero.hallucination();
                        self.untrap_box(object, sure, confused);
                        return Err(true); // Even if no trap found.
                    }
                }
            }
            if automatic && self.flags.autounlock & AUTOUNLOCK_APPLY_KEY != 0 {
                let Some(tool) = tool else {
                    return Err(false);
                };
                let name = self
                    .fit_name(
                        tool,
                        "Unlock it with ?".len(),
                        Game::your_object_name,
                        Game::your_simple_name,
                    )
                    .unwrap_or_else(|| "that".to_owned());
                if self.ask_yes_no_quit(&format!("Unlock it with {name}?")) != b'y' {
                    return Err(false);
                }
            } else {
                let verb = if broken {
                    "fix its lock"
                } else if !locked {
                    "lock it"
                } else if kind != LOCK_PICK {
                    "unlock it"
                } else {
                    "pick its lock"
                };
                let suffix = format!(" here; {verb}?");
                let query = self.query_about(object, "There is ", &suffix, "a box");
                self.objects.get_mut(object).lock_known = true;
                match self.ask_yes_no_quit(&query) {
                    b'q' => return Err(false),
                    b'n' => continue, // Try next box.
                    _ => {}
                }
            }
            if broken {
                let name = tool.map_or_else(String::new, |tool| self.a_simple_object_name(tool));
                self.you_cant(&format!("fix its broken lock with {name}."));
                return Err(true);
            }
            if kind == CREDIT_CARD && !locked {
                // Credit cards are only good for unlocking.
                let name = an(&self.catalog.simple_type_name(&self.hero_extras, kind));
                self.you_cant(&format!("do that with {name}."));
                return Err(true);
            }
            if automatic
                && tool.is_some_and(|tool| {
                    self.hero_touches_artifact(tool)
                        == crate::object::artifact::ArtifactTouch::Evaded
                })
            {
                return Err(true);
            }
            let dexterity = i32::from(self.current_attribute(A_DEX));
            let rogue = i32::from(self.hero_extras.role.species == PM_ROGUE);
            let mut chance = match kind {
                CREDIT_CARD => dexterity + 20 * rogue,
                LOCK_PICK => 4 * dexterity + 25 * rogue,
                SKELETON_KEY => 75 + dexterity,
                _ => 0,
            };
            if self.objects.get(object).cursed {
                chance /= 2;
            }
            self.context.loop_state.lock_work.container = Some(object);
            self.context.loop_state.lock_work.door = None;
            return Ok(chance);
        }
        if !any {
            self.there("doesn't seem to be any sort of lock here.");
        }
        Err(true) // Decided against all boxes.
    }

    /// The hero may use `tool` on the door at `at`: the chance that each try
    /// works, or if not, whether the hero learned something.
    /// C: lock.c:pick_lock()
    fn pick_door_lock(&mut self, tool: ObjectId, at: Coord, automatic: bool) -> Result<i32, bool> {
        let Coord { x, y } = at;
        let kind = self.objects.get(tool).kind;
        // Not the hero's location; pick the lock in an adjacent door.
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT {
            self.you_cant("reach over the edge of the pit.");
            return Err(false);
        }
        if let Some(monster) = self.level.monster_at_position(x, y) {
            let disguise = self.monsters.get(monster).appearance_kind();
            if self.can_see_monster(monster)
                && !matches!(disguise, APPEARANCE_FURNITURE | APPEARANCE_OBJECT)
            {
                let m = self.monsters.get(monster);
                if kind == CREDIT_CARD && (m.is_shopkeeper || m.species == PM_ORACLE) {
                    self.verbalize("No checks, no credit, no problem.");
                } else {
                    let name = self.monster_name(monster);
                    self.print_message(&format!("I don't think {name} would appreciate that."));
                }
                return Err(true);
            }
            if self.monsters.is_posing_as_door(monster) {
                // "The door actually was a <mimic>!"
                self.stumble_onto_mimic(monster);
                // Mimic might keep the key (50% chance, 10% for PYEC or MKoT).
                self.monster_may_absorb(monster, tool, 50, 10);
                return Err(true);
            }
        }
        if self.level.terrain_at(x, y) != Terrain::Door {
            let learned = self.learns_by_feeling(x, y);
            let see = if self.hero.blind() { "feel" } else { "see" };
            if self.level.is_drawbridge_wall(x, y) {
                self.you(&format!("{see} no lock on the drawbridge."));
            } else {
                self.you(&format!("{see} no door there."));
            }
            return Err(learned);
        }
        let flags = self
            .level
            .cell(at)
            .expect("terrain_at() found a door there, so it is on the map")
            .door_flags;
        let problem = match flags {
            D_NODOOR => Some("This doorway has no door."),
            D_ISOPEN => Some("You cannot lock an open door."),
            D_BROKEN => Some("This door is broken."),
            _ => None,
        };
        if let Some(text) = problem {
            self.print_message(text);
            return Err(true);
        }
        if self.flags.autounlock & AUTOUNLOCK_UNTRAP != 0 && self.could_untrap(false, false) {
            match self.ask_yes_no_quit("Check this door for a trap?") {
                b'n' => {}
                b'q' => return Err(false),
                _ => {
                    let sure = self.hero_extras.has_magic_key(&self.objects);
                    let confused = self.hero.has_property(CONFUSION) || self.hero.hallucination();
                    self.untrap_door(at, sure, confused);
                    return Err(true); // Even if no trap found.
                }
            }
        }
        // Credit cards are only good for unlocking.
        let locked = flags & D_LOCKED != 0;
        if kind == CREDIT_CARD && !locked {
            self.you_cant("lock a door with a credit card.");
            return Err(true);
        }
        let how = if locked { "Unlock" } else { "Lock" };
        let with = if automatic {
            // A long key name gets shortened to fit.
            let name = self
                .fit_name(
                    tool,
                    format!("{how} it with ?").len(),
                    Game::your_object_name,
                    Game::your_simple_name,
                )
                .unwrap_or_else(|| "that".to_owned());
            format!(" with {name}")
        } else {
            String::new()
        };
        if self.ask_yes_no_quit(&format!("{how} it{with}?")) != b'y' {
            return Err(false);
        }
        if automatic
            && self.hero_touches_artifact(tool) == crate::object::artifact::ArtifactTouch::Evaded
        {
            return Err(true);
        }
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let rogue = i32::from(self.hero_extras.role.species == PM_ROGUE);
        self.context.loop_state.lock_work.door = Some(at);
        self.context.loop_state.lock_work.container = None;
        Ok(match kind {
            CREDIT_CARD => 2 * dexterity + 20 * rogue,
            LOCK_PICK => 3 * dexterity + 30 * rogue,
            _ => 70 + dexterity,
        })
    }

    /// Asks about `object`, between `prefix` and `suffix`, shortened to fit;
    /// `last_resort` is what it is then called.
    /// C: objnam.c:safe_qbuf()
    pub(crate) fn query_about(
        &mut self,
        object: ObjectId,
        prefix: &str,
        suffix: &str,
        last_resort: &str,
    ) -> String {
        let name = self
            .fit_name(
                object,
                prefix.len() + suffix.len(),
                Game::full_object_name,
                Game::a_simple_object_name,
            )
            .unwrap_or_else(|| last_resort.to_owned());
        format!("{prefix}{name}{suffix}")
    }

    /// Asks which place next to the hero, saying `complaint` if it is off the
    /// map.
    /// C: cmd.c:get_adjacent_loc()
    pub(crate) fn ask_adjacent_location(
        &mut self,
        prompt: Option<&str>,
        complaint: Option<&str>,
    ) -> Option<Coord> {
        if !self.get_direction(prompt) {
            self.print_message("Never mind.");
            return None;
        }
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        if crate::dungeon::level::is_on_map(x, y) {
            return Some(Coord { x, y });
        }
        if let Some(complaint) = complaint {
            self.print_message(complaint);
        }
        None
    }

    /// Whether the hero can pry or bash a lock with what they wield.
    /// C: lock.c:u_have_forceable_weapon()
    pub(crate) fn has_forcing_weapon(&self) -> bool {
        let Some(weapon) = self.hero_extras.worn.weapon else {
            return false;
        };
        let o = self.objects.get(weapon);
        if o.class != WEAPON_CLASS && !self.objects.is_weapon_tool(&self.catalog, weapon) {
            return o.class == ROCK_CLASS;
        }
        let skill = SkillKind(self.catalog.object_types.types[o.kind.index()].subtype);
        (P_DAGGER..=P_LANCE).contains(&skill) && skill != P_FLAIL
    }

    /// Tries to force a chest with the wielded weapon.
    /// C: lock.c:doforce()
    pub(crate) fn force_command(&mut self) -> CommandResult {
        if self.hero.swallowed {
            self.you_cant("force anything from inside here.");
            return CommandResult::OK;
        }
        if !self.has_forcing_weapon() {
            let text = match self.hero_extras.worn.weapon {
                None => "when not wielding a weapon",
                Some(weapon) => {
                    let o = self.objects.get(weapon);
                    let several = o.quantity > 1;
                    match (
                        o.class != WEAPON_CLASS
                            && !self.objects.is_weapon_tool(&self.catalog, weapon),
                        several,
                    ) {
                        (true, true) => "without proper weapons",
                        (true, false) => "without a proper weapon",
                        (false, true) => "with those weapons",
                        (false, false) => "with that weapon",
                    }
                }
            };
            self.you_cant(&format!("force anything {text}."));
            return CommandResult::OK;
        }
        let Coord { x, y } = self.hero.position;
        if !self.can_reach_floor(true) {
            self.cant_reach_floor(x, y, true, false);
            return CommandResult::OK;
        }
        let weapon = self
            .hero_extras
            .worn
            .weapon
            .expect("has_forcing_weapon() found a wielded weapon");
        let pries = self.objects.is_blade(&self.catalog, weapon)
            && !self.objects.is_pick(&self.catalog, weapon);
        let work = self.context.loop_state.lock_work;
        if work.used_time != 0 && work.container.is_some() && i16::from(pries) == work.tool {
            self.you("resume your attempt to force the lock.");
            self.context
                .set_occupation(OccupationAction::ForceLock, "forcing the lock", 0);
            return CommandResult::TIME;
        }
        // A lock is made only for the honest man, the thief will break it.
        self.context.loop_state.lock_work.container = None;
        let index = crate::dungeon::level::cell_index(x, y);
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            let o = self.objects.get(object);
            if !matches!(o.kind, LARGE_BOX | CHEST) {
                continue;
            }
            if o.lock_broken || !o.locked {
                let how = if o.lock_broken { "broken" } else { "unlocked" };
                // Force doname() to omit known "broken" or "unlocked" prefix so
                // that the message isn't worded redundantly.
                self.objects.get_mut(object).lock_known = false;
                let name = self.full_object_name(object);
                self.there(&format!("is {name} here, but its lock is already {how}."));
                self.objects.get_mut(object).lock_known = true;
                continue;
            }
            let query = self.query_about(object, "There is ", " here; force its lock?", "a box");
            self.objects.get_mut(object).lock_known = true;
            match self.ask_yes_no_quit(&query) {
                b'q' => return CommandResult::OK,
                b'n' => continue,
                _ => {}
            }
            let name = self.your_object_name(weapon);
            if pries {
                self.you(&format!("force {name} into a crack and pry."));
            } else {
                self.you(&format!("start bashing it with {name}."));
            }
            let kind = self.objects.get(weapon).kind.index();
            let chance = i32::from(self.catalog.object_types.types[kind].large_damage) * 2;
            self.context.loop_state.lock_work = LockWork {
                container: Some(object),
                chance,
                tool: i16::from(pries),
                finds_traps: false,
                used_time: 0,
                ..self.context.loop_state.lock_work
            };
            break;
        }
        if self.context.loop_state.lock_work.container.is_some() {
            self.context
                .set_occupation(OccupationAction::ForceLock, "forcing the lock", 0);
        } else {
            self.you("decide not to force the issue.");
        }
        CommandResult::TIME
    }

    /// Whether the hero bumps into a mimic that poses as a door.
    /// C: lock.c:stumble_on_door_mimic()
    pub(super) fn stumbles_on_door_mimic(&mut self, x: i16, y: i16) -> bool {
        if let Some(monster) = self.level.monster_at_position(x, y)
            && self.monsters.is_posing_as_door(monster)
            && !self.hero.has_property(PROT_FROM_SHAPE_CHANGERS)
        {
            self.stumble_onto_mimic(monster);
            return true;
        }
        false
    }

    /// Whether the hero learns something about (`x`, `y`) by feeling there.
    fn learns_by_feeling(&mut self, x: i16, y: i16) -> bool {
        let index = crate::dungeon::level::cell_index(x, y);
        let glyph = self.level.memory[index].glyph;
        self.note_level_features();
        let seen = self.level.memory[index].last_seen_terrain;
        self.feel_location(x, y);
        let now = &self.level.memory[index];
        now.glyph != glyph || now.last_seen_terrain != seen
    }

    /// C: lock.c:doopen()
    pub(crate) fn open_command(&mut self) -> CommandResult {
        self.open_at(None)
    }

    /// Tries to open the door at `at`, as walking into it with the
    /// `autoopen` option does.
    pub(crate) fn open_door_in_direction(&mut self, at: Coord) -> CommandResult {
        self.open_at(Some(at))
    }

    /// Tries to open the door at `at`, or asks which.
    /// C: lock.c:doopen_indir()
    fn open_at(&mut self, at: Option<Coord>) -> CommandResult {
        let mut result = CommandResult::OK;
        if self.hero.has_no_hands(&self.catalog) {
            self.you_cant("open anything -- you have no hands!");
            return CommandResult::OK;
        }
        let hero = self.hero.position;
        let in_pit =
            self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT;
        let spot = match at {
            Some(at) => at,
            None => {
                let prompt = (in_pit
                    && !self
                        .level
                        .containers_at(&self.objects, hero.x, hero.y)
                        .is_empty())
                .then_some("Open where? [.>]");
                match self.ask_adjacent_location(prompt, None) {
                    Some(at) => at,
                    None => return CommandResult::OK,
                }
            }
        };
        let Coord { x, y } = spot;
        // Open at yourself/up/down: switch to loot unless there is a closed
        // door here (possible with Passes_walls) and direction isn't 'down'.
        if self.hero.is_at(x, y) && (self.hero.dz > 0 || !self.level.closed_door(x, y)) {
            return self.loot_command();
        }
        // This used to be done prior to get_adjacent_loc() but doing so was
        // incorrect once open at hero's spot became an alternate way to loot.
        if in_pit {
            self.you_cant("reach over the edge of the pit.");
            return CommandResult::OK;
        }
        if self.stumbles_on_door_mimic(x, y) {
            return CommandResult::TIME;
        }
        // When choosing a direction is impaired, use a turn regardless of
        // whether a door is successfully targeted.
        if self.hero.confusion() || self.hero.stunned() {
            result = CommandResult::TIME;
        }
        {
            let index = crate::dungeon::level::cell_index(x, y);
            let glyph = self.level.memory[index].glyph;
            self.note_level_features();
            let seen = self.level.memory[index].last_seen_terrain;
            self.update_location(x, y);
            let now = &self.level.memory[index];
            if now.glyph != glyph || now.last_seen_terrain != seen {
                result = CommandResult::TIME; // Learned something.
            }
        }
        let door = *self
            .level
            .cell(spot)
            .expect("open_at() is given a spot next to the hero, on the map");
        if let Some(raised) = self.level.drawbridge_state(x, y) {
            if raised {
                self.there("is no obvious way to open the drawbridge.");
            } else {
                self.print_message_the("drawbridge is already open.");
            }
            return result;
        }
        if door.terrain != Terrain::Door {
            if self.level.containers_at(&self.objects, x, y).is_empty() {
                let see = if self.hero.blind() { "feel" } else { "see" };
                self.you(&format!("{see} no door there."));
            } else {
                let seems = if self.hero.blind() { "Feels" } else { "Seems" };
                self.print_message(&format!("{seems} like something lootable over there."));
            }
            return result;
        }
        if door.door_flags & D_CLOSED == 0 {
            let (text, locked) = match door.door_flags {
                D_BROKEN => (" is broken", false),
                D_NODOOR => ("way has no door", false),
                D_ISOPEN => (" is already open", false),
                _ => (" is locked", true),
            };
            self.interface.set_message_location(x, y);
            self.print_message(&format!("This door{text}."));
            if locked && self.flags.autounlock != 0 {
                self.hero.dz = 0; // Should already be 0 since hero moved toward door.
                let unlocks = |how| self.flags.autounlock & how != 0;
                let tool = unlocks(AUTOUNLOCK_APPLY_KEY)
                    .then(|| self.hero_extras.lock_tool(&self.objects, true))
                    .flatten();
                if tool.is_some() {
                    return if self.pick_lock(tool, Some(spot), None) {
                        CommandResult::TIME
                    } else {
                        CommandResult::OK
                    };
                }
                // Kicking is different when mounted.
                if unlocks(AUTOUNLOCK_KICK)
                    && self.hero.steed.is_none()
                    && self.ask_yes_no_quit("Kick it?") == b'y'
                {
                    self.context.queue_extended_command("kick");
                    let hero = self.hero.position;
                    let direction = ((x - hero.x).signum(), (y - hero.y).signum(), 0);
                    self.context
                        .queue_direction(direction.0, direction.1, direction.2);
                    // Time passes when the kick takes place.
                    return CommandResult::OK;
                }
            }
            return result;
        }
        if self.catalog.monster_types[self.hero.current_species.index()].is_very_small() {
            self.print_message("You're too small to pull the door open.");
            return result;
        }
        // Door is known to be CLOSED.
        let luck = self.luck();
        if self.rng.luck_adjusted(20, luck) < self.door_handling() {
            self.interface.set_message_location(x, y);
            self.print_message_the("door opens.");
            if door.door_flags & D_TRAPPED != 0 {
                self.body_part_trapped("door", true);
                self.level
                    .cell_mut(spot)
                    .expect("open_at() is given a spot next to the hero, on the map")
                    .door_flags = D_NODOOR;
                if self.level.shop_room_at(x, y) != 0 {
                    self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                }
            } else {
                self.level
                    .cell_mut(spot)
                    .expect("open_at() is given a spot next to the hero, on the map")
                    .door_flags = D_ISOPEN;
            }
            self.feel_or_update_location(x, y); // The hero knows the door is open.
            self.recalculate_block_point(x, y); // Vision: new see through there.
        } else {
            self.exercise(A_STR, true);
            self.interface.set_message_location(x, y);
            self.print_message_the("door resists!");
        }
        CommandResult::TIME
    }

    /// How well the hero does with doors.
    /// C: lock.c:doopen_indir()
    fn door_handling(&self) -> i32 {
        (i32::from(self.condensed_strength())
            + i32::from(self.current_attribute(A_DEX))
            + i32::from(self.current_attribute(A_CON)))
            / 3
    }

    /// Whether something stands or lies in the doorway at (`x`, `y`), which is
    /// said unless `quietly`.
    /// C: lock.c:obstructed()
    pub(super) fn doorway_is_obstructed(&mut self, x: i16, y: i16, quietly: bool) -> bool {
        let monster = self.level.monster_at_position(x, y);
        let disguise = monster.map(|m| self.monsters.get(m).appearance_kind());
        if let Some(monster) = monster
            && !matches!(disguise, Some(APPEARANCE_FURNITURE | APPEARANCE_OBJECT))
        {
            if !quietly {
                let mut name = self.monster_name_or_someone_upper(monster);
                let m = self.monsters.get(monster);
                if m.position != (Coord { x, y }) && self.can_spot_monster(monster) {
                    // Monster's tail.
                    name = format!("{} tail", crate::object::names::grammar::possessive(&name));
                }
                self.print_message(&format!("{name} blocks the way!"));
            }
            if !self.can_spot_monster(monster) {
                self.map_invisible(x, y);
            }
            return true;
        }
        if disguise == Some(APPEARANCE_OBJECT)
            || self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_some()
        {
            if !quietly {
                self.print_message("Something's in the way.");
            }
            return true;
        }
        false
    }

    /// Tries to close a door.
    /// C: lock.c:doclose()
    pub(crate) fn close_command(&mut self) -> CommandResult {
        let mut result = CommandResult::OK;
        if self.hero.has_no_hands(&self.catalog) {
            self.you_cant("close anything -- you have no hands!");
            return CommandResult::OK;
        }
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT {
            self.you_cant("reach over the edge of the pit.");
            return CommandResult::OK;
        }
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        if self.hero.is_at(x, y) && !self.hero.has_property(PASSES_WALLS) {
            self.you("are in the way!");
            return CommandResult::TIME;
        }
        let see = if self.hero.blind() { "feel" } else { "see" };
        if !crate::dungeon::level::is_on_map(x, y) {
            self.you(&format!("{see} no door there."));
            return result;
        }
        if self.stumbles_on_door_mimic(x, y) {
            return CommandResult::TIME;
        }
        // When choosing a direction is impaired, use a turn regardless of
        // whether a door is successfully targeted.
        if self.hero.confusion() || self.hero.stunned() {
            result = CommandResult::TIME;
        }
        if self.hero.blind() && self.learns_by_feeling(x, y) {
            result = CommandResult::TIME; // Learned something.
        }
        let at = Coord { x, y };
        let door = *self
            .level
            .cell(at)
            .expect("close_command() checked the spot with is_on_map()");
        if let Some(raised) = self.level.drawbridge_state(x, y) {
            if raised {
                self.print_message_the("drawbridge is already closed.");
            } else {
                self.there("is no obvious way to close the drawbridge.");
            }
            return result;
        }
        if door.terrain != Terrain::Door {
            self.you(&format!("{see} no door there."));
            return result;
        }
        if door.door_flags == D_NODOOR {
            self.print_message("This doorway has no door.");
            return result;
        }
        if self.doorway_is_obstructed(x, y, false) {
            return result;
        }
        if door.door_flags == D_BROKEN {
            self.print_message("This door is broken.");
            return result;
        }
        if door.door_flags & (D_CLOSED | D_LOCKED) != 0 {
            self.print_message("This door is already closed.");
            return result;
        }
        if door.door_flags == D_ISOPEN {
            let small =
                self.catalog.monster_types[self.hero.current_species.index()].is_very_small();
            let riding = self.hero.steed.is_some();
            if small && !riding {
                self.print_message("You're too small to push the door closed.");
                return result;
            }
            if riding || self.rng.below(25) < self.door_handling() {
                self.print_message_the("door closes.");
                self.level
                    .cell_mut(at)
                    .expect("close_command() checked the spot with is_on_map()")
                    .door_flags = D_CLOSED;
                self.feel_or_update_location(x, y); // The hero knows she closed it.
                self.display.block_point(x, y); // Vision: no longer see there.
            } else {
                self.exercise(A_STR, true);
                self.print_message_the("door resists!");
            }
        }
        CommandResult::TIME
    }

    /// `object` breaks with the chest it was in.
    /// C: lock.c:chest_shatter_msg()
    fn report_shattering(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.class == POTION_CLASS {
            let bottle = an(self.hero.bottle_name(&mut self.rng));
            let how = if self.hero.blind() { "hear" } else { "see" };
            self.you(&format!("{how} {bottle} shatter!"));
            let t = self.creature_type(crate::monster::traits::Creature::Hero);
            if !t.breathless() || t.has_eyes() {
                self.potion_vapors(object);
            }
            return;
        }
        // We have functions for distant and singular names, but not one which
        // does _both_: look as if blind.
        let sight = self.hero.properties[BLINDED];
        self.hero.properties[BLINDED].intrinsic = 1;
        self.hero.properties[BLINDED].blocked = WornSlots::empty();
        let thing = self.singular(object, Game::object_name);
        self.hero.properties[BLINDED] = sight;
        let kind = self.objects.get(object).kind.index();
        let how = match self.catalog.object_types.types[kind].material {
            PAPER => "is torn to shreds",
            WAX => "is crushed",
            VEGGY => "is pulped",
            FLESH => "is mashed",
            GLASS => "shatters",
            WOOD => "splinters to fragments",
            _ => "is destroyed",
        };
        let what = capitalized(an(&thing));
        self.print_message(&format!("{what} {how}!"));
    }

    /// The trap on `container` goes off, touched with the hero's `body_part`,
    /// by accident or when `disarming` it: whether the container is gone.
    /// C: trap.c:chest_trap()
    pub(super) fn chest_trap(
        &mut self,
        container: ObjectId,
        body_part: usize,
        disarming: bool,
    ) -> bool {
        if let Some((x, y)) = self.object_location(container) {
            let o = self.objects.get_mut(container);
            o.position = Coord { x, y };
        }
        let o = self.objects.get_mut(container);
        o.trap_known = false; // For xname(); will be set below.
        o.trapped = false; // Trap is one-shot.
        let (x, y) = (o.position.x, o.position.y);
        self.you(if disarming {
            "set it off!"
        } else {
            "trigger a trap!"
        });
        let messages = self.interface.windows.message;
        self.window.display_window(messages, false);
        let luck = self.luck();
        if luck > -13 && self.rng.below(13 + luck) > 7 {
            // Saved by luck: trap went off, but good luck prevents damage.
            let what = match self.rng.below(13) {
                11.. => "explosive charge is a dud",
                9 | 10 => "electric charge is grounded",
                7 | 8 => "flame fizzles out",
                4..=6 => "poisoned needle misses",
                _ => "gas cloud blows away",
            };
            self.print_message(&format!("But luckily the {what}!"));
            self.objects.get_mut(container).trap_known = true;
            return false;
        }
        let which = if self.rng.below(20) == 0 {
            self.rng.below(26)
        } else if luck >= 13 {
            0
        } else {
            self.rng.below(13 - luck)
        };
        match which {
            21.. => {
                if self.chest_explodes(container, x, y) {
                    return true;
                }
            }
            17..=20 => {
                let name = self.object_name(container);
                let the = self.catalog.the(&mut self.program, &name);
                self.print_message(&format!("A cloud of noxious gas billows from {the}."));
                if self.rng.below(3) != 0 {
                    self.hero_is_poisoned(
                        "gas cloud",
                        A_STR,
                        crate::end_of_game::Killer::An("cloud of poison gas"),
                        15,
                        false,
                    );
                } else {
                    self.create_gas_cloud(x, y, 1, 8);
                }
                self.exercise(A_CON, false);
            }
            13..=16 => {
                let part = self.hero.body_part(&self.catalog, body_part);
                self.you_feel(&format!("a needle prick your {part}."));
                self.hero_is_poisoned(
                    "needle",
                    A_CON,
                    crate::end_of_game::Killer::An("poisoned needle"),
                    10,
                    false,
                );
                self.exercise(A_CON, false);
            }
            9..=12 => self.fire_trap_burns_hero(Some(container)),
            6..=8 => {
                let original = self.rng.dice(4, 4);
                let mut damage = original;
                self.you("are jolted by a surge of electricity!");
                if self.hero.has_property(SHOCK_RES) {
                    let hero = self.hero.position;
                    self.shield_effect(hero.x, hero.y);
                    self.you("don't seem to be affected.");
                    self.monsters_notice_resistance(M_SEEN_ELEC);
                    damage = 0;
                } else {
                    self.monsters_forget_resistance(M_SEEN_ELEC);
                }
                self.destroy_items(AD_ELEC, original);
                if damage != 0 {
                    self.lose_hit_points(damage, "electric shock");
                }
            }
            3..=5 => {
                if self.hero.has_property(FREE_ACTION) {
                    self.you("momentarily stiffen.");
                } else {
                    self.print_message("Suddenly you are frozen in place!");
                    let turns = self.rng.dice(5, 6);
                    self.set_multi_turn(-turns);
                    self.context.loop_state.multi_reason = Some("frozen by a trap".to_owned());
                    self.exercise(A_DEX, false);
                    self.context.loop_state.can_move_message =
                        Some("You can move again.".to_owned());
                }
            }
            _ => self.chest_gas_stuns(container),
        }
        self.update_status_lines(); // To get immediate botl re-display.
        self.objects.get_mut(container).trap_known = true;
        false
    }

    /// C: trap.c:chest_trap()
    fn chest_gas_stuns(&mut self, container: ObjectId) {
        /// C: blindgas[]
        const SMELLS: [&str; 6] = [
            "humid", "odorless", "pungent", "chilling", "acrid", "biting",
        ];
        let kind = if self.hero.blind() {
            SMELLS[self.rng.below(6) as usize]
        } else {
            self.hero.random_color(&mut self.rng)
        };
        let name = self.object_name(container);
        let the = self.catalog.the(&mut self.program, &name);
        self.print_message(&format!("A cloud of {kind} gas billows from {the}."));
        if !self.hero.stunned() {
            if self.hero.hallucination() {
                self.print_message("What a groovy feeling!");
            } else {
                let stagger = self
                    .creature_type(crate::monster::traits::Creature::Hero)
                    .stagger("stagger");
                let end = if self.hero.has_property(HALLUC_RES) {
                    ""
                } else if self.hero.blind() {
                    " and get dizzy"
                } else {
                    " and your vision blurs"
                };
                self.you(&format!("{stagger}{end}..."));
            }
        }
        let turns = self.hero.intrinsic_timeout_of(STUNNED) + i64::from(self.rng.range(7, 16));
        self.make_stunned(turns, false);
        let turns = self.hero.intrinsic_timeout_of(HALLUC) + i64::from(self.rng.range(5, 16));
        self.make_hallucinated(turns, false, WornSlots::empty());
    }

    /// `container` explodes at (`x`, `y`), with all that lies there: whether
    /// it is gone.
    /// C: trap.c:chest_trap()
    fn chest_explodes(&mut self, container: ObjectId, x: i16, y: i16) -> bool {
        // The object's location need not be that of player.
        let shopkeeper = if self.is_costly_spot(x, y) {
            let room = self.level.shop_room_at(x, y);
            self.shopkeeper_of(room)
        } else {
            None
        };
        let peaceful = shopkeeper.is_some_and(|s| self.monsters.get(s).peaceful);
        let hero = self.hero.position;
        let shop = self.hero.shops[0];
        let insider =
            shop != 0 && self.level.inside_shop(hero) && self.level.shop_room_at(x, y) == shop;
        let text = self.the_object_with_verb(container, Some("explode"));
        self.print_message(&format!("{text}!"));
        // Suppress user-supplied names in case the explosion is fatal, and
        // make "an exploding a chest" "an exploding chest".
        let killer =
            format!("an exploding {}", self.killer_object_name(container)).replacen(" a ", " ", 1);
        let mut loss = 0;
        if shopkeeper.is_some() {
            loss += self.steal_from_shop(container, x, y, peaceful, true);
        }
        self.delete_contents(container);
        // Unpunish in advance if either ball or chain (or both) is going to be
        // destroyed.
        let lies_here = |o: ObjectId| {
            let o = self.objects.get(o);
            o.position == (Coord { x, y })
        };
        if self.hero_extras.worn.chain.is_some_and(lies_here)
            || (self.hero_extras.ball_is_on_floor(&self.objects)
                && self.hero_extras.worn.ball.is_some_and(lies_here))
        {
            self.unpunish();
        }
        // Destroy everything at the spot (the Amulet, the invocation tools,
        // and Rider corpses will remain intact); usually the chest will be
        // destroyed too, but not if it is being carried.
        let mut gone = false;
        let index = crate::dungeon::level::cell_index(x, y);
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            if shopkeeper.is_some() {
                loss += self.steal_from_shop(object, x, y, peaceful, true);
            }
            gone |= object == container;
            self.destroy_object(object);
        }
        self.wake_nearby_monsters(false);
        let damage = self.rng.dice(6, 6);
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, crate::end_of_game::Killer::By(&killer));
        self.exercise(A_STR, false);
        if let Some(shopkeeper) = shopkeeper
            && loss != 0
        {
            let zorkmids = self.hero.currency(&mut self.rng, loss);
            if insider {
                self.you(&format!("owe {loss} {zorkmids} for objects destroyed."));
            } else {
                self.you(&format!("caused {loss} {zorkmids} worth of damage!"));
                self.anger_shopkeeper(shopkeeper);
            }
        }
        gone
    }

    /// Opening trapped `container` sets off its trap, which takes the turn.
    /// C: pickup.c:use_container()
    /// C: pickup.c:tipcontainer_checks()
    pub(crate) fn opening_springs_trap(&mut self, container: ObjectId, why: &str) -> bool {
        let gone = self.chest_trap(container, crate::monster::body_parts::HAND, false);
        // Even if the trap fails, you've used up this turn.
        if self.context.multi_turn >= 0 {
            // In case we didn't become paralyzed.
            self.set_multi_turn(-1);
            self.context.loop_state.multi_reason = Some(why.to_owned());
            self.context.loop_state.can_move_message = Some(String::new());
        }
        gone
    }
}

impl Hero {
    /// Whether the hero's form has no hands.
    fn has_no_hands(&self, catalog: &Catalog) -> bool {
        catalog.monster_types[self.current_species.index()].has_no_hands()
    }
}

impl Context {
    /// The hero gives up on a lock because `container` goes away, or for
    /// `None` because they leave the level, without the container.
    /// C: lock.c:maybe_reset_pick()
    pub(crate) fn abandon_lock_of(&mut self, objects: &ObjectStore, container: Option<ObjectId>) {
        let work = self.loop_state.lock_work.container;
        let gone = match (container, work) {
            (Some(_), _) => container == work,
            (None, Some(work)) => !objects.carried(work),
            (None, None) => true,
        };
        if gone {
            self.reset_lock_work();
        }
    }
}

impl HeroExtras {
    /// What the hero would use on a lock: a key, a lock pick or, if `opening`,
    /// a credit card.
    /// C: lock.c:autokey()
    pub(crate) fn lock_tool(&self, objects: &ObjectStore, opening: bool) -> Option<ObjectId> {
        // Mundane item or own role's quest artifact, and others' artifacts.
        let mut own: [Option<ObjectId>; 3] = [None; 3];
        let mut others: [Option<ObjectId>; 3] = [None; 3];
        for object in objects.object_chain(self.inventory) {
            let o = objects.get(object);
            let kind = match o.kind {
                SKELETON_KEY => 0,
                LOCK_PICK => 1,
                CREDIT_CARD => 2,
                _ => continue,
            };
            let others_artifact = ArtifactNumber(i16::from(o.artifact)) >= ART_ORB_OF_DETECTION
                && !objects.is_quest_artifact(self, object);
            let slot = if others_artifact {
                &mut others[kind]
            } else {
                &mut own[kind]
            };
            // Magic key is preferred over skeleton key.
            if slot.is_none()
                || (!others_artifact && kind == 0 && objects.is_magic_key(self, object))
            {
                *slot = Some(object);
            }
        }
        let [mut key, mut pick, mut card] = own;
        let [other_key, other_pick, mut other_card] = others;
        if !opening {
            card = None;
            other_card = None;
        }
        // Only resort to other role's quest artifact if no other choice.
        if key.is_none() && pick.is_none() && card.is_none() {
            key = other_key;
        }
        if pick.is_none() && card.is_none() {
            pick = other_pick;
        }
        if card.is_none() {
            card = other_card;
        }
        key.or(pick).or(card)
    }
}

impl ObjectStore {
    /// Whether `object` is the Master Key of Thievery, fit to work for the
    /// hero.
    /// C: artifact.c:is_magic_key()
    fn is_magic_key(&self, hero_extras: &HeroExtras, object: ObjectId) -> bool {
        let o = self.get(object);
        ArtifactNumber(i16::from(o.artifact)) == ART_MASTER_KEY_OF_THIEVERY
            && if hero_extras.role.species == PM_ROGUE {
                !o.cursed // A rogue; non-cursed suffices for magic.
            } else {
                o.blessed // Not a rogue; key must be blessed to behave as such.
            }
    }
}

impl Hero {
    /// A word for a potion's bottle.
    /// C: potion.c:bottlename()
    pub(super) fn bottle_name(&self, rng: &mut GameRng) -> &'static str {
        const BOTTLES: [&str; 7] = [
            "bottle", "phial", "flagon", "carafe", "flask", "jar", "vial",
        ];
        const HALLUCINATED: [&str; 24] = [
            "jug",
            "pitcher",
            "barrel",
            "tin",
            "bag",
            "box",
            "glass",
            "beaker",
            "tumbler",
            "vase",
            "flowerpot",
            "pan",
            "thingy",
            "mug",
            "teacup",
            "teapot",
            "keg",
            "bucket",
            "thermos",
            "amphora",
            "wineskin",
            "parcel",
            "bowl",
            "ampoule",
        ];
        let names: &[&'static str] = if self.hallucination() {
            &HALLUCINATED
        } else {
            &BOTTLES
        };
        names[rng.below(names.len() as i32) as usize]
    }
}

impl MonsterStore {
    /// Whether monster `monster` poses as a door.
    /// C macro: monst.h:is_door_mappear()
    fn is_posing_as_door(&self, monster: MonsterId) -> bool {
        let m = self.get(monster);
        m.appearance_kind() == APPEARANCE_FURNITURE && [S_hcdoor, S_vcdoor].contains(&m.appearance)
    }
}

impl Level {
    /// What the hero is told of the drawbridge at (`x`, `y`), if there is one:
    /// whether it is raised.
    /// C: lock.c:doopen_indir(), doclose()
    fn drawbridge_state(&self, x: i16, y: i16) -> Option<bool> {
        match self.terrain_at(x, y) {
            Terrain::DrawbridgeWall | Terrain::DrawbridgeUp => Some(true),
            Terrain::DrawbridgeDown => Some(false),
            _ => self.is_drawbridge_wall(x, y).then_some(false),
        }
    }
}

impl Context {
    /// Whether the hero is picking the lock of the door at `at`.
    /// C: lock.c:picking_at()
    pub(crate) fn is_picking_lock_at(&self, at: Coord) -> bool {
        self.loop_state
            .occupation
            .as_ref()
            .is_some_and(|o| o.action == OccupationAction::PickLock)
            && self.loop_state.lock_work.door == Some(at)
    }

    /// The hero gives up on any lock.
    /// C: lock.c:reset_pick()
    pub(crate) fn reset_lock_work(&mut self) {
        self.loop_state.lock_work = LockWork::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;

    /// C's is_magic_key() in artifact.c, for the hero: the Master Key of
    /// Thievery works for a Rogue unless cursed, for anyone else only if
    /// blessed; no other key does.
    #[test]
    fn the_master_key_works_for_rogues_unless_cursed() {
        let key = ART_MASTER_KEY_OF_THIEVERY.0 as i8;
        // (role, artifact, cursed, blessed, magic)
        let cases = [
            (PM_ROGUE, key, false, false, true),
            (PM_ROGUE, key, false, true, true),
            (PM_ROGUE, key, true, false, false),
            (PM_VALKYRIE, key, false, false, false),
            (PM_VALKYRIE, key, false, true, true),
            (PM_VALKYRIE, key, true, false, false),
            (PM_ROGUE, 0, false, true, false),
        ];
        for (i, (role, artifact, cursed, blessed, magic)) in cases.into_iter().enumerate() {
            let mut store = ObjectStore::default();
            let object = store.insert(Object {
                id: i as u32 + 1,
                kind: SKELETON_KEY,
                class: TOOL_CLASS,
                artifact,
                cursed,
                blessed,
                quantity: 1,
                ..Object::default()
            });
            let mut extras = HeroExtras::default();
            extras.role.species = role;
            assert_eq!(
                store.is_magic_key(&extras, object),
                magic,
                "{role:?} artifact {artifact} cursed {cursed} blessed {blessed}"
            );
        }
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c, mklev.c, dungeon.c, dig.c,
// sp_lev.c, zap.c and dothrow.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Michael Allison, 2012.
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! The traps of a level, and making them.
//! C: trap.c

use crate::dungeon::DungeonTopology;
use crate::dungeon::LevelAddress;
use crate::dungeon::level::{D_BROKEN, Level, Terrain};
use crate::game::Catalog;
use crate::game::Game;
use crate::game::Hero;
use crate::game::ObjectId;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::grammar::an;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::DEFSYMS;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::IRON;
use nethack_data::tables::ids::S_arrow_trap;
use nethack_data::tables::ids::W_ARMF;
use nethack_data::tables::ids::{
    ACID_VENOM, AMULET_OF_YENDOR, ARMOR_CLASS, ARROW, ARROW_TRAP, BEAR_TRAP, BELL_OF_OPENING,
    BLINDING_VENOM, BOULDER, CANDELABRUM_OF_INVOCATION, CORPSE, CORPSTAT_INIT, CORPSTAT_NONE,
    CREAM_PIE, DART, DART_TRAP, EGG, EXPENSIVE_CAMERA, FIRE_TRAP, FOOD_CLASS, GEM_CLASS, HOLE,
    LANDMINE, LEVEL_TELEP, MAGIC_PORTAL, MAGIC_TRAP, MELON, MM_NOCOUNTBIRTH, MM_NOMSG, NO_MM_FLAGS,
    NO_TRAP, PIT, PM_ARCHEOLOGIST, PM_DWARF, PM_ELF, PM_GIANT_SPIDER, PM_GNOME, PM_HUMAN, PM_ORC,
    PM_WIZARD, POT_WATER, POTION_CLASS, ROCK, ROCKTRAP, ROLLING_BOULDER_TRAP, RUST_TRAP,
    SLP_GAS_TRAP, SPE_BOOK_OF_THE_DEAD, SPIKED_PIT, SQKY_BOARD, STATUE, STATUE_TRAP, TALLOW_CANDLE,
    TELEP_TRAP, TOOL_CLASS, TRAPDOOR, TRAPNUM, TRAPPED_CHEST, TRAPPED_DOOR, VIBRATING_SQUARE,
    WAX_CANDLE, WEAPON_CLASS, WEB,
};

/// C: tower_of_flame
pub(crate) const TOWER_OF_FLAME: &str = "tower of flame";

/// A boulder that a trap sends rolling, and how the hero takes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Launch {
    /// C: ROLL
    Plain,
    /// The hero knew of the trap.
    /// C: ROLL | LAUNCH_KNOWN
    Known,
    /// The hero does not see who set it off.
    /// C: ROLL | LAUNCH_UNSEEN
    Unseen,
}

/// What became of a rolling boulder.
enum Rolled {
    /// It, or the one it hit, rolls on.
    On(ObjectId),
    Stopped,
    Gone,
}

/// C: halu_trapnames[]
const HALU_TRAPNAMES: [&str; 62] = [
    "bottomless pit",
    "polymorphism trap",
    "devil teleporter",
    "falling boulder trap",
    "anti-anti-magic field",
    "weeping gas trap",
    "queasy board",
    "electrified web",
    "owlbear trap",
    "sand mine",
    "vacillating triangle",
    "death trap",
    "disintegration trap",
    "ice trap",
    "monochrome trap",
    "axeblade trap",
    "pool of boiling oil",
    "pool of quicksand",
    "field of caltrops",
    "buzzsaw trap",
    "spiked floor",
    "revolving wall",
    "uneven floor",
    "finger trap",
    "jack-in-a-box",
    "yellow snow",
    "booby trap",
    "rat trap",
    "poisoned nail",
    "snare",
    "whirlpool",
    "trip wire",
    "roach motel (tm)",
    "negative space",
    "tensor field",
    "singularity",
    "imperial fleet",
    "black hole",
    "thermal detonator",
    "event horizon",
    "entoptic phenomenon",
    "sweet-smelling gas vent",
    "phone booth",
    "exploding runes",
    "never-ending elevator",
    "slime pit",
    "warp zone",
    "illusory floor",
    "pile of poo",
    "honey trap",
    "tourist trap",
    "banana peel",
    "garden rake",
    "whoopie cushion",
    "box and stick trap",
    "fly trap",
    "legal trap",
    "pit of snakes",
    "pollywog trap",
    "slippery slope",
    "thirst trap",
    "suntrap",
];

/// The size of `struct trap` on the 64-bit lanes: ntrap 0, tx 8, ty 10, dst 12,
/// launch 16, flags 20, one byte of padding at 21, vl 22..26, then six bytes of
/// trailing padding to 32.
pub const TRAP_C_SIZE: usize = 32;

/// A map trap. `Level::traps` holds the intrusive `ntrap` chain in
/// newest-first order rather than storing pointers.
/// C: struct trap
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Trap {
    pub position: Coord,
    pub destination: LevelAddress,
    pub launch: Coord,
    /// C: ttyp
    pub kind: u8,
    pub seen: bool,
    pub once: bool,
    pub made_by_hero: bool,
    /// Kept as its four bytes for the save codec.
    /// C: union vlaunchinfo
    pub launch_info: [u8; 4],
}

impl Trap {
    fn new(position: Coord, trap_type: u8) -> Self {
        Self {
            position,
            destination: LevelAddress {
                dungeon: -1,
                level: -1,
            },
            launch: Coord { x: -1, y: -1 },
            kind: trap_type,
            seen: false,
            once: false,
            made_by_hero: false,
            launch_info: [0; 4],
        }
    }
}

/// Flags of `make_random_trap()`.
/// C: MKTRAP_NOFLAGS and the other `MKTRAP_*`
pub(crate) const MKTRAP_NOFLAGS: u32 = 0x0;
pub(crate) const MKTRAP_SEEN: u32 = 0x1;
pub(crate) const MKTRAP_MAZEFLAG: u32 = 0x2;
pub(crate) const MKTRAP_NOSPIDERONWEB: u32 = 0x4;
pub(crate) const MKTRAP_NOVICTIM: u32 = 0x8;

/// Whether traps of type `kind` are set off by stepping on them.
/// C: trap.c:floor_trigger()
pub(crate) fn is_floor_triggered(kind: i32) -> bool {
    use nethack_data::tables::ids::*;
    matches!(
        kind,
        ARROW_TRAP
            | DART_TRAP
            | ROCKTRAP
            | SQKY_BOARD
            | BEAR_TRAP
            | LANDMINE
            | ROLLING_BOULDER_TRAP
            | SLP_GAS_TRAP
            | RUST_TRAP
            | FIRE_TRAP
            | PIT
            | SPIKED_PIT
            | HOLE
            | TRAPDOOR
    )
}

/// What holds the hero in place, in `Hero::trap_type`. A newtype over the
/// saved `u32` rather than an enum, so that it holds whatever a save file
/// has there.
/// C: enum utraptypes
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroHold(pub u32);

/// Nothing holds the hero.
/// C: TT_NONE
pub const HOLD_NONE: HeroHold = HeroHold(0);
/// C: TT_BEARTRAP
pub const HOLD_BEAR_TRAP: HeroHold = HeroHold(1);
/// C: TT_PIT
pub const HOLD_PIT: HeroHold = HeroHold(2);
/// C: TT_WEB
pub const HOLD_WEB: HeroHold = HeroHold(3);
/// C: TT_LAVA
pub const HOLD_LAVA: HeroHold = HeroHold(4);
/// C: TT_INFLOOR
pub const HOLD_IN_FLOOR: HeroHold = HeroHold(5);
/// C: TT_BURIEDBALL
pub const HOLD_BURIED_BALL: HeroHold = HeroHold(6);

/// C macro: trap.h:is_pit()
pub(crate) fn is_pit(trap_type: i32) -> bool {
    trap_type == PIT || trap_type == SPIKED_PIT
}

/// C macro: trap.h:is_hole()
pub(crate) fn is_hole(trap_type: i32) -> bool {
    trap_type == HOLE || trap_type == TRAPDOOR
}

impl Game {
    /// Whether trap `trap` does nothing to monster `monster`.
    /// C: trap.c:m_harmless_trap()
    pub(crate) fn trap_is_harmless(&self, monster: crate::game::MonsterId, trap: usize) -> bool {
        use crate::monster::traits::Creature;
        use nethack_data::tables::ids::*;
        let creature = Creature::Monster(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let kind = i32::from(self.level.traps[trap].kind);
        if !self.sokoban_rules() && is_floor_triggered(kind) && (t.is_floater() || t.is_flyer()) {
            return true;
        }
        let shapeless = t.amorphous() || t.is_whirly() || t.unsolid();
        match kind {
            BEAR_TRAP => t.size <= MZ_SMALL || shapeless,
            // The Sokoban rolling boulder traps are not dangerous.
            ROLLING_BOULDER_TRAP => self.topology.in_sokoban(self.hero.level),
            SLP_GAS_TRAP => self.resists_sleep(creature) || self.is_defended(creature, AD_SLEE),
            RUST_TRAP => t.index != i32::from(PM_IRON_GOLEM.0),
            FIRE_TRAP => self.resists_fire(creature) || self.is_defended(creature, AD_FIRE),
            PIT | SPIKED_PIT | HOLE | TRAPDOOR => t.is_clinger() && !self.sokoban_rules(),
            WEB => shapeless || t.webmaker(),
            STATUE_TRAP | MAGIC_TRAP | VIBRATING_SQUARE => true,
            ANTI_MAGIC => self.resists_magic(creature) || self.is_defended(creature, AD_MAGM),
            _ => false,
        }
    }

    /// Makes a trap of type `count` (or a random type for 0) at `boulder_spot`, or at a
    /// random spot in `current_room` or the maze, then perhaps a victim on it.
    /// C: mklev.c:mktrap()
    pub(crate) fn make_random_trap(
        &mut self,
        count: i32,
        flags: u32,
        current_room: Option<crate::dungeon::level::RoomHandle>,
        boulder_spot: Option<Coord>,
    ) {
        let difficulty = self.hero.level_difficulty(&self.topology);
        if boulder_spot.is_none() && current_room.is_none() && flags & MKTRAP_MAZEFLAG == 0 {
            // C logs the invalid arguments with paniclog() once.
            return;
        }
        // No traps in pools.
        if let Some(boulder_spot) = boulder_spot
            && (self.is_pool(boulder_spot.x, boulder_spot.y)
                || self.level.is_lava(boulder_spot.x, boulder_spot.y))
        {
            return;
        }
        let kind = if count > NO_TRAP && count < TRAPNUM {
            count
        } else if self.topology.is_named(self.hero.level, "rogue") {
            rogue_level_trap_type(&mut self.rng)
        } else if self.topology.in_hell(self.hero.level) && self.rng.below(5) == 0 {
            // Bias the frequency of fire traps in Gehennom.
            FIRE_TRAP
        } else {
            loop {
                let kind = self.random_trap_kind(flags);
                if kind != NO_TRAP {
                    break kind;
                }
            }
        };
        let kind = if is_hole(kind) && !self.level.can_fall_through(&self.topology, self.hero.level)
        {
            ROCKTRAP
        } else {
            kind
        };
        let m = match boulder_spot {
            Some(boulder_spot) => boulder_spot,
            None => {
                let avoid_boulder = is_pit(kind) || is_hole(kind);
                let mut tries = 0;
                loop {
                    tries += 1;
                    if tries > 200 {
                        return;
                    }
                    let m = if flags & MKTRAP_MAZEFLAG != 0 {
                        self.level
                            .random_maze_position(&self.level_generation, &mut self.rng)
                    } else {
                        let room = current_room.expect(
                            "without a boulder spot or the maze flag, a room was required above",
                        );
                        let (found, m) = self.level.random_room_free_spot(room, &mut self.rng);
                        if !found {
                            return;
                        }
                        m
                    };
                    if !self.level.occupied(m)
                        && !(avoid_boulder
                            && self.level.object_kind_at(&self.objects, BOULDER, m.x, m.y))
                    {
                        break m;
                    }
                }
            }
        };

        let trap = self.make_trap(m, kind);
        let kind = trap.map_or(NO_TRAP, |index| i32::from(self.level.traps[index].kind));
        if kind == WEB && flags & MKTRAP_NOSPIDERONWEB == 0 {
            self.make_monster(Some(PM_GIANT_SPIDER), m, NO_MM_FLAGS);
        }
        if let Some(index) = trap
            && flags & MKTRAP_SEEN != 0
        {
            self.level.traps[index].seen = true;
        }
        // The tutorial's portals lead back where the hero came from.
        let came_from = self.hero.came_from;
        if kind == MAGIC_PORTAL
            && (came_from.dungeon != 0 || came_from.level != 0)
            && let Some(index) = trap
        {
            self.level.traps[index].destination = came_from;
        }

        // On the shallowest levels a trap may already have killed someone;
        // see C for why these trap types are excluded.
        let trap = trap.map(|index| self.level.traps[index].clone());
        if self.level_generation.making_level
            && kind != NO_TRAP
            && flags & MKTRAP_NOVICTIM == 0
            && difficulty <= self.rng.roll(4)
            && kind != SQKY_BOARD
            && kind != RUST_TRAP
            && !(kind == ROLLING_BOULDER_TRAP
                && trap.as_ref().is_some_and(|t| t.launch == t.position))
            && !is_pit(kind)
            && (kind < HOLE || kind == MAGIC_TRAP)
        {
            let index = self
                .level
                .trap_at(m)
                .expect("kind is not NO_TRAP, so make_trap() made a trap at m above");
            if kind == LANDMINE {
                // A victim killed by a land mine leaves an unconcealed pit.
                self.level.traps[index].kind = PIT as u8;
                self.level.traps[index].seen = true;
            }
            self.make_trap_victim(index);
        }
    }

    /// Makes a trap at `position`, or turns the trap already there into one
    /// of type `terrain`. Returns its index in `Level::traps`.
    /// C: trap.c:maketrap()
    /// C: dungeon.c:single_level_branch()
    pub fn make_trap(&mut self, position: Coord, terrain: i32) -> Option<usize> {
        let (x, y) = (position.x, position.y);
        if terrain == TRAPPED_DOOR || terrain == TRAPPED_CHEST {
            return None;
        }
        let level = *self.level.cell(position).expect(
            "callers make traps at positions on the map, as C indexes levl[x][y] unchecked",
        );
        let existing = self.level.trap_at(position);
        if let Some(index) = existing {
            let trap_type = i32::from(self.level.traps[index].kind);
            if trap_type == MAGIC_PORTAL || trap_type == VIBRATING_SQUARE {
                return None;
            }
            let held = match self.hero.trap_type {
                HOLD_BEAR_TRAP => terrain != BEAR_TRAP,
                HOLD_WEB => terrain != WEB,
                HOLD_PIT => !is_pit(terrain),
                HOLD_LAVA => !self.level.is_lava(x, y),
                _ => false,
            };
            if self.hero.trap_turns != 0 && self.hero.is_at(x, y) && held {
                self.free_hero_from_trap(false);
            }
        } else if matches!(level.terrain, Terrain::Stairs | Terrain::Ladder)
            || self.is_pool(x, y)
            || self.level.is_lava(x, y)
            || ((Terrain::Stairs..=Terrain::Altar).contains(&level.terrain)
                && terrain != PIT
                && terrain != HOLE)
            || (level.terrain == Terrain::DrawbridgeUp && terrain == MAGIC_PORTAL)
            || (matches!(level.terrain, Terrain::Air | Terrain::Cloud) && terrain != MAGIC_PORTAL)
        {
            return None;
        }
        // As C's `single_level_branch()`, which assumes Fort Ludios is
        // the only single-level branch.
        if existing.is_none()
            && terrain == LEVEL_TELEP
            && self.topology.is_named(self.hero.level, "knox")
        {
            return None;
        }
        let mut trap = Trap::new(position, terrain as u8);
        trap.seen = terrain == HOLE;
        // Until the caller reveals it, the map shows what it hides.
        if let Some(index) = existing {
            self.level.traps[index] = trap.clone();
        }
        match terrain {
            SQKY_BOARD => {
                let trap_note = self.level.choose_trap_note(&mut self.rng, existing) as i16;
                trap.launch_info[..2].copy_from_slice(&trap_note.to_le_bytes());
            }
            STATUE_TRAP => self.make_trap_statue(position),
            ROLLING_BOULDER_TRAP => {
                let (launch, launch2) = self.make_rolling_boulder_launch(position);
                trap.launch = launch;
                trap.launch_info[..2].copy_from_slice(&launch2.x.to_le_bytes());
                trap.launch_info[2..].copy_from_slice(&launch2.y.to_le_bytes());
            }
            PIT | SPIKED_PIT | HOLE | TRAPDOOR => {
                if is_hole(terrain) {
                    trap.destination = self.hero.hole_destination(&self.topology, &mut self.rng);
                }
                let door_or_wall = level.terrain == Terrain::Door || level.terrain.is_wall();
                if !self
                    .level
                    .in_rooms(x, y, Some(crate::dungeon::level::RoomKind::Shop))
                    .is_empty()
                    && (is_hole(terrain) || door_or_wall)
                {
                    // Schedule the repair.
                    let cost = if door_or_wall && !self.context.action.monster_moving {
                        SHOP_HOLE_COST
                    } else {
                        0
                    };
                    self.add_damage(x, y, cost);
                }
                if level.terrain == Terrain::DrawbridgeUp {
                    // Bridge is closed and we're putting a hole or pit at the
                    // span spot; terrain becomes room floor even if it was
                    // moat, lava, or ice.
                    use crate::dungeon::drawbridge::{DB_FLOOR, DB_ICE, DB_UNDER};
                    self.level
                        .set_door_flags(x, y, |flags| flags & !DB_UNDER | DB_FLOOR);
                    if level.door_flags & DB_UNDER == DB_ICE {
                        // Frozen corpses resume rotting, no more ice to melt
                        // away.
                        self.object_ice_effects(x, y, true);
                        self.level_extras
                            .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
                    }
                } else if level.terrain >= Terrain::Room {
                    self.set_terrain_if_allowed(x, y, Terrain::Room as i8);
                } else if matches!(level.terrain, Terrain::Stone | Terrain::SecretCorridor) {
                    self.set_terrain_if_allowed(x, y, Terrain::Corridor as i8);
                } else if level.terrain.is_wall() || level.terrain == Terrain::SecretDoor {
                    let terrain = if self.level.is_maze {
                        Terrain::Room
                    } else if self.level.is_cavernous {
                        Terrain::Corridor
                    } else {
                        Terrain::Door
                    };
                    self.set_terrain_if_allowed(x, y, terrain as i8);
                }
                if level.terrain != Terrain::DrawbridgeUp {
                    self.level.set_door_flags(x, y, |_| 0);
                }
                self.unearth_objects(x, y);
                self.recalculate_block_point(x, y);
            }
            TELEP_TRAP
                if crate::dungeon::level::is_on_map(
                    self.level_generation.launch_place.x,
                    self.level_generation.launch_place.y,
                ) =>
            {
                // C `teledest` is `launch`.
                trap.launch = nethack_data::support::coord::Coord {
                    x: self.level_generation.map_origin_x + self.level_generation.launch_place.x,
                    y: self.level_generation.map_origin_y + self.level_generation.launch_place.y,
                };
            }
            _ => {}
        }
        match existing {
            Some(index) => {
                // C keeps the old trap's position in the list.
                self.level.traps[index] = trap;
                self.check_sokoban_finished();
                Some(index)
            }
            None => {
                self.level.traps.insert(0, trap);
                Some(0)
            }
        }
    }

    /// Buries object `object` where it is: rocks and boulders merge into the
    /// ground and are freed (the result is then true), organic objects
    /// start to rot, and the hero's ball holds them from below.
    /// C: dig.c:bury_an_obj()
    pub(crate) fn bury_an_object(&mut self, object: crate::game::ObjectId) -> bool {
        use nethack_data::tables::ids::{BOULDER, LEASH, POT_OIL, POTION_CLASS, ROCK};
        if Some(object) == self.hero_extras.worn.ball {
            self.unpunish();
            let turns = self.rng.range(50, 20) as u32;
            self.set_hero_trapped(turns, HOLD_BURIED_BALL);
            self.print_message_the("iron ball gets buried!");
        }
        if Some(object) == self.hero_extras.worn.chain
            || self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
        {
            return false;
        }
        let o = self.objects.get(object);
        if o.kind == LEASH && o.corpse_species != 0 {
            self.release_leash(object);
        }
        let o = self.objects.get(object);
        if o.lit && o.kind != POT_OIL {
            self.end_burn(object, true);
        }
        self.extract_object(object);
        let o = self.objects.get(object);
        let under_ice = self.level.is_ice(o.position.x, o.position.y);
        if (o.kind == ROCK && !under_ice) || o.kind == BOULDER {
            // Merges into the burying material.
            self.free_object_tree(object);
            return true;
        }
        let o = self.objects.get(object);
        // Corpses already rot.
        if o.kind != CORPSE {
            // C is_organic()
            const WOOD: u8 = 8;
            let rots = if under_ice {
                o.class == POTION_CLASS
            } else {
                self.catalog.object_types.types[o.kind.index()].material <= WOOD
            };
            if rots
                && !self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 5, 95)
            {
                let when = if under_ice { 0 } else { 250 } + i64::from(self.rng.roll(250));
                self.start_timer(
                    when,
                    crate::timer::TIMER_OBJECT,
                    crate::timer::ROT_ORGANIC,
                    crate::timer::TimerArg::Object(object),
                );
            }
        }
        self.objects.add_to_buried(&mut self.level, object);
        false
    }

    /// A random trap type for a special level: no holes, and no trap
    /// that the level can't have.
    /// C: sp_lev.c:rndtrap()
    pub(crate) fn random_trap_type(&mut self) -> i32 {
        use nethack_data::tables::ids::{
            HOLE, LEVEL_TELEP, MAGIC_PORTAL, ROCKTRAP, ROLLING_BOULDER_TRAP, TELEP_TRAP, TRAPDOOR,
            TRAPNUM, VIBRATING_SQUARE,
        };
        loop {
            let random_trap = self.rng.roll(TRAPNUM - 1);
            let hero_level = self.hero.level;
            let ok = match random_trap {
                HOLE | VIBRATING_SQUARE | MAGIC_PORTAL => false,
                TRAPDOOR => self.level.can_dig_down(&self.topology, hero_level),
                LEVEL_TELEP | TELEP_TRAP => !self.level.no_teleport,
                ROLLING_BOULDER_TRAP | ROCKTRAP => !self.topology.in_endgame(hero_level),
                _ => true,
            };
            if ok {
                return random_trap;
            }
        }
    }

    /// Brings the objects buried at (`x`, `y`) to the surface and removes
    /// any engraving there; a buried ball that holds the hero punishes them
    /// again.
    /// C: dig.c:unearth_objs()
    pub(crate) fn unearth_objects(&mut self, x: i16, y: i16) {
        let mut next = self.level.buried_objects;
        let ball = self.buried_ball_near(Coord { x, y });
        while let Some(object) = next {
            let o = self.objects.get(object);
            next = o.next;
            if o.position == (Coord { x, y }) {
                if ball == Some(object)
                    && self.hero.trap_turns != 0
                    && self.hero.trap_type == HOLD_BURIED_BALL
                {
                    self.buried_ball_to_punishment();
                    continue;
                }
                self.extract_object(object);
                if self.objects.get(object).timer_count != 0 {
                    self.stop_timer(
                        crate::timer::ROT_ORGANIC,
                        crate::timer::TimerArg::Object(object),
                    );
                }
                self.place_object(object, x, y);
                self.stack_object(object);
            }
        }
        self.level.delete_engraving_at(x, y);
        self.update_location(x, y);
    }

    /// A random trap type for the level, or `NO_TRAP` for one it may not
    /// have.
    /// C: mklev.c:traptype_rnd()
    /// C: dungeon.c:single_level_branch()
    fn random_trap_kind(&mut self, flags: u32) -> i32 {
        use nethack_data::tables::ids::{POLY_TRAP, SLP_GAS_TRAP};
        let difficulty = self.hero.level_difficulty(&self.topology);
        let kind = self.rng.roll(TRAPNUM - 1);
        let ok = match kind {
            // Controlled by the feature or object they guard.
            TRAPPED_DOOR | TRAPPED_CHEST => false,
            // These can be placed at random but not chosen at random.
            MAGIC_PORTAL | VIBRATING_SQUARE => false,
            ROLLING_BOULDER_TRAP | SLP_GAS_TRAP => difficulty >= 2,
            LEVEL_TELEP => {
                difficulty >= 5
                    && !self.level.no_teleport
                    && !self.topology.is_named(self.hero.level, "knox")
            }
            SPIKED_PIT => difficulty >= 5,
            LANDMINE => difficulty >= 6,
            WEB => difficulty >= 7 || flags & MKTRAP_NOSPIDERONWEB != 0,
            STATUE_TRAP | POLY_TRAP => difficulty >= 8,
            FIRE_TRAP => self.topology.in_hell(self.hero.level),
            TELEP_TRAP => !self.level.no_teleport,
            // Much less often than other traps.
            HOLE => self.rng.below(7) == 0,
            _ => true,
        };
        if ok { kind } else { NO_TRAP }
    }

    /// Once the last pit or hole of a Sokoban level is gone, its rules are
    /// lifted.
    /// C: trap.c:maybe_finish_sokoban()
    pub(crate) fn check_sokoban_finished(&mut self) {
        if self.level.sokoban_rules && !self.level_generation.making_level {
            let left = self.level.traps.iter().any(|t| {
                !t.made_by_hero
                    && matches!(i32::from(t.kind), nethack_data::tables::ids::PIT | HOLE)
            });
            self.level.sokoban_rules = left;
            if !left {
                // As players think about it: 1 for the entry level, 4 for the
                // top one.
                let here = self.hero.level;
                let entry = self.topology.dungeon(here).entry_level;
                let number = i32::from(entry - here.level + 1);
                let th = nethack_data::support::util::ordinal_suffix(number);
                let flags = crate::command::chronicle::LOG_MINOR_ACHIEVEMENT
                    | crate::command::chronicle::LOG_DUMP;
                self.live_log(flags, &format!("completed {number}{th} Sokoban level"));
            }
        }
    }

    /// C: trap.c:find_random_launch_coord()
    /// C: trap.c:mkroll_launch()
    fn make_rolling_boulder_launch(&mut self, position: Coord) -> (Coord, Coord) {
        const XDIR: [i16; 8] = [-1, -1, 0, 1, 1, 1, 0, -1];
        const YDIR: [i16; 8] = [0, -1, -1, -1, 0, 1, 1, 1];
        // No random launch point in Sokoban: the trap has no boulder.
        if self.level.sokoban_rules {
            self.update_location(position.x, position.y);
            return (position, position);
        }
        // A launch point the level script gave.
        let boulder_at = Coord {
            x: position.x + self.level_generation.launch_place.x,
            y: position.y + self.level_generation.launch_place.y,
        };
        let given = crate::dungeon::level::is_on_map(boulder_at.x, boulder_at.y)
            && self
                .line_to(position.x, position.y, boulder_at.x, boulder_at.y, 1)
                .is_some();
        let mut launch = if given { boulder_at } else { position };
        let mut success = given;
        let mut distance = 0;
        let mut direction = 0;
        if !given {
            distance = self.rng.range(5, 4);
            direction = self.rng.below(8) as usize;
        }
        let mut tries = 0;
        while distance >= 2 {
            let dx = XDIR[direction];
            let dy = YDIR[direction];
            let target = Coord {
                x: position.x + distance as i16 * dx,
                y: position.y + distance as i16 * dy,
            };
            let target_is_water = self.level.cell(target).is_ok_and(|cell| {
                matches!(
                    cell.terrain,
                    crate::dungeon::level::Terrain::Pool
                        | crate::dungeon::level::Terrain::Moat
                        | crate::dungeon::level::Terrain::Water
                        | crate::dungeon::level::Terrain::LavaPool
                        | crate::dungeon::level::Terrain::LavaWall
                )
            });
            let forward = !target_is_water && self.level.is_clear_path(position, distance, dx, dy);
            let backward = self.level.is_clear_path(position, distance, -dx, -dy);
            if forward && backward {
                launch = path_end(position, distance, dx, dy);
                success = true;
                break;
            }
            direction = (direction + 1) % 8;
            tries += 1;
            if tries % 8 == 0 {
                distance -= 1;
            }
        }
        if success {
            let boulder = self.make_object(BOULDER, true, false);
            self.objects.get_mut(boulder).quantity = 1;
            let weight = self.objects.weight(&self.catalog, boulder) as u32;
            self.objects.get_mut(boulder).weight = weight;
            self.place_object(boulder, launch.x, launch.y);
            self.stack_object(boulder);
        } else {
            launch = position;
        }
        self.update_location(launch.x, launch.y);
        let launch2 = Coord {
            x: 2 * position.x - launch.x,
            y: 2 * position.y - launch.y,
        };
        (launch, launch2)
    }

    /// C: mklev.c:mktrap_victim()
    fn make_trap_victim(&mut self, trap_index: usize) {
        let kind = self.level.traps[trap_index].kind;
        let position = self.level.traps[trap_index].position;
        let trap_object = match kind {
            t if t == ARROW_TRAP as u8 => {
                let arrow = self.make_object(ARROW, true, false);
                // C `opoisoned`, which shares `trapped`.
                self.objects.get_mut(arrow).trapped = false;
                Some(arrow)
            }
            t if t == DART_TRAP as u8 => Some(self.make_object(DART, true, false)),
            t if t == ROCKTRAP as u8 => Some(self.make_object(ROCK, true, false)),
            _ => None,
        };
        if let Some(object) = trap_object {
            self.place_object(object, position.x, position.y);
        }
        loop {
            let class = match self.rng.below(4) {
                0 => WEAPON_CLASS,
                1 => TOOL_CLASS,
                2 => FOOD_CLASS,
                _ => GEM_CLASS,
            };
            let object = self.make_random_object(class, false);
            self.curse(object);
            if kind == PIT as u8
                && self
                    .objects
                    .break_test(&self.catalog, &mut self.rng, object)
            {
                self.free_object(object);
            } else {
                self.place_object(object, position.x, position.y);
            }
            if self.rng.below(5) != 0 {
                break;
            }
        }
        let difficulty = self.hero.level_difficulty(&self.topology);
        let mut victim = match self.rng.below(15) {
            0 => {
                let mut victim = PM_ELF;
                if kind == SLP_GAS_TRAP as u8 && !(difficulty <= 2 && self.rng.below(2) != 0) {
                    victim = PM_HUMAN;
                }
                victim
            }
            1 | 2 => PM_DWARF,
            3..=5 => PM_ORC,
            6..=9 => {
                if self.rng.below(10) == 0 {
                    let candle = if self.rng.below(4) != 0 {
                        TALLOW_CANDLE
                    } else {
                        WAX_CANDLE
                    };
                    let candle = self.make_object(candle, true, false);
                    self.objects.get_mut(candle).quantity = 1;
                    let weight = self.objects.weight(&self.catalog, candle) as u32;
                    self.objects.get_mut(candle).weight = weight;
                    self.curse(candle);
                    self.place_object(candle, position.x, position.y);
                    if !self
                        .level
                        .cell(position)
                        .expect("the victim's trap was just made on the map")
                        .lit
                    {
                        self.begin_burn(candle, false);
                    }
                }
                PM_GNOME
            }
            _ => PM_HUMAN,
        };
        if victim == PM_HUMAN && self.rng.below(25) != 0 {
            victim = Species(self.rng.range(
                i32::from(PM_WIZARD.0 - PM_ARCHEOLOGIST.0),
                i32::from(PM_ARCHEOLOGIST.0),
            ) as i16);
        }
        let corpse =
            self.make_corpse_or_statue(CORPSE, Some(victim), position.x, position.y, CORPSTAT_INIT);
        self.objects.get_mut(corpse).age -= 51; // INEDIBLE_AGE + 1
    }

    /// C: trap.c:mk_trap_statue()
    fn make_trap_statue(&mut self, position: Coord) {
        let mut tries = 10;
        let monster = loop {
            let monster = self.random_monster_species_adjusted(3, 6);
            let data = self.catalog.monster_types[monster as usize];
            tries -= 1;
            if !(tries > 0
                && data.is_unicorn()
                && self.hero.alignment.kind.signum() == data.alignment.signum())
            {
                break monster;
            }
        };
        let statue = self.make_corpse_or_statue(
            STATUE,
            Some(Species(monster as i16)),
            position.x,
            position.y,
            CORPSTAT_NONE,
        );
        let Some(temporary) = self.make_monster(
            Some(Species(monster as i16)),
            Coord { x: 0, y: 0 },
            MM_NOCOUNTBIRTH | MM_NOMSG,
        ) else {
            // "Should never happen", but does with debug_mongen.
            return;
        };
        while let Some(object) = self.monsters.get(temporary).inventory {
            self.objects.get_mut(object).worn_mask = WornSlots::empty();
            self.extract_object(object);
            self.add_to_container(statue, object);
        }
        let weight = self.objects.weight(&self.catalog, statue) as u32;
        self.objects.get_mut(statue).weight = weight;
        self.remove_monster(temporary);
    }
}

fn path_end(start: Coord, distance: i32, dx: i16, dy: i16) -> Coord {
    Coord {
        x: start.x + distance as i16 * dx,
        y: start.y + distance as i16 * dy,
    }
}

impl Level {
    /// Whether one can dig down from level `level`.
    /// C: dungeon.c:Can_dig_down()
    /// C: dungeon.c:Is_botlevel()
    pub(crate) fn can_dig_down(
        &self,
        topology: &DungeonTopology,
        level: crate::dungeon::LevelAddress,
    ) -> bool {
        let num_levels = topology.dungeons[level.dungeon as usize].level_count;
        let bottom_level = level.level == num_levels;
        !self.hard_floor && !bottom_level && !topology.is_invocation_level(level)
    }

    /// Whether one can fall through level `level`.
    /// C: dungeon.c:Can_fall_thru()
    pub(crate) fn can_fall_through(
        &self,
        topology: &DungeonTopology,
        level: crate::dungeon::LevelAddress,
    ) -> bool {
        self.can_dig_down(topology, level) || topology.is_named(level, "castle")
    }
}

impl DungeonTopology {
    /// `destination`, or the furthest level one should be able to fall to.
    /// C: trap.c:clamp_hole_destination()
    pub(crate) fn limit_fall_destination(
        &self,
        hero: &Hero,
        mut destination: crate::dungeon::LevelAddress,
    ) -> crate::dungeon::LevelAddress {
        destination.level = destination.level.min(self.fall_limit(hero, destination));
        destination
    }

    /// The deepest level one may fall to in the dungeon of `hero_level`.
    /// C: trap.c:dng_bottom()
    pub(crate) fn fall_limit(&self, hero: &Hero, hero_level: crate::dungeon::LevelAddress) -> i16 {
        let dungeon = &self.dungeons[hero_level.dungeon as usize];
        let mut bottom = dungeon.level_count;
        if self.in_quest(hero_level) {
            // In the upper half of the quest, don't fall past the quest
            // locate level before the hero has been there.
            let quest_locate = self
                .named_levels
                .get("x-loca")
                .expect("a game has its quest locate level, which the save codec checks")
                .level;
            if dungeon.deepest_reached < quest_locate {
                bottom = quest_locate;
            }
        } else if self.in_hell(hero_level) {
            // Until the invocation, the vibrating square level is the
            // bottom of Gehennom.
            if !hero.events.invoked {
                bottom -= 1;
            }
        }
        bottom
    }
}

impl Hero {
    /// The level a hole or trap door on the hero's level leads to.
    /// C: trap.c:hole_destination()
    fn hole_destination(
        &self,
        topology: &DungeonTopology,
        rng: &mut GameRng,
    ) -> crate::dungeon::LevelAddress {
        let hero_level = self.level;
        let bottom = topology.fall_limit(self, hero_level);
        let mut destination = hero_level;
        while destination.level < bottom {
            destination.level += 1;
            if rng.below(4) != 0 {
                break;
            }
        }
        destination
    }
}

impl ObjectStore {
    /// Whether `object` resists destruction: never for the invocation items
    /// and Rider corpses, otherwise with `other_chance` percent (`animal_chance` for
    /// an artifact).
    /// C: zap.c:obj_resists()
    pub(crate) fn object_resists(
        &self,
        catalog: &Catalog,
        rng: &mut GameRng,
        object: crate::game::ObjectId,
        other_chance: i32,
        animal_chance: i32,
    ) -> bool {
        let o = self.get(object);
        if o.kind == AMULET_OF_YENDOR
            || o.kind == SPE_BOOK_OF_THE_DEAD
            || o.kind == CANDELABRUM_OF_INVOCATION
            || o.kind == BELL_OF_OPENING
            || (o.kind == CORPSE && catalog.monster_types[o.corpse_species as usize].is_rider())
        {
            return true;
        }
        let chance = if o.artifact != 0 {
            animal_chance
        } else {
            other_chance
        };
        rng.below(100) < chance
    }

    /// C: dothrow.c:breaktest()
    pub(crate) fn break_test(
        &self,
        catalog: &Catalog,
        rng: &mut GameRng,
        object: crate::game::ObjectId,
    ) -> bool {
        let o = self.get(object);
        let glass_armor =
            o.class == ARMOR_CLASS && catalog.object_types.types[o.kind.index()].material == 19;
        let resistance_chance = if glass_armor { 90 } else { 1 };
        if self.object_resists(catalog, rng, object, resistance_chance, 99) {
            return false;
        }
        let o = self.get(object);
        if catalog.object_types.types[o.kind.index()].material == 19
            && o.artifact == 0
            && o.class != GEM_CLASS
        {
            return true;
        }
        o.class == POTION_CLASS
            || matches!(
                o.kind,
                EXPENSIVE_CAMERA
                    | POT_WATER
                    | EGG
                    | CREAM_PIE
                    | MELON
                    | ACID_VENOM
                    | BLINDING_VENOM
            )
    }
}

/// A trap type for the Rogue level.
/// C: mklev.c:traptype_roguelvl()
fn rogue_level_trap_type(rng: &mut GameRng) -> i32 {
    match rng.below(7) {
        1 => ARROW_TRAP,
        2 => DART_TRAP,
        3 => TRAPDOOR,
        4 => PIT,
        5 => nethack_data::tables::ids::SLP_GAS_TRAP,
        6 => RUST_TRAP,
        _ => BEAR_TRAP,
    }
}

impl Level {
    /// The trap at `position`, as an index into `Level::traps`.
    /// C: trap.c:t_at()
    pub fn trap_at(&self, position: Coord) -> Option<usize> {
        self.traps.iter().position(|trap| trap.position == position)
    }

    /// C macro: trap.h:fixed_tele_trap()
    pub(crate) fn is_fixed_teleport_trap(&self, trap: usize) -> bool {
        use nethack_data::tables::ids::TELEP_TRAP;
        let t = &self.traps[trap];
        i32::from(t.kind) == TELEP_TRAP
            // C `teledest` shares `launch`.
            && crate::dungeon::level::is_on_map(t.launch.x, t.launch.y)
    }

    /// C: trap.c:isclearpath()
    fn is_clear_path(&self, start: Coord, distance: i32, dx: i16, dy: i16) -> bool {
        let mut position = start;
        for _ in 0..distance {
            position.x += dx;
            position.y += dy;
            let Ok(cell) = self.cell(position) else {
                return false;
            };
            if cell.terrain < crate::dungeon::level::Terrain::Pool
                || (cell.terrain == crate::dungeon::level::Terrain::Door
                    && cell.door_flags & 0x0c != 0)
            {
                return false;
            }
            if self
                .traps
                .iter()
                .any(|trap| trap.position == position && (11..=17).contains(&trap.kind))
            {
                return false;
            }
        }
        true
    }

    /// An unused squeaky-board note, or a random one if all are in use.
    /// C: trap.c:choose_trapnote()
    fn choose_trap_note(&self, rng: &mut GameRng, this: Option<usize>) -> i32 {
        let mut trap_available = [false; 12];
        for (index, trap) in self.traps.iter().enumerate() {
            if i32::from(trap.kind) == SQKY_BOARD && Some(index) != this {
                let trap_note = i16::from_le_bytes([trap.launch_info[0], trap.launch_info[1]]);
                trap_available[trap_note as usize] = true;
            }
        }
        let available_traps: Vec<i32> = (0..12).filter(|&k| !trap_available[k as usize]).collect();
        if available_traps.is_empty() {
            rng.below(12)
        } else {
            available_traps[rng.below(available_traps.len() as i32) as usize]
        }
    }
}

/// The cost of a hole or trap door in a shop.
/// C: SHOP_HOLE_COST
const SHOP_HOLE_COST: i64 = 200;

impl Game {
    /// The name of trap type `kind`; `override_` ignores hallucination.
    /// C: trap.c:trapname()
    /// C macro: rm.h:trap_to_defsym()
    pub fn trap_name(&mut self, trap_type: u8, override_: bool) -> String {
        let mut trap_type = trap_type;
        if self.hero.hallucination() && !override_ {
            let real = TRAPNUM as usize;
            let total = real + HALU_TRAPNAMES.len();
            let i = self.rng.below_on_display_rng(total as i32 + 1) as usize;
            if i == total {
                // Like "tourist trap".
                let female = self.hero.own_form_is_female(&self.flags);
                let role = if self.rng.below(3) != 0 {
                    let name = &self.hero_extras.role.name;
                    name.female
                        .filter(|_| female)
                        .or(name.male)
                        .expect("every real role has a male name")
                } else {
                    self.hero_extras.rank_of(self.hero.experience_level, female)
                };
                return format!("{role} trap").to_lowercase();
            }
            if i >= real {
                return HALU_TRAPNAMES[i - real].to_owned();
            }
            if i != 0 {
                trap_type = i as u8;
            }
        }
        let symbol = S_arrow_trap + u32::from(trap_type) - 1;
        DEFSYMS[symbol as usize]
            .explanation
            .unwrap_or_default()
            .to_owned()
    }

    /// Removes trap `trap` from the level.
    /// C: trap.c:deltrap()
    pub(crate) fn delete_trap(&mut self, trap: usize) {
        let kind = i32::from(self.level.traps[trap].kind);
        if is_pit(kind) {
            self.level.separate_joined_pits(trap);
        }
        self.level.traps.remove(trap);
        if matches!(kind, PIT | HOLE) {
            self.check_sokoban_finished();
        }
    }

    /// A boulder in monster `monster`'s pit, or over a hole, falls in.
    /// C: trap.c:fill_pit()
    pub(crate) fn fill_pit(&mut self, x: i16, y: i16) {
        let pit = self.level.trap_at(Coord { x, y }).is_some_and(|t| {
            let kind = i32::from(self.level.traps[t].kind);
            crate::dungeon::trap::is_pit(kind) || crate::dungeon::trap::is_hole(kind)
        });
        if pit && let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
            self.extract_object(boulder);
            self.floor_effects_with(boulder, x, y, "settle");
        }
    }

    /// The hero finds trap `trap`, even unseen.
    /// C: trap.c:feeltrap()
    pub(crate) fn feel_trap(&mut self, trap: usize) {
        self.level.traps[trap].seen = true;
        self.map_trap(trap, true);
        // In case it's beneath something, redisplay the something.
        let at = self.level.traps[trap].position;
        self.update_location(at.x, at.y);
    }

    /// The hero sees trap `trap`.
    /// C: trap.c:seetrap()
    pub(crate) fn see_trap(&mut self, trap: usize) {
        if !self.level.traps[trap].seen {
            self.level.traps[trap].seen = true;
            let Coord { x, y } = self.level.traps[trap].position;
            self.update_location(x, y);
        }
    }

    /// How much a land mine hurts `creature`: iron shoes protect against much
    /// of the damage.
    /// C: trap.c:trapeffect_landmine()
    pub(crate) fn mine_damage(&mut self, creature: Creature) -> i32 {
        let damage = self.rng.roll(16);
        let shod = self
            .creature_armor(creature, W_ARMF)
            .is_some_and(|boots| self.objects.material(&self.catalog, boots) == IRON);
        if shod { (damage + 3) / 4 } else { damage }
    }

    /// Land mine `trap` blows up, leaving a pit.
    /// C: trap.c:blow_up_landmine()
    pub(crate) fn blow_up_mine(&mut self, trap: usize) {
        let at = self.level.traps[trap].position;
        let Coord { x, y } = at;
        let old = self.level.terrain_at(x, y);
        self.scatter_objects(x, y, 4);
        self.level.delete_engraving_at(x, y);
        self.wake_monsters_near(x, y, 400);
        if old == Terrain::Door {
            self.level
                .cell_mut(at)
                .expect("terrain_at() found a door there, so it is on the map")
                .door_flags = D_BROKEN;
        }
        if old == Terrain::DrawbridgeDown || self.level.is_drawbridge_wall(x, y) {
            // If under the portcullis, the bridge is adjacent.
            if let Some(span) = self.level.drawbridge_span(x, y) {
                self.destroy_drawbridge(span);
            }
        }
        // The trap could be gone if scattering blew up oil which melted ice.
        if let Some(trap) = self.level.trap_at(at) {
            let here = self.hero.level;
            if self.topology.is_named(here, "water") || self.topology.is_named(here, "air") {
                self.delete_trap(trap); // No pits here.
            } else {
                // Fill pit with water, if applicable.
                let filling = self.hole_filling(x, y, false);
                if filling != Terrain::Room {
                    self.level
                        .cell_mut(at)
                        .expect("callers set off mines where a creature or boulder is, on the map")
                        .terrain = filling;
                    let seen = self.display.vision.can_see_location(x, y);
                    let message = seen.then_some("The hole fills with %s!");
                    self.liquid_flows(at, filling, Some(trap), message);
                } else {
                    let t = &mut self.level.traps[trap];
                    t.kind = PIT as u8; // Explosion creates a pit.
                    t.made_by_hero = false; // Resulting pit isn't yours.
                    self.see_trap(trap); // And it isn't concealed.
                }
            }
        }
        self.fill_pit(x, y);
        self.boulders_sink_in_liquid(x, y);
        self.recalculate_block_point(x, y);
        self.check_former_ice(at, old);
    }

    /// The boulder of rolling boulder trap `trap` rolls: false if it has none.
    pub(crate) fn launch_boulder(&mut self, trap: usize, launch: Launch) -> bool {
        let info = self.level.traps[trap].launch_info;
        let first = self.level.traps[trap].launch;
        let second = Coord {
            x: i16::from_le_bytes([info[0], info[1]]),
            y: i16::from_le_bytes([info[2], info[3]]),
        };
        self.roll_boulder(first, second, launch)
    }

    /// A boulder rolls from `first` to `second`, or the other way if it is
    /// there: false if there is none.
    /// C: trap.c:launch_obj()
    /// C: trap.c:launch_drop_spot()
    pub(crate) fn roll_boulder(&mut self, first: Coord, second: Coord, launch: Launch) -> bool {
        // Try the other side too.
        let (from, mut to, boulder) = if let Some(boulder) =
            self.level
                .object_kind_id_at(&self.objects, BOULDER, first.x, first.y)
        {
            (first, second, boulder)
        } else if let Some(boulder) =
            self.level
                .object_kind_id_at(&self.objects, BOULDER, second.x, second.y)
        {
            (second, first, boulder)
        } else {
            return false;
        };
        let mut boulder = boulder;
        if self.objects.get(boulder).quantity == 1 {
            self.extract_object(boulder);
            self.maybe_unhide_at(from.x, from.y);
        } else {
            boulder = self.split_object(boulder, 1);
            self.extract_object(boulder);
        }
        self.update_location(from.x, from.y);
        // In case you're using a pick-axe to chop the boulder that's being
        // launched.
        if self.context.action.digging.position == from {
            self.context.action.digging = crate::option_defaults::context().digging;
        }
        let mut distance = nethack_data::support::util::chebyshev_distance(from, to);
        let (dx, dy) = ((to.x - from.x).signum(), (to.y - from.y).signum());
        self.context.projectile_position = from;
        let mut at = from;
        match launch {
            Launch::Unseen => {
                if self.display.vision.can_see_location(at.x, at.y) {
                    let what = an(&self.object_name(boulder));
                    self.you_see(&format!("{what} start to roll."));
                } else if self.hero.hallucination() {
                    self.you_hear("someone bowling.");
                } else {
                    let where_ = if self.hero.distance_to(at.x, at.y) <= 4 * 4 {
                        "nearby"
                    } else {
                        "in the distance"
                    };
                    self.you_hear(&format!("rumbling {where_}."));
                }
            }
            // Use this as a flag for who is blamed.
            Launch::Known => self.objects.get_mut(boulder).trapped = true,
            Launch::Plain => {}
        }
        if !self.display.vision.can_see_location(at.x, at.y) {
            self.cursor_on_hero();
        }
        let glyph = self.object_to_glyph(boulder);
        self.temporary_glyph_at(crate::display::DISP_FLASH, glyph as i16);
        self.temporary_glyph_at(at.x, at.y);

        // Where it goes if it kills the hero: its start, so that it will still
        // launch there.
        self.context.loop_state.rolling_boulder = Some((boulder, from));
        // Set the object in motion.
        let mut rolling = Some(boulder);
        while distance > 0 {
            distance -= 1;
            let Some(boulder) = rolling else { break };
            self.temporary_glyph_at(at.x, at.y);
            // Delay only if hero sees it.
            if self.display.vision.can_see_location(at.x, at.y) {
                self.window.delay_output();
                self.window.delay_output();
            }
            let next = Coord {
                x: at.x + dx,
                y: at.y + dy,
            };
            if !crate::dungeon::level::is_on_map(next.x, next.y) {
                to = at;
                break;
            }
            at = next;
            self.context.projectile_position = at;
            let seen = self.display.vision.can_see_location(at.x, at.y);
            if let Some(monster) = self.level.monster_at_position(at.x, at.y) {
                if self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .throws_rocks()
                    && self.rng.below(3) != 0
                {
                    if seen {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} snatches the boulder."),
                        );
                    }
                    self.objects.get_mut(boulder).trapped = false;
                    self.monster_pick_up(monster, boulder);
                    rolling = None;
                    break;
                }
                if self.missile_reaches_monster(monster, boulder, -1, false) {
                    rolling = None;
                    break;
                }
            } else if self.hero.is_at(at.x, at.y) {
                let damage = self.weapon_damage(boulder, Creature::Hero);
                if self.context.multi_turn != 0 {
                    self.set_multi_turn(0);
                }
                let chance = 9 + i32::from(self.objects.get(boulder).special);
                let damage = self.hero.maybe_half_physical_damage(damage);
                if self.missile_hits_hero(chance, damage, Some(boulder), None) {
                    self.stop_occupation();
                }
            }
            match self.boulder_rolls_over(boulder, at, distance, (dx, dy)) {
                Rolled::On(boulder) => rolling = Some(boulder),
                Rolled::Gone => {
                    rolling = None;
                    break;
                }
                Rolled::Stopped => {
                    to = at;
                    break;
                }
            }
            if self.level.closed_door(at.x, at.y) {
                if self.display.vision.can_see_location(at.x, at.y) {
                    self.interface.set_message_location(at.x, at.y);
                    self.print_message_the("boulder crashes through a door.");
                }
                self.level
                    .cell_mut(at)
                    .expect("closed_door() found a door there, so it is on the map")
                    .door_flags = D_BROKEN;
                if distance != 0 {
                    self.recalculate_block_point(at.x, at.y);
                }
            }
            // If about to hit something, do so now.
            let ahead = Coord {
                x: at.x + dx,
                y: at.y + dy,
            };
            if distance > 0 && crate::dungeon::level::is_on_map(ahead.x, ahead.y) {
                let terrain = self.level.terrain_at(ahead.x, ahead.y);
                if terrain == Terrain::IronBars {
                    to = at; // Object stops here.
                    let always = self.rng.below(20) == 0;
                    let boulder =
                        rolling.expect("the loop breaks whenever the boulder stops rolling");
                    if self.missile_hits_bars(boulder, at, always) {
                        break;
                    }
                } else if terrain == Terrain::Stone || terrain.is_wall() || terrain == Terrain::Tree
                {
                    to = at; // Object stops here.
                    if !self.hero.deaf() {
                        self.print_message("Thump!");
                    }
                    self.wake_monsters_near(at.x, at.y, 16);
                    break;
                }
            }
        }
        self.temporary_glyph_at(crate::display::DISP_END, 0);
        self.context.loop_state.rolling_boulder = None;
        if let Some(boulder) = rolling {
            self.objects.get_mut(boulder).trapped = false;
            self.place_object(boulder, to.x, to.y);
            self.update_location(to.x, to.y);
        }
        true
    }

    /// Rolling `boulder` comes to `at`, with `distance` squares to go in
    /// direction `step`: what the floor there does to it.
    /// C: trap.c:launch_obj()
    fn boulder_rolls_over(
        &mut self,
        boulder: ObjectId,
        at: Coord,
        distance: i32,
        step: (i16, i16),
    ) -> Rolled {
        let Coord { x, y } = at;
        if self.down_gate(Coord { x, y }).is_some() && self.ship_object(boulder, x, y, false) {
            return Rolled::Gone;
        }
        let seen = self.display.vision.can_see_location(x, y);
        if let Some(trap) = self.level.trap_at(at) {
            let kind = i32::from(self.level.traps[trap].kind);
            match kind {
                LANDMINE => {
                    if self.rng.below(10) > 2 {
                        if seen {
                            self.interface.set_message_location(x, y);
                        }
                        let what = if seen {
                            "  The rolling boulder triggers a land mine."
                        } else {
                            ""
                        };
                        self.print_message(&format!("KAABLAMM!!!{what}"));
                        self.delete_trap(trap);
                        self.level.delete_engraving_at(x, y);
                        self.place_object(boulder, x, y);
                        self.objects.get_mut(boulder).trapped = false;
                        self.fracture_rock(boulder);
                        self.scatter_objects(x, y, 4);
                        if self.display.vision.can_see_location(x, y) {
                            self.update_location(x, y);
                        }
                        return Rolled::Gone;
                    }
                }
                LEVEL_TELEP | TELEP_TRAP => {
                    // 20% chance of picking current level; 100% chance for
                    // that if in single-level branch (Knox) or in endgame.
                    let here = self.hero.level;
                    let level = (kind == LEVEL_TELEP).then(|| {
                        self.hero
                            .random_teleport_level(&self.topology, &mut self.rng)
                    });
                    // If trap doesn't work, skip "disappears" message.
                    if level != Some(self.topology.depth(here)) {
                        if seen {
                            self.interface.set_message_location(x, y);
                            self.print_message("Suddenly the rolling boulder disappears!");
                        } else if !self.hero.deaf() {
                            self.you_hear("a rumbling stop abruptly.");
                        }
                        self.objects.get_mut(boulder).trapped = false;
                        if let Some(level) = level {
                            self.add_to_migration(boulder);
                            let to = self.topology.get_level(here, level);
                            let o = self.objects.get_mut(boulder);
                            o.position = Coord {
                                x: to.dungeon,
                                y: to.level,
                            };
                            o.worn_mask = WornSlots::from_bits_retain(i64::from(
                                crate::monster::items::MIGR_RANDOM,
                            ));
                        } else {
                            self.relocate_object(boulder);
                        }
                        self.see_trap(trap);
                        return Rolled::Gone;
                    }
                }
                PIT | SPIKED_PIT | HOLE | TRAPDOOR => {
                    // The boulder won't be used up if there is a monster in
                    // the trap; stop rolling anyway.
                    return if self.floor_effects_with(boulder, x, y, "fall") {
                        Rolled::Gone
                    } else {
                        Rolled::Stopped
                    };
                }
                _ => {}
            }
        }
        if self.floor_effects_with(boulder, x, y, "fall") {
            return Rolled::Gone;
        }
        let Some(other) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) else {
            return Rolled::On(boulder);
        };
        let ahead = Coord {
            x: x + step.0,
            y: y + step.1,
        };
        let blocked = !crate::dungeon::level::is_on_map(ahead.x, ahead.y)
            || distance == 0
            || self.level.terrain_at(ahead.x, ahead.y).is_obstructed();
        let how = match (self.display.vision.can_see_location(x, y), blocked) {
            (false, _) => "",
            (true, true) => " as one boulder hits another",
            (true, false) => " as one boulder sets another in motion",
        };
        self.you_hear(&format!("a loud crash{how}!"));
        self.extract_object(other);
        // Pass off the flag for blame to the next boulder.
        self.objects.get_mut(other).trapped = self.objects.get(boulder).trapped;
        self.objects.get_mut(boulder).trapped = false;
        self.place_object(boulder, x, y);
        self.wake_monsters_near(x, y, 10 * 10);
        Rolled::On(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's floor_trigger() in trap.c: the traps from the arrow trap to the
    /// trap door go off when stepped on; teleporters, webs, magic traps and
    /// the rest do not.
    #[test]
    fn traps_up_to_the_trap_door_trigger_from_the_floor() {
        for kind in -1..=25 {
            assert_eq!(
                is_floor_triggered(kind),
                (1..=14).contains(&kind),
                "trap {kind}"
            );
        }
    }

    /// C's isclearpath() in trap.c: each square after the start must be on
    /// the map, terrain a zap passes (pool or above), not a closed or locked
    /// door, and without a pit, hole or teleporting trap.
    #[test]
    fn a_clear_path_stops_at_walls_closed_doors_and_falling_traps() {
        let start = Coord { x: 10, y: 5 };
        let path = |change: &dyn Fn(&mut Level)| {
            let mut level = Level::default();
            for x in 11..=13 {
                level
                    .cell_mut(Coord { x, y: 5 })
                    .expect("on the map")
                    .terrain = Terrain::Room;
            }
            change(&mut level);
            level.is_clear_path(start, 3, 1, 0)
        };
        let middle = Coord { x: 12, y: 5 };
        let terrain = |terrain: Terrain, door_flags: u8| {
            move |level: &mut Level| {
                let cell = level.cell_mut(middle).expect("on the map");
                cell.terrain = terrain;
                cell.door_flags = door_flags;
            }
        };
        let trap =
            |kind: i32| move |level: &mut Level| level.traps.push(Trap::new(middle, kind as u8));
        assert!(path(&|_| {}));
        assert!(path(&terrain(Terrain::Pool, 0)));
        assert!(!path(&terrain(Terrain::Tree, 0)));
        assert!(!path(&terrain(Terrain::Stone, 0)));
        assert!(!path(&terrain(Terrain::Door, 0x08))); // D_LOCKED
        assert!(!path(&terrain(Terrain::Door, 0x04))); // D_CLOSED
        assert!(path(&terrain(Terrain::Door, 0x02))); // D_ISOPEN
        assert!(path(&terrain(Terrain::Door, 0x01))); // D_BROKEN
        assert!(!path(&trap(PIT)));
        assert!(!path(&trap(TRAPDOOR)));
        assert!(!path(&trap(TELEP_TRAP)));
        assert!(!path(&trap(MAGIC_PORTAL)));
        assert!(path(&trap(WEB)));
        assert!(path(&trap(ARROW_TRAP)));
        // The start itself is not tested, and a path of no squares is clear.
        let level = Level::default();
        assert!(level.is_clear_path(start, 0, 1, 0));
        // Off the right edge of the map.
        let mut level = Level::default();
        let edge = Coord { x: 79, y: 5 };
        level.cell_mut(edge).expect("on the map").terrain = Terrain::Room;
        assert!(level.is_clear_path(Coord { x: 78, y: 5 }, 1, 1, 0));
        assert!(!level.is_clear_path(Coord { x: 78, y: 5 }, 2, 1, 0));
    }

    /// C's fixed_tele_trap() in trap.h: a teleportation trap whose
    /// destination is on the map.
    #[test]
    fn a_fixed_teleporter_has_a_destination_on_the_map() {
        let at = Coord { x: 5, y: 5 };
        let cases = [
            (TELEP_TRAP, Coord { x: -1, y: -1 }, false),
            (TELEP_TRAP, Coord { x: 7, y: 3 }, true),
            (TELEP_TRAP, Coord { x: 0, y: 3 }, false),
            (TELEP_TRAP, Coord { x: 79, y: 20 }, true),
            (TELEP_TRAP, Coord { x: 80, y: 3 }, false),
            (LEVEL_TELEP, Coord { x: 7, y: 3 }, false),
        ];
        for (kind, destination, fixed) in cases {
            let mut level = Level::default();
            let mut trap = Trap::new(at, kind as u8);
            trap.launch = destination;
            level.traps.push(trap);
            assert_eq!(
                level.is_fixed_teleport_trap(0),
                fixed,
                "{kind} to {destination:?}"
            );
        }
    }
}

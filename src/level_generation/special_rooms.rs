// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mkroom.c, shknam.c, priest.c, sp_lev.c,
// mkobj.c, shk.c and detect.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2018.
// NetHack may be freely redistributed.  See license for details.

//! Special rooms (`mkroom.c`), with the shops (`shknam.c`) and temple
//! priests (`priest.c`) in them.
//!
//! Choosing a special room only sets its type; it is stocked at the end of
//! `generate_level()` by `fill_special_room()`.
//!
//! C: mkroom.c
//! C: shknam.c
//! C: priest.c

use crate::display::AM_SHRINE;
use crate::dungeon::level::{
    D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED, Level, ROOM_OFFSET, RoomKind, Terrain,
};
use crate::end_of_game::game_panic;
use crate::game::Options;
use crate::game::{Catalog, Game, MonsterId};
use crate::level_generation::FILL_NORMAL;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SHTYPES;
use nethack_data::tables::Species;
use nethack_data::tables::ids::{
    ALL_TRAPS, AMULET_OF_YENDOR, CHEST, CORPSE, EGG, FOOD_CLASS, G_GONE, GOLD_PIECE, LARGE_BOX,
    LUMP_OF_ROYAL_JELLY, MACE, MAXOCLASSES, MM_ASLEEP, MM_EPRI, MM_ESHK, MM_NOGRP, NO_MM_FLAGS,
    PM_ARCHEOLOGIST, PM_BUGBEAR, PM_CAPTAIN, PM_COCKATRICE, PM_DWARF_RULER, PM_ELECTRIC_EEL,
    PM_ELVEN_MONARCH, PM_FIRE_ANT, PM_GHOST, PM_GIANT_ANT, PM_GIANT_EEL, PM_GNOME_RULER,
    PM_HIGH_CLERIC, PM_HOBGOBLIN, PM_KILLER_BEE, PM_LEPRECHAUN, PM_LICHEN, PM_LIEUTENANT,
    PM_OGRE_TYRANT, PM_PIRANHA, PM_QUEEN_BEE, PM_SERGEANT, PM_SHOPKEEPER, PM_SOLDIER,
    PM_SOLDIER_ANT, PM_WIZARD, PM_WRAITH, RANDOM_CLASS, S_CENTAUR, S_DEMON, S_DRAGON, S_FUNGUS,
    S_GIANT, S_GNOME, S_KOBOLD, S_MIMIC, S_ORC, S_TROLL, S_VAMPIRE, S_ZOMBIE, SCR_CHARGING,
    SPBOOK_CLASS, SPE_NOVEL, STATUE, TIN, TOUCHSTONE, VEGGY, W_ARMC, WAND_CLASS,
};

/// The size of a shopkeeper's name buffer.
/// C: PL_NSIZ
const PL_NSIZ: usize = 32;
/// A health food store's food.
/// C: VEGETARIAN_CLASS
const VEGETARIAN_CLASS: i32 = MAXOCLASSES as i32 + 1;
/// The eight compass directions.
/// C: xdir[], ydir[]
const XDIR: [i16; 8] = [-1, -1, 0, 1, 1, 1, 0, -1];
const YDIR: [i16; 8] = [0, -1, -1, -1, 0, 1, 1, 1];

/// Indices into [`SHTYPES`] of shop types whose shopkeeper name lists C
/// compares by identity.
const SHK_GENERAL: usize = 0;
const SHK_RINGS: usize = 6;
const SHK_WANDS: usize = 7;
const SHK_TOOLS: usize = 8;
const SHK_LIGHT: usize = 11;

/// C: mkroom.c:isbig()
fn is_big_room(room: &crate::dungeon::level::Room) -> bool {
    (room.high_x - room.low_x + 1) * (room.high_y - room.low_y + 1) > 20
}

impl Game {
    /// Makes a room of type `room_type`, or tries to; it is stocked later.
    /// C: mkroom.c:do_mkroom()
    pub(super) fn make_special_room_of_kind(&mut self, room_type: RoomKind) {
        match room_type {
            kind if kind >= RoomKind::Shop => self.make_shop(),
            RoomKind::Court
            | RoomKind::Zoo
            | RoomKind::Beehive
            | RoomKind::Morgue
            | RoomKind::Barracks
            | RoomKind::Leprehall
            | RoomKind::Cocknest
            | RoomKind::Anthole => self.level.make_zoo(&self.options, &mut self.rng, room_type),
            RoomKind::Swamp => self.make_swamp(),
            RoomKind::Temple => self.make_temple(),
            // C reports any other type with impossible().
            _ => {}
        }
    }

    /// Turns a suitable ordinary room into a shop of a random type.
    /// C: mkroom.c:mkshop()
    fn make_shop(&mut self) {
        // Wizard mode can pick the type.
        let wish =
            crate::options::environment_variable("SHOPTYPE").filter(|_| self.options.wizard_mode);
        let mut wanted = None;
        if let Some(wish) = &wish {
            let letter = wish.chars().next().unwrap_or_default();
            let kind = match letter.to_ascii_lowercase() {
                'z' => Some(RoomKind::Zoo),
                'm' => Some(RoomKind::Morgue),
                'b' => Some(RoomKind::Beehive),
                't' | '\\' => Some(RoomKind::Court),
                's' => Some(RoomKind::Barracks),
                'a' => Some(RoomKind::Anthole),
                'c' => Some(RoomKind::Cocknest),
                'l' => Some(RoomKind::Leprehall),
                '_' => return self.make_temple(),
                '}' => return self.make_swamp(),
                _ => None,
            };
            if let Some(kind) = kind {
                return self.level.make_zoo(&self.options, &mut self.rng, kind);
            }
            let symbol_of = |shop: &nethack_data::tables::ShopClass| {
                nethack_data::tables::DEF_OC_SYMS
                    .get(shop.symbol as usize)
                    .map(|class| char::from(class.symbol as u8))
            };
            wanted = SHTYPES
                .iter()
                .position(|shop| symbol_of(shop) == Some(letter))
                .or(match letter {
                    'g' | 'G' => Some(0),
                    // For vegetarian food.
                    'v' | 'V' => Some(RoomKind::FodderShop as usize - RoomKind::Shop as usize),
                    _ => None,
                });
        }
        let mut chosen = None;
        for index in 0..self.level.rooms.len() {
            let room = &self.level.rooms[index];
            if room.kind != RoomKind::Ordinary {
                continue;
            }
            if self.level.has_downstairs(index) || self.level.has_upstairs(index) {
                continue;
            }
            if room.door_count == 1 || (wish.is_some() && room.door_count != 0) {
                if self.level.invalid_shop_shape(index) {
                    continue;
                }
                chosen = Some(index);
                break;
            }
        }
        // No eligible room to be a shop.
        let Some(index) = chosen else {
            return;
        };
        let room = self.level.rooms[index].clone();
        if !room.lit {
            for x in room.low_x - 1..=room.high_x + 1 {
                for y in room.low_y - 1..=room.high_y + 1 {
                    self.level
                        .cell_mut(Coord { x, y })
                        .expect("a room and its walls are on the map")
                        .lit = true;
                }
            }
            self.level.rooms[index].lit = true;
        }
        // Pick a shop type at random.
        let i = match wanted {
            Some(wanted) => wanted,
            None => {
                let mut j = self.rng.roll(100);
                let mut i = 0;
                loop {
                    j -= SHTYPES[i].probability;
                    if j <= 0 {
                        break;
                    }
                    i += 1;
                }
                // Big rooms cannot be wand or book shops; make them general
                // stores.
                let is_for_small_rooms = [WAND_CLASS, SPBOOK_CLASS].contains(&SHTYPES[i].symbol);
                if is_big_room(&room) && is_for_small_rooms {
                    0
                } else {
                    i
                }
            }
        };
        self.level.rooms[index].kind = RoomKind::from_c(RoomKind::Shop as u8 + i as u8)
            .expect("i indexes SHTYPES, whose kinds follow RoomKind::Shop");
        self.level
            .topologize_by_reference(crate::dungeon::level::RoomHandle::Room(index));
        self.level.rooms[index].fill = FILL_NORMAL;
    }

    /// Turns up to five rooms into swamps with eels and fungi.
    /// C: mkroom.c:mkswamp()
    fn make_swamp(&mut self) {
        let mut eel_count = 0;
        for _ in 0..5 {
            let index = self.rng.below(self.level.rooms.len() as i32) as usize;
            if self.level.rooms[index].kind != RoomKind::Ordinary
                || self.level.has_upstairs(index)
                || self.level.has_downstairs(index)
            {
                continue;
            }
            let room_number = index as u8 + ROOM_OFFSET;
            self.level.rooms[index].kind = RoomKind::Swamp;
            let room = self.level.rooms[index].clone();
            for spot_x in room.low_x..=room.high_x {
                for spot_y in room.low_y..=room.high_y {
                    let position = Coord {
                        x: spot_x,
                        y: spot_y,
                    };
                    let cell = *self.level.cell(position).expect("a room is on the map");
                    if cell.terrain < Terrain::Room || cell.room_no != room_number {
                        continue;
                    }
                    let index = spot_x as usize * crate::dungeon::level::ROWNO + spot_y as usize;
                    if self.level.objects_at[index].is_some()
                        || self.level.monster_at[index].is_some()
                        || self.level.trap_at(position).is_some()
                        || self.level.adjacent_to_door(spot_x, spot_y)
                    {
                        continue;
                    }
                    if (spot_x + spot_y) % 2 != 0 {
                        self.level.delete_engraving_at(spot_x, spot_y);
                        self.level
                            .cell_mut(position)
                            .expect("a room is on the map")
                            .terrain = Terrain::Pool;
                        if eel_count == 0 || self.rng.below(4) == 0 {
                            // Not mkclass(), which might make a kraken.
                            let eel = if self.rng.below(5) != 0 {
                                PM_GIANT_EEL
                            } else if self.rng.below(2) != 0 {
                                PM_PIRANHA
                            } else {
                                PM_ELECTRIC_EEL
                            };
                            self.make_monster(
                                Some(eel),
                                Coord {
                                    x: spot_x,
                                    y: spot_y,
                                },
                                NO_MM_FLAGS,
                            );
                            eel_count += 1;
                        }
                    } else if self.rng.below(4) == 0 {
                        // Swamps tend to be moldy.
                        let fungus =
                            self.random_species_of_class(S_FUNGUS, GenerationFlags::empty());
                        self.make_monster(
                            fungus,
                            Coord {
                                x: spot_x,
                                y: spot_y,
                            },
                            NO_MM_FLAGS,
                        );
                    }
                }
            }
            self.level.has_swamp = true;
        }
    }

    /// Makes a temple with a shrine and its priest.
    /// C: mkroom.c:mktemple()
    fn make_temple(&mut self) {
        let Some(index) = self.level.pick_room(&self.options, &mut self.rng, true) else {
            return;
        };
        self.level.rooms[index].kind = RoomKind::Temple;
        // In temples, shrines are blessed altars in the center of the room.
        let spot = self.level.shrine_position(&mut self.rng, index);
        self.level
            .cell_mut(spot)
            .expect("shrine_position() picked a spot in the room")
            .terrain = Terrain::Altar;
        let altar_mask = self.hero.induced_align(&self.topology, &mut self.rng, 80);
        self.level
            .cell_mut(spot)
            .expect("shrine_position() picked a spot in the room")
            .door_flags = altar_mask as u8;
        self.init_priest(index, spot, false);
        self.level
            .cell_mut(spot)
            .expect("shrine_position() picked a spot in the room")
            .door_flags |= AM_SHRINE;
        self.level.has_temple = true;
    }

    /// Makes the priest of the shrine at `shrine` in room `index`.
    /// C: priest.c:priestini()
    /// C: sp_lev.c:pm_good_location()
    /// C macro: align.h:Amask2align()
    /// C: priest.c:p_coaligned()
    pub(crate) fn init_priest(&mut self, index: usize, shrine: Coord, sanctum: bool) {
        use nethack_data::tables::ids::PM_ALIGNED_CLERIC;
        let shuffle_index = self.rng.below(8) as usize;
        let primary = if sanctum {
            PM_HIGH_CLERIC
        } else {
            PM_ALIGNED_CLERIC
        };
        let humidity = self.catalog.monster_humidity(Some(primary));
        let mut spot = shrine;
        let found = (0..8).any(|i| {
            let d = (i + shuffle_index) % 8;
            spot = Coord {
                x: shrine.x + XDIR[d],
                y: shrine.y + YDIR[d],
            };
            crate::lua::des::is_ok_location(self, spot.x, spot.y, humidity)
        });
        if !found {
            spot = shrine;
        }
        let (spot_x, spot_y) = (spot.x, spot.y);
        if let Some(m) = self.level.monster_at_position(spot_x, spot_y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let Some(priest) = self.make_monster(
            Some(primary),
            Coord {
                x: spot_x,
                y: spot_y,
            },
            MM_EPRI,
        ) else {
            return;
        };
        let altar_mask = self
            .level
            .cell(shrine)
            .expect("a shrine is a spot of its temple, on the map")
            .door_flags;
        let shrine_alignment = match altar_mask & 7 {
            0 => crate::game::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        let hero_level = self.hero.level;
        let m = self.monsters.get_mut(priest);
        let priest_info = m
            .extensions
            .as_mut()
            .and_then(|x| x.priest.as_mut())
            .expect("make_monster() with MM_EPRI gives the priest its record");
        priest_info.shrine_room = (index as u8 + ROOM_OFFSET) as i8;
        priest_info.shrine_alignment = shrine_alignment;
        priest_info.shrine_position = shrine;
        priest_info.shrine_level = hero_level;
        m.monster_learns_traps(ALL_TRAPS);
        m.peaceful = true;
        m.is_priest = true;
        m.is_minion = false;
        m.sleeping = false;
        self.set_malign(priest);
        // Now his or her goodies.
        if sanctum
            && shrine_alignment == crate::game::A_NONE
            && self.topology.is_named(hero_level, "sanctum")
        {
            self.give_monster_object(priest, AMULET_OF_YENDOR);
        }
        // 2 to 4 spellbooks.
        for _ in 0..self.rng.range(3, 2) {
            let book = self.make_random_object(crate::object::creation::SPBOOK_NO_NOVEL, false);
            self.monster_pick_up(priest, book);
        }
        // The robe, from makemon().
        if self.rng.below(2) != 0
            && let Some(robe) = self.monsters.which_armor(&self.objects, priest, W_ARMC)
        {
            if self.hero.alignment.kind
                == self.monsters.monster_alignment_type(&self.catalog, priest)
            {
                self.uncurse(robe);
            } else {
                self.curse(robe);
            }
        }
    }

    /// The monster for a throne room square.
    /// C: mkroom.c:courtmon()
    pub(crate) fn court_monster(&mut self) -> Option<Species> {
        let i = self.rng.below(60)
            + self
                .rng
                .below(3 * self.hero.level_difficulty(&self.topology));
        if i > 100 {
            self.random_species_of_class(S_DRAGON, GenerationFlags::empty())
        } else if i > 95 {
            self.random_species_of_class(S_GIANT, GenerationFlags::empty())
        } else if i > 85 {
            self.random_species_of_class(S_TROLL, GenerationFlags::empty())
        } else if i > 75 {
            self.random_species_of_class(S_CENTAUR, GenerationFlags::empty())
        } else if i > 60 {
            self.random_species_of_class(S_ORC, GenerationFlags::empty())
        } else if i > 45 {
            Some(PM_BUGBEAR)
        } else if i > 30 {
            Some(PM_HOBGOBLIN)
        } else if i > 15 {
            self.random_species_of_class(S_GNOME, GenerationFlags::empty())
        } else {
            self.random_species_of_class(S_KOBOLD, GenerationFlags::empty())
        }
    }

    /// A soldier type for a barracks square.
    /// C: mkroom.c:squadmon()
    fn squad_monster(&mut self) -> Option<Species> {
        const SQUADPROB: [(Species, i32); 4] = [
            (PM_SOLDIER, 80),
            (PM_SERGEANT, 15),
            (PM_LIEUTENANT, 4),
            (PM_CAPTAIN, 1),
        ];
        let selected_probability = self
            .rng
            .roll(80 + self.hero.level_difficulty(&self.topology));
        let mut cumulative_probability = 0;
        let mut species = None;
        for (kind_species, prob) in SQUADPROB {
            cumulative_probability += prob;
            if cumulative_probability > selected_probability {
                species = Some(kind_species);
                break;
            }
        }
        let species = species.unwrap_or_else(|| SQUADPROB[self.rng.below(4) as usize].0);
        (!self.catalog.monster_vitals[species.index()]
            .flags
            .intersects(G_GONE))
        .then_some(species)
    }

    /// An undead (or demon) for a graveyard square.
    /// C: mkroom.c:morguemon()
    pub(crate) fn morgue_monster(&mut self) -> Option<Species> {
        let i = self.rng.below(100);
        let rank_roll = self.rng.below(self.hero.level_difficulty(&self.topology));
        if rank_roll > 10 && i < 10 {
            let hero_level = self.hero.level;
            if self.topology.in_hell(hero_level) || self.topology.in_endgame(hero_level) {
                return self.random_species_of_class(S_DEMON, GenerationFlags::empty());
            }
            if let Some(demon) = self.random_ordinary_demon(crate::game::A_NONE) {
                return Some(demon);
            }
            // Otherwise fall through to ghost, wraith or zombie.
        }
        if rank_roll > 8 && i > 85 {
            return self.random_species_of_class(S_VAMPIRE, GenerationFlags::empty());
        }
        if i < 20 {
            Some(PM_GHOST)
        } else if i < 40 {
            Some(PM_WRAITH)
        } else {
            self.random_species_of_class(S_ZOMBIE, GenerationFlags::empty())
        }
    }

    /// The ant type for an anthole: the same on a level, varying between
    /// levels.
    /// C: mkroom.c:antholemon()
    pub(super) fn anthole_monster(&self) -> Option<Species> {
        let mut index = (self.clock.birthday % 3) as i32;
        index += self.hero.level_difficulty(&self.topology);
        let gone = |kind_species: Species| {
            self.catalog.monster_vitals[kind_species.index()]
                .flags
                .intersects(G_GONE)
        };
        let mut tries = 0;
        let mut species;
        loop {
            species = match (index + tries) % 3 {
                0 => PM_SOLDIER_ANT,
                1 => PM_FIRE_ANT,
                _ => PM_GIANT_ANT,
            };
            tries += 1;
            if !(tries < 3 && gone(species)) {
                break;
            }
        }
        (!gone(species)).then_some(species)
    }

    /// The ruler of a throne room, asleep and hostile, with a mace.
    /// C: mkroom.c:mk_zoo_thronemon()
    fn make_throne_monster(&mut self, x: i16, y: i16) {
        let i = self.rng.roll(self.hero.level_difficulty(&self.topology));
        let species = if i > 9 {
            PM_OGRE_TYRANT
        } else if i > 5 {
            PM_ELVEN_MONARCH
        } else if i > 2 {
            PM_DWARF_RULER
        } else {
            PM_GNOME_RULER
        };
        if let Some(monster) = self.make_monster(Some(species), Coord { x, y }, NO_MM_FLAGS) {
            let m = self.monsters.get_mut(monster);
            m.sleeping = true;
            m.peaceful = false;
            self.set_malign(monster);
            // Give him a sceptre to pound in judgment.
            self.give_monster_object(monster, MACE);
        }
    }

    /// A corpse or statue of a player character, one with a high score if there
    /// are any.
    /// C: mkobj.c:mk_tt_object()
    pub(crate) fn make_topten_object(
        &mut self,
        object_type: ObjectTypeId,
        x: i16,
        y: i16,
    ) -> crate::game::ObjectId {
        // Player statues never contain books.
        let object = self.make_object_at(object_type, x, y, object_type != STATUE, false);
        if !self.name_after_score(object) {
            let species = self.rng.range(
                i32::from(PM_WIZARD.0 - PM_ARCHEOLOGIST.0 + 1),
                i32::from(PM_ARCHEOLOGIST.0),
            );
            self.set_corpse_species(object, species);
        }
        object
    }

    /// Stocks a throne room, zoo, beehive, graveyard, barracks, leprechaun
    /// hall, cockatrice nest or anthole with its monsters and treasure.
    /// C: mkroom.c:fill_zoo()
    pub(super) fn fill_zoo(&mut self, reference: crate::dungeon::level::RoomHandle) {
        use crate::dungeon::level::RoomKind as K;
        let shop_room = self.level.room(reference).clone();
        let kind = shop_room.kind;
        let room_number = self.level.room_no(reference);
        let door_index = shop_room.first_door;
        let door = |game: &Game| {
            game.level
                .doors
                .get(door_index)
                .copied()
                .unwrap_or_default()
        };
        let mut gold_limit = 0;
        let (mut throne_x, mut throne_y) = (0, 0);
        match kind {
            K::Court => {
                let mut placed = false;
                if self.level.is_maze {
                    'search: for x in shop_room.low_x..=shop_room.high_x {
                        for y in shop_room.low_y..=shop_room.high_y {
                            if self
                                .level
                                .cell(Coord { x, y })
                                .expect("a room is on the map")
                                .terrain
                                == Terrain::Throne
                            {
                                (throne_x, throne_y, placed) = (x, y, true);
                                break 'search;
                            }
                        }
                    }
                }
                if !placed {
                    // Don't place the throne on top of stairs.
                    let mut i = 100;
                    loop {
                        let (_, spot) = self.level.random_room_free_spot(reference, &mut self.rng);
                        (throne_x, throne_y) = (spot.x, spot.y);
                        i -= 1;
                        if !(self.level.occupied(spot) && i > 0) {
                            break;
                        }
                    }
                }
                self.make_throne_monster(throne_x, throne_y);
            }
            K::Beehive => {
                throne_x = shop_room.low_x + (shop_room.high_x - shop_room.low_x + 1) / 2;
                throne_y = shop_room.low_y + (shop_room.high_y - shop_room.low_y + 1) / 2;
                if shop_room.irregular {
                    // The center might not be valid; put the queen elsewhere.
                    let cell = *self
                        .level
                        .cell(Coord {
                            x: throne_x,
                            y: throne_y,
                        })
                        .expect("a room's center is in it, on the map");
                    if cell.room_no != room_number || cell.edge {
                        let (_, spot) = self.level.random_room_free_spot(reference, &mut self.rng);
                        (throne_x, throne_y) = (spot.x, spot.y);
                    }
                }
            }
            K::Zoo | K::Leprehall => gold_limit = 500 * self.hero.level_difficulty(&self.topology),
            _ => {}
        }

        for spot_x in shop_room.low_x..=shop_room.high_x {
            for spot_y in shop_room.low_y..=shop_room.high_y {
                let cell = *self
                    .level
                    .cell(Coord {
                        x: spot_x,
                        y: spot_y,
                    })
                    .expect("a room is on the map");
                let d = door(self);
                if shop_room.irregular {
                    if cell.room_no != room_number
                        || cell.edge
                        || (shop_room.door_count != 0
                            && nethack_data::support::util::chebyshev_distance(
                                Coord {
                                    x: spot_x,
                                    y: spot_y,
                                },
                                d,
                            ) <= 1)
                    {
                        continue;
                    }
                } else if cell.terrain <= Terrain::Door
                    || (shop_room.door_count != 0
                        && ((spot_x == shop_room.low_x && d.x == spot_x - 1)
                            || (spot_x == shop_room.high_x && d.x == spot_x + 1)
                            || (spot_y == shop_room.low_y && d.y == spot_y - 1)
                            || (spot_y == shop_room.high_y && d.y == spot_y + 1)))
                {
                    continue;
                }
                // Don't place a monster on an explicitly placed throne.
                if kind == K::Court && cell.terrain == Terrain::Throne {
                    continue;
                }
                let monster_type = match kind {
                    K::Court => self.court_monster(),
                    K::Barracks => self.squad_monster(),
                    K::Morgue => self.morgue_monster(),
                    K::Beehive => Some(if (spot_x, spot_y) == (throne_x, throne_y) {
                        PM_QUEEN_BEE
                    } else {
                        PM_KILLER_BEE
                    }),
                    K::Leprehall => Some(PM_LEPRECHAUN),
                    K::Cocknest => Some(PM_COCKATRICE),
                    K::Anthole => self.anthole_monster(),
                    _ => None,
                };
                if let Some(monster) = self.make_monster(
                    monster_type,
                    Coord {
                        x: spot_x,
                        y: spot_y,
                    },
                    MM_ASLEEP | MM_NOGRP,
                ) {
                    self.monsters.get_mut(monster).sleeping = true;
                    if kind == K::Court && self.monsters.get(monster).peaceful {
                        self.monsters.get_mut(monster).peaceful = false;
                        self.set_malign(monster);
                    }
                }
                match kind {
                    K::Zoo | K::Leprehall => {
                        let mut i = if shop_room.door_count != 0 {
                            let door_distance = nethack_data::support::util::distance_squared(
                                Coord {
                                    x: spot_x,
                                    y: spot_y,
                                },
                                d,
                            );
                            door_distance * door_distance
                        } else {
                            gold_limit
                        };
                        if i >= gold_limit {
                            i = 5 * self.hero.level_difficulty(&self.topology);
                        }
                        gold_limit -= i;
                        let amount = self.rng.range(i, 10);
                        self.make_gold(i64::from(amount), spot_x, spot_y);
                    }
                    K::Morgue => {
                        if self.rng.below(5) == 0 {
                            self.make_topten_object(CORPSE, spot_x, spot_y);
                        }
                        // Lots of treasure buried with the dead.
                        if self.rng.below(10) == 0 {
                            let box_ = if self.rng.below(3) != 0 {
                                LARGE_BOX
                            } else {
                                CHEST
                            };
                            self.make_object_at(box_, spot_x, spot_y, true, false);
                        }
                        if self.rng.below(5) == 0 {
                            self.make_grave_at(
                                Coord {
                                    x: spot_x,
                                    y: spot_y,
                                },
                                None,
                            );
                        }
                    }
                    K::Beehive if self.rng.below(3) == 0 => {
                        self.make_object_at(LUMP_OF_ROYAL_JELLY, spot_x, spot_y, true, false);
                    }
                    K::Barracks => {
                        // The payroll and some loot.
                        if self.rng.below(20) == 0 {
                            let box_ = if self.rng.below(3) != 0 {
                                LARGE_BOX
                            } else {
                                CHEST
                            };
                            self.make_object_at(box_, spot_x, spot_y, true, false);
                        }
                    }
                    K::Cocknest => {
                        if self.rng.below(3) == 0 {
                            let scroll = self.make_topten_object(STATUE, spot_x, spot_y);
                            for _ in 0..self.rng.below(5) {
                                let object = self.make_random_object(RANDOM_CLASS, false);
                                self.add_to_container(scroll, object);
                            }
                            self.objects.get_mut(scroll).weight =
                                self.objects.weight(&self.catalog, scroll) as u32;
                        }
                    }
                    K::Anthole if self.rng.below(3) == 0 => {
                        self.make_random_object_at(FOOD_CLASS, spot_x, spot_y, false);
                    }
                    _ => {}
                }
            }
        }
        match kind {
            K::Court => {
                self.level
                    .cell_mut(Coord {
                        x: throne_x,
                        y: throne_y,
                    })
                    .expect("the throne's spot is in the room, on the map")
                    .terrain = Terrain::Throne;
                let (_, spot) = self.level.random_room_free_spot(reference, &mut self.rng);
                let gold = self.make_object(GOLD_PIECE, true, false);
                let quantity = self
                    .rng
                    .range(50 * self.hero.level_difficulty(&self.topology), 10);
                self.objects.get_mut(gold).quantity = i64::from(quantity);
                self.objects.get_mut(gold).weight = self.objects.weight(&self.catalog, gold) as u32;
                // The royal coffers.
                let chest = self.make_object_at(CHEST, spot.x, spot.y, true, false);
                self.add_to_container(chest, gold);
                self.objects.get_mut(chest).weight =
                    self.objects.weight(&self.catalog, chest) as u32;
                // So it can be found later.
                self.objects.get_mut(chest).special = 2;
                self.level.has_court = true;
            }
            K::Barracks => self.level.has_barracks = true,
            K::Zoo => self.level.has_zoo = true,
            K::Morgue => self.level.has_morgue = true,
            K::Swamp => self.level.has_swamp = true,
            K::Beehive => self.level.has_beehive = true,
            _ => {}
        }
    }

    /// Stocks shop room `reference` (of shop type `shop_index`) with a shopkeeper
    /// and wares.
    /// C: shknam.c:stock_room()
    /// C: shk.c:shop_keeper()
    pub(super) fn stock_room(
        &mut self,
        shop_index: usize,
        reference: crate::dungeon::level::RoomHandle,
    ) {
        let room_number = self.level.room_no(reference);
        // First, try to place a shopkeeper in the room.
        let Some(door_index) = self.init_shopkeeper(shop_index, reference) else {
            return;
        };
        // No doorways without doors, and no trapped doors, in shops.
        let first_door = self.level.doors[self.level.room(reference).first_door];
        let cell = self
            .level
            .cell_mut(first_door)
            .expect("a room's doors are in its walls, on the map");
        if cell.door_flags == D_NODOOR {
            cell.door_flags = D_ISOPEN;
        }
        if cell.terrain == Terrain::SecretDoor {
            self.secret_door_to_door(first_door);
        }
        let cell = self
            .level
            .cell_mut(first_door)
            .expect("a room's doors are in its walls, on the map");
        if cell.door_flags & D_TRAPPED != 0 {
            cell.door_flags = D_LOCKED;
        }
        if cell.door_flags == D_LOCKED {
            let (spot_x, spot_y) = (first_door.x, first_door.y);
            let (mut m, mut n) = (spot_x, spot_y);
            if self.level.inside_shop(Coord {
                x: spot_x + 1,
                y: spot_y,
            }) {
                m -= 1;
            } else if self.level.inside_shop(Coord {
                x: spot_x - 1,
                y: spot_y,
            }) {
                m += 1;
            }
            if self.level.inside_shop(Coord {
                x: spot_x,
                y: spot_y + 1,
            }) {
                n -= 1;
            } else if self.level.inside_shop(Coord {
                x: spot_x,
                y: spot_y - 1,
            }) {
                n += 1;
            }
            self.make_engraving_at(
                m,
                n,
                "Closed for inventory",
                None,
                0,
                crate::action::engrave::DUST,
            );
            let terrain = self
                .level
                .cell(Coord { x: m, y: n })
                .expect("the spot inside the shop's door is in the shop, on the map")
                .terrain;
            if terrain != Terrain::Corridor && terrain != Terrain::Room {
                let room = self.topology.is_special(self.hero.level).is_some()
                    || !self.level.in_rooms(m, n, None).is_empty();
                self.level
                    .cell_mut(Coord { x: m, y: n })
                    .expect("the spot inside the shop's door is in the shop, on the map")
                    .terrain = if room {
                    Terrain::Room
                } else {
                    Terrain::Corridor
                };
            }
        }
        let shop_room = self.level.room(reference).clone();
        let mut special_spot = 0;
        let mut stock_count = 0;
        if self.context.action.tribute.enabled && !self.context.action.tribute.book_stocked {
            // Of the spots that will get stock, single out one at random.
            for spot_x in shop_room.low_x..=shop_room.high_x {
                for spot_y in shop_room.low_y..=shop_room.high_y {
                    if self.level.stock_room_good_position(
                        &shop_room,
                        room_number,
                        door_index,
                        spot_x,
                        spot_y,
                    ) {
                        stock_count += 1;
                    }
                }
            }
            special_spot = self.rng.roll(stock_count);
            stock_count = 0;
        }
        for spot_x in shop_room.low_x..=shop_room.high_x {
            for spot_y in shop_room.low_y..=shop_room.high_y {
                if self.level.stock_room_good_position(
                    &shop_room,
                    room_number,
                    door_index,
                    spot_x,
                    spot_y,
                ) {
                    stock_count += 1;
                    self.make_shop_object_at(
                        shop_index,
                        spot_x,
                        spot_y,
                        stock_count == special_spot,
                    );
                }
            }
        }
        // Orcus's level is a ghost town: get rid of the shopkeepers.
        if self.topology.is_named(self.hero.level, "orcus") {
            // As C's `shop_keeper()`, the room's resident.
            let keeper = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&id| {
                    let m = self.monsters.get(id);
                    m.is_shopkeeper
                        && m.extensions
                            .as_ref()
                            .and_then(|x| x.shopkeeper.as_ref())
                            .is_some_and(|e| e.shop_room == room_number as i8)
                });
            if let Some(keeper) = keeper {
                self.remove_monster(keeper);
            }
        }
        self.level.has_shop = true;
    }

    /// Turns the secret door at `position` into a closed (or locked) door.
    /// C: detect.c:cvt_sdoor_to_door()
    pub(crate) fn secret_door_to_door(&mut self, position: Coord) {
        use crate::display::WM_MASK;
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let cell = self
            .level
            .cell_mut(position)
            .expect("callers pass the spot of a secret door on the map");
        let mut new_mask = cell.door_flags & !WM_MASK;
        if rogue {
            // Rogue had no doors, only doorways.
            new_mask = D_NODOOR;
        } else if new_mask & D_LOCKED == 0 {
            // A newly exposed door is closed.
            new_mask |= D_CLOSED;
        }
        cell.terrain = Terrain::Door;
        cell.door_flags = new_mask;
        cell.can_dig = false;
    }

    /// Makes the shopkeeper of shop room `reference`; the shop door's index.
    /// C: shknam.c:shkinit()
    fn init_shopkeeper(
        &mut self,
        shop_index: usize,
        reference: crate::dungeon::level::RoomHandle,
    ) -> Option<usize> {
        let (door_index, spot) = self.level.good_shop_door(reference)?;
        if let Some(m) = self.level.monster_at_position(spot.x, spot.y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let keeper = self.make_monster(Some(PM_SHOPKEEPER), spot, MM_ESHK)?;
        let room_number = self.level.room_no(reference);
        let shop_type = i32::from(self.level.room(reference).kind as u8);
        let shop_door = self.level.doors[door_index];
        let hero_level = self.hero.level;
        let m = self.monsters.get_mut(keeper);
        m.is_shopkeeper = true;
        m.peaceful = true;
        self.set_malign(keeper);
        let m = self.monsters.get_mut(keeper);
        m.sleeping = false;
        // We know all the traps already.
        m.monster_learns_traps(ALL_TRAPS);
        let shopkeeper_info = m
            .extensions
            .as_mut()
            .and_then(|x| x.shopkeeper.as_mut())
            .expect("make_monster() with MM_ESHK gives the shopkeeper its record");
        shopkeeper_info.shop_room = room_number as i8;
        shopkeeper_info.shop_type = shop_type;
        shopkeeper_info.shop_level = hero_level;
        shopkeeper_info.door = shop_door;
        shopkeeper_info.usual_position = spot;
        // Initial capital.
        let capital = 1000 + 30 * i64::from(self.rng.roll(100));
        self.give_monster_gold(keeper, capital);
        if shop_index == SHK_RINGS {
            self.give_monster_object(keeper, TOUCHSTONE);
        }
        if shop_index == SHK_TOOLS
            || shop_index == SHK_WANDS
            || (shop_index == SHK_RINGS && self.rng.below(2) != 0)
            || (shop_index == SHK_GENERAL && self.rng.below(5) != 0)
        {
            self.give_monster_object(keeper, SCR_CHARGING);
        }
        self.name_shopkeeper(keeper, shop_index);
        Some(door_index)
    }

    /// Names shopkeeper `usual_position` from shop type `shop_index`'s list: a name that
    /// varies with the game and level, or failing that a random unused one.
    /// C: shknam.c:nameshk()
    fn name_shopkeeper(&mut self, keeper: MonsterId, shop_index: usize) {
        let hero_level = self.hero.level;
        let is_minetown = shop_index == SHK_LIGHT
            && self.topology.in_mines(hero_level)
            && self
                .topology
                .is_special(hero_level)
                .is_some_and(|level| level.flags.town);
        let mut female;
        let shopkeeper_name: &str = if is_minetown {
            // The Minetown lighting shopkeeper.
            female = false;
            "+Izchak"
        } else {
            // Variation from game to game, without needing save support.
            let name_seed = (self.clock.birthday / 257) as i32;
            let m_id = self.monsters.get(keeper).id as i32;
            let mut name_wanted =
                m_id + self.topology.ledger_no(hero_level) + (name_seed % 13) - (name_seed % 5);
            if name_wanted < 0 {
                name_wanted += 13 + 5;
            }
            female = name_wanted & 1 != 0;
            let mut name_list = shop_index;
            let mut names_avail = SHTYPES[name_list].shopkeeper_names.len() as i32;
            name_wanted %= names_avail;
            let mut shopkeeper_name = "";
            for _ in 0..50 {
                if name_list == SHK_TOOLS {
                    shopkeeper_name =
                        SHTYPES[SHK_TOOLS].shopkeeper_names[self.rng.below(names_avail) as usize];
                    female = false; // reversed below for a '_' prefix
                } else if name_wanted < names_avail {
                    shopkeeper_name = SHTYPES[name_list].shopkeeper_names[name_wanted as usize];
                } else {
                    let i = self.rng.below(names_avail);
                    if i != 0 {
                        shopkeeper_name = SHTYPES[name_list].shopkeeper_names[i as usize - 1];
                    } else if name_list != SHK_GENERAL {
                        // Try the general names.
                        name_list = SHK_GENERAL;
                        names_avail = SHTYPES[name_list].shopkeeper_names.len() as i32;
                        continue;
                    } else {
                        shopkeeper_name = if female { "-Lucrezia" } else { "+Dirk" };
                    }
                }
                match shopkeeper_name.as_bytes().first() {
                    Some(b'_' | b'-') => female = true,
                    Some(b'|' | b'+') => female = false,
                    _ => {}
                }
                // Is the name already in use on this level?
                let in_use = self
                    .monsters
                    .monster_chain(self.level.monsters)
                    .into_iter()
                    .filter(|&id| id != keeper)
                    .map(|id| self.monsters.get(id))
                    .any(|m| {
                        !m.is_dead()
                            && m.is_shopkeeper
                            && m.extensions
                                .as_ref()
                                .and_then(|x| x.shopkeeper.as_ref())
                                .is_some_and(|shopkeeper_info| {
                                    shopkeeper_info.name == shopkeeper_name
                                })
                    });
                if !in_use {
                    break;
                }
                // Try a random name.
                name_wanted = names_avail;
            }
            shopkeeper_name
        };
        let m = self.monsters.get_mut(keeper);
        m.female = female;
        let shopkeeper_info = m
            .extensions
            .as_mut()
            .and_then(|x| x.shopkeeper.as_mut())
            .expect("init_shopkeeper() made the shopkeeper with MM_ESHK");
        // C copies into a PL_NSIZ buffer.
        shopkeeper_info.name = shopkeeper_name.chars().take(PL_NSIZ - 1).collect();
    }

    /// Stock for a shop square: a mimic, the tribute novel, or an item the
    /// shop type sells.
    /// C: shknam.c:mkshobj_at()
    fn make_shop_object_at(
        &mut self,
        shop_index: usize,
        spot_x: i16,
        spot_y: i16,
        make_special: bool,
    ) {
        let shop_kind = &SHTYPES[shop_index];
        // The 3.6 tribute.
        if make_special
            && (shop_kind.name == "rare books" || shop_kind.name == "second-hand bookstore")
        {
            self.make_object_at(SPE_NOVEL, spot_x, spot_y, false, false);
            self.context.action.tribute.book_stocked = true;
            return;
        }
        if self.rng.below(100) < self.topology.depth(self.hero.level)
            && self.level.monster_at_position(spot_x, spot_y).is_none()
            && let Some(monster_type) =
                self.random_species_of_class(S_MIMIC, GenerationFlags::empty())
            && self
                .make_monster(
                    Some(monster_type),
                    Coord {
                        x: spot_x,
                        y: spot_y,
                    },
                    NO_MM_FLAGS,
                )
                .is_some()
        {
            return;
        }
        let item_type = get_shop_item(&mut self.rng, shop_index);
        if item_type == VEGETARIAN_CLASS {
            self.make_vegetarian_object_at(spot_x, spot_y);
        } else if item_type < 0 {
            self.make_object_at(ObjectTypeId(-item_type as i16), spot_x, spot_y, true, true);
        } else {
            self.make_random_object_at(item_type as i8, spot_x, spot_y, true);
        }
    }

    /// A random item for a health food store.
    /// C: shknam.c:mkveggy_at()
    fn make_vegetarian_object_at(&mut self, spot_x: i16, spot_y: i16) {
        let object_type =
            ObjectTypeId(self.catalog.shopkeeper_vegetarian_food(&mut self.rng) as i16);
        let object = self.make_object_at(object_type, spot_x, spot_y, true, true);
        if self.objects.get(object).kind == TIN {
            self.objects.set_tin_variety(
                &self.catalog,
                &mut self.rng,
                object,
                crate::object::creation::HEALTHY_TIN,
            );
        }
    }
}

impl Level {
    /// An unused ordinary room, preferably with only one door.
    /// C: mkroom.c:pick_room()
    fn pick_room(&self, options: &Options, rng: &mut GameRng, strict: bool) -> Option<usize> {
        let room_count = self.rooms.len();
        let mut index = rng.below(room_count as i32) as usize;
        for _ in 0..room_count {
            if index == room_count {
                index = 0;
            }
            let room = &self.rooms[index];
            let eligible = room.kind == RoomKind::Ordinary
                && if strict {
                    !self.has_upstairs(index) && !self.has_downstairs(index)
                } else {
                    !(self.has_upstairs(index) || (self.has_downstairs(index) && rng.below(3) != 0))
                };
            if eligible
                && (self.rooms[index].door_count == 1 || rng.below(5) == 0 || options.wizard_mode)
            {
                return Some(index);
            }
            index += 1;
        }
        None
    }

    /// C: mkroom.c:mkzoo()
    fn make_zoo(&mut self, options: &Options, rng: &mut GameRng, kind: RoomKind) {
        if let Some(index) = self.pick_room(options, rng, false) {
            let room = &mut self.rooms[index];
            room.kind = kind;
            room.fill = FILL_NORMAL;
        }
    }
}

impl ObjectStore {
    /// Whether `object` is something a health food store deals in.
    /// C: shknam.c:veggy_item(), for an actual object
    pub(crate) fn is_vegetarian_goods(
        &self,
        catalog: &Catalog,
        object: crate::game::ObjectId,
    ) -> bool {
        let o = self.get(object);
        if o.class != FOOD_CLASS {
            return false;
        }
        let class = &catalog.object_types.types[o.kind.index()];
        let vegetarian = usize::try_from(o.corpse_species)
            .ok()
            .and_then(|species| catalog.monster_types.get(species))
            .is_some_and(|t| t.vegetarian());
        match o.kind {
            _ if class.material == VEGGY => true,
            EGG => true,
            TIN if o.corpse_species == i32::from(nethack_data::tables::ids::NON_PM.0) => {
                o.special == 1
            }
            TIN | CORPSE => vegetarian,
            _ => false,
        }
    }
}

/// A random kind of item shop type `shop_index` sells: an object class,
/// or the negated object type.
/// C: shknam.c:get_shop_item()
pub(crate) fn get_shop_item(rng: &mut GameRng, shop_index: usize) -> i32 {
    let shop_kind = &SHTYPES[shop_index];
    let mut j = rng.roll(100);
    let mut i = 0;
    loop {
        j -= shop_kind.item_probabilities[i].probability;
        if j <= 0 {
            break;
        }
        i += 1;
    }
    shop_kind.item_probabilities[i].item_type
}

impl Level {
    /// Whether a shopkeeper standing just inside room `index`'s first door
    /// could move to only one other square.
    /// C: mkroom.c:invalid_shop_shape()
    fn invalid_shop_shape(&self, index: usize) -> bool {
        let room = &self.rooms[index];
        let door = self.doors[room.first_door];
        let is_room = |x, y| {
            self.cell(Coord { x, y })
                .is_ok_and(|cell| cell.terrain == Terrain::Room)
        };
        // Squares inside the room and next to the door.
        let (mut inside_x, mut inside_y, mut inside_count) = (0, 0, 0);
        for x in (door.x - 1).max(room.low_x)..=(door.x + 1).min(room.high_x) {
            for y in (door.y - 1).max(room.low_y)..=(door.y + 1).min(room.high_y) {
                if is_room(x, y) {
                    (inside_x, inside_y) = (x, y);
                    inside_count += 1;
                }
            }
        }
        if inside_count < 1 {
            // C reports this with impossible().
            return true;
        }
        if inside_count == 1 {
            inside_count = 0;
            for x in (inside_x - 1).max(room.low_x)..=(inside_x + 1).min(room.high_x) {
                for y in (inside_y - 1).max(room.low_y)..=(inside_y + 1).min(room.high_y) {
                    if (x, y) != (inside_x, inside_y) && is_room(x, y) {
                        inside_count += 1;
                    }
                }
            }
            // The shopkeeper could only move to one other square.
            if inside_count == 1 {
                return true;
            }
        }
        false
    }

    /// Whether a door or secret door is at or next to (`spot_x`, `spot_y`).
    /// C: mkroom.c:nexttodoor()
    pub(crate) fn adjacent_to_door(&self, spot_x: i16, spot_y: i16) -> bool {
        (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                let (x, y) = (spot_x + dx, spot_y + dy);
                crate::dungeon::level::is_on_map(x, y)
                    && matches!(
                        self.cell(Coord { x, y })
                            .expect("is_on_map() was checked first")
                            .terrain,
                        Terrain::Door | Terrain::SecretDoor
                    )
            })
        })
    }

    /// C: shknam.c:stock_room_goodpos()
    fn stock_room_good_position(
        &self,
        shop_room: &crate::dungeon::level::Room,
        room_number: u8,
        door_index: usize,
        spot_x: i16,
        spot_y: i16,
    ) -> bool {
        let cell = self
            .cell(Coord {
                x: spot_x,
                y: spot_y,
            })
            .expect("the spot is in the shop, on the map");
        let d = self.doors[door_index];
        if shop_room.irregular {
            if cell.edge
                || cell.room_no != room_number
                || nethack_data::support::util::chebyshev_distance(
                    Coord {
                        x: spot_x,
                        y: spot_y,
                    },
                    d,
                ) <= 1
            {
                return false;
            }
        } else if (spot_x == shop_room.low_x && d.x == spot_x - 1)
            || (spot_x == shop_room.high_x && d.x == spot_x + 1)
            || (spot_y == shop_room.low_y && d.y == spot_y - 1)
            || (spot_y == shop_room.high_y && d.y == spot_y + 1)
        {
            return false;
        }
        // Only solid floor gets items.
        cell.terrain >= Terrain::Room
    }

    /// The door of shop room `reference` a shopkeeper can stand inside: its
    /// index in `Level::doors` and the shopkeeper's spot.
    /// C: shknam.c:good_shopdoor()
    fn good_shop_door(
        &self,
        reference: crate::dungeon::level::RoomHandle,
    ) -> Option<(usize, Coord)> {
        let shop_room = self.room(reference);
        let room_number = self.room_no(reference);
        for door_index in shop_room.first_door..shop_room.first_door + shop_room.door_count {
            let Coord { mut x, mut y } = self.doors[door_index];
            if shop_room.irregular {
                let in_room = |x: i16, y: i16| {
                    crate::dungeon::level::is_on_map(x, y)
                        && self
                            .cell(Coord { x, y })
                            .is_ok_and(|cell| !cell.edge && cell.room_no == room_number)
                };
                if in_room(x - 1, y) {
                    x -= 1;
                } else if in_room(x + 1, y) {
                    x += 1;
                } else if in_room(x, y - 1) {
                    y -= 1;
                } else if in_room(x, y + 1) {
                    y += 1;
                } else {
                    continue;
                }
            } else if x == shop_room.low_x - 1 {
                x += 1;
            } else if x == shop_room.high_x + 1 {
                x -= 1;
            } else if y == shop_room.low_y - 1 {
                y += 1;
            } else if y == shop_room.high_y + 1 {
                y -= 1;
            } else {
                continue;
            }
            return Some((door_index, Coord { x, y }));
        }
        None
    }

    /// Where room `index`'s shrine goes: its center, or next to it, or a
    /// random free spot if the room is irregular or that spot is not floor.
    /// C: mkroom.c:shrine_pos()
    fn shrine_position(&self, rng: &mut GameRng, index: usize) -> Coord {
        let room = &self.rooms[index];
        let (low_x, high_x, low_y, high_y) = (room.low_x, room.high_x, room.low_y, room.high_y);
        let delta = high_x - low_x;
        let mut x = low_x + delta / 2;
        if delta % 2 != 0 && rng.below(2) != 0 {
            x += 1;
        }
        let delta = high_y - low_y;
        let mut y = low_y + delta / 2;
        if delta % 2 != 0 && rng.below(2) != 0 {
            y += 1;
        }
        let center = Coord { x, y };
        let cell = self
            .cell(center)
            .expect("a room's center is in it, on the map");
        if cell.room_no != index as u8 + crate::dungeon::level::ROOM_OFFSET
            || !matches!(cell.terrain, Terrain::Room | Terrain::Ice | Terrain::Cloud)
        {
            // C ignores whether a free spot was found and takes the last
            // one tried.
            let reference = crate::dungeon::level::RoomHandle::Room(index);
            return self.random_room_free_spot(reference, rng).1;
        }
        center
    }
}

impl Catalog {
    /// Whether object type `object_type` counts as vegetarian for a health food
    /// store: tins and corpses are assumed to be, since the caller handles
    /// them.
    /// C: shknam.c:veggy_item()
    fn is_vegetarian_type(&self, object_type: usize) -> bool {
        let class = &self.object_types.types[object_type];
        if class.class != FOOD_CLASS {
            return false;
        }
        if class.material == VEGGY || object_type == EGG.index() {
            return true;
        }
        // The vegetarian stand-in for a corpse type, a lichen.
        (object_type == TIN.index() || object_type == CORPSE.index())
            && self.monster_types[PM_LICHEN.index()].vegetarian()
    }

    /// A random vegetarian food type.
    /// C: shknam.c:shkveg()
    fn shopkeeper_vegetarian_food(&self, rng: &mut GameRng) -> usize {
        let base = self.object_types.bases[FOOD_CLASS as usize] as usize;
        let ok: Vec<usize> = (base..nethack_data::tables::ids::NUM_OBJECTS as usize)
            .take_while(|&i| self.object_types.types[i].class == FOOD_CLASS)
            .filter(|&i| self.is_vegetarian_type(i))
            .collect();
        let max_probability: i32 = ok
            .iter()
            .map(|&i| i32::from(self.object_types.types[i].probability))
            .sum();
        if max_probability < 1 {
            game_panic("shkveg no veggy objects");
        }
        let mut prob = rng.roll(max_probability);
        let mut j = 0;
        let mut i = ok[0];
        loop {
            prob -= i32::from(self.object_types.types[i].probability);
            if prob <= 0 {
                break;
            }
            j += 1;
            i = ok[j];
        }
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::level::{Level, Room};

    /// C's invalid_shop_shape() in mkroom.c: a room cannot be a shop when
    /// the one square inside its door has only one other room square next to
    /// it, or when no room square is inside the door at all; two squares
    /// inside the door, or none beyond the one, are fine.
    #[test]
    fn a_shop_needs_room_for_its_shopkeeper_to_step_aside() {
        let shape = |room: Room, door: Coord, fountain: Option<Coord>| {
            let mut level = Level::default();
            level.add_room(room);
            level.doors.push(door);
            level.cell_mut(door).expect("on the map").terrain = Terrain::Door;
            if let Some(at) = fountain {
                level.cell_mut(at).expect("on the map").terrain = Terrain::Fountain;
            }
            level.invalid_shop_shape(0)
        };
        let cases = [
            (
                Room::ordinary(10, 14, 5, 8),
                Coord { x: 9, y: 6 },
                None,
                false,
            ),
            (
                Room::ordinary(10, 10, 5, 8),
                Coord { x: 10, y: 4 },
                None,
                true,
            ),
            (
                Room::ordinary(10, 11, 5, 8),
                Coord { x: 10, y: 4 },
                None,
                false,
            ),
            (
                Room::ordinary(10, 10, 5, 5),
                Coord { x: 10, y: 4 },
                None,
                false,
            ),
            (
                Room::ordinary(10, 10, 5, 8),
                Coord { x: 10, y: 4 },
                Some(Coord { x: 10, y: 5 }),
                true,
            ),
            (
                Room::ordinary(10, 10, 5, 8),
                Coord { x: 10, y: 4 },
                Some(Coord { x: 10, y: 6 }),
                false,
            ),
        ];
        for (room, door, fountain, invalid) in cases {
            assert_eq!(
                shape(room.clone(), door, fountain),
                invalid,
                "{room:?} {door:?} {fountain:?}"
            );
        }
    }

    /// C's nexttodoor() in mkroom.c: a door or secret door on the spot or
    /// one of the eight around it, on the map.
    #[test]
    fn a_spot_beside_a_door_or_secret_door_is_next_to_a_door() {
        let mut level = Level::default();
        level
            .cell_mut(Coord { x: 10, y: 5 })
            .expect("on the map")
            .terrain = Terrain::Door;
        level
            .cell_mut(Coord { x: 20, y: 5 })
            .expect("on the map")
            .terrain = Terrain::SecretDoor;
        level
            .cell_mut(Coord { x: 0, y: 5 })
            .expect("in the array")
            .terrain = Terrain::Door;
        let cases = [
            ((10, 5), true),
            ((11, 6), true),
            ((9, 4), true),
            ((12, 5), false),
            ((21, 4), true),
            ((1, 5), false), // column 0 is off the map
        ];
        for ((x, y), beside) in cases {
            assert_eq!(level.adjacent_to_door(x, y), beside, "({x}, {y})");
        }
    }
}

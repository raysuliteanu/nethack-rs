// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from mkroom.c, shknam.c, priest.c, sp_lev.c,
// mkobj.c, engrave.c, shk.c, detect.c and hack.c. The Git history records each
// change and its date.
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

use crate::dungeon::level::{Coord, ROOM_OFFSET, RoomKind, Terrain};
use crate::game::{Game, MonsterId};
use crate::level_generation::FILL_NORMAL;
use crate::tables::SHTYPES;
use crate::tables::ids::{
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

/// Door states.
/// C: D_NODOOR, D_ISOPEN, D_CLOSED
const D_NODOOR: u8 = 0x00;
const D_ISOPEN: u8 = 0x02;
const D_CLOSED: u8 = 0x04;
const D_LOCKED: u8 = 0x08;
const D_TRAPPED: u8 = 0x10;
/// The size of a shopkeeper's name buffer.
/// C: PL_NSIZ
const PL_NSIZ: usize = 32;
/// C: AM_SHRINE
const AM_SHRINE: u8 = 0x08;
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
            | RoomKind::Anthole => self.make_zoo(room_type),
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
        let wish = crate::options::environment_variable("SHOPTYPE").filter(|_| self.wizard_mode);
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
                return self.make_zoo(kind);
            }
            let symbol_of = |shop: &crate::tables::ShopClass| {
                crate::tables::DEF_OC_SYMS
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
                if self.invalid_shop_shape(index) {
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
                        .expect("room in bounds")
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
        self.level.rooms[index].kind =
            RoomKind::from_c(RoomKind::Shop as u8 + i as u8).expect("a shop type");
        self.level
            .topologize_by_reference(crate::dungeon::level::RoomRef::Room(index));
        self.level.rooms[index].fill = FILL_NORMAL;
    }

    /// Whether a shopkeeper standing just inside room `index`'s first door
    /// could move to only one other square.
    /// C: mkroom.c:invalid_shop_shape()
    fn invalid_shop_shape(&self, index: usize) -> bool {
        let room = &self.level.rooms[index];
        let door = self.level.doors[room.first_door];
        let is_room = |x, y| {
            self.level
                .cell(Coord { x, y })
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

    /// An unused ordinary room, preferably with only one door.
    /// C: mkroom.c:pick_room()
    fn pick_room(&mut self, strict: bool) -> Option<usize> {
        let room_count = self.level.rooms.len();
        let mut index = self.rng.below(room_count as i32) as usize;
        for _ in 0..room_count {
            if index == room_count {
                index = 0;
            }
            let room = &self.level.rooms[index];
            let eligible = room.kind == RoomKind::Ordinary
                && if strict {
                    !self.level.has_upstairs(index) && !self.level.has_downstairs(index)
                } else {
                    !(self.level.has_upstairs(index)
                        || (self.level.has_downstairs(index) && self.rng.below(3) != 0))
                };
            if eligible
                && (self.level.rooms[index].door_count == 1
                    || self.rng.below(5) == 0
                    || self.wizard_mode)
            {
                return Some(index);
            }
            index += 1;
        }
        None
    }

    /// C: mkroom.c:mkzoo()
    fn make_zoo(&mut self, kind: RoomKind) {
        if let Some(index) = self.pick_room(false) {
            let room = &mut self.level.rooms[index];
            room.kind = kind;
            room.fill = FILL_NORMAL;
        }
    }

    /// Whether a door or secret door is at or next to (`spot_x`, `spot_y`).
    /// C: mkroom.c:nexttodoor()
    pub(crate) fn adjacent_to_door(&self, spot_x: i16, spot_y: i16) -> bool {
        (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                let (x, y) = (spot_x + dx, spot_y + dy);
                crate::dungeon::teleport::is_on_map(x, y)
                    && matches!(
                        self.level.cell(Coord { x, y }).expect("isok").terrain,
                        Terrain::Door | Terrain::SecretDoor
                    )
            })
        })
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
                    let cell = *self.level.cell(position).expect("room in bounds");
                    if cell.terrain < Terrain::Room || cell.room_no != room_number {
                        continue;
                    }
                    let index = spot_x as usize * crate::dungeon::level::ROWNO + spot_y as usize;
                    if self.level.objects_at[index].is_some()
                        || self.level.monster_at[index].is_some()
                        || self.trap_at(position).is_some()
                        || self.adjacent_to_door(spot_x, spot_y)
                    {
                        continue;
                    }
                    if (spot_x + spot_y) % 2 != 0 {
                        self.delete_engraving_at(spot_x, spot_y);
                        self.level.cell_mut(position).expect("in bounds").terrain = Terrain::Pool;
                        if eel_count == 0 || self.rng.below(4) == 0 {
                            // Not mkclass(), which might make a kraken.
                            let eel = if self.rng.below(5) != 0 {
                                PM_GIANT_EEL
                            } else if self.rng.below(2) != 0 {
                                PM_PIRANHA
                            } else {
                                PM_ELECTRIC_EEL
                            };
                            self.make_monster(Some(eel), spot_x, spot_y, NO_MM_FLAGS);
                            eel_count += 1;
                        }
                    } else if self.rng.below(4) == 0 {
                        // Swamps tend to be moldy.
                        let fungus = self.random_species_of_class(S_FUNGUS, 0);
                        self.make_monster(fungus, spot_x, spot_y, NO_MM_FLAGS);
                    }
                }
            }
            self.level.has_swamp = true;
        }
    }

    /// Where room `index`'s shrine goes: its center, or next to it.
    /// C: mkroom.c:shrine_pos()
    fn shrine_position(&mut self, index: usize) -> Coord {
        let room = &self.level.rooms[index];
        let (low_x, high_x, low_y, high_y) = (room.low_x, room.high_x, room.low_y, room.high_y);
        let delta = high_x - low_x;
        let mut x = low_x + delta / 2;
        if delta % 2 != 0 && self.rng.below(2) != 0 {
            x += 1;
        }
        let delta = high_y - low_y;
        let mut y = low_y + delta / 2;
        if delta % 2 != 0 && self.rng.below(2) != 0 {
            y += 1;
        }
        Coord { x, y }
    }

    /// Makes a temple with a shrine and its priest.
    /// C: mkroom.c:mktemple()
    fn make_temple(&mut self) {
        let Some(index) = self.pick_room(true) else {
            return;
        };
        self.level.rooms[index].kind = RoomKind::Temple;
        // In temples, shrines are blessed altars in the center of the room.
        let spot = self.shrine_position(index);
        self.level.cell_mut(spot).expect("in the room").terrain = Terrain::Altar;
        let altar_mask = self.induced_align(80);
        self.level.cell_mut(spot).expect("in the room").door_flags = altar_mask as u8;
        self.init_priest(index, spot, false);
        self.level.cell_mut(spot).expect("in the room").door_flags |= AM_SHRINE;
        self.level.has_temple = true;
    }

    /// Makes the priest of the shrine at `shrine` in room `index`.
    /// C: priest.c:priestini()
    /// C: sp_lev.c:pm_good_location()
    /// C macro: align.h:Amask2align()
    /// C: priest.c:p_coaligned()
    pub(crate) fn init_priest(&mut self, index: usize, shrine: Coord, sanctum: bool) {
        use crate::tables::ids::PM_ALIGNED_CLERIC;
        let shuffle_index = self.rng.below(8) as usize;
        let primary = if sanctum {
            PM_HIGH_CLERIC
        } else {
            PM_ALIGNED_CLERIC
        };
        let humidity = crate::lua::des::monsters::monster_humidity(self, Some(primary));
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
        if let Some(m) = self.monster_at_position(spot_x, spot_y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let Some(priest) = self.make_monster(Some(primary), spot_x, spot_y, MM_EPRI) else {
            return;
        };
        let altar_mask = self.level.cell(shrine).expect("in the room").door_flags;
        let shrine_alignment = match altar_mask & 7 {
            0 => crate::object::artifact::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        let hero_level = self.hero.level;
        let m = self.monsters.get_mut(priest);
        let priest_info = m
            .extensions
            .as_mut()
            .and_then(|x| x.priest.as_mut())
            .expect("MM_EPRI made EPRI");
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
            && shrine_alignment == crate::object::artifact::A_NONE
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
            && let Some(robe) = self.which_armor(priest, W_ARMC)
        {
            if self.hero.alignment.kind == self.monster_alignment_type(priest) {
                self.uncurse(robe);
            } else {
                self.curse(robe);
            }
        }
    }

    /// The monster for a throne room square.
    /// C: mkroom.c:courtmon()
    pub(crate) fn court_monster(&mut self) -> Option<i16> {
        let i = self.rng.below(60) + self.rng.below(3 * self.level_difficulty());
        if i > 100 {
            self.random_species_of_class(S_DRAGON, 0)
        } else if i > 95 {
            self.random_species_of_class(S_GIANT, 0)
        } else if i > 85 {
            self.random_species_of_class(S_TROLL, 0)
        } else if i > 75 {
            self.random_species_of_class(S_CENTAUR, 0)
        } else if i > 60 {
            self.random_species_of_class(S_ORC, 0)
        } else if i > 45 {
            Some(PM_BUGBEAR)
        } else if i > 30 {
            Some(PM_HOBGOBLIN)
        } else if i > 15 {
            self.random_species_of_class(S_GNOME, 0)
        } else {
            self.random_species_of_class(S_KOBOLD, 0)
        }
    }

    /// A soldier type for a barracks square.
    /// C: mkroom.c:squadmon()
    fn squad_monster(&mut self) -> Option<i16> {
        const SQUADPROB: [(i16, i32); 4] = [
            (PM_SOLDIER, 80),
            (PM_SERGEANT, 15),
            (PM_LIEUTENANT, 4),
            (PM_CAPTAIN, 1),
        ];
        let selected_probability = self.rng.roll(80 + self.level_difficulty());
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
        (u16::from(self.monster_vitals[species as usize].flags) & G_GONE == 0).then_some(species)
    }

    /// An undead (or demon) for a graveyard square.
    /// C: mkroom.c:morguemon()
    pub(crate) fn morgue_monster(&mut self) -> Option<i16> {
        let i = self.rng.below(100);
        let rank_roll = self.rng.below(self.level_difficulty());
        if rank_roll > 10 && i < 10 {
            let hero_level = self.hero.level;
            if self.topology.in_hell(hero_level) || self.topology.in_endgame(hero_level) {
                return self.random_species_of_class(S_DEMON, 0);
            }
            if let Some(demon) = self.random_ordinary_demon(crate::object::artifact::A_NONE) {
                return Some(demon);
            }
            // Otherwise fall through to ghost, wraith or zombie.
        }
        if rank_roll > 8 && i > 85 {
            return self.random_species_of_class(S_VAMPIRE, 0);
        }
        if i < 20 {
            Some(PM_GHOST)
        } else if i < 40 {
            Some(PM_WRAITH)
        } else {
            self.random_species_of_class(S_ZOMBIE, 0)
        }
    }

    /// The ant type for an anthole: the same on a level, varying between
    /// levels.
    /// C: mkroom.c:antholemon()
    pub(super) fn anthole_monster(&self) -> Option<i16> {
        let mut index = (self.birthday % 3) as i32;
        index += self.level_difficulty();
        let gone = |kind_species: i16| {
            u16::from(self.monster_vitals[kind_species as usize].flags) & G_GONE != 0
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
        let i = self.rng.roll(self.level_difficulty());
        let species = if i > 9 {
            PM_OGRE_TYRANT
        } else if i > 5 {
            PM_ELVEN_MONARCH
        } else if i > 2 {
            PM_DWARF_RULER
        } else {
            PM_GNOME_RULER
        };
        if let Some(monster) = self.make_monster(Some(species), x, y, NO_MM_FLAGS) {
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
        object_type: i16,
        x: i16,
        y: i16,
    ) -> crate::game::ObjectId {
        // Player statues never contain books.
        let object = self.make_object_at(object_type, x, y, object_type != STATUE, false);
        if !self.name_after_score(object) {
            let species = self.rng.range(
                i32::from(PM_WIZARD - PM_ARCHEOLOGIST + 1),
                i32::from(PM_ARCHEOLOGIST),
            );
            self.set_corpse_species(object, species);
        }
        object
    }

    /// A grave at (`x`, `y`) with a random epitaph, if the spot allows.
    /// C: engrave.c:make_grave()
    pub fn make_grave_at(&mut self, x: i16, y: i16, text: Option<&str>) {
        let terrain = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        if !matches!(terrain, Terrain::Room | Terrain::Grave)
            || self.trap_at(Coord { x, y }).is_some()
        {
            return;
        }
        if !self.set_terrain_if_allowed(x, y, Terrain::Grave as i8) {
            return;
        }
        // Engrave the headstone.
        self.delete_engraving_at(x, y);
        let text = match text {
            Some(text) => text.to_owned(),
            None => self.random_text_line("epitaph", crate::rumors::MD_PAD_RUMORS, false),
        };
        self.make_engraving_at(x, y, &text, None, 0, crate::action::engrave::HEADSTONE);
    }

    /// Stocks a throne room, zoo, beehive, graveyard, barracks, leprechaun
    /// hall, cockatrice nest or anthole with its monsters and treasure.
    /// C: mkroom.c:fill_zoo()
    pub(super) fn fill_zoo(&mut self, reference: crate::dungeon::level::RoomRef) {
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
                            if self.level.cell(Coord { x, y }).expect("in room").terrain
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
                        .expect("in room");
                    if cell.room_no != room_number || cell.edge {
                        let (_, spot) = self.level.random_room_free_spot(reference, &mut self.rng);
                        (throne_x, throne_y) = (spot.x, spot.y);
                    }
                }
            }
            K::Zoo | K::Leprehall => gold_limit = 500 * self.level_difficulty(),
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
                    .expect("in room");
                let d = door(self);
                if shop_room.irregular {
                    if cell.room_no != room_number
                        || cell.edge
                        || (shop_room.door_count != 0
                            && crate::support::util::chebyshev_distance(spot_x, spot_y, d.x, d.y)
                                <= 1)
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
                if let Some(monster) =
                    self.make_monster(monster_type, spot_x, spot_y, MM_ASLEEP | MM_NOGRP)
                {
                    self.monsters.get_mut(monster).sleeping = true;
                    if kind == K::Court && self.monsters.get(monster).peaceful {
                        self.monsters.get_mut(monster).peaceful = false;
                        self.set_malign(monster);
                    }
                }
                match kind {
                    K::Zoo | K::Leprehall => {
                        let mut i = if shop_room.door_count != 0 {
                            let door_distance =
                                crate::support::util::distance_squared(spot_x, spot_y, d.x, d.y);
                            door_distance * door_distance
                        } else {
                            gold_limit
                        };
                        if i >= gold_limit {
                            i = 5 * self.level_difficulty();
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
                            self.make_grave_at(spot_x, spot_y, None);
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
                            self.objects.get_mut(scroll).weight = self.weight(scroll) as u32;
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
                    .expect("in room")
                    .terrain = Terrain::Throne;
                let (_, spot) = self.level.random_room_free_spot(reference, &mut self.rng);
                let gold = self.make_object(GOLD_PIECE, true, false);
                let quantity = self.rng.range(50 * self.level_difficulty(), 10);
                self.objects.get_mut(gold).quantity = i64::from(quantity);
                self.objects.get_mut(gold).weight = self.weight(gold) as u32;
                // The royal coffers.
                let chest = self.make_object_at(CHEST, spot.x, spot.y, true, false);
                self.add_to_container(chest, gold);
                self.objects.get_mut(chest).weight = self.weight(chest) as u32;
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
        reference: crate::dungeon::level::RoomRef,
    ) {
        let room_number = self.level.room_no(reference);
        // First, try to place a shopkeeper in the room.
        let Some(door_index) = self.init_shopkeeper(shop_index, reference) else {
            return;
        };
        // No doorways without doors, and no trapped doors, in shops.
        let first_door = self.level.doors[self.level.room(reference).first_door];
        let cell = self.level.cell_mut(first_door).expect("door on the map");
        if cell.door_flags == D_NODOOR {
            cell.door_flags = D_ISOPEN;
        }
        if cell.terrain == Terrain::SecretDoor {
            self.secret_door_to_door(first_door);
        }
        let cell = self.level.cell_mut(first_door).expect("door on the map");
        if cell.door_flags & D_TRAPPED != 0 {
            cell.door_flags = D_LOCKED;
        }
        if cell.door_flags == D_LOCKED {
            let (spot_x, spot_y) = (first_door.x, first_door.y);
            let (mut m, mut n) = (spot_x, spot_y);
            if self.inside_shop(spot_x + 1, spot_y) {
                m -= 1;
            } else if self.inside_shop(spot_x - 1, spot_y) {
                m += 1;
            }
            if self.inside_shop(spot_x, spot_y + 1) {
                n -= 1;
            } else if self.inside_shop(spot_x, spot_y - 1) {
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
                .expect("by the door")
                .terrain;
            if terrain != Terrain::Corridor && terrain != Terrain::Room {
                let room = self.topology.is_special(self.hero.level).is_some()
                    || !self.level.in_rooms(m, n, None).is_empty();
                self.level
                    .cell_mut(Coord { x: m, y: n })
                    .expect("by the door")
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
        if self.action_context.tribute.enabled && !self.action_context.tribute.book_stocked {
            // Of the spots that will get stock, single out one at random.
            for spot_x in shop_room.low_x..=shop_room.high_x {
                for spot_y in shop_room.low_y..=shop_room.high_y {
                    if self.stock_room_good_position(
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
                if self.stock_room_good_position(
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
            .level
            .cell(Coord {
                x: spot_x,
                y: spot_y,
            })
            .expect("in room");
        let d = self.level.doors[door_index];
        if shop_room.irregular {
            if cell.edge
                || cell.room_no != room_number
                || crate::support::util::chebyshev_distance(spot_x, spot_y, d.x, d.y) <= 1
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

    /// Whether (`x`, `y`) is in a shop, not on its wall.
    /// C: shk.c:inside_shop()
    pub(crate) fn inside_shop(&self, x: i16, y: i16) -> bool {
        let cell = self.level.cell(Coord { x, y }).expect("on the map");
        cell.room_no >= ROOM_OFFSET
            && !cell.edge
            && self
                .level
                .room_by_c_index(usize::from(cell.room_no - ROOM_OFFSET))
                .is_some_and(|room| room.kind >= RoomKind::Shop)
    }

    /// Turns the secret door at `position` into a closed (or locked) door.
    /// C: detect.c:cvt_sdoor_to_door()
    pub(crate) fn secret_door_to_door(&mut self, position: Coord) {
        const WM_MASK: u8 = 0x07;
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let cell = self.level.cell_mut(position).expect("on the map");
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

    /// The door of shop room `reference` a shopkeeper can stand inside: its
    /// index in `Level::doors` and the shopkeeper's spot.
    /// C: shknam.c:good_shopdoor()
    fn good_shop_door(&self, reference: crate::dungeon::level::RoomRef) -> Option<(usize, Coord)> {
        let shop_room = self.level.room(reference);
        let room_number = self.level.room_no(reference);
        for door_index in shop_room.first_door..shop_room.first_door + shop_room.door_count {
            let Coord { mut x, mut y } = self.level.doors[door_index];
            if shop_room.irregular {
                let in_room = |x: i16, y: i16| {
                    crate::dungeon::teleport::is_on_map(x, y)
                        && self
                            .level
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

    /// Makes the shopkeeper of shop room `reference`; the shop door's index.
    /// C: shknam.c:shkinit()
    fn init_shopkeeper(
        &mut self,
        shop_index: usize,
        reference: crate::dungeon::level::RoomRef,
    ) -> Option<usize> {
        let (door_index, spot) = self.good_shop_door(reference)?;
        if let Some(m) = self.monster_at_position(spot.x, spot.y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let keeper = self.make_monster(Some(PM_SHOPKEEPER), spot.x, spot.y, MM_ESHK)?;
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
            .expect("MM_ESHK made ESHK");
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
            let name_seed = (self.birthday / 257) as i32;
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
            .expect("a shopkeeper has ESHK");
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
            self.action_context.tribute.book_stocked = true;
            return;
        }
        if self.rng.below(100) < self.topology.depth(self.hero.level)
            && self.monster_at_position(spot_x, spot_y).is_none()
            && let Some(monster_type) = self.random_species_of_class(S_MIMIC, 0)
            && self
                .make_monster(Some(monster_type), spot_x, spot_y, NO_MM_FLAGS)
                .is_some()
        {
            return;
        }
        let item_type = self.get_shop_item(shop_index);
        if item_type == VEGETARIAN_CLASS {
            self.make_vegetarian_object_at(spot_x, spot_y);
        } else if item_type < 0 {
            self.make_object_at(-item_type as i16, spot_x, spot_y, true, true);
        } else {
            self.make_random_object_at(item_type as i8, spot_x, spot_y, true);
        }
    }

    /// A random kind of item shop type `shop_index` sells: an object class,
    /// or the negated object type.
    /// C: shknam.c:get_shop_item()
    pub(crate) fn get_shop_item(&mut self, shop_index: usize) -> i32 {
        let shop_kind = &SHTYPES[shop_index];
        let mut j = self.rng.roll(100);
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

    /// Whether object type `object_type` counts as vegetarian for a health food
    /// store: tins and corpses are assumed to be, since the caller handles
    /// them.
    /// C: shknam.c:veggy_item()
    fn is_vegetarian_type(&self, object_type: usize) -> bool {
        let class = &self.object_types.types[object_type];
        if class.class != FOOD_CLASS {
            return false;
        }
        if class.material == VEGGY || object_type == EGG as usize {
            return true;
        }
        // The vegetarian stand-in for a corpse type, a lichen.
        (object_type == TIN as usize || object_type == CORPSE as usize)
            && self.monster_types[PM_LICHEN as usize].vegetarian()
    }

    /// Whether `object` is something a health food store deals in.
    /// C: shknam.c:veggy_item(), for an actual object
    pub(crate) fn is_vegetarian_goods(&self, object: crate::game::ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.class != FOOD_CLASS {
            return false;
        }
        let class = &self.object_types.types[o.kind as usize];
        let vegetarian = usize::try_from(o.corpse_species)
            .ok()
            .and_then(|species| self.monster_types.get(species))
            .is_some_and(|t| t.vegetarian());
        match o.kind {
            _ if class.material == VEGGY => true,
            EGG => true,
            TIN if o.corpse_species == i32::from(crate::tables::ids::NON_PM) => o.special == 1,
            TIN | CORPSE => vegetarian,
            _ => false,
        }
    }

    /// A random vegetarian food type.
    /// C: shknam.c:shkveg()
    fn shopkeeper_vegetarian_food(&mut self) -> usize {
        let base = self.object_types.bases[FOOD_CLASS as usize] as usize;
        let ok: Vec<usize> = (base..crate::tables::ids::NUM_OBJECTS as usize)
            .take_while(|&i| self.object_types.types[i].class == FOOD_CLASS)
            .filter(|&i| self.is_vegetarian_type(i))
            .collect();
        let max_probability: i32 = ok
            .iter()
            .map(|&i| i32::from(self.object_types.types[i].probability))
            .sum();
        assert!(max_probability >= 1, "shkveg no veggy objects");
        let mut prob = self.rng.roll(max_probability);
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

    /// A random item for a health food store.
    /// C: shknam.c:mkveggy_at()
    fn make_vegetarian_object_at(&mut self, spot_x: i16, spot_y: i16) {
        let object_type = self.shopkeeper_vegetarian_food() as i16;
        let object = self.make_object_at(object_type, spot_x, spot_y, true, true);
        if self.objects.get(object).kind == TIN {
            self.set_tin_variety(object, crate::object::creation::HEALTHY_TIN);
        }
    }
}

impl crate::dungeon::level::Level {
    /// The C room numbers of the rooms (of kind `kind_wanted`, or any; any
    /// shop for `Shop`) that (`x`, `y`) is in or on the wall of, in C's
    /// order.
    /// C: hack.c:in_rooms()
    pub(crate) fn in_rooms(&self, x: i16, y: i16, kind_wanted: Option<RoomKind>) -> Vec<u8> {
        const SHARED: u8 = 1;
        const SHARED_PLUS: u8 = 2;
        let wanted_type = |room_number: u8| match kind_wanted {
            None => true,
            Some(wanted) => self
                .room_by_c_index(usize::from(room_number - ROOM_OFFSET))
                .is_some_and(|room| {
                    room.kind == wanted || (wanted == RoomKind::Shop && room.kind > RoomKind::Shop)
                }),
        };
        let room_letter = |x: i16, y: i16| self.cell(Coord { x, y }).map_or(0, |cell| cell.room_no);
        let mut found = Vec::new();
        let step = match room_letter(x, y) {
            0 => return found,
            SHARED => 2,
            SHARED_PLUS => 1,
            room_number => {
                if wanted_type(room_number) {
                    found.push(room_number);
                }
                return found;
            }
        };
        let (mut min_x, mut max_x) = (x - 1, x + 1);
        if x < 1 {
            min_x += step;
        } else if x >= crate::dungeon::level::COLNO as i16 {
            max_x -= step;
        }
        let mut min_y = y - 1;
        let mut max_y_offset = 2;
        if min_y < 0 {
            min_y += step;
            max_y_offset -= step;
        } else if min_y + max_y_offset >= crate::dungeon::level::ROWNO as i16 {
            max_y_offset -= step;
        }
        let mut x = min_x;
        while x <= max_x {
            let mut y = 0;
            while y <= max_y_offset {
                let room_number = room_letter(x, min_y + y);
                // C builds its list backwards in a buffer and returns its
                // start, so the last room found comes first.
                if room_number >= ROOM_OFFSET
                    && !found.contains(&room_number)
                    && wanted_type(room_number)
                {
                    found.insert(0, room_number);
                }
                y += step;
            }
            x += step;
        }
        found
    }
}

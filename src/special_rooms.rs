//! Special rooms (`mkroom.c`), with the shops (`shknam.c`) and temple
//! priests (`priest.c`) in them.
//!
//! Choosing a special room only sets its type; it is stocked at the end of
//! `generate_level()` by `fill_special_room()`.
//!
//! C: mkroom.c
//! C: shknam.c
//! C: priest.c

use crate::game::{Game, MonsterId};
use crate::level::{Coord, ROOM_OFFSET, RoomKind, Terrain};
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

/// C `D_*` door states used here.
const D_NODOOR: u8 = 0x00;
const D_ISOPEN: u8 = 0x02;
const D_CLOSED: u8 = 0x04;
const D_LOCKED: u8 = 0x08;
const D_TRAPPED: u8 = 0x10;
/// C `PL_NSIZ`: the size of a shopkeeper's name buffer.
const PL_NSIZ: usize = 32;
/// C `AM_SHRINE`.
const AM_SHRINE: u8 = 0x08;
/// C `VEGETARIAN_CLASS` in `shknam.c`: a health food store's food.
const VEGETARIAN_CLASS: i32 = MAXOCLASSES as i32 + 1;
/// C `xdir[]` and `ydir[]` for the eight compass directions.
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
fn is_big_room(room: &crate::level::Room) -> bool {
    (room.high_x - room.low_x + 1) * (room.high_y - room.low_y + 1) > 20
}

impl Game {
    /// Makes a room of type `roomtype`, or tries to; it is stocked later.
    /// C: mkroom.c:do_mkroom()
    pub fn make_special_room_of_kind(&mut self, roomtype: RoomKind) {
        match roomtype {
            kind if kind >= RoomKind::Shop => self.make_shop(),
            RoomKind::Court
            | RoomKind::Zoo
            | RoomKind::Beehive
            | RoomKind::Morgue
            | RoomKind::Barracks
            | RoomKind::Leprehall
            | RoomKind::Cocknest
            | RoomKind::Anthole => self.make_zoo(roomtype),
            RoomKind::Swamp => self.make_swamp(),
            RoomKind::Temple => self.make_temple(),
            // C reports any other type with impossible().
            _ => {}
        }
    }

    /// Turns a suitable ordinary room into a shop of a random type.
    /// C: mkroom.c:mkshop()
    fn make_shop(&mut self) {
        // C also lets wizard mode pick the type with $SHOPTYPE.
        assert!(
            !(self.wizard_mode && std::env::var_os("SHOPTYPE").is_some()),
            "SHOPTYPE is not ported yet"
        );
        let mut chosen = None;
        for index in 0..self.level.rooms.len() {
            let room = &self.level.rooms[index];
            if room.kind != RoomKind::Ordinary {
                continue;
            }
            if self.level.has_downstairs(index) || self.level.has_upstairs(index) {
                continue;
            }
            if room.door_count == 1 {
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
        let mut j = self.rng.roll(100);
        let mut i = 0;
        loop {
            j -= SHTYPES[i].probability;
            if j <= 0 {
                break;
            }
            i += 1;
        }
        // Big rooms cannot be wand or book shops; make them general stores.
        if is_big_room(&room)
            && (SHTYPES[i].symbol == WAND_CLASS || SHTYPES[i].symbol == SPBOOK_CLASS)
        {
            i = 0;
        }
        self.level.rooms[index].kind =
            RoomKind::from_c(RoomKind::Shop as u8 + i as u8).expect("a shop type");
        self.level
            .topologize_by_reference(crate::level::RoomRef::Room(index));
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
        let (mut insidex, mut insidey, mut insidect) = (0, 0, 0);
        for x in (door.x - 1).max(room.low_x)..=(door.x + 1).min(room.high_x) {
            for y in (door.y - 1).max(room.low_y)..=(door.y + 1).min(room.high_y) {
                if is_room(x, y) {
                    (insidex, insidey) = (x, y);
                    insidect += 1;
                }
            }
        }
        if insidect < 1 {
            // C reports this with impossible().
            return true;
        }
        if insidect == 1 {
            insidect = 0;
            for x in (insidex - 1).max(room.low_x)..=(insidex + 1).min(room.high_x) {
                for y in (insidey - 1).max(room.low_y)..=(insidey + 1).min(room.high_y) {
                    if (x, y) != (insidex, insidey) && is_room(x, y) {
                        insidect += 1;
                    }
                }
            }
            // The shopkeeper could only move to one other square.
            if insidect == 1 {
                return true;
            }
        }
        false
    }

    /// An unused ordinary room, preferably with only one door.
    /// C: mkroom.c:pick_room()
    fn pick_room(&mut self, strict: bool) -> Option<usize> {
        let nroom = self.level.rooms.len();
        let mut index = self.rng.below(nroom as i32) as usize;
        for _ in 0..nroom {
            if index == nroom {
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

    /// Whether a door or secret door is at or next to (`sx`, `sy`).
    /// C: mkroom.c:nexttodoor()
    fn adjacent_to_door(&self, sx: i16, sy: i16) -> bool {
        (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                let (x, y) = (sx + dx, sy + dy);
                crate::teleport::is_on_map(x, y)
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
        let mut eelct = 0;
        for _ in 0..5 {
            let index = self.rng.below(self.level.rooms.len() as i32) as usize;
            if self.level.rooms[index].kind != RoomKind::Ordinary
                || self.level.has_upstairs(index)
                || self.level.has_downstairs(index)
            {
                continue;
            }
            let rmno = index as u8 + ROOM_OFFSET;
            self.level.rooms[index].kind = RoomKind::Swamp;
            let room = self.level.rooms[index].clone();
            for sx in room.low_x..=room.high_x {
                for sy in room.low_y..=room.high_y {
                    let position = Coord { x: sx, y: sy };
                    let cell = *self.level.cell(position).expect("room in bounds");
                    if cell.terrain < Terrain::Room || cell.room_no != rmno {
                        continue;
                    }
                    let index = sx as usize * crate::level::ROWNO + sy as usize;
                    if self.level.objects_at[index].is_some()
                        || self.level.monster_at[index].is_some()
                        || self.t_at(position).is_some()
                        || self.adjacent_to_door(sx, sy)
                    {
                        continue;
                    }
                    if (sx + sy) % 2 != 0 {
                        self.delete_engraving_at(sx, sy);
                        self.level.cell_mut(position).expect("in bounds").terrain = Terrain::Pool;
                        if eelct == 0 || self.rng.below(4) == 0 {
                            // Not mkclass(), which might make a kraken.
                            let eel = if self.rng.below(5) != 0 {
                                PM_GIANT_EEL
                            } else if self.rng.below(2) != 0 {
                                PM_PIRANHA
                            } else {
                                PM_ELECTRIC_EEL
                            };
                            self.make_monster(Some(eel), sx, sy, NO_MM_FLAGS);
                            eelct += 1;
                        }
                    } else if self.rng.below(4) == 0 {
                        // Swamps tend to be moldy.
                        let fungus = self.random_species_of_class(S_FUNGUS, 0);
                        self.make_monster(fungus, sx, sy, NO_MM_FLAGS);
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
        let (lx, hx, ly, hy) = (room.low_x, room.high_x, room.low_y, room.high_y);
        let delta = hx - lx;
        let mut x = lx + delta / 2;
        if delta % 2 != 0 && self.rng.below(2) != 0 {
            x += 1;
        }
        let delta = hy - ly;
        let mut y = ly + delta / 2;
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
        let altarmask = self.induced_align(80);
        self.level.cell_mut(spot).expect("in the room").door_flags = altarmask as u8;
        self.init_priest(index, spot, false);
        self.level.cell_mut(spot).expect("in the room").door_flags |= AM_SHRINE;
        self.level.has_temple = true;
    }

    /// Makes the priest of the shrine at `shrine` in room `index`.
    /// C: priest.c:priestini()
    /// C: sp_lev.c:pm_good_location()
    pub(crate) fn init_priest(&mut self, index: usize, shrine: Coord, sanctum: bool) {
        use crate::tables::ids::PM_ALIGNED_CLERIC;
        let si = self.rng.below(8) as usize;
        let prim = if sanctum {
            PM_HIGH_CLERIC
        } else {
            PM_ALIGNED_CLERIC
        };
        let humidity = crate::lua::des::monster_humidity(self, Some(prim));
        let mut spot = shrine;
        let found = (0..8).any(|i| {
            let d = (i + si) % 8;
            spot = Coord {
                x: shrine.x + XDIR[d],
                y: shrine.y + YDIR[d],
            };
            crate::lua::des::is_ok_location(self, spot.x, spot.y, humidity)
        });
        if !found {
            spot = shrine;
        }
        let (px, py) = (spot.x, spot.y);
        if let Some(m) = self.monster_at_position(px, py) {
            // Insurance.
            self.relocate_monster(m);
        }
        let Some(priest) = self.make_monster(Some(prim), px, py, MM_EPRI) else {
            return;
        };
        let altarmask = self.level.cell(shrine).expect("in the room").door_flags;
        // C: align.h:Amask2align()
        let shralign = match altarmask & 7 {
            0 => crate::artifact::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        let uz = self.hero.level;
        let m = self.monsters.get_mut(priest);
        let epri = m
            .extensions
            .as_mut()
            .and_then(|x| x.priest.as_mut())
            .expect("MM_EPRI made EPRI");
        epri.shrine_room = (index as u8 + ROOM_OFFSET) as i8;
        epri.shrine_alignment = shralign;
        epri.shrine_position = shrine;
        epri.shrine_level = uz;
        m.monster_learns_traps(ALL_TRAPS);
        m.peaceful = true;
        m.is_priest = true;
        m.is_minion = false;
        m.sleeping = false;
        self.set_malign(priest);
        // Now his or her goodies.
        if sanctum && shralign == crate::artifact::A_NONE && self.topology.is_named(uz, "sanctum") {
            self.give_monster_object(priest, AMULET_OF_YENDOR);
        }
        // 2 to 4 spellbooks.
        for _ in 0..self.rng.range(3, 2) {
            let book = self.make_random_object(crate::object_creation::SPBOOK_NO_NOVEL, false);
            self.monster_pick_up(priest, book);
        }
        // The robe, from makemon().
        if self.rng.below(2) != 0
            && let Some(robe) = self.which_armor(priest, W_ARMC)
        {
            // C: priest.c:p_coaligned()
            if self.hero.alignment.kind == self.monster_alignment_type(priest) {
                self.uncurse(robe);
            } else {
                self.curse(robe);
            }
        }
    }

    /// The monster for a throne room square.
    /// C: mkroom.c:courtmon()
    fn court_monster(&mut self) -> Option<i16> {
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
        let sel_prob = self.rng.roll(80 + self.level_difficulty());
        let mut cpro = 0;
        let mut species = None;
        for (pm, prob) in SQUADPROB {
            cpro += prob;
            if cpro > sel_prob {
                species = Some(pm);
                break;
            }
        }
        let species = species.unwrap_or_else(|| SQUADPROB[self.rng.below(4) as usize].0);
        (u16::from(self.monster_vitals[species as usize].flags) & G_GONE == 0).then_some(species)
    }

    /// An undead (or demon) for a graveyard square.
    /// C: mkroom.c:morguemon()
    pub fn morgue_monster(&mut self) -> Option<i16> {
        let i = self.rng.below(100);
        let hd = self.rng.below(self.level_difficulty());
        if hd > 10 && i < 10 {
            let uz = self.hero.level;
            if self.topology.in_hell(uz) || self.topology.in_endgame(uz) {
                return self.random_species_of_class(S_DEMON, 0);
            }
            // C: minion.c:ndemon()
            let monster_type =
                self.random_aligned_species_of_class(S_DEMON, 0, crate::artifact::A_NONE);
            if let Some(monster_type) = monster_type {
                let data = &self.monster_types[monster_type as usize];
                if data.is_demon() && !data.is_lord() && !data.is_prince() {
                    return Some(monster_type);
                }
            }
            // Otherwise fall through to ghost, wraith or zombie.
        }
        if hd > 8 && i > 85 {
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
    pub fn anthole_monster(&self) -> Option<i16> {
        let mut indx = (self.birthday % 3) as i32;
        indx += self.level_difficulty();
        let gone = |pm: i16| u16::from(self.monster_vitals[pm as usize].flags) & G_GONE != 0;
        let mut trycnt = 0;
        let mut mtyp;
        loop {
            mtyp = match (indx + trycnt) % 3 {
                0 => PM_SOLDIER_ANT,
                1 => PM_FIRE_ANT,
                _ => PM_GIANT_ANT,
            };
            trycnt += 1;
            if !(trycnt < 3 && gone(mtyp)) {
                break;
            }
        }
        (!gone(mtyp)).then_some(mtyp)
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

    /// A corpse or statue of a player character. C names it after a random
    /// high-score entry; the port has no score file yet, which C treats like
    /// an empty one, without a draw when the file cannot be opened.
    /// C: mkobj.c:mk_tt_object()
    /// C: topten.c:tt_oname()
    pub(crate) fn make_topten_object(
        &mut self,
        objtype: i16,
        x: i16,
        y: i16,
    ) -> crate::game::ObjectId {
        // Player statues never contain books.
        let object = self.make_object_at(objtype, x, y, objtype != STATUE, false);
        let species = self.rng.range(
            i32::from(PM_WIZARD - PM_ARCHEOLOGIST + 1),
            i32::from(PM_ARCHEOLOGIST),
        );
        self.set_corpse_species(object, species);
        object
    }

    /// A grave at (`x`, `y`) with a random epitaph, if the spot allows.
    /// C: engrave.c:make_grave()
    pub fn make_grave(&mut self, x: i16, y: i16, text: Option<&str>) {
        let terrain = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        if !matches!(terrain, Terrain::Room | Terrain::Grave) || self.t_at(Coord { x, y }).is_some()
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
            None => self.get_rnd_text("epitaph", crate::rumors::MD_PAD_RUMORS, false),
        };
        self.make_engraving_at(x, y, &text, None, 0, crate::engrave::HEADSTONE);
    }

    /// Stocks a throne room, zoo, beehive, graveyard, barracks, leprechaun
    /// hall, cockatrice nest or anthole with its monsters and treasure.
    /// C: mkroom.c:fill_zoo()
    pub fn fill_zoo(&mut self, reference: crate::level::RoomRef) {
        use crate::level::RoomKind as K;
        let sroom = self.level.room(reference).clone();
        let kind = sroom.kind;
        let rmno = self.level.room_no(reference);
        let sh = sroom.first_door;
        let door = |game: &Game| game.level.doors.get(sh).copied().unwrap_or_default();
        let mut goldlim = 0;
        let (mut tx, mut ty) = (0, 0);
        match kind {
            K::Court => {
                let mut placed = false;
                if self.level.is_maze {
                    'search: for x in sroom.low_x..=sroom.high_x {
                        for y in sroom.low_y..=sroom.high_y {
                            if self.level.cell(Coord { x, y }).expect("in room").terrain
                                == Terrain::Throne
                            {
                                (tx, ty, placed) = (x, y, true);
                                break 'search;
                            }
                        }
                    }
                }
                if !placed {
                    // Don't place the throne on top of stairs.
                    let mut i = 100;
                    loop {
                        let (_, mm) = self.level.random_room_free_spot(reference, &mut self.rng);
                        (tx, ty) = (mm.x, mm.y);
                        i -= 1;
                        if !(self.level.occupied(mm) && i > 0) {
                            break;
                        }
                    }
                }
                self.make_throne_monster(tx, ty);
            }
            K::Beehive => {
                tx = sroom.low_x + (sroom.high_x - sroom.low_x + 1) / 2;
                ty = sroom.low_y + (sroom.high_y - sroom.low_y + 1) / 2;
                if sroom.irregular {
                    // The center might not be valid; put the queen elsewhere.
                    let cell = *self.level.cell(Coord { x: tx, y: ty }).expect("in room");
                    if cell.room_no != rmno || cell.edge {
                        let (_, mm) = self.level.random_room_free_spot(reference, &mut self.rng);
                        (tx, ty) = (mm.x, mm.y);
                    }
                }
            }
            K::Zoo | K::Leprehall => goldlim = 500 * self.level_difficulty(),
            _ => {}
        }

        for sx in sroom.low_x..=sroom.high_x {
            for sy in sroom.low_y..=sroom.high_y {
                let cell = *self.level.cell(Coord { x: sx, y: sy }).expect("in room");
                let d = door(self);
                if sroom.irregular {
                    if cell.room_no != rmno
                        || cell.edge
                        || (sroom.door_count != 0
                            && crate::util::chebyshev_distance(sx, sy, d.x, d.y) <= 1)
                    {
                        continue;
                    }
                } else if cell.terrain <= Terrain::Door
                    || (sroom.door_count != 0
                        && ((sx == sroom.low_x && d.x == sx - 1)
                            || (sx == sroom.high_x && d.x == sx + 1)
                            || (sy == sroom.low_y && d.y == sy - 1)
                            || (sy == sroom.high_y && d.y == sy + 1)))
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
                    K::Beehive => Some(if (sx, sy) == (tx, ty) {
                        PM_QUEEN_BEE
                    } else {
                        PM_KILLER_BEE
                    }),
                    K::Leprehall => Some(PM_LEPRECHAUN),
                    K::Cocknest => Some(PM_COCKATRICE),
                    K::Anthole => self.anthole_monster(),
                    _ => None,
                };
                if let Some(monster) = self.make_monster(monster_type, sx, sy, MM_ASLEEP | MM_NOGRP)
                {
                    self.monsters.get_mut(monster).sleeping = true;
                    if kind == K::Court && self.monsters.get(monster).peaceful {
                        self.monsters.get_mut(monster).peaceful = false;
                        self.set_malign(monster);
                    }
                }
                match kind {
                    K::Zoo | K::Leprehall => {
                        let mut i = if sroom.door_count != 0 {
                            let distval = crate::util::distance_squared(sx, sy, d.x, d.y);
                            distval * distval
                        } else {
                            goldlim
                        };
                        if i >= goldlim {
                            i = 5 * self.level_difficulty();
                        }
                        goldlim -= i;
                        let amount = self.rng.range(i, 10);
                        self.make_gold(i64::from(amount), sx, sy);
                    }
                    K::Morgue => {
                        if self.rng.below(5) == 0 {
                            self.make_topten_object(CORPSE, sx, sy);
                        }
                        // Lots of treasure buried with the dead.
                        if self.rng.below(10) == 0 {
                            let box_ = if self.rng.below(3) != 0 {
                                LARGE_BOX
                            } else {
                                CHEST
                            };
                            self.make_object_at(box_, sx, sy, true, false);
                        }
                        if self.rng.below(5) == 0 {
                            self.make_grave(sx, sy, None);
                        }
                    }
                    K::Beehive if self.rng.below(3) == 0 => {
                        self.make_object_at(LUMP_OF_ROYAL_JELLY, sx, sy, true, false);
                    }
                    K::Barracks => {
                        // The payroll and some loot.
                        if self.rng.below(20) == 0 {
                            let box_ = if self.rng.below(3) != 0 {
                                LARGE_BOX
                            } else {
                                CHEST
                            };
                            self.make_object_at(box_, sx, sy, true, false);
                        }
                    }
                    K::Cocknest => {
                        if self.rng.below(3) == 0 {
                            let sobj = self.make_topten_object(STATUE, sx, sy);
                            for _ in 0..self.rng.below(5) {
                                let object = self.make_random_object(RANDOM_CLASS, false);
                                self.add_to_container(sobj, object);
                            }
                            self.objects.get_mut(sobj).weight = self.weight(sobj) as u32;
                        }
                    }
                    K::Anthole if self.rng.below(3) == 0 => {
                        self.make_random_object_at(FOOD_CLASS, sx, sy, false);
                    }
                    _ => {}
                }
            }
        }
        match kind {
            K::Court => {
                self.level
                    .cell_mut(Coord { x: tx, y: ty })
                    .expect("in room")
                    .terrain = Terrain::Throne;
                let (_, mm) = self.level.random_room_free_spot(reference, &mut self.rng);
                let gold = self.make_object(GOLD_PIECE, true, false);
                let quan = self.rng.range(50 * self.level_difficulty(), 10);
                self.objects.get_mut(gold).quantity = i64::from(quan);
                self.objects.get_mut(gold).weight = self.weight(gold) as u32;
                // The royal coffers.
                let chest = self.make_object_at(CHEST, mm.x, mm.y, true, false);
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

    /// Stocks shop room `reference` (of shop type `shp_indx`) with a shopkeeper
    /// and wares.
    /// C: shknam.c:stock_room()
    pub fn stock_room(&mut self, shp_indx: usize, reference: crate::level::RoomRef) {
        let rmno = self.level.room_no(reference);
        // First, try to place a shopkeeper in the room.
        let Some(sh) = self.init_shopkeeper(shp_indx, reference) else {
            return;
        };
        // No doorways without doors, and no trapped doors, in shops.
        let fdoor = self.level.doors[self.level.room(reference).first_door];
        let cell = self.level.cell_mut(fdoor).expect("door on the map");
        if cell.door_flags == D_NODOOR {
            cell.door_flags = D_ISOPEN;
        }
        if cell.terrain == Terrain::SecretDoor {
            self.secret_door_to_door(fdoor);
        }
        let cell = self.level.cell_mut(fdoor).expect("door on the map");
        if cell.door_flags & D_TRAPPED != 0 {
            cell.door_flags = D_LOCKED;
        }
        if cell.door_flags == D_LOCKED {
            let (sx, sy) = (fdoor.x, fdoor.y);
            let (mut m, mut n) = (sx, sy);
            if self.inside_shop(sx + 1, sy) {
                m -= 1;
            } else if self.inside_shop(sx - 1, sy) {
                m += 1;
            }
            if self.inside_shop(sx, sy + 1) {
                n -= 1;
            } else if self.inside_shop(sx, sy - 1) {
                n += 1;
            }
            self.make_engraving_at(m, n, "Closed for inventory", None, 0, crate::engrave::DUST);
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
        let sroom = self.level.room(reference).clone();
        let mut specialspot = 0;
        let mut stockcount = 0;
        if self.action_context.tribute.enabled && !self.action_context.tribute.book_stocked {
            // Of the spots that will get stock, single out one at random.
            for sx in sroom.low_x..=sroom.high_x {
                for sy in sroom.low_y..=sroom.high_y {
                    if self.stock_room_good_position(&sroom, rmno, sh, sx, sy) {
                        stockcount += 1;
                    }
                }
            }
            specialspot = self.rng.roll(stockcount);
            stockcount = 0;
        }
        for sx in sroom.low_x..=sroom.high_x {
            for sy in sroom.low_y..=sroom.high_y {
                if self.stock_room_good_position(&sroom, rmno, sh, sx, sy) {
                    stockcount += 1;
                    self.make_shop_object_at(shp_indx, sx, sy, stockcount == specialspot);
                }
            }
        }
        // Orcus's level is a ghost town: get rid of the shopkeepers.
        if self.topology.is_named(self.hero.level, "orcus") {
            // C: shk.c:shop_keeper(), the room's resident.
            let shk = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&id| {
                    let m = self.monsters.get(id);
                    m.is_shopkeeper
                        && m.extensions
                            .as_ref()
                            .and_then(|x| x.shopkeeper.as_ref())
                            .is_some_and(|e| e.shop_room == rmno as i8)
                });
            if let Some(shk) = shk {
                self.remove_monster(shk);
            }
        }
        self.level.has_shop = true;
    }

    /// C: shknam.c:stock_room_goodpos()
    fn stock_room_good_position(
        &self,
        sroom: &crate::level::Room,
        rmno: u8,
        sh: usize,
        sx: i16,
        sy: i16,
    ) -> bool {
        let cell = self.level.cell(Coord { x: sx, y: sy }).expect("in room");
        let d = self.level.doors[sh];
        if sroom.irregular {
            if cell.edge
                || cell.room_no != rmno
                || crate::util::chebyshev_distance(sx, sy, d.x, d.y) <= 1
            {
                return false;
            }
        } else if (sx == sroom.low_x && d.x == sx - 1)
            || (sx == sroom.high_x && d.x == sx + 1)
            || (sy == sroom.low_y && d.y == sy - 1)
            || (sy == sroom.high_y && d.y == sy + 1)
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
    pub fn secret_door_to_door(&mut self, position: Coord) {
        const WM_MASK: u8 = 0x07;
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let cell = self.level.cell_mut(position).expect("on the map");
        let mut newmask = cell.door_flags & !WM_MASK;
        if rogue {
            // Rogue had no doors, only doorways.
            newmask = D_NODOOR;
        } else if newmask & D_LOCKED == 0 {
            // A newly exposed door is closed.
            newmask |= D_CLOSED;
        }
        cell.terrain = Terrain::Door;
        cell.door_flags = newmask;
        cell.can_dig = false;
    }

    /// The door of shop room `reference` a shopkeeper can stand inside: its
    /// index in `Level::doors` and the shopkeeper's spot.
    /// C: shknam.c:good_shopdoor()
    fn good_shop_door(&self, reference: crate::level::RoomRef) -> Option<(usize, Coord)> {
        let sroom = self.level.room(reference);
        let rmno = self.level.room_no(reference);
        for di in sroom.first_door..sroom.first_door + sroom.door_count {
            let Coord { mut x, mut y } = self.level.doors[di];
            if sroom.irregular {
                let in_room = |x: i16, y: i16| {
                    crate::teleport::is_on_map(x, y)
                        && self
                            .level
                            .cell(Coord { x, y })
                            .is_ok_and(|cell| !cell.edge && cell.room_no == rmno)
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
            } else if x == sroom.low_x - 1 {
                x += 1;
            } else if x == sroom.high_x + 1 {
                x -= 1;
            } else if y == sroom.low_y - 1 {
                y += 1;
            } else if y == sroom.high_y + 1 {
                y -= 1;
            } else {
                continue;
            }
            return Some((di, Coord { x, y }));
        }
        None
    }

    /// Makes the shopkeeper of shop room `reference`; the shop door's index.
    /// C: shknam.c:shkinit()
    fn init_shopkeeper(
        &mut self,
        shp_indx: usize,
        reference: crate::level::RoomRef,
    ) -> Option<usize> {
        let (sh, spot) = self.good_shop_door(reference)?;
        if let Some(m) = self.monster_at_position(spot.x, spot.y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let shk = self.make_monster(Some(PM_SHOPKEEPER), spot.x, spot.y, MM_ESHK)?;
        let rmno = self.level.room_no(reference);
        let shoptype = i32::from(self.level.room(reference).kind as u8);
        let shd = self.level.doors[sh];
        let uz = self.hero.level;
        let m = self.monsters.get_mut(shk);
        m.is_shopkeeper = true;
        m.peaceful = true;
        self.set_malign(shk);
        let m = self.monsters.get_mut(shk);
        m.sleeping = false;
        // We know all the traps already.
        m.monster_learns_traps(ALL_TRAPS);
        let eshk = m
            .extensions
            .as_mut()
            .and_then(|x| x.shopkeeper.as_mut())
            .expect("MM_ESHK made ESHK");
        eshk.shop_room = rmno as i8;
        eshk.shop_type = shoptype;
        eshk.shop_level = uz;
        eshk.door = shd;
        eshk.usual_position = spot;
        // Initial capital.
        let capital = 1000 + 30 * i64::from(self.rng.roll(100));
        self.give_monster_gold(shk, capital);
        if shp_indx == SHK_RINGS {
            self.give_monster_object(shk, TOUCHSTONE);
        }
        if shp_indx == SHK_TOOLS
            || shp_indx == SHK_WANDS
            || (shp_indx == SHK_RINGS && self.rng.below(2) != 0)
            || (shp_indx == SHK_GENERAL && self.rng.below(5) != 0)
        {
            self.give_monster_object(shk, SCR_CHARGING);
        }
        self.name_shopkeeper(shk, shp_indx);
        Some(sh)
    }

    /// Names shopkeeper `usual_position` from shop type `shp_indx`'s list: a name that
    /// varies with the game and level, or failing that a random unused one.
    /// C: shknam.c:nameshk()
    fn name_shopkeeper(&mut self, shk: MonsterId, shp_indx: usize) {
        let uz = self.hero.level;
        let minetown = shp_indx == SHK_LIGHT
            && self.topology.in_mines(uz)
            && self
                .topology
                .is_special(uz)
                .is_some_and(|level| level.flags.town);
        let mut female;
        let shname: &str = if minetown {
            // The Minetown lighting shopkeeper.
            female = false;
            "+Izchak"
        } else {
            // Variation from game to game, without needing save support.
            let nseed = (self.birthday / 257) as i32;
            let m_id = self.monsters.get(shk).id as i32;
            let mut name_wanted = m_id + self.topology.ledger_no(uz) + (nseed % 13) - (nseed % 5);
            if name_wanted < 0 {
                name_wanted += 13 + 5;
            }
            female = name_wanted & 1 != 0;
            let mut nlp = shp_indx;
            let mut names_avail = SHTYPES[nlp].shopkeeper_names.len() as i32;
            name_wanted %= names_avail;
            let mut shname = "";
            for _ in 0..50 {
                if nlp == SHK_TOOLS {
                    shname =
                        SHTYPES[SHK_TOOLS].shopkeeper_names[self.rng.below(names_avail) as usize];
                    female = false; // reversed below for a '_' prefix
                } else if name_wanted < names_avail {
                    shname = SHTYPES[nlp].shopkeeper_names[name_wanted as usize];
                } else {
                    let i = self.rng.below(names_avail);
                    if i != 0 {
                        shname = SHTYPES[nlp].shopkeeper_names[i as usize - 1];
                    } else if nlp != SHK_GENERAL {
                        // Try the general names.
                        nlp = SHK_GENERAL;
                        names_avail = SHTYPES[nlp].shopkeeper_names.len() as i32;
                        continue;
                    } else {
                        shname = if female { "-Lucrezia" } else { "+Dirk" };
                    }
                }
                match shname.as_bytes().first() {
                    Some(b'_' | b'-') => female = true,
                    Some(b'|' | b'+') => female = false,
                    _ => {}
                }
                // Is the name already in use on this level?
                let in_use = self
                    .monsters
                    .monster_chain(self.level.monsters)
                    .into_iter()
                    .filter(|&id| id != shk)
                    .map(|id| self.monsters.get(id))
                    .any(|m| {
                        !m.is_dead()
                            && m.is_shopkeeper
                            && m.extensions
                                .as_ref()
                                .and_then(|x| x.shopkeeper.as_ref())
                                .is_some_and(|eshk| eshk.name == shname)
                    });
                if !in_use {
                    break;
                }
                // Try a random name.
                name_wanted = names_avail;
            }
            shname
        };
        let m = self.monsters.get_mut(shk);
        m.female = female;
        let eshk = m
            .extensions
            .as_mut()
            .and_then(|x| x.shopkeeper.as_mut())
            .expect("a shopkeeper has ESHK");
        // C copies into a PL_NSIZ buffer.
        eshk.name = shname.chars().take(PL_NSIZ - 1).collect();
    }

    /// Stock for a shop square: a mimic, the tribute novel, or an item the
    /// shop type sells.
    /// C: shknam.c:mkshobj_at()
    fn make_shop_object_at(&mut self, shp_indx: usize, sx: i16, sy: i16, mkspecl: bool) {
        let shp = &SHTYPES[shp_indx];
        // The 3.6 tribute.
        if mkspecl && (shp.name == "rare books" || shp.name == "second-hand bookstore") {
            self.make_object_at(SPE_NOVEL, sx, sy, false, false);
            self.action_context.tribute.book_stocked = true;
            return;
        }
        if self.rng.below(100) < self.topology.depth(self.hero.level)
            && self.monster_at_position(sx, sy).is_none()
            && let Some(monster_type) = self.random_species_of_class(S_MIMIC, 0)
            && self
                .make_monster(Some(monster_type), sx, sy, NO_MM_FLAGS)
                .is_some()
        {
            return;
        }
        let atype = self.get_shop_item(shp_indx);
        if atype == VEGETARIAN_CLASS {
            self.make_veggy_object_at(sx, sy);
        } else if atype < 0 {
            self.make_object_at(-atype as i16, sx, sy, true, true);
        } else {
            self.make_random_object_at(atype as i8, sx, sy, true);
        }
    }

    /// A random kind of item shop type `shp_indx` sells: an object class,
    /// or the negated object type.
    /// C: shknam.c:get_shop_item()
    pub(crate) fn get_shop_item(&mut self, shp_indx: usize) -> i32 {
        let shp = &SHTYPES[shp_indx];
        let mut j = self.rng.roll(100);
        let mut i = 0;
        loop {
            j -= shp.item_probabilities[i].probability;
            if j <= 0 {
                break;
            }
            i += 1;
        }
        shp.item_probabilities[i].item_type
    }

    /// Whether object type `object_type` counts as vegetarian for a health food
    /// store: tins and corpses are assumed to be, since the caller handles
    /// them.
    /// C: shknam.c:veggy_item()
    fn veggy_type(&self, object_type: usize) -> bool {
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
    pub fn is_vegetarian_goods(&self, object: crate::game::ObjectId) -> bool {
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
            .filter(|&i| self.veggy_type(i))
            .collect();
        let maxprob: i32 = ok
            .iter()
            .map(|&i| i32::from(self.object_types.types[i].probability))
            .sum();
        assert!(maxprob >= 1, "shkveg no veggy objects");
        let mut prob = self.rng.roll(maxprob);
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
    fn make_veggy_object_at(&mut self, sx: i16, sy: i16) {
        let object_type = self.shopkeeper_vegetarian_food() as i16;
        let object = self.make_object_at(object_type, sx, sy, true, true);
        // Upstream bug UB-012 (docs/upstream-bugs.md): bug-compatible with
        // C, which makes corpses meat or not at random here.
        if self.objects.get(object).kind == TIN {
            self.set_tin_variety(object, crate::object_creation::HEALTHY_TIN);
        }
    }
}

impl crate::level::Level {
    /// The C room numbers of the rooms (of kind `typewanted`, or any; any
    /// shop for `Shop`) that (`x`, `y`) is in or on the wall of, in C's
    /// order.
    /// C: hack.c:in_rooms()
    pub(crate) fn in_rooms(&self, x: i16, y: i16, typewanted: Option<RoomKind>) -> Vec<u8> {
        const SHARED: u8 = 1;
        const SHARED_PLUS: u8 = 2;
        let goodtype = |rno: u8| match typewanted {
            None => true,
            Some(wanted) => self
                .room_by_c_index(usize::from(rno - ROOM_OFFSET))
                .is_some_and(|room| {
                    room.kind == wanted || (wanted == RoomKind::Shop && room.kind > RoomKind::Shop)
                }),
        };
        let roomno = |x: i16, y: i16| self.cell(Coord { x, y }).map_or(0, |cell| cell.room_no);
        let mut found = Vec::new();
        let step = match roomno(x, y) {
            0 => return found,
            SHARED => 2,
            SHARED_PLUS => 1,
            rno => {
                if goodtype(rno) {
                    found.push(rno);
                }
                return found;
            }
        };
        let (mut min_x, mut max_x) = (x - 1, x + 1);
        if x < 1 {
            min_x += step;
        } else if x >= crate::level::COLNO as i16 {
            max_x -= step;
        }
        let mut min_y = y - 1;
        let mut max_y_offset = 2;
        if min_y < 0 {
            min_y += step;
            max_y_offset -= step;
        } else if min_y + max_y_offset >= crate::level::ROWNO as i16 {
            max_y_offset -= step;
        }
        let mut x = min_x;
        while x <= max_x {
            let mut y = 0;
            while y <= max_y_offset {
                let rno = roomno(x, min_y + y);
                // C builds its list backwards in a buffer and returns its
                // start, so the last room found comes first.
                if rno >= ROOM_OFFSET && !found.contains(&rno) && goodtype(rno) {
                    found.insert(0, rno);
                }
                y += step;
            }
            x += step;
        }
        found
    }
}

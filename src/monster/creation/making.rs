// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from makemon.c, hack.c, mon.c, monmove.c,
// dogmove.c, do_name.c and dokick.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Izchak Miller, Mike Stephenson, Steve Linhart, 1989.
// NetHack may be freely redistributed.  See license for details.

//! Making a monster (`makemon()`): where it goes, its group, a mimic's
//! disguise, hiding, its name, and announcing it.
//! C: makemon.c
//! C: hack.c
//! C: mon.c
//! C: monmove.c
//! C: dogmove.c
//! C: do_name.c
//! C: dokick.c

use super::{
    AM_CHAOTIC, AM_LAWFUL, AM_NEUTRAL, APPEARANCE_FURNITURE, APPEARANCE_MONSTER,
    APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::dungeon::level::Level;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Game, MonsterId};
use crate::level_generation::special_rooms::get_shop_item;
use crate::monster::MonsterStore;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::sign_of;
use nethack_data::tables::MonsterCreationFlags;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::MonsterType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// C: M_SEEN_NOTHING
const M_SEEN_NOTHING: u64 = 0;
/// Mimic furniture, a pseudo-class of `MIMIC_SYMS`.
/// C: MAXOCLASSES
const MAXOCLASSES_SYM: i8 = MAXOCLASSES;

/// What a mimic outside a shop pretends to be.
/// C: syms[]
const MIMIC_SYMS: [i8; 17] = [
    MAXOCLASSES_SYM,
    MAXOCLASSES_SYM,
    RING_CLASS,
    WAND_CLASS,
    WEAPON_CLASS,
    FOOD_CLASS,
    COIN_CLASS,
    SCROLL_CLASS,
    POTION_CLASS,
    ARMOR_CLASS,
    AMULET_CLASS,
    TOOL_CLASS,
    ROCK_CLASS,
    GEM_CLASS,
    SPBOOK_CLASS,
    S_MIMIC_DEF,
    S_MIMIC_DEF,
];

/// C: ghostnames[]
const GHOSTNAMES: [&str; 34] = [
    "Adri",
    "Andries",
    "Andreas",
    "Bert",
    "David",
    "Dirk",
    "Emile",
    "Frans",
    "Fred",
    "Greg",
    "Hether",
    "Jay",
    "John",
    "Jon",
    "Karnov",
    "Kay",
    "Kenny",
    "Kevin",
    "Maud",
    "Michiel",
    "Mike",
    "Peter",
    "Robert",
    "Ron",
    "Tom",
    "Wilmar",
    "Nick Danger",
    "Phoenix",
    "Jiro",
    "Mizue",
    "Stephan",
    "Lance Braccus",
    "Shadowhawk",
    "Murphy",
];

impl Game {
    /// Makes a group of up to `n` more monsters like `monster` around
    /// (`x`, `y`).
    /// C: makemon.c:m_initgrp()
    fn make_group(
        &mut self,
        monster: MonsterId,
        x: i16,
        y: i16,
        n: i32,
        flags: MonsterCreationFlags,
    ) {
        let mut count = self.rng.roll(n);
        let hero_level = self.hero.experience_level;
        count /= if hero_level < 3 {
            4
        } else if hero_level < 5 {
            2
        } else {
            1
        };
        if count == 0 {
            count += 1;
        }
        let data = self.monster(monster).species;
        let monster_type = self.catalog.monster_types[data.index()];
        let (mut monster_x, mut monster_y) = (x, y);
        while count > 0 {
            count -= 1;
            if self
                .hero
                .peace_minded(&self.hero_extras, &mut self.rng, &monster_type)
            {
                continue;
            }
            if let Some(spot) = self.nearby_position_with_flags(monster_x, monster_y, data, flags) {
                monster_x = spot.x;
                monster_y = spot.y;
                if let Some(new) = self.make_monster(
                    Some(data),
                    Coord {
                        x: monster_x,
                        y: monster_y,
                    },
                    flags | MM_NOGRP,
                ) {
                    let m = self.monster_mut(new);
                    m.peaceful = false;
                    m.deserves_retaliation = false;
                    self.set_malign(new);
                }
            }
        }
    }

    /// Makes mimic `monster` look like an object or furniture suiting its
    /// place.
    /// C: makemon.c:set_mimic_sym()
    pub(crate) fn set_mimic_appearance(&mut self, monster: MonsterId) {
        if self
            .hero
            .has_property(nethack_data::tables::ids::PROT_FROM_SHAPE_CHANGERS)
        {
            return;
        }
        let m = self.monster(monster);
        let (monster_x, monster_y) = (m.position.x, m.position.y);
        let cell = self
            .level
            .cell(nethack_data::support::coord::Coord {
                x: monster_x,
                y: monster_y,
            })
            .copied()
            .expect("a monster that takes a disguise stands on the map");
        let terrain = cell.terrain;
        let room_number = i32::from(cell.room_no) - i32::from(crate::dungeon::level::ROOM_OFFSET);
        let room_kind = if room_number >= 0 {
            self.level
                .room_by_c_index(room_number as usize)
                .map_or(0, |room| i32::from(room.kind as u8))
        } else {
            0
        };
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let index = monster_x as usize * crate::dungeon::level::ROWNO + monster_y as usize;
        let object_here = self.level.objects_at[index];
        let is_wall = terrain != crate::dungeon::level::Terrain::Stone
            && terrain <= crate::dungeon::level::Terrain::DrawbridgeWall;
        use crate::dungeon::level::Terrain as T;
        let (appearance_type, appear): (u8, u32);
        let mut shape_symbol: Option<i8> = None;
        if let Some(object_id) = object_here {
            appearance_type = APPEARANCE_OBJECT;
            appear = self.objects.get(object_id).kind.0 as u32;
        } else if terrain == T::Door
            || is_wall
            || terrain == T::SecretDoor
            || terrain == T::SecretCorridor
        {
            appearance_type = APPEARANCE_FURNITURE;
            let left = if monster_x != 0 {
                self.level
                    .cell(nethack_data::support::coord::Coord {
                        x: monster_x - 1,
                        y: monster_y,
                    })
                    .map_or(T::Stone, |c| c.terrain)
            } else {
                T::Stone
            };
            let horizontal = monster_x != 0
                && matches!(
                    left,
                    T::HorizontalWall
                        | T::TopLeftCorner
                        | T::TRightWall
                        | T::BottomLeftCorner
                        | T::TDownWall
                        | T::CrossWall
                        | T::TUpWall
                );
            appear = match (horizontal, rogue) {
                (true, true) => S_hwall,
                (true, false) => S_hcdoor,
                (false, true) => S_vwall,
                (false, false) => S_vcdoor,
            };
        } else if self.level.is_maze
            && !(self.topology.in_mines(self.hero.level) && self.hero.is_in_town(&self.level))
            && !self.topology.in_sokoban(self.hero.level)
            && self.rng.below(2) != 0
        {
            appearance_type = APPEARANCE_OBJECT;
            appear = STATUE.0 as u32;
        } else if room_number < 0
            && self
                .level
                .trap_at(nethack_data::support::coord::Coord {
                    x: monster_x,
                    y: monster_y,
                })
                .is_none()
        {
            appearance_type = APPEARANCE_OBJECT;
            appear = BOULDER.0 as u32;
        } else if room_kind == nethack_data::tables::ids::ZOO
            || room_kind == nethack_data::tables::ids::VAULT
        {
            appearance_type = APPEARANCE_OBJECT;
            appear = GOLD_PIECE.0 as u32;
        } else if room_kind == nethack_data::tables::ids::DELPHI {
            if self.rng.below(2) != 0 {
                appearance_type = APPEARANCE_OBJECT;
                appear = STATUE.0 as u32;
            } else {
                appearance_type = APPEARANCE_FURNITURE;
                appear = nethack_data::tables::ids::S_fountain;
            }
        } else if room_kind == nethack_data::tables::ids::TEMPLE {
            appearance_type = APPEARANCE_FURNITURE;
            appear = nethack_data::tables::ids::S_altar;
        // Not for beehives, morgues, barracks or throne rooms, which should
        // not hold many mimics.
        } else if room_kind >= nethack_data::tables::ids::SHOPBASE {
            appearance_type = 0;
            appear = 0;
            if self.rng.below(10) >= self.topology.depth(self.hero.level) {
                shape_symbol = Some(S_MIMIC_DEF);
            } else {
                let item = get_shop_item(
                    &mut self.rng,
                    (room_kind - nethack_data::tables::ids::SHOPBASE) as usize,
                );
                if item < 0 {
                    return self.finish_mimic_appearance(
                        monster,
                        APPEARANCE_OBJECT,
                        (-item) as u32,
                    );
                } else if room_kind == nethack_data::tables::ids::FODDERSHOP
                    && item > i32::from(MAXOCLASSES)
                {
                    // A health food store's VEGETARIAN_CLASS: not worth
                    // choosing among every vegetarian food.
                    let appear = if self.rng.below(2) != 0 {
                        nethack_data::tables::ids::LUMP_OF_ROYAL_JELLY
                    } else {
                        nethack_data::tables::ids::SLIME_MOLD
                    };
                    return self.finish_mimic_appearance(
                        monster,
                        APPEARANCE_OBJECT,
                        appear.0 as u32,
                    );
                } else {
                    let mut symbol = item as i8;
                    if item == i32::from(RANDOM_CLASS) || item >= i32::from(MAXOCLASSES) {
                        symbol =
                            MIMIC_SYMS[self.rng.below(MIMIC_SYMS.len() as i32 - 2) as usize + 2];
                    }
                    shape_symbol = Some(symbol);
                }
            }
        } else {
            shape_symbol = Some(MIMIC_SYMS[self.rng.below(MIMIC_SYMS.len() as i32) as usize]);
            appearance_type = 0;
            appear = 0;
        }
        let (appearance_type, appear) = match shape_symbol {
            None => (appearance_type, appear),
            Some(MAXOCLASSES_SYM) => {
                const FURNSYMS: [u32; 8] = [
                    S_upstair, S_upstair, S_dnstair, S_dnstair, S_altar, S_grave, S_throne, S_sink,
                ];
                (APPEARANCE_FURNITURE, FURNSYMS[self.rng.below(8) as usize])
            }
            Some(S_MIMIC_DEF) => (APPEARANCE_OBJECT, STRANGE_OBJECT.0 as u32),
            Some(COIN_CLASS) => (APPEARANCE_OBJECT, GOLD_PIECE.0 as u32),
            Some(class) => {
                let object = self.make_random_object(class, false);
                let object_type = self.objects.get(object).kind;
                self.free_object_tree(object);
                (APPEARANCE_OBJECT, object_type.0 as u32)
            }
        };
        self.finish_mimic_appearance(monster, appearance_type, appear);
    }

    /// The end of `set_mimic_appearance()`: sets the disguise, and for one based
    /// on a monster type or the fruit, which one.
    /// C: makemon.c:set_mimic_sym()
    fn finish_mimic_appearance(&mut self, monster: MonsterId, appearance_type: u8, appear: u32) {
        let m = self.monster_mut(monster);
        m.appearance_type = appearance_type;
        m.appearance = appear;
        let appear16 = ObjectTypeId(appear as i16);

        if appearance_type == APPEARANCE_OBJECT
            && matches!(appear16, STATUE | FIGURINE | CORPSE | EGG | TIN)
        {
            let mut species = self.random_monster_species();
            let no_corpse = self.catalog.monster_vitals[species as usize]
                .flags
                .intersects(STATUS_NO_CORPSE);
            if appear16 == CORPSE && no_corpse {
                species = self.rng.range(
                    i32::from(PM_WIZARD.0 - PM_ARCHEOLOGIST.0) + 1,
                    i32::from(PM_ARCHEOLOGIST.0),
                );
            // Upstream bug UB-013 (docs/upstream-bugs.md): bug-compatible
            // with C, whose !can_be_hatched() is only true for monster 0.
            } else if (appear16 == EGG && self.catalog.can_be_hatched(&mut self.rng, species) == 0)
                || (appear16 == TIN && no_corpse)
            {
                species = i32::from(NON_PM.0);
            }
            self.monsters.new_corpse_species(monster).corpse_species = species;
        } else if appearance_type == APPEARANCE_OBJECT && appear16 == SLIME_MOLD {
            let fruit = self.context.action.current_fruit;
            self.monsters.new_corpse_species(monster).corpse_species = fruit;
            self.flags.made_fruit = true;
        } else if appearance_type == APPEARANCE_FURNITURE && appear == S_altar {
            let alignment = self.rng.below(3) - 1;
            let mask = if self.hero.is_in_gehennom(&self.topology) && self.rng.below(3) != 0 {
                0
            } else {
                match alignment {
                    -1 => AM_CHAOTIC,
                    0 => AM_NEUTRAL,
                    _ => AM_LAWFUL,
                }
            };
            self.monsters.new_corpse_species(monster).corpse_species = mask;
        } else if let Some(x) = self.monster_mut(monster).extensions.as_mut() {
            x.corpse_species = i32::from(NON_PM.0);
        }
        let m = self.monster(monster);
        let (x, y) = (m.position.x, m.position.y);
        if self.does_block(x, y) != 0 {
            self.display.block_point(x, y);
        }
    }

    /// Hides monster `monster` under an object or in water where it is, if it
    /// can; true if hidden.
    /// C: mon.c:hideunder(), for a monster
    pub(in crate::monster) fn hide_under(&mut self, monster: MonsterId) -> bool {
        let m = self.monster(monster).clone();
        let monster_type = self.catalog.monster_types[m.species.index()];
        let (x, y) = (m.position.x, m.position.y);
        let seen = !self.level_generation.making_level && self.can_see_monster(monster);
        let mut undetected = false;
        let mut place = None;
        let mut verb = None;
        // No hiding while trapped, or on any trap but a pit.
        let on_trap = self
            .level
            .trap_at(nethack_data::support::coord::Coord { x, y })
            .is_some_and(|t| {
                !matches!(
                    i32::from(self.level.traps[t].kind),
                    nethack_data::tables::ids::PIT | nethack_data::tables::ids::SPIKED_PIT
                )
            });
        if self.hero.stuck_to == Some(monster) || m.trapped || on_trap {
            // Can't hide if holding you or held by you either.
        } else if monster_type.symbol == S_EEL {
            // Aquatic creatures only hide under water, not when hero is also
            // under water unless some obstacle blocks line-of-sight.
            undetected = self.is_pool(x, y)
                && !self.topology.is_named(self.hero.level, "water")
                && (!self.underwater() || !self.display.vision.could_see(x, y));
            if seen {
                place = Some("the water".to_owned());
                verb = Some("dive");
            }
        } else if monster_type.hides_under() {
            let index = crate::dungeon::level::cell_index(x, y);
            if let Some(top) = self.level.objects_at[index]
                && self.objects.can_hide_under_object(&self.level, top)
                && (m.tameness == 0 || !self.level.cursed_object_at(&self.objects, x, y))
                && !(self.is_pool(x, y) || self.level.is_lava(x, y))
            {
                if seen {
                    place = Some(self.a_simple_object_name(top));
                }
                // Most monsters won't hide under a cockatrice corpse but they
                // can hide under a pile containing more than just such corpses.
                undetected = self
                    .resists_stoning(crate::monster::traits::Creature::Monster(monster))
                    || self
                        .objects
                        .next_here_chain(Some(top))
                        .into_iter()
                        .any(|o| {
                            let item = self.objects.get(o);
                            item.kind != CORPSE
                                || !self.catalog.monster_types[item.corpse_species as usize]
                                    .touch_petrifies()
                        });
            }
        }
        let name = seen.then(|| self.monster_name_your(monster));
        self.monster_mut(monster).undetected = undetected;
        if undetected && let (Some(name), Some(place)) = (name, place) {
            let verb = verb.unwrap_or_else(|| monster_type.locomotion("hide"));
            self.interface.set_message_location(x, y);
            self.you_see(&format!("{name} {verb} under {place}."));
            self.options.instance_flags.last_msg = crate::interface::message::PLNMSG_HIDE_UNDER;
            self.context.loop_state.last_hider_id = m.id;
        }
        if undetected != m.undetected {
            self.update_location(x, y);
        }
        undetected
    }

    /// A random good position on the map for a new monster (of `monster`'s type,
    /// or for anything with `None`).
    ///
    /// Outside level creation, positions the hero cannot see are preferred.
    /// C: makemon.c:makemon_rnd_goodpos()
    fn random_good_position_for_monster(
        &mut self,
        monster: Option<&crate::monster::Monster>,
        flags: MonsterCreationFlags,
    ) -> Option<nethack_data::support::coord::Coord> {
        let mut flags = flags | GP_AVOID_MONPOS;
        let (mut near_x, mut near_y);
        let mut tries = 0;
        loop {
            near_x = self.rng.range(crate::dungeon::level::COLNO as i32 - 3, 2) as i16;
            near_y = self.rng.below(crate::dungeon::level::ROWNO as i32) as i16;
            let in_sight = !self.level_generation.making_level
                && self.display.vision.can_see_location(near_x, near_y);
            let good = !in_sight && self.good_position(near_x, near_y, monster, flags);
            tries += 1;
            if good {
                return Some(nethack_data::support::coord::Coord {
                    x: near_x,
                    y: near_y,
                });
            }
            if tries >= 50 {
                break;
            }
        }
        let (offset_x, offset_y) = (i32::from(near_x), i32::from(near_y));
        let first_side = if self.level_generation.making_level || self.hero.blind() {
            1
        } else {
            0
        };
        for side in first_side..2 {
            if side == 0 {
                flags &= !GP_CHECKSCARY;
            }
            for dx in 0..crate::dungeon::level::COLNO as i32 {
                for dy in 0..crate::dungeon::level::ROWNO as i32 {
                    let x = ((dx + offset_x) % (crate::dungeon::level::COLNO as i32 - 1)) + 1;
                    let y = ((dy + offset_y) % (crate::dungeon::level::ROWNO as i32 - 1)) + 1;
                    // C's fallback below starts from the last one tried.
                    (near_x, near_y) = (x as i16, y as i16);
                    if side == 0 && self.display.vision.can_see_location(near_x, near_y) {
                        continue;
                    }
                    if self.good_position(x as i16, y as i16, monster, flags) {
                        return Some(nethack_data::support::coord::Coord {
                            x: x as i16,
                            y: y as i16,
                        });
                    }
                }
            }
            if side == 0
                && monster.is_none_or(|m| self.catalog.monster_types[m.species.index()].speed != 0)
            {
                let hero_level = self.hero.level;
                for stair in self.level.stairs.clone() {
                    if stair.destination.dungeon == hero_level.dungeon && self.rng.below(2) == 0 {
                        near_x = stair.position.x;
                        near_y = stair.position.y;
                        break;
                    }
                }
                if self.good_position(near_x, near_y, monster, flags) {
                    return Some(nethack_data::support::coord::Coord {
                        x: near_x,
                        y: near_y,
                    });
                }
            }
        }
        None
    }

    /// Makes a monster of type `monster_type` (a random one for the level with
    /// `None`) at `at` (anywhere with (0, 0)), with `MM_*` flags.
    /// C: makemon.c:makemon()
    pub fn make_monster(
        &mut self,
        monster_type: Option<Species>,
        at: Coord,
        creation_flags: MonsterCreationFlags,
    ) -> Option<MonsterId> {
        let Coord { x, y } = at;
        let any_monster = monster_type.is_none();
        let at_hero = self.hero.is_at(x, y);
        let mut allow_inventory = !creation_flags.contains(NO_MINVENT);
        let count_birth = !creation_flags.contains(MM_NOCOUNTBIRTH);
        let flags = (creation_flags & MM_IGNOREWATER) | GP_CHECKSCARY | GP_AVOID_MONPOS;
        if self.options.instance_flags.debug_mongen
            || (!self.level.random_monster_generation && monster_type.is_none())
        {
            return None;
        }
        let Coord { x, y } =
            self.choose_new_monster_position(monster_type, at, at_hero, creation_flags, flags)?;
        let (monster_type, species_index) =
            self.choose_new_monster_species(monster_type, x, y, flags)?;
        let chosen_species = self.catalog.monster_types[monster_type.index()];
        self.catalog.propagate(species_index, count_birth, false);

        let monster = self.allocate_new_monster(monster_type, species_index, creation_flags);
        self.choose_new_monster_gender(monster, &chosen_species, species_index, creation_flags);
        self.teach_new_monster_its_level(monster, &chosen_species);

        self.monsters.place_monster(&mut self.level, monster, x, y);
        let making_level = self.level_generation.making_level;
        let m = self.monster_mut(monster);
        m.can_see = true;
        m.can_move = true;
        m.made_by_level_generation = making_level;
        m.seen_resistances = M_SEEN_NOTHING;
        let peaceful = if creation_flags.contains(MM_ANGRY) {
            false
        } else {
            self.hero
                .peace_minded(&self.hero_extras, &mut self.rng, &chosen_species)
        };
        self.monster_mut(monster).peaceful = peaceful;
        if creation_flags.contains(MM_MINVIS) {
            self.make_monster_invisible(monster, false);
        }

        self.set_up_new_monster_of_class(monster, &chosen_species, species_index, x, y);
        self.light_new_monster(monster);
        allow_inventory = self.give_new_monster_special_item(
            monster,
            &chosen_species,
            species_index,
            creation_flags,
            allow_inventory,
        );

        self.settle_new_monster(monster, &chosen_species, species_index, at_hero);
        if chosen_species.is_demon_prince() && chosen_species.sound == MS_BRIBE {
            let hated_weapon = self
                .hero_extras
                .wields_artifact(&self.objects, ART_EXCALIBUR)
                || self
                    .hero_extras
                    .wields_artifact(&self.objects, ART_DEMONBANE);
            let m = self.monster_mut(monster);
            m.peaceful = true;
            m.invisible = true;
            m.permanently_invisible = true;
            m.deserves_retaliation = false;
            if hated_weapon {
                m.peaceful = false;
                m.tameness = 0;
            }
        }
        if species_index == PM_RAVEN
            && self
                .hero_extras
                .worn
                .weapon
                .is_some_and(|weapon| self.objects.get(weapon).kind == BEC_DE_CORBIN)
        {
            self.monster_mut(monster).peaceful = true;
        }
        if species_index == PM_LONG_WORM {
            self.grow_new_long_worm(monster, creation_flags, x, y);
        }
        self.make_new_monster_minion(monster, species_index, creation_flags);
        self.set_malign(monster);
        if any_monster && !creation_flags.contains(MM_NOGRP) {
            self.make_new_monster_group(monster, &chosen_species, creation_flags);
        }

        if allow_inventory {
            self.equip_new_monster(monster, &chosen_species);
        } else {
            self.discard_monster_inventory(monster, true);
            allow_inventory = false;
        }
        self.set_new_monster_strategy(monster, &chosen_species, creation_flags);
        if allow_inventory && self.off_level_lists.migrating_objects.is_some() {
            // In case of waiting items.
            self.deliver_object_to_monster(monster, false);
        }
        if !self.level_generation.making_level {
            self.show_new_monster(monster, creation_flags);
        }
        Some(monster)
    }

    /// Where a new monster goes: a random spot for (0, 0), near the hero for
    /// the hero's spot, or next to `at` when a monster is there already and
    /// `MM_ADJACENTOK` allows it; `None` if there is no room.
    /// C: makemon.c:makemon()
    fn choose_new_monster_position(
        &mut self,
        monster_type: Option<Species>,
        at: Coord,
        at_hero: bool,
        creation_flags: MonsterCreationFlags,
        flags: MonsterCreationFlags,
    ) -> Option<Coord> {
        let Coord { x, y } = at;
        let (mut x, mut y) = (x, y);
        if x == 0 && y == 0 {
            let mut candidate_monster = crate::monster::Monster {
                species: Species(-1),
                ..Default::default()
            };
            let fake = monster_type.map(|p| {
                candidate_monster.set_monster_species(&self.catalog.monster_types, p);
                candidate_monster.clone()
            });
            let spot = self.random_good_position_for_monster(fake.as_ref(), flags)?;
            x = spot.x;
            y = spot.y;
        } else if at_hero && !self.level_generation.making_level {
            let chosen_species = monster_type.unwrap_or(NON_PM);
            let spot = match self.nearby_position_core(
                self.hero.position.x,
                self.hero.position.y,
                chosen_species,
                flags,
            ) {
                Some(spot) => spot,
                None => self.nearby_position_core(
                    self.hero.position.x,
                    self.hero.position.y,
                    chosen_species,
                    flags & !GP_CHECKSCARY,
                )?,
            };
            x = spot.x;
            y = spot.y;
        }
        if !crate::dungeon::level::is_on_map(x, y) {
            return None;
        }
        if self.level.monster_at_position(x, y).is_some() {
            if !creation_flags.contains(MM_ADJACENTOK) {
                return None;
            }
            let spot = self.nearby_position_core(x, y, monster_type.unwrap_or(NON_PM), flags)?;
            x = spot.x;
            y = spot.y;
        }
        Some(Coord { x, y })
    }

    /// The species of a new monster: `monster_type` unless it is genocided,
    /// or a random one that can live at (`x`, `y`); `None` if there is none.
    /// C: makemon.c:makemon()
    fn choose_new_monster_species(
        &mut self,
        monster_type: Option<Species>,
        x: i16,
        y: i16,
        flags: MonsterCreationFlags,
    ) -> Option<(Species, Species)> {
        let (monster_type, species_index) = match monster_type {
            Some(p) => {
                if self.catalog.monster_vitals[p.index()]
                    .flags
                    .intersects(G_GENOD)
                {
                    return None;
                }
                (p, p)
            }
            None => {
                let mut tries = 0;
                let mut p;
                loop {
                    p = self.random_species()?;
                    let mut candidate_monster = crate::monster::Monster {
                        species: Species(-1),
                        ..Default::default()
                    };
                    candidate_monster.set_monster_species(&self.catalog.monster_types, p);
                    tries += 1;
                    let chosen_species = self.catalog.monster_types[p.index()];
                    let retry = tries <= 50
                        && ((tries == 1
                            && chosen_species.throws_rocks()
                            && self.topology.in_sokoban(self.hero.level))
                            || !self.good_position(x, y, Some(&candidate_monster), flags));
                    if !retry {
                        break;
                    }
                }
                (p, p)
            }
        };
        Some((monster_type, species_index))
    }

    /// Makes the record of a new monster, with the extensions that
    /// `creation_flags` ask for, links it first in the level's list, and
    /// gives it its level and hit points.
    /// C: makemon.c:makemon()
    fn allocate_new_monster(
        &mut self,
        monster_type: Species,
        species_index: Species,
        creation_flags: MonsterCreationFlags,
    ) -> MonsterId {
        let chosen_species = self.catalog.monster_types[monster_type.index()];
        let m_id = self.context.next_id(&mut self.rng);
        let mut monster_record = crate::monster::Monster {
            id: m_id,
            species: Species(-1),
            next: self.level.monsters,
            ..Default::default()
        };
        // C calls newepri(), neweshk(), newemin() and newedog() before the
        // monster has its id, so parentmid stays 0: upstream bug UB-009,
        // kept bug-compatible.
        if creation_flags.intersects(MM_EGD | MM_EPRI | MM_ESHK | MM_EMIN | MM_EDOG) {
            monster_record.extensions = Some(Box::new(crate::monster::MonsterExtensions {
                guard: creation_flags
                    .contains(MM_EGD)
                    .then(crate::monster::vault::GuardInfo::default),
                priest: creation_flags
                    .contains(MM_EPRI)
                    .then(crate::monster::PriestInfo::default),
                shopkeeper: creation_flags
                    .contains(MM_ESHK)
                    .then(crate::monster::ShopkeeperInfo::default),
                minion: creation_flags
                    .contains(MM_EMIN)
                    .then(crate::monster::MinionInfo::default),
                pet: creation_flags
                    .contains(MM_EDOG)
                    .then(crate::monster::PetMemory::default),
                ..Default::default()
            }));
        }
        if creation_flags.contains(MM_ASLEEP) {
            monster_record.sleeping = true;
        }
        monster_record.set_monster_species(&self.catalog.monster_types, monster_type);
        let monster = self.monsters.insert(monster_record);
        self.level.monsters = Some(monster);
        if chosen_species.sound == MS_LEADER
            && Species(self.hero_extras.quest_info(MS_LEADER)) == species_index
        {
            self.hero_extras.quest_status.leader_id = m_id;
        }
        self.monster_mut(monster).species_index = species_index;
        self.new_monster_hit_points(monster, species_index);
        monster
    }

    /// Makes a new monster female or male: as its species is, as
    /// `creation_flags` ask, as the quest chose for its leader or nemesis, or
    /// at random.
    /// C: makemon.c:makemon()
    fn choose_new_monster_gender(
        &mut self,
        monster: MonsterId,
        chosen_species: &MonsterType,
        species_index: Species,
        creation_flags: MonsterCreationFlags,
    ) {
        let female_allowed = !chosen_species.is_male() && !chosen_species.is_neuter();
        let male_allowed = !chosen_species.is_female() && !chosen_species.is_neuter();
        let female = if chosen_species.is_female()
            || (creation_flags.contains(MM_FEMALE) && female_allowed)
        {
            true
        } else if chosen_species.is_male() || (creation_flags.contains(MM_MALE) && male_allowed) {
            false
        } else if chosen_species.sound == MS_LEADER
            && Species(self.hero_extras.quest_info(MS_LEADER)) == species_index
        {
            self.hero_extras.quest_status.leader_gender != 0
        } else if chosen_species.sound == MS_NEMESIS
            && Species(self.hero_extras.quest_info(MS_NEMESIS)) == species_index
        {
            self.hero_extras.quest_status.nemesis_gender != 0
        } else {
            female_allowed && self.rng.below(2) != 0
        };
        self.monster_mut(monster).female = female;
    }

    /// Teaches a new monster the traps of its level, and makes it used to
    /// wands where monsters are.
    /// C: makemon.c:makemon()
    fn teach_new_monster_its_level(&mut self, monster: MonsterId, chosen_species: &MonsterType) {
        let hero_level = self.hero.level;
        if self.topology.in_sokoban(hero_level) && !chosen_species.mindless() {
            self.monster_mut(monster).monster_learns_traps(PIT);
            self.monster_mut(monster).monster_learns_traps(HOLE);
        }
        if self.topology.is_named(hero_level, "castle") && !chosen_species.mindless() {
            self.monster_mut(monster).monster_learns_traps(TRAPDOOR);
        }
        if chosen_species.sound == MS_LEADER || chosen_species.sound == MS_NEMESIS {
            self.monster_mut(monster).monster_learns_traps(ALL_TRAPS);
        }
        if self.topology.is_named(hero_level, "castle")
            || self.topology.is_named(hero_level, "knox")
            || self.topology.in_endgame(hero_level)
            || self.topology.in_hell(hero_level)
            || self.topology.in_v_tower(hero_level)
            || self.topology.in_quest(hero_level)
        {
            self.monster_mut(monster).wand_experienced = true;
        }
    }

    /// What a new monster's class makes of it: a mimic's disguise, hiding,
    /// invisibility, sleep, peacefulness or speed.
    /// C: makemon.c:makemon()
    fn set_up_new_monster_of_class(
        &mut self,
        monster: MonsterId,
        chosen_species: &MonsterType,
        species_index: Species,
        x: i16,
        y: i16,
    ) {
        match chosen_species.symbol {
            S_MIMIC => self.set_mimic_appearance(monster),
            S_SPIDER | S_SNAKE => {
                if self.level_generation.making_level {
                    if x != 0 && y != 0 {
                        self.make_random_object_at(
                            crate::object::creation::RANDOM_CLASS,
                            x,
                            y,
                            true,
                        );
                    }
                    self.hide_under(monster);
                }
            }
            S_LIGHT | S_ELEMENTAL => {
                if species_index == PM_STALKER || species_index == PM_BLACK_LIGHT {
                    let m = self.monster_mut(monster);
                    m.permanently_invisible = true;
                    m.invisible = true;
                }
            }
            S_EEL => {
                if self.level_generation.making_level {
                    self.hide_under(monster);
                }
            }
            S_LEPRECHAUN => self.monster_mut(monster).sleeping = true,
            S_JABBERWOCK | S_NYMPH => {
                if self.rng.below(5) != 0 && !self.hero.special_items.amulet {
                    self.monster_mut(monster).sleeping = true;
                }
            }
            S_ORC => {
                if self.hero_extras.race.species == PM_ELF {
                    self.monster_mut(monster).peaceful = false;
                }
            }
            S_UNICORN => {
                if chosen_species.is_unicorn()
                    && sign_of(i32::from(self.hero.alignment.kind))
                        == sign_of(i32::from(chosen_species.alignment))
                {
                    self.monster_mut(monster).peaceful = true;
                }
            }
            S_BAT if self.hero.is_in_gehennom(&self.topology) && chosen_species.is_bat() => {
                self.monster_adjust_speed(monster, 2);
            }
            _ => {}
        }
    }

    /// Gives a new monster that shines its light source.
    /// C: makemon.c:makemon()
    fn light_new_monster(&mut self, monster: MonsterId) {
        let light_range =
            self.catalog.monster_types[self.monster(monster).species.index()].emits_light();
        if light_range > 0 {
            let m = self.monster(monster);
            let (monster_x, monster_y) = (m.position.x, m.position.y);
            self.level_extras.new_light_source(
                &mut self.display,
                monster_x,
                monster_y,
                light_range as i16,
                crate::display::light::LS_MONSTER,
                crate::display::light::LightId::Monster(monster),
            );
        }
    }

    /// Makes a new monster a shapeshifter, the Wizard or a named ghost as its
    /// species is, and gives it its species' special item if
    /// `allow_inventory`; false if it took a new shape and so may have no
    /// inventory.
    /// C: makemon.c:makemon()
    fn give_new_monster_special_item(
        &mut self,
        monster: MonsterId,
        chosen_species: &MonsterType,
        species_index: Species,
        creation_flags: MonsterCreationFlags,
        mut allow_inventory: bool,
    ) -> bool {
        let hero_level = self.hero.level;
        let mut item_type = STRANGE_OBJECT;
        if species_index == PM_VLAD_THE_IMPALER {
            item_type = CANDELABRUM_OF_INVOCATION;
        }
        self.monster_mut(monster).shapeshifter_species = NON_PM;
        if let Some(shapeshifter_species) =
            crate::monster::shapechange::shapeshifter_of(species_index)
            && !self.hero.protected_from_shape_changers()
        {
            self.monster_mut(monster).shapeshifter_species = shapeshifter_species;
            if species_index != PM_VLAD_THE_IMPALER
                && self.change_shape(monster, None, false, false)
            {
                allow_inventory = false;
            }
        } else if species_index == PM_WIZARD_OF_YENDOR {
            self.monster_mut(monster).is_wizard = true;
            self.context.action.wizard_count += 1;
            if self.context.action.wizard_count == 1 && self.topology.is_named(hero_level, "earth")
            {
                item_type = SPE_DIG;
            }
        } else if species_index == PM_GHOST && !creation_flags.contains(MM_NONAME) {
            let name = self.hero_extras.random_ghost_name(&mut self.rng);
            self.monsters.name_monster(monster, &name);
        } else if species_index == PM_CROESUS {
            item_type = TWO_HANDED_SWORD;
        } else if chosen_species.sound == MS_NEMESIS {
            item_type = BELL_OF_OPENING;
        } else if species_index == PM_PESTILENCE {
            item_type = POT_SICKNESS;
        }
        if item_type != STRANGE_OBJECT && allow_inventory {
            self.give_monster_object(monster, item_type);
        }
        allow_inventory
    }

    /// Puts some new monsters of the level to sleep while the level is being
    /// made, and otherwise shows a new monster made at the hero's spot.
    /// C: makemon.c:makemon()
    fn settle_new_monster(
        &mut self,
        monster: MonsterId,
        chosen_species: &MonsterType,
        species_index: Species,
        at_hero: bool,
    ) {
        if self.level_generation.making_level {
            if (chosen_species.is_ordinary_demon()
                || species_index == PM_WUMPUS
                || species_index == PM_LONG_WORM
                || species_index == PM_GIANT_EEL)
                && !self.hero.special_items.amulet
                && self.rng.below(5) != 0
            {
                self.monster_mut(monster).sleeping = true;
            }
        } else if at_hero {
            let (monster_x, monster_y) = (
                self.monster(monster).position.x,
                self.monster(monster).position.y,
            );
            self.update_location(monster_x, monster_y);
            self.set_believed_hero_position(monster);
        }
    }

    /// Gives a new long worm, made at (`x`, `y`), its worm number and a tail
    /// of up to four segments.
    /// C: makemon.c:makemon()
    fn grow_new_long_worm(
        &mut self,
        monster: MonsterId,
        creation_flags: MonsterCreationFlags,
        x: i16,
        y: i16,
    ) {
        let worm_number = self.level.free_worm_number();
        self.monster_mut(monster).worm_number = worm_number;
        if worm_number != 0 {
            let segs = if !creation_flags.contains(MM_NOTAIL) {
                self.rng.below(5)
            } else {
                0
            };
            self.level.init_worm(&self.monsters, monster, segs);
            if self.monsters.count_worm_segments(&self.level, monster) != 0 {
                self.place_worm_tail_randomly(monster, Coord { x, y });
            }
        }
    }

    /// Makes a new aligned or high cleric, or now and then an Angel, a
    /// minion of a random alignment, unless the caller sets that up itself.
    /// C: makemon.c:makemon()
    fn make_new_monster_minion(
        &mut self,
        monster: MonsterId,
        species_index: Species,
        creation_flags: MonsterCreationFlags,
    ) {
        let add_minion_info = if species_index == PM_ALIGNED_CLERIC
            || species_index == PM_HIGH_CLERIC
        {
            !creation_flags.intersects(MM_EPRI | MM_EMIN)
        } else {
            species_index == PM_ANGEL && !creation_flags.contains(MM_EMIN) && self.rng.below(3) == 0
        };
        if add_minion_info {
            let min_align = (self.rng.below(3) - 1) as i8;
            let renegade = if creation_flags.contains(MM_ANGRY) {
                true
            } else {
                self.rng.below(3) == 0
            };
            let hero_alignment = self.hero.alignment.kind;
            let m = self.monster_mut(monster);
            let m_id = m.id;
            // C newemin(): a new record remembers the monster's id.
            let minion_info = m
                .extensions
                .get_or_insert_with(Default::default)
                .minion
                .get_or_insert(crate::monster::MinionInfo {
                    owner_id: m_id,
                    ..Default::default()
                });
            minion_info.alignment = min_align;
            minion_info.renegade = renegade;
            m.is_minion = true;
            m.peaceful = if min_align == hero_alignment {
                !renegade
            } else {
                renegade
            };
        }
    }

    /// Makes a small or large group of a new random monster's kind around
    /// it, as its species is generated.
    /// C: makemon.c:makemon()
    fn make_new_monster_group(
        &mut self,
        monster: MonsterId,
        chosen_species: &MonsterType,
        creation_flags: MonsterCreationFlags,
    ) {
        let (monster_x, monster_y) = (
            self.monster(monster).position.x,
            self.monster(monster).position.y,
        );
        if chosen_species.generation_flags.intersects(G_SGROUP) && self.rng.below(2) != 0 {
            self.make_group(monster, monster_x, monster_y, 3, creation_flags);
        } else if chosen_species.generation_flags.intersects(G_LGROUP) {
            if self.rng.below(3) != 0 {
                self.make_group(monster, monster_x, monster_y, 10, creation_flags);
            } else {
                self.make_group(monster, monster_x, monster_y, 3, creation_flags);
            }
        }
    }

    /// Gives a new monster its weapons, if its species is armed, its other
    /// starting inventory, puts on what it can wear, and now and then saddles
    /// a domestic one.
    /// C: makemon.c:makemon()
    fn equip_new_monster(&mut self, monster: MonsterId, chosen_species: &MonsterType) {
        if chosen_species.is_armed() {
            self.give_monster_weapons(monster);
        }
        self.give_monster_inventory(monster);
        self.monster_wear(monster, true);
        if self.rng.below(100) == 0
            && chosen_species.is_domestic()
            && self.monsters.can_saddle(&self.catalog, monster)
            && self
                .monsters
                .which_armor(&self.objects, monster, W_SADDLE)
                .is_none()
        {
            self.put_saddle_on_monster(None, monster);
        }
    }

    /// Makes a new monster wait for the hero, stay close, or announce itself,
    /// as its species does, unless `MM_NOWAIT`.
    /// C: makemon.c:makemon()
    fn set_new_monster_strategy(
        &mut self,
        monster: MonsterId,
        chosen_species: &MonsterType,
        creation_flags: MonsterCreationFlags,
    ) {
        if !chosen_species.flags3.is_empty() && !creation_flags.contains(MM_NOWAIT) {
            let m = self.monster_mut(monster);
            if chosen_species.flags3.intersects(M3_WAITFORU) {
                m.strategy |= STRAT_WAITFORU;
            }
            if chosen_species.flags3.intersects(M3_CLOSE) {
                m.strategy |= STRAT_CLOSE;
            }
            if chosen_species.flags3.intersects(M3_WAITMASK | M3_COVETOUS) {
                m.strategy |= STRAT_APPEARMSG;
            }
        }
    }

    /// Shows a monster made outside level generation, says that it appears
    /// unless `MM_NOMSG`, and lets it interrupt what the hero is doing.
    /// C: makemon.c:makemon()
    fn show_new_monster(&mut self, monster: MonsterId, creation_flags: MonsterCreationFlags) {
        let (monster_x, monster_y) = (
            self.monster(monster).position.x,
            self.monster(monster).position.y,
        );
        self.update_location(monster_x, monster_y);
        // A new game makes its pet before the hero's vision is first
        // computed, so C says nothing then.
        if !creation_flags.contains(MM_NOMSG) {
            self.report_new_monster(monster, !creation_flags.contains(MM_NOEXCLAM));
        }
        // If discernable and a threat, stop fiddling while Rome burns.
        if self.context.loop_state.occupation.is_some() {
            self.monster_acts_watched(monster, false);
        }
    }

    /// Says that new monster `monster` appears, if the hero can see or sense
    /// it.
    /// C: makemon.c:makemon()
    fn report_new_monster(&mut self, monster: MonsterId, exclaim: bool) {
        let m = self.monster(monster);
        let (x, y, appearance) = (m.position.x, m.position.y, m.appearance_kind());
        let seen = self.can_see_monster(monster);
        let poses_as_monster = appearance == APPEARANCE_MONSTER;
        let undisguised = appearance == APPEARANCE_NOTHING || poses_as_monster;
        if !(seen && undisguised) && !self.senses_monster(monster) {
            if !seen {
                return;
            }
            // A mimic masquerading as furniture or an object.
            let how = crate::action::zap::monster_effects::HiddenDescription {
                prefix: false,
                article: true,
                other_monsters: true,
                region: false,
            };
            let what = self.describe_hidden_monster(monster, how);
            let what = crate::object::names::grammar::capitalized(what);
            self.say_monster_appears(x, y, &what, exclaim);
            return;
        }
        let what = self.a_monster_name_upper(monster);
        self.say_monster_appears(x, y, &what, exclaim || poses_as_monster);
    }

    /// `what` appears at (`x`, `y`).
    /// C: makemon.c:makemon()
    fn say_monster_appears(&mut self, x: i16, y: i16, what: &str, exclaim: bool) {
        self.interface.set_message_location(x, y);
        let suddenly = if exclaim { " suddenly" } else { "" };
        let verb = crate::object::names::grammar::verb_tense(Some(what), "appear");
        let hero = self.hero.position;
        let place = if (x - hero.x).abs() <= 1 && (y - hero.y).abs() <= 1 {
            " next to you"
        } else if self.hero.distance_to(x, y) <= BOLT_LIM * BOLT_LIM {
            " close by"
        } else {
            ""
        };
        let mark = if exclaim { '!' } else { '.' };
        self.message_no_repeat(&format!("{what}{suddenly} {verb}{place}{mark}"));
    }

    /// Gives monster `monster` the first migrating object waiting for its
    /// kind, or `all` of them, as an orc gang's loot waits for the gang's orcs.
    /// C: dokick.c:deliver_obj_to_mon(), with DF_NONE or DF_ALL.
    /// C: do_name.c:free_oname()
    pub(in crate::monster) fn deliver_object_to_monster(&mut self, monster: MonsterId, all: bool) {
        use crate::action::drop::MIGR_TO_SPECIES;
        const DELIVER_PM: MonsterFlags2 = M2_UNDEAD
            .union(M2_WERE)
            .union(M2_HUMAN)
            .union(M2_ELF)
            .union(M2_DWARF)
            .union(M2_GNOME)
            .union(M2_ORC)
            .union(M2_DEMON)
            .union(M2_GIANT);
        let at_crime_scene = self.topology.in_mines(self.hero.level);
        for object in self
            .objects
            .object_chain(self.off_level_lists.migrating_objects)
        {
            let o = self.objects.get(object);
            // The destination code.
            if o.worn_mask.bits() & 0x7fff & MIGR_TO_SPECIES == 0 {
                continue;
            }
            let species = o.corpse_species;
            let flags2 = self.monsters.monster_type_of(&self.catalog, monster).flags2;
            if species == i32::from(NON_PM.0) || (flags2 & DELIVER_PM).bits() as i32 != species {
                continue;
            }
            self.extract_object(object);
            let o = self.objects.get_mut(object);
            o.worn_mask = WornSlots::empty();
            o.position = Coord { x: 0, y: 0 };
            // Orcs and their kind name themselves after the gang.
            let given_name = o.extensions.as_ref().and_then(|x| x.name.clone());
            if species as u64 & M2_ORC.bits() != 0
                && let Some(given_name) = given_name
            {
                let named = self
                    .monster(monster)
                    .extensions
                    .as_ref()
                    .is_some_and(|x| x.given_name.is_some());
                if !named && (at_crime_scene || self.rng.below(2) == 0) {
                    // Away from the crime scene, one who bought the goods.
                    let gang = at_crime_scene.then_some(given_name.as_bytes());
                    self.monsters
                        .christen_orc(&mut self.rng, monster, gang, " the Fence");
                }
                if let Some(x) = self.objects.get_mut(object).extensions.as_mut() {
                    x.name = None;
                }
            }
            let o = self.objects.get_mut(object);
            o.corpse_species = i32::from(NON_PM.0);
            o.migrating_from_dungeon = 0;
            o.migrating_from_level = 0;
            self.add_to_monster_inventory(monster, object);
            if !all {
                break;
            }
        }
    }
}

impl Hero {
    /// Whether the hero is in a town.
    /// C: hack.c:in_town()
    fn is_in_town(&self, level: &Level) -> bool {
        level.in_town(self.position)
    }
}

impl ObjectStore {
    /// C: monmove.c:can_hide_under_obj()
    pub(crate) fn can_hide_under_object(
        &self,
        level: &Level,
        object: crate::game::ObjectId,
    ) -> bool {
        let o = self.get(object);
        if o.location != crate::object::OBJ_FLOOR {
            return false;
        }
        // Can't hide in, on or under traps (except pits) even when there is an
        // object here.
        if level
            .trap_at(o.position)
            .is_some_and(|t| !crate::dungeon::trap::is_pit(i32::from(level.traps[t].kind)))
        {
            return false;
        }
        if o.class == COIN_CLASS {
            let mut coin_count = 0;
            return self.next_here_chain(Some(object)).into_iter().any(|c| {
                let o = self.get(c);
                if o.class != COIN_CLASS {
                    return true;
                }
                coin_count += o.quantity;
                coin_count >= 10
            });
        }
        true
    }
}

impl Level {
    /// C: dogmove.c:cursed_object_at()
    pub(in crate::monster) fn cursed_object_at(
        &self,
        objects: &ObjectStore,
        x: i16,
        y: i16,
    ) -> bool {
        let head = self.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
        objects
            .next_here_chain(head)
            .into_iter()
            .any(|o| objects.get(o).cursed)
    }
}

impl HeroExtras {
    /// A random ghost name, or the player's.
    /// C: do_name.c:rndghostname()
    fn random_ghost_name(&self, rng: &mut GameRng) -> String {
        if rng.below(7) != 0 {
            GHOSTNAMES[rng.below(GHOSTNAMES.len() as i32) as usize].to_owned()
        } else {
            self.player_name.clone()
        }
    }
}

impl MonsterStore {
    /// Gives monster `monster` an extension holding `corpse_species` (unset).
    /// C: makemon.c:newmcorpsenm()
    fn new_corpse_species(&mut self, monster: MonsterId) -> &mut crate::monster::MonsterExtensions {
        let x = self
            .get_mut(monster)
            .extensions
            .get_or_insert_with(Default::default);
        x.corpse_species = i32::from(NON_PM.0);
        x
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::game::Game;
    use crate::interface::window::HeadlessWindowPort;
    use crate::program::startup::StartupOptions;
    use nethack_data::tables::ids::*;
    use nethack_data::tables::{ArtifactNumber, ObjectTypeId, Species};

    /// A started game whose hero wields a new `weapon`, made an artifact
    /// when `artifact` is not `ART_NONARTIFACT`, and wields it only if
    /// `wield`. The rules are about the hero's weapon, so they need a hero,
    /// a level to put the monster on and objects: a whole started game.
    fn game_wielding(weapon: ObjectTypeId, artifact: ArtifactNumber, wield: bool) -> Game {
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
        let object = game.make_object(weapon, false, false);
        game.objects.get_mut(object).artifact = artifact.0 as _;
        if wield {
            game.hero_extras.worn.weapon = Some(object);
        }
        game
    }

    /// Makes `species` next to the hero; whether it is peaceful, its
    /// tameness and the next draw of the core RNG.
    fn make_next_to_hero(game: &mut Game, species: Species) -> (bool, i8, i32) {
        let hero = game.hero.position;
        let made = game
            .make_monster(Some(species), hero, NO_MM_FLAGS)
            .expect("there is room next to the hero");
        let monster = game.monsters.get(made);
        (monster.peaceful, monster.tameness, game.rng.below(1000))
    }

    /// C's makemon() in makemon.c: a demon prince who takes bribes is made
    /// peaceful, but not while the hero wields Excalibur or Demonbane; the
    /// rule draws nothing.
    #[test]
    fn bribable_demon_princes_are_hostile_to_excalibur_and_demonbane() {
        let mut bare = game_wielding(LONG_SWORD, ART_EXCALIBUR, false);
        let (peaceful, _, draw) = make_next_to_hero(&mut bare, PM_ASMODEUS);
        assert!(peaceful, "Asmodeus offers a bribe");
        // The same object type each time, so that making it draws the same.
        for artifact in [ART_EXCALIBUR, ART_DEMONBANE] {
            let mut game = game_wielding(LONG_SWORD, artifact, true);
            let made = make_next_to_hero(&mut game, PM_ASMODEUS);
            assert_eq!(made, (false, 0, draw), "{artifact:?}");
        }
    }

    /// C's makemon() in makemon.c: a raven is made peaceful when the hero
    /// wields a bec de corbin; the rule draws nothing.
    #[test]
    fn ravens_are_peaceful_to_a_bec_de_corbin() {
        let mut bare = game_wielding(BEC_DE_CORBIN, ART_NONARTIFACT, false);
        let (peaceful, _, draw) = make_next_to_hero(&mut bare, PM_RAVEN);
        assert!(!peaceful, "ravens are always hostile");
        let mut game = game_wielding(BEC_DE_CORBIN, ART_NONARTIFACT, true);
        assert_eq!(make_next_to_hero(&mut game, PM_RAVEN), (true, 0, draw));
    }
}

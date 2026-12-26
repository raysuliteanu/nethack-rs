// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from objnam.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Wizard mode's wishes for traps and terrain, which appear where the hero is.
//!
//! C: objnam.c

use crate::dungeon::drawbridge::{DB_FLOOR, DB_ICE, DB_LAVA, DB_MOAT, DB_UNDER};
use crate::dungeon::level::Level;
use crate::dungeon::level::{COLNO, ROWNO, Terrain, W_NONDIGGABLE, W_NONPASSWALL};
use crate::dungeon::level::{D_BROKEN, D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED};
use crate::game::Hero;
use crate::game::{A_NONE, Game};
use crate::object::names::grammar::{an, an_upper, capitalized};
use crate::object::names::wish_parsing::starts_with_ignore_case;
use nethack_data::support::coord::Coord;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// What the player said about a door or piece of furniture before its name.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TerrainWish {
    pub(crate) blessed: bool,
    pub(crate) looted: bool,
    pub(crate) locked: bool,
    pub(crate) open: bool,
    pub(crate) broken: bool,
    pub(crate) doorless: bool,
    /// Trapped with 1, and said not to be with 2.
    pub(crate) trapped: i32,
}

/// Whether `text` ends in `end`, in any case.
/// C macro: objnam.c:BSTRCMPI()
fn ends_with_ignore_case(text: &[u8], end: &str) -> bool {
    text.len() >= end.len() && text[text.len() - end.len()..].eq_ignore_ascii_case(end.as_bytes())
}

impl Game {
    /// Makes the trap or terrain that `text` names where the hero is. False if
    /// it names none.
    /// C: objnam.c:wizterrainwish()
    pub(super) fn wish_for_terrain(&mut self, text: &[u8], wish: TerrainWish) -> bool {
        let hero = self.hero.position;
        let (x, y) = (hero.x, hero.y);
        for kind in 1..TRAPNUM {
            let name = self.trap_name(kind as u8, true);
            if starts_with_ignore_case(text, name.as_bytes()) {
                self.wish_for_trap(kind);
                return true;
            }
        }
        let old = self.level.terrain_at(x, y);
        let Some(changed) = self.change_terrain_by_wish(text, wish, old) else {
            return false;
        };
        if changed {
            self.settle_wished_terrain(hero, old);
        }
        true
    }

    /// C: objnam.c:wizterrainwish()
    fn wish_for_trap(&mut self, kind: i32) {
        let wanted = self.trap_name(kind as u8, true);
        // Avoid stupid mistakes.
        let hole = crate::dungeon::trap::is_hole(kind);
        let kind = if hole && !self.level.can_fall_through(&self.topology, self.hero.level) {
            ROCKTRAP
        } else {
            kind
        };
        if let Some(trap) = self.make_trap(self.hero.position, kind) {
            let kind = self.level.traps[trap].kind;
            let name = self.trap_name(kind, true);
            let nowhere = if i32::from(kind) == MAGIC_PORTAL {
                " to nowhere"
            } else {
                ""
            };
            self.print_message(&format!("{}{nowhere}.", an_upper(&name)));
        } else {
            self.print_message(&format!("Creation of {} failed.", an(&wanted)));
        }
    }

    /// Turns the `old` terrain where the hero is into what `text` names:
    /// whether that worked, or `None` if it names nothing.
    /// C: objnam.c:wizterrainwish()
    fn change_terrain_by_wish(
        &mut self,
        text: &[u8],
        wish: TerrainWish,
        old: Terrain,
    ) -> Option<bool> {
        let hero = self.hero.position;
        let is = |name: &str| ends_with_ignore_case(text, name);
        let looted = |flags: u8| if wish.looted { flags } else { 0 };
        if is("fountain") {
            let blessed = wish.blessed || starts_with_ignore_case(text, b"magic ");
            self.level
                .put_wished_terrain(&self.hero, Terrain::Fountain, looted(1));
            self.level.wished_cell(&self.hero).horizontal = blessed;
            if old != Terrain::Fountain {
                self.level.fountain_count += 1;
            }
            let magic = if blessed { "magic " } else { "" };
            self.print_message(&format!("A {magic}fountain."));
        } else if is("throne") {
            self.level
                .put_wished_terrain(&self.hero, Terrain::Throne, looted(1));
            self.print_message("A throne.");
        } else if is("sink") {
            self.level
                .put_wished_terrain(&self.hero, Terrain::Sink, looted(1 | 2 | 4));
            if old != Terrain::Sink {
                self.level.sink_count += 1;
            }
            self.print_message("A sink.");
        } else if is("pool") || is("moat") || is("wall of water") {
            let kind = if is("pool") {
                Terrain::Pool
            } else if is("moat") {
                Terrain::Moat
            } else {
                Terrain::Water
            };
            self.wish_for_water(kind);
        } else if is("lava") || is("wall of lava") {
            self.wish_for_lava(if is("wall of lava") {
                Terrain::LavaWall
            } else {
                Terrain::LavaPool
            });
        } else if is("ice") {
            self.wish_for_ice(old, starts_with_ignore_case(text, b"melting "));
        } else if is("altar") {
            let given = [(&b"chaotic "[..], -1), (b"neutral ", 0), (b"lawful ", 1)];
            let given = given
                .into_iter()
                .chain([(&b"unaligned "[..], A_NONE)])
                .find(|(word, _)| starts_with_ignore_case(text, word));
            let alignment = match given {
                Some((_, alignment)) => alignment,
                None if self.rng.below(6) == 0 => A_NONE,
                None => self.rng.below(3) as i8 - 1,
            };
            let mask = crate::lua::des::alignment_to_mask(alignment) as u8;
            self.level
                .put_wished_terrain(&self.hero, Terrain::Altar, mask);
            let what = an_upper(crate::hero::role::alignment_text(alignment));
            self.print_message(&format!("{what} altar."));
        } else if is("grave") || is("headstone") {
            self.make_grave_at(hero, None);
            if self.level.terrain_at(hero.x, hero.y) != Terrain::Grave {
                self.print_message("Can't place a grave here.");
                return Some(false);
            }
            let cell = self.level.wished_cell(&self.hero);
            cell.door_flags = 0;
            cell.horizontal = wish.looted;
            let disturbed = if wish.looted { "disturbed " } else { "" };
            self.print_message(&format!("A {disturbed}grave."));
        } else if is("tree") {
            self.level
                .put_wished_terrain(&self.hero, Terrain::Tree, looted(1 | 2));
            self.level.set_wished_wall_property(&self.hero, text);
            self.print_message("A tree.");
        } else if is("bars") {
            self.level
                .put_wished_terrain(&self.hero, Terrain::IronBars, 0);
            self.level.set_wished_wall_property(&self.hero, text);
            self.print_message("Iron bars.");
        } else if is("cloud") {
            self.level.put_wished_terrain(&self.hero, Terrain::Cloud, 0);
            self.print_message("A cloud.");
            self.level.delete_engraving_at(hero.x, hero.y);
        } else if is("door") || (wish.doorless && is("doorway")) {
            return Some(self.wish_for_door(is("secret door"), wish));
        } else if is("wall") && (text.len() == 4 || text[text.len() - 5] == b' ') {
            let above_or_below = [hero.y - 1, hero.y + 1].into_iter().any(|y| {
                crate::dungeon::level::is_on_map(hero.x, y)
                    && self.level.terrain_at(hero.x, y).is_wall()
            });
            let wall = if above_or_below {
                Terrain::VerticalWall
            } else {
                Terrain::HorizontalWall
            };
            self.level.put_wished_terrain(&self.hero, wall, 0);
            self.level.set_wished_wall_property(&self.hero, text);
            self.level.fix_wall_spines(
                (hero.x - 1).max(0),
                (hero.y - 1).max(0),
                (hero.x + 1).min(COLNO as i16),
                (hero.y + 1).min(ROWNO as i16),
            );
            self.print_message("A wall.");
        } else if is("secret corridor") {
            if old != Terrain::Corridor {
                self.print_message("Secret corridor requires corridor location.");
                return Some(false);
            }
            self.level.wished_cell(&self.hero).terrain = Terrain::SecretCorridor;
            self.print_message("Secret corridor.");
        } else if is("room") || is("floor") || is("ground") {
            return Some(self.wish_for_floor(old));
        } else {
            return None;
        }
        Some(true)
    }

    /// C: objnam.c:dbterrainmesg()
    fn tell_of_drawbridge(&mut self, what: &str) {
        let place = if self.level.wished_cell(&self.hero).terrain == Terrain::DrawbridgeUp {
            "in front of"
        } else {
            "under"
        };
        self.print_message(&format!("{what} {place} the drawbridge."));
    }

    /// C: objnam.c:wizterrainwish()
    fn wish_for_water(&mut self, kind: Terrain) {
        let hero = self.hero.position;
        let bridge = self.level.put_under_drawbridge(&self.hero, DB_MOAT);
        if !bridge {
            self.level.put_wished_terrain(&self.hero, kind, 0);
        }
        self.level.delete_engraving_at(hero.x, hero.y);
        if bridge {
            self.tell_of_drawbridge("Moat");
        } else {
            let resistance = &mut self.hero.properties[HALLUC_RES].extrinsic;
            let saved = std::mem::replace(resistance, WornSlots::from_bits_retain(1));
            let water = self.water_body_name(hero.x, hero.y);
            self.hero.properties[HALLUC_RES].extrinsic = saved;
            self.print_message(&format!("{}.", an_upper(&water)));
        }
        let pile = self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
        self.water_damage_chain(pile, true);
    }

    /// C: objnam.c:wizterrainwish()
    fn wish_for_lava(&mut self, kind: Terrain) {
        let hero = self.hero.position;
        let bridge = self.level.put_under_drawbridge(&self.hero, DB_LAVA);
        if !bridge {
            self.level.put_wished_terrain(&self.hero, kind, 0);
        }
        self.level.delete_engraving_at(hero.x, hero.y);
        if bridge {
            self.tell_of_drawbridge("Lava");
        } else {
            let what = if kind == Terrain::LavaPool {
                "pool"
            } else {
                "wall"
            };
            self.print_message(&format!("A {what} of molten lava."));
            if !(self.hero.levitation() || self.flying())
                || self.level.terrain_at(hero.x, hero.y) == Terrain::LavaWall
            {
                self.pool_effects(false);
            }
        }
        let pile = self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
        self.fire_damage_chain(pile, true, true, hero);
    }

    /// C: objnam.c:wizterrainwish()
    fn wish_for_ice(&mut self, old: Terrain, melting: bool) {
        const ICED_POOL: u8 = 8;
        const ICED_MOAT: u8 = 16;
        let hero = self.hero.position;
        let bridge = self.level.put_under_drawbridge(&self.hero, DB_ICE);
        if !bridge {
            // What the ice will melt into.
            let melts_into = if old == Terrain::Room {
                ICED_POOL
            } else {
                ICED_MOAT
            };
            self.level
                .put_wished_terrain(&self.hero, Terrain::Ice, melts_into);
        }
        self.level.delete_engraving_at(hero.x, hero.y);
        if melting {
            self.start_melting_ice(hero, 0);
        }
        if bridge {
            self.tell_of_drawbridge("Ice");
        } else {
            let ice = capitalized(self.ice_description(hero));
            self.print_message(&format!("{ice}."));
        }
    }

    /// C: objnam.c:wizterrainwish()
    fn wish_for_door(&mut self, secret: bool, wish: TerrainWish) -> bool {
        let mut wish = wish;
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        let cell = self.level.wished_cell(&self.hero);
        let old = cell.terrain;
        let possible = matches!(old, Terrain::Door | Terrain::SecretDoor | Terrain::IronBars)
            || (old.is_wall() && old != Terrain::DrawbridgeWall);
        if !possible {
            let what = if secret { "Secret door" } else { "Door" };
            self.print_message(&format!("{what} requires door or wall location."));
            return false;
        }
        // Remember previous wall info.
        let wall = if old == Terrain::Door {
            0
        } else {
            cell.door_flags
        };
        if rogue {
            wish = TerrainWish {
                doorless: true,
                trapped: wish.trapped,
                ..Default::default()
            };
        }
        let mut flags = if wish.locked {
            D_LOCKED
        } else if wish.doorless || secret {
            D_NODOOR
        } else if wish.open {
            D_ISOPEN
        } else if wish.broken {
            D_BROKEN
        } else {
            D_CLOSED
        };
        // Open door states aren't eligible; being closed is implicit for
        // secret doors.
        let can_trap = flags & (D_LOCKED | D_CLOSED) != 0 || secret;
        if secret {
            flags |= wall & crate::display::WM_MASK;
        }
        if wish.trapped == 1 && can_trap {
            flags |= D_TRAPPED;
        }
        cell.terrain = if secret {
            Terrain::SecretDoor
        } else {
            Terrain::Door
        };
        cell.door_flags = flags;
        // The wall's look shares its bits with the state of the door.
        let has = |flag: u8| flags & flag != 0;
        let mut what = String::new();
        if has(D_TRAPPED) {
            what.push_str("trapped ");
        }
        if has(D_LOCKED) {
            what.push_str("locked ");
        }
        if secret {
            what.push_str("secret door");
        } else {
            for (flag, word) in [
                (D_CLOSED, "closed "),
                (D_ISOPEN, "open "),
                (D_BROKEN, "broken "),
            ] {
                what.push_str(if has(flag) { word } else { "" });
            }
            what.push_str(if flags & !D_TRAPPED == D_NODOOR {
                "doorless doorway"
            } else {
                "door"
            });
        }
        self.print_message(&format!("{}.", an_upper(&what)));
        true
    }

    /// C: objnam.c:wizterrainwish()
    fn wish_for_floor(&mut self, old: Terrain) -> bool {
        let hero = self.hero.position;
        let furniture = old.is_furniture();
        let removable = furniture && !matches!(old, Terrain::Stairs | Terrain::Ladder);
        if old == Terrain::Room
            || removable
            || old == Terrain::Ice
            || self.is_pool(hero.x, hero.y)
            || self.level.is_lava(hero.x, hero.y)
        {
            self.level.wished_cell(&self.hero).terrain = Terrain::Room;
            self.print_message("Room floor.");
            if furniture {
                self.level.count_level_features();
            }
            if let Some(trap) = self.level.trap_at(hero)
                && i32::from(self.level.traps[trap].kind) != MAGIC_PORTAL
            {
                self.delete_trap(trap);
            }
            true
        } else if self.level.put_under_drawbridge(&self.hero, DB_FLOOR) {
            self.tell_of_drawbridge("Floor");
            true
        } else {
            self.print_message("Room|floor|ground not allowed here.");
            false
        }
    }

    /// Adjusts the hero, who may have left, and the level to the terrain that
    /// replaced `old` at `at`.
    /// C: objnam.c:wizterrainwish()
    fn settle_wished_terrain(&mut self, at: Coord, old: Terrain) {
        let hero = self.hero.position;
        let (x, y) = (at.x, at.y);
        self.feel_or_update_location(x, y); // Map the spot.
        if self.hero.underwater && !self.is_pool(hero.x, hero.y) {
            self.hero.underwater = false; // Leave the water.
            self.redraw_screen();
        } else {
            if self.hero.trap_turns != 0
                && self.hero.trap_type == crate::dungeon::trap::HOLD_LAVA
                && !self.level.is_lava(hero.x, hero.y)
            {
                self.free_hero_from_trap(false);
            }
            self.recalculate_block_point(x, y);
        }
        // Fixups for replaced terrain.
        if matches!(old, Terrain::Fountain | Terrain::Sink) {
            self.level.count_level_features();
        }
        if !self.level.is_ice(x, y) {
            self.level_extras
                .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
        }
        // What tells a blessed fountain or disturbed grave tells which way a
        // wall or door runs.
        let runs = |terrain: Terrain| {
            terrain.is_wall()
                || matches!(
                    terrain,
                    Terrain::Fountain
                        | Terrain::Grave
                        | Terrain::IronBars
                        | Terrain::Door
                        | Terrain::SecretDoor
                )
        };
        let cell = self
            .level
            .cell_mut(at)
            .expect("the caller passes the hero's place, which is on the map");
        let keeps = matches!(
            cell.terrain,
            Terrain::Fountain | Terrain::Grave | Terrain::Door | Terrain::SecretDoor
        );
        if runs(old) && !keeps {
            cell.horizontal = false;
        }
        // Might have changed terrain from something that blocked levitation
        // and flying to something that doesn't.
        self.switch_terrain();
    }
}

impl Level {
    /// The hero's own place on the map.
    fn wished_cell(&mut self, hero: &Hero) -> &mut crate::dungeon::level::Cell {
        let hero = hero.position;
        self.cell_mut(hero).expect("the hero is on the map")
    }

    fn put_wished_terrain(&mut self, hero: &Hero, terrain: Terrain, flags: u8) {
        let cell = self.wished_cell(hero);
        cell.terrain = terrain;
        cell.door_flags = flags;
    }

    /// Whether the hero is at a drawbridge, under or in front of which terrain
    /// `under` now is. Says so as `name`.
    /// C: objnam.c:dbterrainmesg()
    fn put_under_drawbridge(&mut self, hero: &Hero, under: u8) -> bool {
        let cell = self.wished_cell(hero);
        let bridge = matches!(
            cell.terrain,
            Terrain::DrawbridgeUp | Terrain::DrawbridgeDown
        );
        if bridge {
            cell.door_flags = cell.door_flags & !DB_UNDER | under;
        }
        bridge
    }

    /// C: objnam.c:set_wallprop_from_str()
    fn set_wished_wall_property(&mut self, hero: &Hero, text: &[u8]) {
        let says = |words: [&str; 2]| {
            let text = String::from_utf8_lossy(text);
            words.iter().any(|word| text.contains(word))
        };
        let mut flags = 0;
        if says(["undiggable ", "nondiggable "]) {
            flags |= W_NONDIGGABLE;
        }
        if says(["unphaseable ", "nonpasswall "]) {
            flags |= W_NONPASSWALL;
        }
        self.wished_cell(hero).door_flags |= flags;
    }
}

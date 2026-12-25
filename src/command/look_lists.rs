// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pager.c and cmd.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Lists of the monsters, objects, traps and engravings that the map shows,
//! for the `/` command, and the `^` command.
//!
//! C: pager.c

use crate::command::CommandResult;
use crate::display::{glyph_is_invisible, glyph_is_map_symbol, glyph_is_monster, glyph_is_trap};
use crate::dungeon::level::{COLNO, ROWNO, Terrain};
use crate::game::{Game, Hero, Options};
use crate::interface::pick_position::{
    GPCOORDS_COMPASS, GPCOORDS_MAP, GPCOORDS_NONE, GPCOORDS_SCREEN, glyph_is_object,
    glyph_is_warning,
};
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::coord::Coord;
use nethack_data::tables::DEF_WARNSYMS;
use nethack_data::tables::ids::*;

/// How far from the hero is near.
/// C: BOLT_LIM
const NEAR: i16 = 8;

impl Game {
    /// Starts a list in `window` with a `title`.
    fn put_list_title(&mut self, window: WindowId, title: &str) {
        self.window.put_string(window, TextAttribute::NONE, title);
        self.window.put_string(window, TextAttribute::NONE, "    "); // Separator.
    }

    /// Puts `text` about what is at `at`, drawn as `glyph`, into a list, after
    /// `gap`; with `pad`, the place takes one more column.
    fn put_list_line(
        &mut self,
        window: WindowId,
        at: Coord,
        glyph: i32,
        pad: bool,
        gap: &str,
        text: &str,
    ) {
        let mode = self.options.list_coordinates();
        let mut place = self.hero.coordinate_description(at, mode);
        if pad {
            place.push(' ');
        }
        let place = match mode {
            GPCOORDS_SCREEN => place,
            GPCOORDS_MAP => format!("{place:>8}"),
            _ => format!("{place:>12}"),
        };
        let mut line = format!("{place}  {}{gap}", self.context.encode_glyph(glyph));
        // Guard against potential overflow.
        let room = crate::interface::message::BUFSZ - 1 - line.len();
        line.push_str(&text[..text.len().min(room)]);
        self.put_mixed(window, TextAttribute::NONE, &line);
    }

    /// Lists the monsters, or objects if not `monsters`, that the map shows, or
    /// only those `nearby`.
    /// C: pager.c:look_all()
    pub(super) fn list_shown_things(&mut self, nearby: bool, monsters: bool) {
        let window = self.window.create_window(WindowKind::Text);
        let what = if monsters { "monsters" } else { "objects" };
        let mut any = false;
        for at in self.hero.places_to_look_at(nearby) {
            let Coord { x, y } = at;
            let glyph = self.glyph_at(x, y);
            let text = if !monsters {
                glyph_is_object(glyph).then(|| self.look_at_object(x, y, glyph))
            } else if glyph_is_monster(glyph) {
                if self.hero.is_at(x, y) && self.hero.can_spot_self() {
                    Some(self.look_at_self())
                } else {
                    self.level
                        .monster_at_position(x, y)
                        .map(|monster| self.look_at_monster(monster, Coord { x, y }))
                }
            } else if glyph_is_invisible(glyph) {
                Some("remembered, unseen, creature".to_owned())
            } else if glyph_is_warning(glyph) {
                let warning = (glyph - GLYPH_WARNING_OFF) as usize;
                DEF_WARNSYMS[warning].explanation.map(str::to_owned)
            } else {
                None
            };
            let Some(text) = text else {
                continue;
            };
            if !any {
                let title = if nearby {
                    let hero = self.hero.position;
                    let mode = self.options.list_coordinates();
                    let near = if mode != GPCOORDS_COMPASS {
                        self.hero.coordinate_description(hero, mode)
                    } else if self.hero.can_spot_self() {
                        "you".to_owned()
                    } else {
                        "your position".to_owned()
                    };
                    format!(
                        "{} currently shown near {near}:",
                        capitalized(what.to_owned())
                    )
                } else {
                    format!("All {what} currently shown on the map:")
                };
                self.put_list_title(window, &title);
            }
            any = true;
            // Line up one-digit rows, as only this list does.
            let pad = self.options.list_coordinates() == GPCOORDS_MAP && y < 10;
            self.put_list_line(window, at, glyph, pad, "  ", &text);
        }
        if any {
            self.window.display_window(window, true);
        } else {
            let place = if nearby { "nearby" } else { "on the map" };
            self.print_message(&format!("No {what} are currently shown {place}."));
        }
        self.destroy_window(window);
    }

    /// The title of a list of `what` the hero has seen.
    fn remembered_title(nearby: bool, what: &str) -> String {
        if nearby {
            format!("Nearby seen or remembered {what}:")
        } else {
            format!("Seen or remembered {what} on this level:")
        }
    }

    /// Lists the traps that the hero knows of, or only those `nearby`.
    /// C: pager.c:look_traps()
    pub(super) fn list_shown_traps(&mut self, nearby: bool) {
        let window = self.window.create_window(WindowKind::Text);
        let mut any = false;
        let level = self.hero.level;
        let shifting = self.topology.is_water_plane(level) || self.topology.is_air_plane(level);
        for at in self.hero.places_to_look_at(nearby) {
            let Coord { x, y } = at;
            let mut glyph = self.glyph_at(x, y);
            let known = self
                .level
                .trap_at(at)
                .map(|trap| &self.level.traps[trap])
                .filter(|trap| trap.seen)
                .map(|trap| trap.kind);
            let text = if glyph_is_trap(glyph) {
                let kind = crate::display::glyph_map_symbol(glyph) - S_arrow_trap + 1;
                self.trap_description(kind as i32, Coord { x, y })
            } else if let Some(kind) =
                known.filter(|_| !shifting || self.display.vision.could_see(x, y))
            {
                let cover = self.context.encode_glyph(glyph);
                glyph = self
                    .topology
                    .map_symbol_glyph(&self.hero, S_arrow_trap + u32::from(kind) - 1);
                format!("{}, obscured by {cover}", self.trap_name(kind, false))
            } else {
                continue;
            };
            if !any {
                self.put_list_title(window, &Self::remembered_title(nearby, "traps"));
            }
            any = true;
            self.put_list_line(window, at, glyph, false, "  ", &text);
        }
        if any {
            self.window.display_window(window, true);
        } else {
            let place = if nearby { " nearby" } else { "" };
            self.print_message(&format!("No traps seen or remembered{place}."));
        }
        self.destroy_window(window);
    }

    /// Lists the engravings and headstones that the hero knows of, or only
    /// those `nearby`.
    /// C: pager.c:look_engrs()
    pub(super) fn list_shown_engravings(&mut self, nearby: bool) {
        let window = self.window.create_window(WindowKind::Text);
        let mut any = false;
        for at in self.hero.places_to_look_at(nearby) {
            let Coord { x, y } = at;
            let index = crate::dungeon::level::cell_index(x, y);
            let remembered = self.level.memory[index];
            // This won't find remembered engravings which aren't there any
            // more (or remembered traps, for look_traps()).
            let Some(engraving) = self
                .level
                .engraving_at(x, y)
                .filter(|_| remembered.seen_angles != 0)
            else {
                continue;
            };
            let headstone = remembered.last_seen_terrain == Terrain::Grave;
            let start = if headstone { " (grave" } else { " (engraving" };
            let mut text = start.to_owned();
            self.level
                .add_quoted_engraving(Coord { x, y }, &mut text, true);
            for (from, to) in if headstone {
                [("(grave with ", ""), ("(grave whose ", "")]
            } else {
                [("(engraving with ", ""), ("(engraving ", "engraving ")]
            } {
                text = text.replacen(from, to, 1);
            }
            let mut glyph = self.glyph_at(x, y);
            let shown = glyph_is_map_symbol(glyph)
                && [S_engroom, S_engrcorr, S_grave]
                    .contains(&crate::display::glyph_map_symbol(glyph));
            if !shown {
                // Engraving or grave covered by object(s).
                let cover = self.context.encode_glyph(glyph);
                text.push_str(&format!(", obscured by {cover}"));
                glyph = if headstone {
                    self.topology.map_symbol_glyph(&self.hero, S_grave)
                } else {
                    self.engraving_glyph(engraving)
                };
            }
            if !any {
                self.put_list_title(window, &Self::remembered_title(nearby, "engravings"));
            }
            any = true;
            self.put_list_line(window, at, glyph, false, " ", &text);
        }
        if any {
            self.window.display_window(window, true);
        } else {
            let place = if nearby { " nearby" } else { "" };
            self.print_message(&format!("No engravings seen or remembered{place}."));
        }
        self.destroy_window(window);
    }

    /// The `^` command.
    /// C: pager.c:doidtrap()
    pub(super) fn identify_trap_command(&mut self) -> CommandResult {
        if !self.get_direction(Some("^")) {
            return CommandResult::CANCEL;
        }
        let at = Coord {
            x: self.hero.position.x + self.hero.dx as i16,
            y: self.hero.position.y + self.hero.dy as i16,
        };
        // Check fake bear trap from confused gold detection.
        let glyph = self.glyph_at(at.x, at.y);
        if glyph_is_trap(glyph) {
            let kind = (crate::display::glyph_map_symbol(glyph) - S_arrow_trap + 1) as i32;
            if matches!(kind, BEAR_TRAP | TRAPPED_DOOR | TRAPPED_CHEST) {
                let chest = self.trapped_chest_at(kind, at.x, at.y);
                if chest || self.trapped_door_at(kind, at) {
                    let what = if chest { "chest" } else { "door" };
                    self.print_message(&format!("That is a trapped {what}."));
                    return CommandResult::OK; // Trap ID'd, but no time elapses.
                }
            }
        }
        let trap = self
            .level
            .trap_at(at)
            .map(|trap| (i32::from(self.level.traps[trap].kind), trap))
            .filter(|&(kind, trap)| {
                // If the hero is at the trap: only what is above or below.
                self.level.traps[trap].seen
                    && match self.hero.dz {
                        ..0 => !crate::dungeon::trap::is_hole(kind),
                        0 => true,
                        _ => kind != ROCKTRAP,
                    }
            });
        let Some((kind, trap)) = trap else {
            self.print_message("I can't see a trap there.");
            return CommandResult::OK;
        };
        let by_hero = self.level.traps[trap].made_by_hero;
        let name = an(&self.trap_name(kind as u8, false));
        let made = match kind {
            _ if !by_hero => "",
            // Trap doors & spiked pits can't be made by player, and should be
            // considered at least as much "set" as "dug" anyway.
            WEB => " woven by you",
            HOLE | PIT => " dug by you",
            _ => " set by you",
        };
        self.print_message(&format!("That is {name}{made}."));
        CommandResult::OK
    }

    /// The `#terrain` command.
    /// C: cmd.c:doterrain()
    pub(super) fn terrain_command(&mut self) -> CommandResult {
        use crate::action::detection::{TER_FULL, TER_MAP, TER_OBJ, TER_TRP};
        use crate::interface::window_helpers::{
            MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SELECTED, NO_COLOR, PICK_ONE,
        };
        // This used to be done each time vision was recalculated.
        self.note_level_features();
        let mut choices = vec![
            "known map without monsters, objects, and traps",
            "known map without monsters and objects",
            "known map without monsters",
        ];
        if self.flags.explore || self.options.wizard_mode {
            choices.push("full map without monsters, objects, and traps");
        }
        if self.options.wizard_mode {
            choices.push("internal levl[][].typ codes in base-36");
            choices.push("legend of base-36 levl[][].typ codes");
        }
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        for (i, text) in choices.into_iter().enumerate() {
            self.add_menu(
                window,
                crate::display::NO_GLYPH,
                0,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                if i == 0 {
                    MENU_ITEMFLAGS_SELECTED
                } else {
                    MENU_ITEMFLAGS_NONE
                },
                true,
            );
        }
        self.window.end_menu(window, Some("View which?"));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        let Some(picks) = picks else {
            return CommandResult::OK;
        };
        // Pick the preselected entry if none is, and the other one if two are.
        let which = match picks[..] {
            [] => 0,
            [first, second, ..] if first.line == 0 => second.line,
            [first, ..] => first.line,
        };
        match which {
            0 => self.reveal_terrain(TER_MAP),
            1 => self.reveal_terrain(TER_MAP | TER_TRP),
            2 => self.reveal_terrain(TER_MAP | TER_TRP | TER_OBJ),
            3 => self.reveal_terrain(TER_MAP | TER_FULL),
            4 => self.show_terrain_codes(),
            _ => self.show_terrain_code_legend(),
        }
        CommandResult::OK
    }
}

impl Options {
    /// How the lists tell of places.
    fn list_coordinates(&self) -> u8 {
        match self.instance_flags.position_coordinates as u8 {
            GPCOORDS_NONE => GPCOORDS_MAP,
            mode => mode,
        }
    }
}

impl Hero {
    /// The places on the map, row by row, or only those `nearby` the hero.
    /// C: pager.c:look_region_nearby()
    fn places_to_look_at(&self, nearby: bool) -> Vec<Coord> {
        let hero = self.position;
        let (most_x, most_y) = (COLNO as i16 - 1, ROWNO as i16 - 1);
        let (columns, rows) = if nearby {
            (
                (hero.x - NEAR).max(1)..=(hero.x + NEAR).min(most_x),
                (hero.y - NEAR).max(0)..=(hero.y + NEAR).min(most_y),
            )
        } else {
            (1..=most_x, 0..=most_y)
        };
        rows.flat_map(|y| columns.clone().map(move |x| Coord { x, y }))
            .collect()
    }
}

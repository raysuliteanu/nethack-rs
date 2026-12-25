// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from display.c and invent.c. The Git history
// records each change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Seeing what changed, redrawing the screen (`docrt()`) and flushing it
//! to the window port.
//! C: display.c
//! C: invent.c

use super::{
    APPEARANCE_FURNITURE, APPEARANCE_OBJECT, GLYPH_UNEXPLORED, GlyphInfo, NO_COLOR, NUL_GBUF,
    glyph_is_generic_object, glyph_is_trap,
};
use crate::display::Display;
use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain};
use crate::game::{Game, MonsterId};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

impl Game {
    /// Redraws every monster, then the hero.
    /// C: display.c:see_monsters()
    pub(crate) fn see_monsters(&mut self) {
        if self.context.defer_see_monsters {
            return;
        }
        if let Some(s) = self.hero.steed {
            self.monsters.get_mut(s).ever_seen = true;
        }
        if let Some(s) = self.hero.stuck_to {
            self.monsters.get_mut(s).ever_seen = true;
        }
        const MON_STILL_ARRIVING: i64 = 0x100;
        let mut new_warned_objects = 0;
        for m in self.monsters.monster_chain(self.level.monsters) {
            let monster_info = self.monsters.get(m);
            // A vault guard parked off the map.
            let parked = monster_info.is_guard && monster_info.position.x == 0;
            if monster_info.hit_points < 1 || parked || monster_info.state & MON_STILL_ARRIVING != 0
            {
                continue;
            }
            let (x, y, worm, data) = (
                monster_info.position.x,
                monster_info.position.y,
                monster_info.worm_number,
                monster_info.species,
            );
            self.update_location(x, y);
            if worm != 0 {
                self.see_worm_segments(m);
            }
            let p = self.hero.properties[WARN_OF_MON];
            if (p.intrinsic != 0 || !p.extrinsic.is_empty())
                && self
                    .context
                    .action
                    .warning_type
                    .object
                    .intersects(self.catalog.monster_types[data.index()].flags2)
            {
                new_warned_objects += 1;
            }
        }
        if new_warned_objects != self.context.warned_monster_count {
            self.warning_blade_glows(new_warned_objects);
            self.context.warned_monster_count = new_warned_objects;
        }
        if self.hero.steed.is_none() {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.update_location(hero_x, hero_y);
        }
    }

    /// Blocks or unblocks sight at an invisible mimic posing as something
    /// that blocks it, as See_invisible changes.
    /// C: display.c:mimic_light_blocking()
    /// C macro: monst.h:is_lightblocker_mappear()
    fn mimic_light_blocking(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let blocker = (m.appearance_kind() == APPEARANCE_OBJECT
            && m.appearance == BOULDER.0 as u32)
            || (m.appearance_kind() == APPEARANCE_FURNITURE
                && (m.appearance == S_hcdoor
                    || m.appearance == S_vcdoor
                    || m.appearance < S_ndoor
                    || m.appearance == S_tree));
        if m.invisible && blocker {
            let (x, y) = (m.position.x, m.position.y);
            if self.hero.see_invisible() {
                self.display.block_point(x, y);
            } else {
                self.display.unblock_point(x, y);
            }
        }
    }

    /// C: display.c:set_mimic_blocking()
    pub(crate) fn set_mimic_blocking(&mut self) {
        for m in self.monsters.monster_chain(self.level.monsters) {
            if self.monsters.get(m).hit_points > 0 {
                self.mimic_light_blocking(m);
            }
        }
    }

    /// Redraws every spot with a floor object on top, as hallucination
    /// starts or stops.
    /// C: display.c:see_objects()
    pub(crate) fn see_objects(&mut self) {
        for o in self.objects.object_chain(self.level.floor_objects) {
            let item = self.objects.get(o);
            let (x, y) = (item.position.x, item.position.y);
            if self.level.visible_object_at(x, y) == Some(o) {
                self.update_location(x, y);
            }
        }
        self.update_inventory();
    }

    /// Looks closely at the top object of each pile near the hero, and
    /// redraws one shown as a generic object.
    /// C: display.c:see_nearby_objects()
    pub(crate) fn see_nearby_objects(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let r = if self.hero.xray_range > 2 {
            self.hero.xray_range as i16
        } else {
            2
        };
        let near_distance = i32::from(r * r) * 2 - i32::from(r);
        for near_y in y - r..=y + r {
            for near_x in x - r..=x + r {
                if !crate::dungeon::level::is_on_map(near_x, near_y) {
                    continue;
                }
                let Some(object) = self.level.visible_object_at(near_x, near_y) else {
                    continue;
                };
                if self.objects.get(object).description_known {
                    continue;
                }
                if !self.display.vision.can_see_location(near_x, near_y)
                    || self.hero.distance_to(near_x, near_y) > near_distance
                {
                    continue;
                }
                self.observe_object(object);
                let glyph =
                    self.level.memory[crate::dungeon::level::cell_index(near_x, near_y)].glyph;
                if glyph_is_generic_object(glyph) {
                    self.update_location_forced(near_x, near_y);
                }
            }
        }
    }

    /// Redraws the traps shown, as hallucination starts or stops.
    /// C: display.c:see_traps()
    pub(crate) fn see_traps(&mut self) {
        for i in 0..self.level.traps.len() {
            let p = self.level.traps[i].position;
            if glyph_is_trap(
                self.display.glyph_buffer.borrow().rows[p.y as usize][p.x as usize].glyph,
            ) {
                self.update_location(p.x, p.y);
            }
        }
    }

    /// C: display.c:curs_on_u()
    pub(crate) fn cursor_on_hero(&mut self) {
        self.flush_screen(true);
    }

    /// The `^R` command.
    /// C: display.c:doredraw()
    pub(crate) fn redraw_command(&mut self) -> crate::command::CommandResult {
        self.redraw_screen();
        crate::command::CommandResult::OK
    }

    /// Redraws the whole map from memory, then what the hero now sees.
    /// C: display.c:docrt()
    pub fn redraw_screen(&mut self) {
        self.redraw_screen_with_flags(DOCRT_RECALC);
    }

    /// [`Game::redraw_screen`] with C's `docrt*` flags.
    /// C: display.c:docrt_flags()
    pub(crate) fn redraw_screen_with_flags(&mut self, refresh_flags: u32) {
        let map_only = refresh_flags & DOCRT_MAP_ONLY != 0;
        let redraw_only = refresh_flags & DOCRT_REFRESH != 0;
        let no_clearing = refresh_flags & DOCRT_NOCLS != 0;
        if self.hero.position.x == 0 || self.program.state.redrawing {
            return;
        }
        self.program.state.redrawing = true;
        if redraw_only {
            self.redraw_map(false);
        } else if self.hero.swallowed {
            self.swallowed(true);
        } else if self.underwater() && !self.topology.is_named(self.hero.level, "water") {
            self.under_water(1);
        } else if self.hero.buried {
            self.under_ground(1);
        } else {
            self.recalculate_vision(2);
            if !no_clearing {
                self.clear_screen();
            }
            for x in 1..COLNO as i16 {
                for y in 0..ROWNO as i16 {
                    let glyph = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
                    self.show_glyph(x, y, glyph);
                }
            }
            self.recalculate_vision(0);
            self.see_monsters();
        }
        if !map_only {
            self.update_inventory();
            self.display.state.redraw_status = true;
        }
        self.program.state.redrawing = false;
    }

    /// Resends the map the glyph buffer holds to the window port.
    /// C: display.c:redraw_map()
    pub(crate) fn redraw_map(&mut self, cursor_on_u: bool) {
        if self.hero.position.x == 0
            || self.program.suppress_map_output(&self.level_generation)
            || self.hero.previous_level != self.hero.level
        {
            return;
        }
        for y in 0..ROWNO as i16 {
            for x in 1..COLNO as i16 {
                let (background, frame_color) = self.background_glyph_and_frame_color(x, y);
                self.print_buffered_glyph(x, y, background, frame_color);
            }
        }
        self.flush_screen(cursor_on_u);
    }

    /// Redoes the remembered dark floor and corridors after the
    /// `dark_room` option changes.
    /// C: display.c:reglyph_darkroom()
    pub(crate) fn reglyph_dark_room(&mut self) {
        use crate::display::symbols::{SYM_NOTHING, SYM_OFF_X};
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let position = Coord { x, y };
                let index = crate::dungeon::level::cell_index(x, y);
                let was_lit = self.level.was_lit_at(position);
                let can_see = self.display.vision.can_see_location(x, y);
                let seen_angles = self.level.seen_angles_at(position);
                let terrain = self
                    .level
                    .cell(position)
                    .expect("the loops stay on the map")
                    .terrain;
                let mut glyph = self.level.memory[index].glyph;
                if !self.flags.dark_room {
                    if glyph == self.topology.map_symbol_glyph(&self.hero, S_corr) && was_lit {
                        glyph = self.topology.map_symbol_glyph(&self.hero, S_litcorr);
                    }
                } else if glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr) && !can_see
                {
                    glyph = self.topology.map_symbol_glyph(&self.hero, S_corr);
                }
                if !self.flags.dark_room || !self.options.instance_flags.wc_color || rogue {
                    if glyph == self.topology.map_symbol_glyph(&self.hero, S_darkroom) {
                        glyph = if was_lit {
                            self.topology.map_symbol_glyph(&self.hero, S_room)
                        } else {
                            GLYPH_NOTHING_OFF
                        };
                    }
                } else if (glyph == self.topology.map_symbol_glyph(&self.hero, S_room)
                    && seen_angles != 0
                    && was_lit
                    && !can_see)
                    || (glyph == GLYPH_NOTHING_OFF
                        && terrain == Terrain::Room
                        && seen_angles != 0
                        && !can_see)
                {
                    glyph = self.topology.map_symbol_glyph(&self.hero, S_darkroom);
                }
                self.level.memory[index].glyph = glyph;
            }
        }
        let s = &mut self.display.symbols.shown_symbols;
        s[S_darkroom as usize] = if self.flags.dark_room && self.options.instance_flags.wc_color {
            s[S_room as usize]
        } else {
            s[SYM_NOTHING + SYM_OFF_X]
        };
    }

    /// [`Game::update_location`], then marks the spot changed even if its glyph is
    /// the same.
    /// C: display.c:newsym_force()
    pub(crate) fn update_location_forced(&mut self, x: i16, y: i16) {
        self.update_location(x, y);
        let mut g = self.display.glyph_buffer.borrow_mut();
        g.rows[y as usize][x as usize].changed = true;
        if g.start[y as usize] > x {
            g.start[y as usize] = x;
        }
        if g.stop[y as usize] < x {
            g.stop[y as usize] = x;
        }
    }

    /// Resends columns `start..=stop` of row `y` of the glyph buffer to
    /// the window port, for a port that erased them.
    /// C: display.c:row_refresh()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn resend_row(&mut self, start: i16, stop: i16, y: i16) {
        let corner = self.display.glyph_buffer.borrow().rows[0][0];
        let force = corner.tty_char != NUL_GBUF.tty_char
            || corner.glyph_map.color != NUL_GBUF.glyph_map.color
            || corner.glyph_map.glyph_flags != NUL_GBUF.glyph_map.glyph_flags;
        for x in start..=stop {
            let glyph = self.display.glyph_buffer.borrow().rows[y as usize][x as usize].glyph;
            let (background, frame_color) = self.background_glyph_and_frame_color(x, y);
            if force || glyph != GLYPH_UNEXPLORED || frame_color != NO_COLOR {
                self.print_buffered_glyph(x, y, background, frame_color);
            }
        }
    }

    /// Sends what the glyph buffer has at (`x`, `y`) to the map window.
    /// C macro: display.c:Glyphinfo_at()
    fn print_buffered_glyph(&mut self, x: i16, y: i16, background: i32, frame_color: u8) {
        let entry = self.display.glyph_buffer.borrow().rows[y as usize][x as usize];
        let glyph = GlyphInfo {
            glyph: entry.glyph,
            tty_char: entry.tty_char,
            glyph_map: entry.glyph_map,
        };
        let background = self.glyph_info(x, y, background, 0);
        let window = self.interface.windows.map;
        self.window
            .print_glyph(window, x, y, &glyph, &background, frame_color);
    }

    /// Clears the screen and the glyph buffer.
    /// C: display.c:cls()
    pub(crate) fn clear_screen(&mut self) {
        if self.display.statics.clearing_screen {
            return;
        }
        self.display.statics.clearing_screen = true;
        let win_message = self.interface.windows.message;
        self.window.display_window(win_message, false);
        self.display.state.redraw_status = true;
        let win_map = self.interface.windows.map;
        self.window.clear_window(win_map);
        self.display.clear_glyph_buffer();
        self.display.statics.clearing_screen = false;
    }

    /// Sends the changed glyphs to the map window, row by row, then puts
    /// the cursor on the hero (with `cursor_on_u`), after redrawing the
    /// status lines if they changed. C's `-1` (toggling a delay of all
    /// flushing) is [`Display::toggle_delay_flushing`].
    /// C: display.c:flush_screen()
    /// C macro: display.c:reset_glyph_bbox()
    pub(crate) fn flush_screen(&mut self, cursor_on_u: bool) {
        if self.program.suppress_map_output(&self.level_generation)
            || self.display.statics.delay_flushing
            || self.display.flushing
        {
            return;
        }
        self.display.flushing = true;
        self.tell_port_settings();
        if self.display.state.update_status || self.display.state.redraw_status {
            self.update_status_lines();
        } else if self.display.state.update_status_time {
            self.update_time_status();
        }
        let win_map = self.interface.windows.map;
        for y in 0..ROWNO {
            let (start, stop) = {
                let buffer = self.display.glyph_buffer.borrow();
                (buffer.start[y], buffer.stop[y])
            };
            let mut x = start;
            while x <= stop {
                let (background, frame_color) = self.background_glyph_and_frame_color(x, y as i16);
                let changed = self.display.glyph_buffer.borrow().rows[y][x as usize].changed;
                if changed || frame_color != NO_COLOR {
                    self.print_buffered_glyph(x, y as i16, background, frame_color);
                    self.display.glyph_buffer.borrow_mut().rows[y][x as usize].changed = false;
                }
                x += 1;
            }
        }
        let mut buffer = self.display.glyph_buffer.borrow_mut();
        buffer.start = [COLNO as i16 - 1; ROWNO];
        buffer.stop = [0; ROWNO];
        drop(buffer);
        if cursor_on_u {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.window.set_cursor(win_map, hero_x, hero_y);
        }
        self.window.display_window(win_map, false);
        self.display.flushing = false;
    }

    /// Toggles holding back all flushing, and flushes when that ends.
    /// C: display.c:flush_screen()
    pub(crate) fn flush_screen_postpone(&mut self) {
        if self.program.suppress_map_output(&self.level_generation) {
            return;
        }
        self.display.toggle_delay_flushing();
        if !self.display.statics.delay_flushing {
            self.flush_screen(true);
        }
    }

    /// The glyph shown at (`x`, `y`).
    /// C: display.c:glyph_at()
    pub(crate) fn glyph_at(&self, x: i16, y: i16) -> i32 {
        if x < 0 || y < 0 || x >= COLNO as i16 || y >= ROWNO as i16 {
            return self.topology.map_symbol_glyph(&self.hero, S_room);
        }
        self.display.glyph_buffer.borrow().rows[y as usize][x as usize].glyph
    }

    /// The background glyph a graphical port may draw under (`x`, `y`)
    /// (with the `use_background_glyph` option), and the frame color.
    /// C: display.c:get_bkglyph_and_framecolor()
    fn background_glyph_and_frame_color(&self, x: i16, y: i16) -> (i32, u8) {
        let mut temporary_background = GLYPH_UNEXPLORED;
        let position = Coord { x, y };
        if self.options.instance_flags.use_background_glyph
            && self.level.seen_angles_at(position) != 0
            && self.display.glyph_buffer.borrow().rows[y as usize][x as usize].glyph
                != GLYPH_UNEXPLORED
        {
            let terrain = self
                .level
                .cell(position)
                .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked")
                .terrain;
            let was_lit = self.level.was_lit_at(position);
            let mut index = match terrain {
                Terrain::SecretCorridor | Terrain::Stone => {
                    if self.level.arboreal {
                        S_tree
                    } else {
                        S_stone
                    }
                }
                Terrain::Room => S_room,
                Terrain::Corridor => {
                    if was_lit || self.flags.lit_corridor {
                        S_litcorr
                    } else {
                        S_corr
                    }
                }
                Terrain::Ice => S_ice,
                Terrain::Air => S_air,
                Terrain::Cloud => S_cloud,
                Terrain::Pool | Terrain::Moat => S_pool,
                Terrain::Water => S_water,
                Terrain::LavaPool => S_lava,
                Terrain::LavaWall => S_lavawall,
                _ => S_room,
            };
            if !self.display.vision.can_see_location(x, y) && (!was_lit || self.flags.dark_room) {
                if terrain == Terrain::Corridor && index == S_litcorr {
                    index = S_corr;
                } else if index == S_room {
                    index = if self.flags.dark_room && self.options.instance_flags.wc_color {
                        self.topology.dark_room_symbol(&self.hero)
                    } else {
                        S_stone
                    };
                }
            }
            if index != S_room {
                temporary_background = self.topology.map_symbol_glyph(&self.hero, index);
            }
        }
        let frame_color = self
            .interface
            .position_picker
            .map_frame_color
            .filter(|_| self.options.instance_flags.bgcolors && self.map_position_valid(x, y));
        (temporary_background, frame_color.unwrap_or(NO_COLOR))
    }

    /// Tells the window port to update the permanent inventory, once the
    /// game is under way.
    /// C: invent.c:update_inventory()
    pub(crate) fn update_inventory(&mut self) {
        if !self.program.state.in_move_loop
            || self.program.suppress_map_output(&self.level_generation)
        {
            return;
        }
        let save_suppress_price = self.options.instance_flags.suppress_price;
        self.options.instance_flags.suppress_price = 0;
        self.window.update_inventory();
        self.options.instance_flags.suppress_price = save_suppress_price;
    }
}

impl Level {
    /// Forgets seeing (`x1`, `y1`) from (`x0`, `y0`), as when a vault
    /// guard's corridor goes away.
    /// C: display.c:unset_seenv()
    pub(crate) fn unset_seen_angles(&mut self, x0: i16, y0: i16, x1: i16, y1: i16) {
        let (dx, dy) = (x1 - x0, y0 - y1);
        let position = Coord { x: x1, y: y1 };
        let angles = crate::display::vision::SEENV_MATRIX[(dy + 1) as usize][(dx + 1) as usize];
        let seen_angles = self.seen_angles_at(position);
        self.set_seen_angles(position, seen_angles & !angles);
    }
}

impl Display {
    /// Toggles holding back all flushing.
    /// C: display.c:flush_screen()
    fn toggle_delay_flushing(&mut self) {
        self.statics.delay_flushing = !self.statics.delay_flushing;
    }
}

/// Flags of `redraw_screen_with()`.
/// C: enum docrt_flags_bits
const DOCRT_RECALC: u32 = 0;
const DOCRT_MAP_ONLY: u32 = 1;
pub(crate) const DOCRT_REFRESH: u32 = 2;
const DOCRT_NOCLS: u32 = 4;

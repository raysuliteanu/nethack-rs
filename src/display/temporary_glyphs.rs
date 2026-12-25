// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from display.c. The Git history records each
// change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// NetHack may be freely redistributed.  See license for details.

//! Temporary glyphs (`tmp_at()`), shield effects and flashes, and the
//! engulfed and underwater views.
//! C: display.c

use super::{
    BACKTRACK, DISP_ALL, DISP_ALWAYS, DISP_BEAM, DISP_CHANGE, DISP_END, DISP_FLASH, DISP_FREEMEM,
    DISP_TETHER, GLYPH_UNEXPLORED, TMP_AT_MAX_GLYPHS, TemporaryGlyph, zap_direction_glyph,
};
use crate::display::Display;
use crate::end_of_game::game_panic;
use crate::game::{Game, Hero};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Game {
    /// Flashes the magic shield at (`x`, `y`), if the hero sees it.
    /// C: display.c:shieldeff()
    pub(crate) fn shield_effect(&mut self, x: i16, y: i16) {
        const SHIELD_STATIC: [u32; 7] = [S_ss1, S_ss2, S_ss3, S_ss2, S_ss1, S_ss2, S_ss4];
        if !self.flags.sparkle {
            return;
        }
        if self.display.vision.can_see_location(x, y) {
            // C's array holds the sequence three times.
            for &s in SHIELD_STATIC.repeat(3).iter() {
                let g = self.topology.map_symbol_glyph(&self.hero, s);
                self.show_glyph(x, y, g);
                self.flush_screen(true);
                self.window.delay_output();
            }
            self.update_location(x, y);
        }
    }

    /// Temporarily shows glyphs: `x` is a `DISP_*` control (`y` then a
    /// glyph, or for `DISP_END` maybe `BACKTRACK`), or a position to show
    /// the current effect's glyph at. Like C, the glyph passes through
    /// the coordinate type.
    /// C: display.c:tmp_at()
    pub fn temporary_glyph_at(&mut self, x: i16, y: i16) {
        match x {
            DISP_BEAM | DISP_ALL | DISP_TETHER | DISP_FLASH | DISP_ALWAYS => {
                self.display.statics.temporary_glyphs.push(TemporaryGlyph {
                    saved: Vec::new(),
                    shown_on_map: Vec::new(),
                    style: x,
                    glyph: i32::from(y),
                });
                self.flush_screen(false);
                return;
            }
            DISP_FREEMEM => {
                self.display.statics.temporary_glyphs.clear();
                return;
            }
            _ => {}
        }
        let Some(temporary) = self.display.statics.temporary_glyphs.last().cloned() else {
            game_panic("tmp_at: tglyph not initialized");
        };
        match x {
            DISP_CHANGE => {
                self.display.current_temporary_glyph().glyph = i32::from(y);
            }
            DISP_END => {
                if temporary.style == DISP_BEAM || temporary.style == DISP_ALL {
                    for c in &temporary.saved {
                        self.update_location(c.x, c.y);
                    }
                } else if temporary.style == DISP_TETHER {
                    let mut saved = temporary.saved.clone();
                    let mut shown = temporary.shown_on_map.clone();
                    if y == BACKTRACK && saved.len() > 1 {
                        for i in (1..saved.len()).rev() {
                            if shown[i] {
                                self.update_location(saved[i].x, saved[i].y);
                                shown[i] = false;
                            }
                            if self
                                .display
                                .vision
                                .can_see_location(saved[i - 1].x, saved[i - 1].y)
                            {
                                shown[i - 1] = true;
                                self.show_glyph(saved[i - 1].x, saved[i - 1].y, temporary.glyph);
                                self.flush_screen(false);
                                self.window.delay_output();
                            }
                        }
                        saved.truncate(1);
                    }
                    for (c, &was_shown) in saved.iter().zip(&shown) {
                        if was_shown {
                            self.update_location(c.x, c.y);
                        }
                    }
                } else if let Some(c) = temporary.saved.first()
                    && temporary.shown_on_map[0]
                {
                    self.update_location(c.x, c.y);
                }
                self.display.statics.temporary_glyphs.pop();
            }
            _ => {
                if !crate::dungeon::level::is_on_map(x, y) {
                    return;
                }
                let style = temporary.style;
                let mut suppress_show = false;
                if style == DISP_BEAM || style == DISP_ALL {
                    if temporary.saved.len() >= TMP_AT_MAX_GLYPHS {
                        return;
                    }
                    if style != DISP_ALL && !self.display.vision.can_see_location(x, y) {
                        return;
                    }
                    // C never reads a beam's `shown_on_map`.
                    let t = self.display.current_temporary_glyph();
                    t.saved.push(Coord { x, y });
                    t.shown_on_map.push(false);
                } else if style == DISP_TETHER {
                    if temporary.saved.len() >= TMP_AT_MAX_GLYPHS {
                        return;
                    }
                    if let Some(&p) = temporary.saved.last() {
                        let previous_shown = self.display.vision.can_see_location(p.x, p.y);
                        if previous_shown {
                            let g = self.hero.tether_glyph(p);
                            self.show_glyph(p.x, p.y, g);
                        } else {
                            suppress_show = true;
                        }
                        *self
                            .display
                            .current_temporary_glyph()
                            .shown_on_map
                            .last_mut()
                            .expect(
                                "saved and shown_on_map grow together, and saved has a position",
                            ) = previous_shown;
                    }
                    let shown = self.display.vision.can_see_location(x, y);
                    if !shown {
                        suppress_show = true;
                    }
                    let t = self.display.current_temporary_glyph();
                    t.saved.push(Coord { x, y });
                    t.shown_on_map.push(shown);
                } else {
                    if let Some(&p) = temporary.saved.first() {
                        self.update_location(p.x, p.y);
                        let t = self.display.current_temporary_glyph();
                        t.saved.clear();
                        t.shown_on_map.clear();
                    }
                    if !self.display.vision.can_see_location(x, y) && style != DISP_ALWAYS {
                        return;
                    }
                    let t = self.display.current_temporary_glyph();
                    t.saved.clear();
                    t.saved.push(Coord { x, y });
                    t.shown_on_map.clear();
                    t.shown_on_map.push(true);
                }
                if !suppress_show {
                    let glyph = self.display.current_temporary_glyph().glyph;
                    self.show_glyph(x, y, glyph);
                }
                self.flush_screen(false);
            }
        }
    }

    /// Flashes glyph `temporary` at (`x`, `y`) `repeats` times, ending with what the
    /// hero remembers there.
    /// C: display.c:flash_glyph_at()
    pub(crate) fn flash_glyph_at(&mut self, x: i16, y: i16, temporary: i32, repeats: i32) {
        let glyph = [
            temporary,
            if self.level.hero_memory {
                self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph
            } else {
                self.back_to_glyph(x, y)
            },
        ];
        for i in 0..repeats * 2 {
            self.show_glyph(x, y, glyph[(i % 2) as usize]);
            self.flush_screen(true);
            self.window.delay_output();
        }
    }

    /// Shows the engulfed hero inside the engulfer; `first` redraws the
    /// whole screen.
    /// C: display.c:swallowed()
    pub(crate) fn swallowed(&mut self, first: bool) {
        if first {
            self.clear_screen();
            self.update_status_lines();
        } else {
            let last = self.display.statics.swallow_last;
            for y in last.y - 1..=last.y + 1 {
                for x in last.x - 1..=last.x + 1 {
                    if crate::dungeon::level::is_on_map(x, y) {
                        self.show_glyph(x, y, GLYPH_UNEXPLORED);
                    }
                }
            }
        }
        let stuck = self
            .hero
            .stuck_to
            .expect("a swallowed hero has an engulfer");
        let swallower =
            self.catalog.monster_types[self.monsters.get(stuck).species.index()].species_index_of();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let left_ok = crate::dungeon::level::is_on_map(hero_x - 1, hero_y);
        let right_ok = crate::dungeon::level::is_on_map(hero_x + 1, hero_y);
        if crate::dungeon::level::is_on_map(hero_x, hero_y - 1) {
            if left_ok {
                let g = self
                    .hero
                    .swallow_to_glyph(&mut self.rng, swallower, S_sw_tl);
                self.show_glyph(hero_x - 1, hero_y - 1, g);
            }
            let g = self
                .hero
                .swallow_to_glyph(&mut self.rng, swallower, S_sw_tc);
            self.show_glyph(hero_x, hero_y - 1, g);
            if right_ok {
                let g = self
                    .hero
                    .swallow_to_glyph(&mut self.rng, swallower, S_sw_tr);
                self.show_glyph(hero_x + 1, hero_y - 1, g);
            }
        }
        if left_ok {
            let g = self
                .hero
                .swallow_to_glyph(&mut self.rng, swallower, S_sw_ml);
            self.show_glyph(hero_x - 1, hero_y, g);
        }
        self.display_self();
        if right_ok {
            let g = self
                .hero
                .swallow_to_glyph(&mut self.rng, swallower, S_sw_mr);
            self.show_glyph(hero_x + 1, hero_y, g);
        }
        if crate::dungeon::level::is_on_map(hero_x, hero_y + 1) {
            if left_ok {
                let g = self
                    .hero
                    .swallow_to_glyph(&mut self.rng, swallower, S_sw_bl);
                self.show_glyph(hero_x - 1, hero_y + 1, g);
            }
            let g = self
                .hero
                .swallow_to_glyph(&mut self.rng, swallower, S_sw_bc);
            self.show_glyph(hero_x, hero_y + 1, g);
            if right_ok {
                let g = self
                    .hero
                    .swallow_to_glyph(&mut self.rng, swallower, S_sw_br);
                self.show_glyph(hero_x + 1, hero_y + 1, g);
            }
        }
        self.display.statics.swallow_last = Coord {
            x: hero_x,
            y: hero_y,
        };
    }

    /// Shows only the water next to a hero who is under water: `mode` 1
    /// redraws the screen, 2 delays that to the next call.
    /// C: display.c:under_water()
    pub(crate) fn under_water(&mut self, mode: i32) {
        if self.topology.is_named(self.hero.level, "water") || self.hero.swallowed {
            return;
        }
        if mode == 1 || self.display.statics.water_delay {
            self.clear_screen();
            self.display.statics.water_delay = false;
        } else if mode == 2 {
            self.display.statics.water_delay = true;
            return;
        } else {
            let last = self.display.statics.water_last;
            for y in last.y - 1..=last.y + 1 {
                for x in last.x - 1..=last.x + 1 {
                    if crate::dungeon::level::is_on_map(x, y) {
                        self.show_glyph(x, y, GLYPH_UNEXPLORED);
                    }
                }
            }
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if crate::dungeon::level::is_on_map(x, y)
                    && (self.is_pool(x, y) || self.level.is_lava(x, y) || self.level.is_ice(x, y))
                {
                    if self.hero.blind() && !self.hero.is_at(x, y) {
                        self.show_glyph(x, y, GLYPH_UNEXPLORED);
                    } else {
                        self.update_location(x, y);
                    }
                }
            }
        }
        self.display.statics.water_last = Coord {
            x: hero_x,
            y: hero_y,
        };
    }

    /// Shows only a buried hero: `mode` 1 redraws the screen, 2 delays
    /// that to the next call.
    /// C: display.c:under_ground()
    pub(crate) fn under_ground(&mut self, mode: i32) {
        if self.hero.swallowed {
            return;
        }
        if mode == 1 || self.display.statics.ground_delay {
            self.clear_screen();
            self.display.statics.ground_delay = false;
        } else if mode == 2 {
            self.display.statics.ground_delay = true;
        } else {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.update_location(hero_x, hero_y);
        }
    }
}

impl Display {
    /// The innermost `temporary_glyph_at()` effect.
    fn current_temporary_glyph(&mut self) -> &mut TemporaryGlyph {
        self.statics
            .temporary_glyphs
            .last_mut()
            .expect("temporary_glyph_at() checked that an effect is in progress")
    }
}

impl Hero {
    /// The tether glyph at `at`, pointing at the hero.
    /// C: display.c:tether_glyph()
    fn tether_glyph(&self, at: Coord) -> i32 {
        let Coord { x, y } = at;
        let target_dx = i32::from(self.position.x - x);
        let target_dy = i32::from(self.position.y - y);
        zap_direction_glyph(target_dx.signum(), target_dy.signum(), 2)
    }

    /// The glyph of part `symbol` (`S_sw_tl` ..) of monster `species`'s
    /// stomach.
    /// C: display.c:swallow_to_glyph()
    fn swallow_to_glyph(&self, rng: &mut GameRng, species: Species, symbol: u32) -> i32 {
        let m_3 = i32::from(self.what_monster(rng, species).0) << 3;
        let symbol = if (S_sw_tl..=S_sw_br).contains(&symbol) {
            symbol
        } else {
            S_sw_br
        };
        (m_3 | (symbol - S_sw_tl) as i32) + GLYPH_SWALLOW_OFF
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from display.c, region.c and engrave.c. The
// Git history records each change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What the hero sees, senses or remembers at a location: the
//! remembered background, traps, objects and monsters, and
//! `update_location()` (`newsym()`).
//! C: display.c
//! C: region.c
//! C: engrave.c

use super::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT, DETECTED,
    GLYPH_INVISIBLE, GLYPH_UNEXPLORED, PHYSICALLY_SEEN, detected_monster_glyph,
    glyph_is_generic_object, glyph_is_invisible, glyph_is_map_symbol, glyph_species,
    map_symbol_terrain, monster_glyph, object_glyph, pet_glyph, warning_to_glyph,
};
use crate::display::random_object_glyph;
use crate::dungeon::level::Level;
use crate::dungeon::level::{ROWNO, Terrain};
use crate::end_of_game::game_panic;
use crate::game::{Game, MonsterId, ObjectId};
use crate::level_generation::LevelGeneration;
use crate::monster::MonsterStore;
use crate::object::ObjectStore;
use crate::program::Program;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Game {
    /// Remembers terrain the hero cannot see as magic mapping shows it:
    /// unlit floor and corridors stay dark.
    /// C: display.c:magic_map_background()
    pub(crate) fn magic_map_background(&mut self, x: i16, y: i16, show: bool) {
        let mut glyph = self.back_to_glyph(x, y);
        let position = Coord { x, y };
        let terrain = self
            .level
            .cell(position)
            .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked")
            .terrain;
        if !self.display.vision.can_see_location(x, y) && !self.level.was_lit_at(position) {
            if terrain == Terrain::Room
                && glyph == self.topology.map_symbol_glyph(&self.hero, S_room)
            {
                glyph = if self.flags.dark_room && self.options.instance_flags.wc_color {
                    self.topology
                        .map_symbol_glyph(&self.hero, self.topology.dark_room_symbol(&self.hero))
                } else {
                    GLYPH_NOTHING_OFF
                };
            } else if terrain == Terrain::Corridor
                && glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr)
            {
                glyph = self.topology.map_symbol_glyph(&self.hero, S_corr);
            }
        }
        let index = crate::dungeon::level::cell_index(x, y);
        let remembered = self.level.memory[index].glyph;
        if self.level.hero_memory
            && (remembered == GLYPH_UNEXPLORED || glyph_is_map_symbol(remembered))
        {
            self.level.memory[index].glyph = glyph;
        }
        if show {
            self.show_glyph(x, y, glyph);
        }
        self.update_last_seen_terrain(Coord { x, y });
    }

    /// Remembers and maybe shows the terrain at (`x`, `y`).
    /// C: display.c:map_background()
    pub(crate) fn map_background(&mut self, x: i16, y: i16, show: bool) {
        let glyph = self.back_to_glyph(x, y);
        self.level.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers and maybe shows trap `trap`.
    /// C: display.c:map_trap()
    pub(crate) fn map_trap(&mut self, trap: usize, show: bool) {
        let t = &self.level.traps[trap];
        let (x, y) = (t.position.x, t.position.y);
        let glyph = self
            .topology
            .map_symbol_glyph(&self.hero, S_arrow_trap + u32::from(t.kind) - 1);
        self.level.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// The glyph for engraving `engraving`.
    /// C macro: engrave.h:engraving_to_defsym()
    pub(crate) fn engraving_glyph(&self, engraving: usize) -> i32 {
        let shown_engraving = &self.level.engravings[engraving];
        let terrain = self
            .level
            .terrain_at(shown_engraving.position.x, shown_engraving.position.y);
        self.topology.map_symbol_glyph(
            &self.hero,
            if terrain == Terrain::Corridor {
                S_engrcorr
            } else {
                S_engroom
            },
        )
    }

    /// Remembers and maybe shows engraving `engraving`.
    /// C: display.c:map_engraving()
    pub(crate) fn map_engraving(&mut self, engraving: usize, show: bool) {
        let glyph = self.engraving_glyph(engraving);
        let shown_engraving = &self.level.engravings[engraving];
        let (x, y) = (shown_engraving.position.x, shown_engraving.position.y);
        self.level.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers and maybe shows object `object`, which the hero looks at
    /// closely if it is near and still unidentified by appearance. A
    /// hallucinating hero remembers a statue as a random object.
    /// C: display.c:map_object()
    pub(crate) fn map_object(&mut self, object: ObjectId, show: bool) {
        let (x, y, object_type) = {
            let o = self.objects.get(object);
            (o.position.x, o.position.y, o.kind)
        };
        let mut glyph = self.object_to_glyph(object);
        if glyph_is_generic_object(glyph)
            && self.display.vision.can_see_location(x, y)
            && !self.hero.hallucination()
        {
            let r = if self.hero.xray_range > 2 {
                self.hero.xray_range
            } else {
                2
            };
            let near_distance = (r * r) * 2 - r;
            if self.hero.distance_to(x, y) <= near_distance {
                self.observe_object(object);
                glyph = self.object_to_glyph(object);
            }
        }
        if self.level.hero_memory {
            let remembered = if self.hero.hallucination() && object_type == STATUE {
                random_object_glyph(&mut self.rng)
            } else {
                glyph
            };
            self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph = remembered;
        }
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers an unseen monster at (`x`, `y`) (not the hero's spot).
    /// C: display.c:map_invisible()
    pub(crate) fn map_invisible(&mut self, x: i16, y: i16) {
        if !self.hero.is_at(x, y) {
            self.level.remember_glyph(x, y, GLYPH_INVISIBLE);
            self.show_glyph(x, y, GLYPH_INVISIBLE);
        }
    }

    /// Forgets a remembered unseen monster at (`x`, `y`), if any.
    /// C: display.c:unmap_invisible()
    pub(crate) fn unmap_invisible(&mut self, x: i16, y: i16) -> bool {
        if crate::dungeon::level::is_on_map(x, y)
            && glyph_is_invisible(self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph)
        {
            self.unmap_object(x, y);
            self.update_location(x, y);
            return true;
        }
        false
    }

    /// Forgets what the hero remembered at (`x`, `y`) above the terrain,
    /// keeping a known trap or engraving.
    /// C: display.c:unmap_object()
    pub(crate) fn unmap_object(&mut self, x: i16, y: i16) {
        if !self.level.hero_memory {
            return;
        }
        let position = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        if let Some(t) = self.level.trap_at(position)
            && self.level.traps[t].seen
            && !self.covers_objects(x, y)
        {
            self.map_trap(t, false);
        } else if self.level.seen_angles_at(position) != 0 {
            if self.level.spot_shows_engravings(Coord { x, y })
                && let Some(e) = self.level.engraving_at(x, y)
                && !self.covers_objects(x, y)
            {
                if self.display.vision.can_see_location(x, y) {
                    self.level.engravings[e].revealed = true;
                }
                self.map_engraving(e, false);
            } else {
                self.map_background(x, y, false);
            }
            let terrain = self
                .level
                .cell(position)
                .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked")
                .terrain;
            if !self.level.was_lit_at(position)
                && self.level.memory[index].glyph
                    == self.topology.map_symbol_glyph(&self.hero, S_room)
                && terrain == Terrain::Room
            {
                self.level.memory[index].glyph =
                    self.topology.map_symbol_glyph(&self.hero, S_stone);
            }
        } else {
            self.level.memory[index].glyph = self.topology.map_symbol_glyph(&self.hero, S_stone);
        }
    }

    /// Remembers (and with `show`, shows) the top thing at (`x`, `y`): an
    /// object, a seen trap, a revealed engraving, else the terrain.
    /// C: display.c:map_location()
    /// C: region.c:show_region()
    pub(crate) fn map_location(&mut self, x: i16, y: i16, show: bool) {
        let position = Coord { x, y };
        if let Some(object) = self.level.visible_object_at(x, y)
            && !self.covers_objects(x, y)
        {
            self.map_object(object, show);
        } else if let Some(t) = self.level.trap_at(position)
            && self.level.traps[t].seen
            && !self.covers_objects(x, y)
        {
            self.map_trap(t, show);
        } else if self.level.spot_shows_engravings(Coord { x, y })
            && let Some(e) = self.level.engraving_at(x, y)
            && self.level.engravings[e].revealed
            && !self.covers_objects(x, y)
        {
            self.map_engraving(e, show);
        } else {
            self.map_background(x, y, show);
        }
        self.update_last_seen_terrain(Coord { x, y });
        if show
            && !self.hero.blind()
            && let Some(r) = self.level.visible_region_at(x, y)
        {
            let glyph = self.level.regions[r].glyph;
            self.show_glyph(x, y, glyph);
        }
    }

    /// The monster type that the map shows at `at`, if any.
    pub(crate) fn species_shown_at(&self, at: Coord) -> Option<Species> {
        let Coord { x, y } = at;
        glyph_species(self.glyph_at(x, y))
    }

    /// Shows monster `monster` where it is, seen or not.
    /// C macro: display.h:mon_to_glyph()
    pub(crate) fn show_monster_as_is(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let glyph = self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF);
        self.show_glyph(x, y, glyph);
    }

    /// Shows `monster_glyph` on the monster layer, forgetting a remembered
    /// unseen monster there.
    /// C: display.c:show_mon_or_warn()
    fn show_monster_or_warning(&mut self, x: i16, y: i16, monster_glyph: i32) {
        if glyph_is_invisible(self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph) {
            self.unmap_object(x, y);
            if self.display.vision.can_see_location(x, y)
                && let Some(o) = self.level.visible_object_at(x, y)
            {
                self.map_object(o, false);
            }
        }
        self.show_glyph(x, y, monster_glyph);
    }

    /// Shows monster `monster` at (`x`, `y`) (a long worm's tail when
    /// `worm_tail`), seen (`PHYSICALLY_SEEN`) or detected (`DETECTED`), or
    /// what a mimic poses as.
    /// C: display.c:display_monster()
    fn display_monster(
        &mut self,
        x: i16,
        y: i16,
        monster: MonsterId,
        sight_flags: i32,
        worm_tail: bool,
    ) {
        let m = self.monsters.get(monster).clone();
        let is_mimicking = m.appearance_kind() != APPEARANCE_NOTHING;
        let p = self.hero.properties[PROT_FROM_SHAPE_CHANGERS];
        let sensed = is_mimicking
            && (p.intrinsic != 0 || !p.extrinsic.is_empty() || self.senses_monster(monster));
        if is_mimicking && sight_flags == PHYSICALLY_SEEN {
            match m.appearance_kind() {
                APPEARANCE_FURNITURE => {
                    let symbol = m.appearance;
                    let glyph = self.topology.map_symbol_glyph(&self.hero, symbol);
                    let index = crate::dungeon::level::cell_index(x, y);
                    self.level.memory[index].glyph = glyph;
                    if !sensed {
                        self.show_glyph(x, y, glyph);
                        self.level.memory[index].last_seen_terrain = map_symbol_terrain(symbol);
                    }
                }
                APPEARANCE_OBJECT => {
                    // Make a fake object to send to map_object(); it has no
                    // class, and no object has id 0.
                    let species = m
                        .extensions
                        .as_ref()
                        .map_or(i32::from(NON_PM.0), |e| e.corpse_species);
                    let fake = self.objects.insert(crate::object::Object {
                        position: nethack_data::support::coord::Coord { x, y },
                        kind: ObjectTypeId(m.appearance as i16),
                        corpse_species: if species == i32::from(NON_PM.0) {
                            i32::from(PM_TENGU.0)
                        } else {
                            species // Might be mimicking a corpse or statue.
                        },
                        ..Default::default()
                    });
                    self.map_object(fake, !sensed);
                    self.objects.remove(fake);
                }
                APPEARANCE_MONSTER => {
                    let species = self
                        .hero
                        .what_monster(&mut self.rng, Species(m.appearance as i16));
                    self.show_glyph(x, y, monster_glyph(species, m.female));
                }
                _ => {
                    // Should not happen; shown as the monster.
                    let glyph =
                        self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF);
                    self.show_glyph(x, y, glyph);
                }
            }
        }
        if !is_mimicking || sensed {
            let count = if m.tameness != 0 && !self.hero.hallucination() {
                if worm_tail {
                    pet_glyph(PM_LONG_WORM_TAIL, m.female)
                } else {
                    self.monster_glyph_at(monster, GLYPH_PET_MALE_OFF, GLYPH_PET_FEM_OFF)
                }
            } else if sight_flags == DETECTED {
                if worm_tail {
                    let t = self.hero.what_monster(&mut self.rng, PM_LONG_WORM_TAIL);
                    detected_monster_glyph(t, m.female)
                } else {
                    self.monster_glyph_at(monster, GLYPH_DETECT_MALE_OFF, GLYPH_DETECT_FEM_OFF)
                }
            } else if worm_tail {
                let t = self.hero.what_monster(&mut self.rng, PM_LONG_WORM_TAIL);
                monster_glyph(t, m.female)
            } else {
                self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF)
            };
            self.show_monster_or_warning(x, y, count);
            self.monsters.get_mut(monster).ever_seen = true;
        }
    }

    /// Shows the warning symbol for monster `monster` (not for a worm's tail).
    /// C: display.c:display_warning()
    fn display_warning(&mut self, monster: MonsterId) {
        let (x, y) = {
            let m = self.monsters.get(monster);
            (m.position.x, m.position.y)
        };
        let glyph = if self.monster_warning(monster) {
            let warning_level = if self.hero.hallucination() {
                self.rng
                    .below_on_display_rng(crate::display::symbols::WARNCOUNT as i32 - 1)
                    + 1
            } else {
                self.warning_of(monster)
            };
            warning_to_glyph(warning_level)
        } else if self.match_warn_of_monster(monster) {
            self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF)
        } else {
            unreachable!(
                "display_warning did not match warning type?: both callers check monster_warning() first"
            );
        };
        self.show_monster_or_warning(x, y, glyph);
    }

    /// How strongly the hero is warned of monster `monster`.
    /// C: display.c:warning_of()
    pub(crate) fn warning_of(&self, monster: MonsterId) -> i32 {
        if self.monster_warning(monster) {
            let tmp = i32::from(self.monsters.get(monster).level) / 4;
            tmp.min(crate::display::symbols::WARNCOUNT as i32 - 1)
        } else {
            0
        }
    }

    /// Whether monster `monster` (or a remembered unseen one) shows through a
    /// gas cloud at (`monster_x`, `monster_y`).
    /// C: display.c:mon_overrides_region()
    fn monster_overrides_region(
        &self,
        monster: Option<MonsterId>,
        monster_x: i16,
        monster_y: i16,
    ) -> bool {
        if self.hero.swallowed && (monster.is_none() || monster != self.hero.stuck_to) {
            return false;
        }
        if let Some(m) = monster {
            let monster_info = self.monsters.get(m);
            if monster_x == monster_info.position.x
                && monster_y == monster_info.position.y
                && (self.senses_monster(m) || self.monster_warning(m))
            {
                return true;
            }
            let r = self.hero.xray_range.max(1);
            if !self.hero.blind()
                && self.monsters.monster_visible(&self.hero, m)
                && monster_info.appearance_kind() != APPEARANCE_FURNITURE
                && monster_info.appearance_kind() != APPEARANCE_OBJECT
                && self.hero.distance_to(monster_x, monster_y) <= r * (r + 1)
            {
                return true;
            }
        }
        glyph_is_invisible(
            self.level.memory[crate::dungeon::level::cell_index(monster_x, monster_y)].glyph,
        )
    }

    /// Redraws (`x`, `y`) by touch if the hero is blind, else by sight.
    /// C: display.c:feel_newsym()
    pub(crate) fn feel_or_update_location(&mut self, x: i16, y: i16) {
        if self.hero.blind() {
            self.feel_location(x, y);
        } else {
            self.update_location(x, y);
        }
    }

    /// Updates the hero's memory of (`x`, `y`) by touch, for a blind hero
    /// next to it.
    /// C: display.c:feel_location()
    /// C: display.c:set_seenv()
    /// C: engrave.c:engr_can_be_felt()
    pub(crate) fn feel_location(&mut self, x: i16, y: i16) {
        if self.program.suppress_map_output(&self.level_generation)
            || !crate::dungeon::level::is_on_map(x, y)
        {
            return;
        }
        let position = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        if glyph_is_invisible(self.level.memory[index].glyph)
            && self.level.monster_at_position(x, y).is_some()
        {
            return;
        }
        if self.underwater()
            && !self.topology.is_named(self.hero.level, "water")
            && !(self.is_pool(x, y) || self.level.is_lava(x, y))
            && !self.level.is_ice(x, y)
        {
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let angles = crate::display::vision::SEENV_MATRIX[((hero_y - y).signum() + 1) as usize]
            [((x - hero_x).signum() + 1) as usize];
        let seen_angles = self.level.seen_angles_at(position);
        self.level.set_seen_angles(position, seen_angles | angles);

        let cell = *self
            .level
            .cell(position)
            .expect("feel_location() returned above for a position off the map");
        if !self.can_reach_floor(false) {
            // Levitating: walls, closed doors and boulders can be felt,
            // and whether the hero is in a room, doorway or corridor.
            use crate::dungeon::level::{D_CLOSED, D_LOCKED};
            if cell.terrain.is_obstructed()
                || (cell.terrain == Terrain::Door && cell.door_flags & (D_LOCKED | D_CLOSED) != 0)
            {
                self.map_background(x, y, true);
            } else if let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y)
            {
                self.map_object(boulder, true);
            } else if cell.terrain == Terrain::Door {
                self.map_background(x, y, true);
            } else if cell.terrain.is_room() || cell.terrain.is_pool_type() {
                let glyph = self.level.memory[index].glyph;
                let mut do_room_glyph = false;
                if glyph == object_glyph(BOULDER) || glyph_is_invisible(glyph) {
                    if cell.terrain != Terrain::Room && self.level.seen_angles_at(position) != 0 {
                        self.map_background(x, y, true);
                    } else {
                        do_room_glyph = true;
                    }
                } else if glyph >= self.topology.map_symbol_glyph(&self.hero, S_stone)
                    && glyph < self.topology.map_symbol_glyph(&self.hero, S_darkroom)
                {
                    do_room_glyph = true;
                }
                if do_room_glyph {
                    let g = if self.flags.dark_room
                        && self.options.instance_flags.wc_color
                        && !self.topology.is_named(self.hero.level, "rogue")
                    {
                        self.topology.map_symbol_glyph(&self.hero, S_darkroom)
                    } else if self.level.was_lit_at(position) {
                        self.topology.map_symbol_glyph(&self.hero, S_room)
                    } else {
                        self.topology.map_symbol_glyph(&self.hero, S_stone)
                    };
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                }
            } else {
                // Hallways: felt, never as lit unless remembered so.
                self.map_background(x, y, true);
                let glyph = self.level.memory[index].glyph;
                if cell.terrain == Terrain::Corridor
                    && glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr)
                    && !self.level.was_lit_at(position)
                {
                    let g = self.topology.map_symbol_glyph(&self.hero, S_corr);
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                } else if cell.terrain == Terrain::Room
                    && self.flags.dark_room
                    && self.options.instance_flags.wc_color
                    && glyph == self.topology.map_symbol_glyph(&self.hero, S_room)
                {
                    let g = self.topology.map_symbol_glyph(&self.hero, S_darkroom);
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                }
            }
        } else {
            if let Some(e) = self.level.engraving_at(x, y) {
                use crate::action::engrave::{BURN, ENGRAVE, HEADSTONE};
                let kind = self.level.engravings[e].kind;
                if kind == ENGRAVE || kind == HEADSTONE || kind == BURN {
                    self.level.engravings[e].revealed = true;
                }
            }
            self.map_location(x, y, true);
            if self.hero_extras.worn.ball.is_some() {
                // A ball or chain is only felt if it is first on the object
                // location list. Otherwise, we need to clear the felt bit --
                // something has been dropped on the ball/chain. If the bit is
                // not cleared, then when the ball/chain is moved it will drop
                // the wrong glyph.
                let top = self.level.objects_at[index];
                use crate::hero::ball_and_chain::{BC_BALL, BC_CHAIN};
                for (object, bit) in [
                    (self.hero_extras.worn.chain, BC_CHAIN),
                    (self.hero_extras.worn.ball, BC_BALL),
                ] {
                    if object.is_some() && object == top {
                        self.hero.ball_and_chain_felt |= bit;
                    } else {
                        self.hero.ball_and_chain_felt &= !bit;
                    }
                }
            }
            let glyph = self.level.memory[index].glyph;
            let was_lit = self.level.was_lit_at(position);
            if cell.terrain == Terrain::Room
                && glyph == self.topology.map_symbol_glyph(&self.hero, S_room)
                && (!was_lit || (self.flags.dark_room && self.options.instance_flags.wc_color))
            {
                let symbol = if self.flags.dark_room {
                    S_darkroom
                } else {
                    S_stone
                };
                let g = self.topology.map_symbol_glyph(&self.hero, symbol);
                self.level.memory[index].glyph = g;
                self.show_glyph(x, y, g);
            } else if cell.terrain == Terrain::Corridor
                && glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr)
                && !was_lit
            {
                let g = self.topology.map_symbol_glyph(&self.hero, S_corr);
                self.level.memory[index].glyph = g;
                self.show_glyph(x, y, g);
            }
        }
        if !self.hero.is_at(x, y)
            && let Some(m) = self.level.monster_at_position(x, y)
            && self.senses_monster(m)
        {
            let sight = if self.telepathy_senses_monster(m) || self.match_warn_of_monster(m) {
                PHYSICALLY_SEEN
            } else {
                DETECTED
            };
            let tail = self.monsters.is_worm_tail(m, x, y);
            self.display_monster(x, y, m, sight, tail);
        }
    }

    /// Redraws map position (`x`, `y`) from what the hero sees, senses or
    /// remembers there.
    /// C: display.c:newsym()
    /// C: region.c:show_region()
    pub fn update_location(&mut self, x: i16, y: i16) {
        if self.program.suppress_map_output(&self.level_generation) {
            return;
        }
        if !crate::dungeon::level::is_on_map(x, y) {
            let problem = format!("newsym: attempting screen update for <{x},{y}>");
            // Misuse of column 0 is less severe.
            if !(x == 0 && (0..ROWNO as i16).contains(&y)) {
                game_panic(&problem);
            }
            self.impossible(&problem);
            return;
        }
        if self.hero.swallowed {
            if self.hero.is_at(x, y) {
                self.display_self();
            }
            return;
        }
        if self.underwater()
            && !self.topology.is_named(self.hero.level, "water")
            && (!(self.is_pool(x, y) || self.level.is_lava(x, y) || self.level.is_ice(x, y))
                || self.hero.distance_to(x, y) > 2)
        {
            return;
        }
        let position = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        if self.display.vision.can_see_location(x, y) {
            let region = self.level.visible_region_at(x, y);
            let lit = self
                .level
                .cell(position)
                .expect("update_location() returned above for a position off the map")
                .lit;
            self.level.set_was_lit(position, lit);
            let monster = self.level.monster_at_position(x, y);
            let worm_tail = monster.is_some_and(|m| self.monsters.is_worm_tail(m, x, y));
            if let Some(e) = self.level.engraving_at(x, y) {
                self.level.engravings[e].revealed = true;
            }
            if let Some(r) = region {
                let terrain = self
                    .level
                    .cell(position)
                    .expect("update_location() returned above for a position off the map")
                    .terrain;
                let visible = self.level.regions[r].visible;
                if (terrain >= Terrain::Door
                    || (visible && (self.is_pool(x, y) || self.level.is_lava(x, y))))
                    && !self.monster_overrides_region(monster, x, y)
                {
                    let glyph = self.level.regions[r].glyph;
                    self.show_glyph(x, y, glyph);
                    return;
                }
            }
            if self.hero.is_at(x, y) {
                let see_self = self.hero.can_spot_self();
                self.map_location(x, y, !see_self);
                if see_self {
                    self.display_self();
                }
            } else {
                let see_it = monster.is_some_and(|m| {
                    self.monsters.monster_visible(&self.hero, m)
                        || (!worm_tail
                            && (self.telepathy_senses_monster(m) || self.match_warn_of_monster(m)))
                });
                if let Some(m) = monster
                    && (see_it || (!worm_tail && self.hero.detect_monsters()))
                {
                    if self.monsters.get(m).trapped
                        && let Some(t) = self.level.trap_at(position)
                    {
                        let trap_type = self.level.traps[t].kind;
                        if trap_type == BEAR_TRAP as u8
                            || trap_type == PIT as u8
                            || trap_type == SPIKED_PIT as u8
                            || trap_type == WEB as u8
                        {
                            self.level.traps[t].seen = true;
                        }
                    }
                    self.map_location(x, y, false);
                    let sight = if see_it { PHYSICALLY_SEEN } else { DETECTED };
                    self.display_monster(x, y, m, sight, worm_tail);
                } else if let Some(m) = monster
                    && self.monster_warning(m)
                    && !worm_tail
                {
                    self.display_warning(m);
                } else if glyph_is_invisible(self.level.memory[index].glyph) {
                    self.map_invisible(x, y);
                } else {
                    self.map_location(x, y, true);
                }
            }
        } else if self.hero.is_at(x, y) {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.feel_location(hero_x, hero_y);
            if self.hero.can_spot_self() {
                self.display_self();
            }
        } else if let Some(m) = self.level.monster_at_position(x, y)
            && {
                let see_it = self.telepathy_senses_monster(m)
                    || self.match_warn_of_monster(m)
                    || (self.see_with_infrared(m) && self.monsters.monster_visible(&self.hero, m));
                see_it || (self.hero.detect_monsters() && !self.monsters.is_worm_tail(m, x, y))
            }
        {
            let see_it = self.telepathy_senses_monster(m)
                || self.match_warn_of_monster(m)
                || (self.see_with_infrared(m) && self.monsters.monster_visible(&self.hero, m));
            let tail = self.monsters.is_worm_tail(m, x, y);
            self.display_monster(x, y, m, if see_it { 0 } else { DETECTED }, tail);
        } else if let Some(m) = self.level.monster_at_position(x, y)
            && self.monster_warning(m)
            && !self.monsters.is_worm_tail(m, x, y)
        {
            self.display_warning(m);
        } else {
            // The hero remembers lit floor and corridors that are out of
            // sight as dark if they were not lit when last seen.
            let glyph = self.level.memory[index].glyph;
            let terrain = self
                .level
                .cell(position)
                .expect("update_location() returned above for a position off the map")
                .terrain;
            let was_lit = self.level.was_lit_at(position);
            let darken = if self.topology.is_named(self.hero.level, "rogue") {
                if glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr)
                    && terrain == Terrain::Corridor
                {
                    Some(S_corr)
                } else if glyph == self.topology.map_symbol_glyph(&self.hero, S_room)
                    && terrain == Terrain::Room
                    && !was_lit
                {
                    Some(S_stone)
                } else {
                    None
                }
            } else if !was_lit || (self.flags.dark_room && self.options.instance_flags.wc_color) {
                if glyph == self.topology.map_symbol_glyph(&self.hero, S_litcorr)
                    && terrain == Terrain::Corridor
                {
                    Some(S_corr)
                } else if glyph == self.topology.map_symbol_glyph(&self.hero, S_room)
                    && terrain == Terrain::Room
                {
                    Some(self.topology.dark_room_symbol(&self.hero))
                } else {
                    None
                }
            } else {
                None
            };
            match darken {
                Some(symbol) => {
                    let g = self.topology.map_symbol_glyph(&self.hero, symbol);
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                }
                None => self.show_glyph(x, y, glyph),
            }
        }
    }
}

impl Program {
    /// No map output while a level is made or a game is saved or restored.
    /// C: display.c:suppress_map_output()
    pub(crate) fn suppress_map_output(&self, level_generation: &LevelGeneration) -> bool {
        level_generation.making_level
            || self.state.saving
            || self.state.restoring != crate::game::Restoring::No
    }
}

impl Level {
    /// The first object of type `object_type` at (`x`, `y`).
    pub(crate) fn object_kind_id_at(
        &self,
        objects: &ObjectStore,
        object_type: ObjectTypeId,
        x: i16,
        y: i16,
    ) -> Option<ObjectId> {
        objects
            .next_here_chain(self.visible_object_at(x, y))
            .into_iter()
            .find(|&id| objects.get(id).kind == object_type)
    }
}

impl MonsterStore {
    /// Monster `monster` shows at (`x`, `y`) by a tail segment, not its
    /// head.
    /// C macro: display.c:is_worm_tail()
    fn is_worm_tail(&self, monster: MonsterId, x: i16, y: i16) -> bool {
        let m = self.get(monster);
        x != m.position.x || y != m.position.y
    }
}

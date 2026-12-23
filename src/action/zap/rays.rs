// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from zap.c, dig.c, mthrowu.c and muse.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2012.
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (C) 1990 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! Rays and bolts: digging beams, flashes, bounces, reflection and what a
//! ray does to the floor it crosses.
//! C: zap.c
//! C: dig.c
//! C: mthrowu.c
//! C: muse.c

use super::{
    D_BROKEN, D_NODOOR, ZT_ACID, ZT_COLD, ZT_DEATH, ZT_FIRE, ZT_LIGHTNING, ZT_POISON_GAS,
    zap_position,
};
use crate::display::{DISP_BEAM, DISP_END};
use crate::dungeon::level::{Coord, Terrain};
use crate::game::Game;
use crate::object::names::body_parts::HEAD;
use crate::tables::ids::*;

/// What rays are called: wands', spells', breath.
/// C: flash_types[]
pub(crate) const FLASH_TYPES: [&str; 30] = [
    "magic missile",
    "bolt of fire",
    "bolt of cold",
    "sleep ray",
    "death ray",
    "bolt of lightning",
    "",
    "",
    "",
    "",
    "magic missile",
    "fireball",
    "cone of cold",
    "sleep ray",
    "finger of death",
    "bolt of lightning",
    "",
    "",
    "",
    "",
    "blast of missiles",
    "blast of fire",
    "blast of frost",
    "blast of sleep gas",
    "blast of disintegration",
    "blast of lightning",
    "blast of poison gas",
    "blast of acid",
    "",
    "",
];

/// C: hallublasts[]
const HALLUBLASTS: [&str; 96] = [
    "asteroids",
    "beads",
    "bubbles",
    "butterflies",
    "champagne",
    "chaos",
    "coins",
    "cotton candy",
    "crumbs",
    "dark matter",
    "darkness",
    "data",
    "dust specks",
    "emoticons",
    "emotions",
    "entropy",
    "flowers",
    "foam",
    "fog",
    "gamma rays",
    "gelatin",
    "gemstones",
    "ghosts",
    "glass shards",
    "glitter",
    "good vibes",
    "gravel",
    "gravity",
    "gravy",
    "grawlixes",
    "holy light",
    "hornets",
    "hot air",
    "hyphens",
    "hypnosis",
    "infrared",
    "insects",
    "jargon",
    "laser beams",
    "leaves",
    "lightening",
    "logic gates",
    "magma",
    "marbles",
    "mathematics",
    "megabytes",
    "metal shavings",
    "metapatterns",
    "meteors",
    "mist",
    "mud",
    "music",
    "nanites",
    "needles",
    "noise",
    "nostalgia",
    "oil",
    "paint",
    "photons",
    "pixels",
    "plasma",
    "polarity",
    "powder",
    "powerups",
    "prismatic light",
    "pure logic",
    "purple",
    "radio waves",
    "rainbows",
    "rock music",
    "rocket fuel",
    "rope",
    "sadness",
    "salt",
    "sand",
    "scrolls",
    "sludge",
    "smileys",
    "snowflakes",
    "sparkles",
    "specularity",
    "spores",
    "stars",
    "steam",
    "tetrahedrons",
    "text",
    "the past",
    "tornadoes",
    "toxic waste",
    "ultraviolet light",
    "viruses",
    "water",
    "waveforms",
    "wind",
    "X-rays",
    "zorkmids",
];

impl Game {
    /// The hero digs with magic, in the direction chosen.
    /// C: dig.c:zap_dig()
    pub(super) fn zap_dig(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let hero_level = self.hero.level;
        if self.hero.swallowed {
            let engulfer = self.hero.stuck_to.expect("what swallowed the hero");
            let t = self.monster_type_of(engulfer);
            if !t.is_whirly() {
                if t.digests() {
                    let whose =
                        crate::object::names::grammar::possessive(&self.monster_name(engulfer));
                    let stomach =
                        self.monster_body_part(engulfer, crate::object::names::body_parts::STOMACH);
                    self.you(&format!("pierce {whose} {stomach} wall!"));
                }
                let unique = t.generation_flags & G_UNIQ != 0;
                let m = self.monsters.get_mut(engulfer);
                m.hit_points = if unique {
                    (m.hit_points + 1) / 2
                } else {
                    1 // Almost dead.
                };
                self.expel_hero(engulfer, !t.digests());
            }
            return;
        }
        if self.hero.dz != 0 {
            let planes = self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water");
            if planes || self.underwater() {
                return;
            }
            let stairs = self.stairway_at(hero_x, hero_y);
            if self.hero.dz > 0 && stairs.is_none() {
                self.watchman_sees_digging(None, hero_x, hero_y, true);
                self.dig_hole(false, true, self.hero.position);
                return;
            }
            let ceiling = self.ceiling(hero_x, hero_y);
            if let Some(s) = stairs {
                let what = if self.level.stairs[s].is_ladder {
                    "ladder"
                } else {
                    "stairs"
                };
                self.print_message_the(&format!(
                    "beam bounces off the {what} and hits the {ceiling}."
                ));
            }
            self.you(&format!("loosen a rock from the {ceiling}."));
            let head = self.body_part(HEAD);
            self.print_message(&format!("It falls on your {head}!"));
            self.rock_falls();
            return;
        }
        let from_pit = self.hero.trap_turns != 0
            && self.hero.trap_type == crate::dungeon::trap::TT_PIT
            && self.trap_at(self.hero.position).is_some();
        let maze_dig = self.level.is_maze && !self.topology.is_named(hero_level, "earth");
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let (mut x, mut y) = (hero_x + dx, hero_y + dy);
        let mut shop_damage = None;
        let mut dig_depth = self.rng.range(18, 8);
        let glyph = self.map_symbol_glyph(S_digbeam);
        self.temporary_glyph_at(DISP_BEAM, glyph as i16);
        loop {
            dig_depth -= 1;
            if dig_depth < 0 || !crate::dungeon::level::is_on_map(x, y) {
                break;
            }
            let at = Coord { x, y };
            let terrain = self.terrain_at(x, y);
            self.temporary_glyph_at(x, y);
            self.window.delay_output();
            if from_pit {
                // We are already in a pit if this is true.
                if self.zap_would_join_pits(at) {
                    self.zap_digs_from_pit(at); // Limited to the adjacent location only.
                    return;
                }
                x += dx;
                y += dy;
                continue;
            }
            let in_shop = self.shop_room_at(x, y) != 0;
            let dug = |g: &mut Game, terrain: Terrain| {
                let cell = g.level.cell_mut(at).expect("on the map");
                cell.terrain = terrain;
                cell.door_flags = D_NODOOR;
            };
            if self.closed_door(x, y) || terrain == Terrain::SecretDoor {
                if in_shop {
                    self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                    shop_damage = Some("destroy");
                }
                if terrain != Terrain::SecretDoor && self.vision.can_see_location(x, y) {
                    self.print_message_the("door is razed!");
                }
                self.level.cell_mut(at).expect("on the map").terrain = Terrain::Door;
                self.watchman_sees_digging(None, x, y, true);
                dug(self, Terrain::Door);
                self.recalculate_block_point(x, y);
                dig_depth -= 2;
                if maze_dig {
                    break;
                }
            } else if maze_dig {
                let (new, safe) = if terrain.is_wall() {
                    (Terrain::Room, "wall glows then fades.")
                } else if terrain == Terrain::Tree {
                    (Terrain::Room, "tree shudders but is unharmed.")
                } else if matches!(terrain, Terrain::Stone | Terrain::SecretCorridor) {
                    (Terrain::Corridor, "rock glows then fades.")
                } else {
                    x += dx;
                    y += dy;
                    continue;
                };
                const W_NONDIGGABLE: u8 = 0x08;
                let flags = self.level.cell(at).expect("on the map").door_flags;
                if flags & W_NONDIGGABLE == 0 {
                    if terrain.is_wall() && in_shop {
                        self.add_damage(x, y, crate::action::digging::SHOP_WALL_COST);
                        shop_damage = shop_damage.or(Some("dig into"));
                    }
                    dug(self, new);
                    self.unblock_point(x, y);
                } else if !self.blind() {
                    self.print_message_the(safe);
                }
                break;
            } else if terrain.is_obstructed() {
                if !self.may_dig(x, y) {
                    break;
                }
                if terrain.is_wall() {
                    if in_shop {
                        self.add_damage(x, y, crate::action::digging::SHOP_WALL_COST);
                        shop_damage = shop_damage.or(Some("dig into"));
                    }
                    self.watchman_sees_digging(None, x, y, true);
                    if self.level.is_cavernous && !self.level.in_town(at) {
                        dug(self, Terrain::Corridor);
                    } else {
                        dug(self, Terrain::Door);
                    }
                    dig_depth -= 2;
                } else if terrain == Terrain::Tree {
                    dug(self, Terrain::Room);
                    dig_depth -= 2;
                } else {
                    dug(self, Terrain::Corridor);
                    dig_depth -= 1;
                }
                self.unblock_point(x, y);
            }
            x += dx;
            y += dy;
        }
        self.temporary_glyph_at(DISP_END, 0);
        if let Some(how) = shop_damage {
            self.pay_for_damage(how, false);
        }
    }

    /// What a ray of type `beam_type` is called.
    /// C: zap.c:flash_str()
    pub(crate) fn flash_text(&mut self, beam_type: i32) -> String {
        if self.hallucination() {
            format!("blast of {}", self.hallucinatory_blast())
        } else {
            FLASH_TYPES[beam_type as usize].to_owned()
        }
    }

    /// What a hallucinating hero takes a ray for.
    /// C: mthrowu.c:rnd_hallublast()
    pub(crate) fn hallucinatory_blast(&mut self) -> &'static str {
        HALLUBLASTS[self.rng.below(HALLUBLASTS.len() as i32) as usize]
    }

    /// Whether a ray hits something with armor class `armor_class`; it is that of the
    /// hero's spell `spell`, or 0.
    /// C: zap.c:zap_hit()
    pub(crate) fn zap_hit(&mut self, armor_class: i32, spell: i16) -> bool {
        let chance = self.rng.below(20);
        let bonus = if spell != 0 {
            self.spell_to_hit_bonus(spell)
        } else {
            0
        };
        // Small chance for naked target to avoid being hit.
        if chance == 0 {
            return self.rng.roll(10) < armor_class + bonus;
        }
        // C macro: AC_VALUE()
        let armor_class = if armor_class >= 0 {
            armor_class
        } else {
            -self.rng.roll(-armor_class)
        };
        3 - chance < armor_class + bonus
    }

    /// The direction a ray going (`dx`, `dy`) bounces off (`start_x`, `start_y`).
    /// C: zap.c:bounce_dir()
    pub(crate) fn bounce_direction(
        &mut self,
        start_x: i16,
        start_y: i16,
        dx: i32,
        dy: i32,
        bounces_back: i32,
    ) -> (i32, i32) {
        if dx == 0 || dy == 0 || self.rng.below(bounces_back) == 0 {
            return (-dx, -dy);
        }
        let (last_x, last_y) = (start_x - dx as i16, start_y - dy as i16);
        // Whether the ray could go on from (`x`, `y`), past it to
        // (`x2`, `y2`).
        let open = |g: &Game, x: i16, y: i16, x2: i16, y2: i16| {
            let passes =
                |x, y| crate::dungeon::level::is_on_map(x, y) && zap_position(g.terrain_at(x, y));
            passes(x, y) && !g.closed_door(x, y) && (g.terrain_at(x, y).is_room() || passes(x2, y2))
        };
        let mut bounce = 0;
        if open(self, start_x, last_y, start_x + dx as i16, last_y) {
            bounce = 1;
        }
        if open(self, last_x, start_y, last_x, start_y + dy as i16)
            && (bounce == 0 || self.rng.below(2) != 0)
        {
            bounce = 2;
        }
        match bounce {
            0 => (-dx, -dy),
            1 => (dx, -dy),
            _ => (-dx, dy),
        }
    }

    /// Whether something of the hero's reflects an attack; says so between
    /// `before` and `after`.
    /// C: muse.c:ureflects()
    pub(crate) fn hero_reflects(&mut self, before: &str, after: &str) -> bool {
        // Check from outermost to innermost objects.
        let from = self.hero.properties[REFLECTING].extrinsic;
        let (what, kind) = if from & W_ARMS != 0 {
            ("shield", Some(SHIELD_OF_REFLECTION))
        } else if from & W_WEP != 0 {
            ("weapon", None) // Due to wielded artifact weapon.
        } else if from & W_AMUL != 0 {
            ("medallion", Some(AMULET_OF_REFLECTION))
        } else if from & W_ARM != 0 {
            let skin = self.worn.skin.is_some();
            (if skin { "luster" } else { "armor" }, None)
        } else if self.hero.current_species == PM_SILVER_DRAGON {
            ("scales", None)
        } else {
            return false;
        };
        self.print_message(&format!("{before} {what}{after}"));
        if let Some(kind) = kind {
            self.make_known(kind);
        }
        true
    }

    /// A ray or explosion of `kind` (C's beam type, negative if not the
    /// hero's) passes over (`x`, `y`): the change to its range. `exploding` is
    /// what exploded, if anything. Sets `shop_damage` if the hero is to pay
    /// for it.
    /// C: zap.c:zap_over_floor()
    /// C: zap.c:zaptype()
    pub(crate) fn zap_over_floor(
        &mut self,
        x: i16,
        y: i16,
        kind: i32,
        shop_damage: &mut bool,
        ignore_monster: bool,
        exploding: Option<i16>,
    ) -> i32 {
        if kind == crate::combat::explosions::FORCE_BLAST {
            // This won't have any effect on the floor.
            return -1000;
        }
        let at = Coord { x, y };
        let beam_type = if (-39..=-30).contains(&kind) {
            kind + 30
        } else {
            kind
        }
        .abs();
        let damage_type = beam_type % 10;
        let hero_s = kind >= 0;
        let see_it = self.vision.can_see_location(x, y);
        let terrain = self.terrain_at(x, y);
        let mut range_change = 0;
        match damage_type {
            ZT_FIRE => {
                if let Some(web) = self
                    .trap_at(at)
                    .filter(|&t| i32::from(self.level.traps[t].kind) == WEB)
                {
                    // A burning web is too flimsy to notice if you can't see it.
                    if see_it {
                        self.message_no_repeat("A web bursts into flames!");
                    }
                    self.remove_floor_trap(web);
                    if see_it {
                        self.update_location(x, y);
                    }
                }
                if self.is_ice(x, y) {
                    self.melt_ice(x, y, None);
                } else if self.is_pool(x, y) {
                    range_change -= self.fire_boils_water(at, hero_s);
                } else if terrain == Terrain::Fountain {
                    let size = self.rng.roll(3);
                    self.create_gas_cloud(x, y, size, 0); // No damage.
                    if see_it {
                        self.print_message("Steam billows from the fountain.");
                    }
                    range_change -= 1;
                    self.dry_up_fountain(x, y, kind > 0);
                }
            }
            ZT_COLD => {
                if self.is_pool(x, y) || self.is_lava(x, y) || terrain == Terrain::LavaWall {
                    range_change -= self.cold_freezes_liquid(at);
                } else if self.is_ice(x, y) {
                    // Already ice here, so just firm it up; only ice that is
                    // already timed is affected.
                    let left = self.spot_time_left(x, y, crate::timer::MELT_ICE_AWAY);
                    if left != 0 {
                        self.spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
                        self.start_melting_ice(x, y, left);
                    }
                }
            }
            ZT_POISON_GAS => {
                // Poison gas breath leaves a series of 1x1 clouds along its
                // path; wall locations might be included.
                if zap_position(terrain) {
                    self.create_gas_cloud(x, y, 1, 8);
                }
            }
            ZT_LIGHTNING | ZT_ACID
                if terrain == Terrain::IronBars
                    && (damage_type == ZT_ACID || self.rng.below(10) == 0) =>
            {
                const W_NONDIGGABLE: u8 = 8;
                const SHOP_BARS_COST: i64 = 300;
                let acid = damage_type == ZT_ACID;
                let cell = self.level.cell(at).expect("on the map");
                if cell.door_flags & W_NONDIGGABLE != 0 {
                    if see_it {
                        let how = if acid { "corrode" } else { "melt" };
                        self.message_no_repeat(&format!(
                            "The iron bars {how} somewhat but remain intact."
                        ));
                    }
                } else {
                    range_change -= 3;
                    if see_it {
                        let how = if acid { "corrode away" } else { "melt" };
                        self.message_no_repeat(&format!("The iron bars {how}."));
                    }
                    self.dissolve_iron_bars(x, y);
                    if self.shop_room_at(x, y) != 0 {
                        self.add_damage(x, y, if hero_s { SHOP_BARS_COST } else { 0 });
                        *shop_damage |= hero_s;
                    }
                }
            }
            _ => {}
        }
        // For exploding wand, "the blast" rather than "your blast" even if
        // hero caused it.
        let blast = exploding.is_some();
        let zap_verb = match beam_type {
            _ if blast => "blast",
            ..10 => "bolt",
            10..20 => "spell",
            _ => "blast",
        };
        let hero_zap = hero_s && !blast;
        // Not actually an exploding wand.
        let wand = exploding.filter(|&w| !matches!(w, POT_OIL | SCR_FIRE));
        // Secret door gets revealed, converted into regular door.
        if terrain == Terrain::SecretDoor {
            self.secret_door_to_door(at);
            self.recalculate_block_point(x, y);
            self.update_location(x, y);
            if see_it {
                let whose = if hero_zap { "Your" } else { "The" };
                self.print_message(&format!("{whose} {zap_verb} reveals a secret door."));
            } else if self.topology.is_named(self.hero.level, "rogue") {
                self.feel_draft(false);
            }
        }
        // Regular door absorbs remaining zap range, possibly gets destroyed.
        if self.closed_door(x, y) {
            range_change = -1000;
            // The new state, what the hero sees, and else senses or hears.
            let broken = match damage_type {
                ZT_FIRE => Some((
                    D_NODOOR,
                    "The door is consumed in flames!",
                    "smell smoke.",
                    "",
                )),
                ZT_COLD => Some((
                    D_NODOOR,
                    "The door freezes and shatters!",
                    "",
                    "a deep cracking sound.",
                )),
                // Death spells/wands don't disintegrate.
                ZT_DEATH if kind.abs() == 20 + ZT_DEATH => {
                    Some((D_NODOOR, "The door disintegrates!", "", "crashing wood."))
                }
                ZT_LIGHTNING => Some((D_BROKEN, "The door splinters!", "", "crackling.")),
                _ if wand == Some(WAN_STRIKING) => Some((
                    D_BROKEN,
                    "The door crashes open!",
                    "feel a burst of cool air.",
                    "",
                )),
                _ => None,
            };
            match broken {
                Some((mask, seen, sensed, heard)) => {
                    if self.shop_room_at(x, y) != 0 {
                        if hero_s {
                            self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                            *shop_damage = true;
                        } else {
                            self.add_damage(x, y, 0); // Caused by monster.
                        }
                    }
                    self.level.cell_mut(at).expect("on the map").door_flags = mask;
                    self.recalculate_block_point(x, y);
                    if see_it {
                        self.print_message(seen);
                        self.update_location(x, y);
                    } else if !sensed.is_empty() {
                        self.you(sensed);
                    } else {
                        self.you_hear(heard);
                    }
                    if self.is_picking_lock_at(x, y) {
                        self.stop_occupation();
                        self.reset_lock_work();
                    }
                }
                None if !see_it => self.you_feel("vibrations."),
                None if wand.is_some() => self.print_message_the("door remains intact."),
                None => {
                    let whose = if hero_zap { "your" } else { "the" };
                    self.print_message_the(&format!("door absorbs {whose} {zap_verb}!"));
                }
            }
        }
        let objects = self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_some();
        if objects
            && damage_type == ZT_FIRE
            && self.burn_floor_objects(x, y, false, kind > 0)
            && self.vision.could_see(x, y)
        {
            self.update_location(x, y);
            let how = if self.blind() {
                "smell a whiff"
            } else {
                "see a puff"
            };
            self.you(&format!("{how} of smoke."));
        }
        if !ignore_monster && let Some(monster) = self.monster_at_position(x, y) {
            self.wake_up(monster, hero_s);
        }
        range_change
    }

    /// Fire at `at` boils the water there: how much that takes off a ray's
    /// range.
    /// C: zap.c:zap_over_floor()
    fn fire_boils_water(&mut self, at: Coord, by_hero: bool) -> i32 {
        let Coord { x, y } = at;
        let see_it = self.vision.can_see_location(x, y);
        let water_level = self.topology.is_named(self.hero.level, "water");
        let mut message = if !self.deaf() {
            Some("You hear hissing gas.")
        } else if by_hero {
            Some("That seemed remarkably uneventful.")
        } else {
            None
        };
        let mut enveloped = false;
        // Don't create steam clouds on Plane of Water; air bubble movement and
        // gas regions don't understand each other.
        if !water_level {
            let size = self.rng.roll(5);
            self.create_gas_cloud(x, y, size, 0); // No damage.
            enveloped =
                self.instance_flags.last_msg == crate::dungeon::region::PLNMSG_ENVELOPED_IN_GAS;
        }
        let pool = self.terrain_at(x, y) == Terrain::Pool;
        let mut trap = None;
        if pool {
            let cell = self.level.cell_mut(at).expect("on the map");
            cell.terrain = Terrain::Room;
            cell.door_flags = 0;
            trap = self.make_trap(at, PIT);
            if see_it {
                message = Some("The water evaporates.");
            }
        } else if water_level {
            message = (see_it || !self.deaf()).then_some("Some water boils.");
        } else if see_it {
            message = Some("Some water evaporates.");
        }
        if let Some(message) = message.filter(|_| !enveloped) {
            self.message_no_repeat(message);
        }
        if !pool {
            return 0;
        }
        let monster = self.monster_at_position(x, y);
        // Eels are forced out of hiding.
        if let Some(monster) = monster
            && self.monster_type_of(monster).is_swimmer()
        {
            self.monsters.get_mut(monster).undetected = false;
        }
        self.update_location(x, y);
        if let Some(trap) = trap {
            // If water walking/swimming/magical breathing, maybe fall into the
            // new pit; if flying or levitating, nothing will happen.
            if self.hero_at(x, y) {
                self.trigger_trap(trap, crate::monster::movement::NO_TRAP_FLAGS);
            } else if let Some(monster) = monster {
                self.trigger_monster_trap(monster, crate::monster::movement::NO_TRAP_FLAGS);
            }
        }
        3
    }

    /// Cold at `at` freezes the water or lava there: how much that takes off a
    /// ray's range.
    /// C: zap.c:zap_over_floor()
    fn cold_freezes_liquid(&mut self, at: Coord) -> i32 {
        use crate::level_generation::cave_generation::{ICED_MOAT, ICED_POOL};
        const DB_UNDER: u8 = 28;
        const DB_ICE: u8 = 8;
        const DB_FLOOR: u8 = 16;
        let Coord { x, y } = at;
        let see_it = self.vision.can_see_location(x, y);
        let terrain = self.terrain_at(x, y);
        let lava_wall = terrain == Terrain::LavaWall;
        let lava = self.is_lava(x, y) || lava_wall;
        let moat = self.is_moat(x, y);
        let chance = (5 + i32::from(self.level.temperature) * 10).max(2);
        if terrain == Terrain::Water || (lava_wall && self.rng.below(chance) != 0) {
            // Don't let water walls freeze.
            if see_it {
                let what = self.hallucination_liquid(if lava_wall { "lava" } else { "water" });
                self.print_message_the(&format!("{what} freezes for a moment."));
            } else {
                self.you_hear("a soft crackling.");
            }
            return 1000; // Stop.
        }
        let body = self.water_body_name(x, y);
        let wall = |g: &Self, y: i16| {
            crate::dungeon::level::is_on_map(x, y) && g.terrain_at(x, y).is_wall()
        };
        let vertical = wall(self, y - 1) || wall(self, y + 1);
        let cell = self.level.cell_mut(at).expect("on the map");
        if terrain == Terrain::DrawbridgeUp {
            cell.door_flags &= !DB_UNDER;
            cell.door_flags |= if lava { DB_FLOOR } else { DB_ICE };
        } else {
            cell.door_flags = if lava {
                0
            } else if terrain == Terrain::Pool {
                ICED_POOL
            } else {
                ICED_MOAT
            };
            cell.terrain = match (lava_wall, vertical, lava) {
                (true, true, _) => Terrain::VerticalWall,
                (true, false, _) => Terrain::HorizontalWall,
                (false, _, true) => Terrain::Room,
                _ => Terrain::Ice,
            };
            if lava_wall {
                self.level.fix_wall_spines(
                    (x - 1).max(0),
                    (y - 1).max(0),
                    (x + 1).min(crate::dungeon::level::COLNO as i16 - 1),
                    (y + 1).min(crate::dungeon::level::ROWNO as i16 - 1),
                );
            }
        }
        self.bury_objects(x, y);
        if see_it {
            if lava {
                let lava = self.hallucination_liquid("lava");
                self.message_no_repeat(&format!("The {lava} cools and solidifies."));
            } else if moat {
                self.message_no_repeat(&format!("The {body} is bridged with ice!"));
            } else {
                let water = self.hallucination_liquid("water");
                self.message_no_repeat(&format!("The {water} freezes."));
            }
            self.update_location(x, y);
        } else if !lava {
            self.you_hear("a crackling sound.");
        }
        if self.hero_at(x, y) {
            if self.hero.underwater {
                // Leave the no longer existent water.
                self.hero.underwater = false;
                self.hero.undetected = false;
                self.redraw_screen();
                self.vision.full_recalc = true;
            } else if self.hero.trap_turns != 0
                && self.hero.trap_type == crate::dungeon::trap::TT_LAVA
            {
                if self.has_property(PASSES_WALLS) {
                    self.you("pass through the now-solid rock.");
                    self.free_hero_from_trap(true);
                } else {
                    let turns = self.rng.range(50, 20);
                    self.set_hero_trapped(turns as u32, crate::dungeon::trap::TT_INFLOOR);
                    self.you("are firmly stuck in the cooling rock.");
                }
            }
        } else if let Some(monster) = self.monster_at_position(x, y)
            && self.monster_type_of(monster).is_swimmer()
            && self.monsters.get(monster).undetected
        {
            // Eels are forced out of hiding.
            self.monsters.get_mut(monster).undetected = false;
            self.update_location(x, y);
        }
        if !lava {
            self.start_melting_ice(x, y, 0);
            self.object_ice_effects(x, y, true);
        }
        3
    }

    /// New ice at (`x`, `y`) will melt, in `least` turns or later, or is there
    /// to stay.
    /// C: zap.c:start_melt_ice_timeout()
    pub(crate) fn start_melting_ice(&mut self, x: i16, y: i16, least: i64) {
        const LEAST: i32 = 50;
        const MOST: i32 = 2000;
        let mut when = (least as i32).max(LEAST - 1);
        loop {
            when += 1;
            if when > MOST {
                return; // It is permanent.
            }
            if self.rng.below(MOST - when + LEAST) == 0 {
                break;
            }
        }
        self.start_timer(
            i64::from(when),
            crate::timer::TIMER_LEVEL,
            crate::timer::MELT_ICE_AWAY,
            crate::timer::TimerArg::Location(Coord { x, y }),
        );
    }
}

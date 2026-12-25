// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mkmaze.c, mon.c, timeout.c, allmain.c,
// do.c and hack.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The Planes of Air and Water, whose clouds and bubbles drift about, gas from
//! lava, and crowds of monsters in the endgame.
//!
//! C: mkmaze.c
//! C: mon.c
//! C: timeout.c

use crate::dungeon::DungeonTopology;
use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain};
use crate::dungeon::teleport::RLOC_NOMSG;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// What a bubble carries along as it moves.
/// C: struct container
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Carried {
    /// C: CONS_OBJ
    Objects(Vec<ObjectId>),
    /// C: CONS_MON
    Monster(MonsterId),
    /// C: CONS_HERO
    Hero,
    /// The trap there, by its index: the portal, or one that a wizard wished
    /// for. Where bubbles overlap, each carries it and the last one wins.
    /// C: CONS_TRAP
    Trap(usize),
}

/// Something in a bubble, and where it was.
pub(crate) type Cargo = (Coord, Carried);

impl Game {
    /// What drifts about on the level does: bubbles, clouds or gas from lava.
    /// C: allmain.c:moveloop_core()
    /// C: do.c:goto_level()
    pub(crate) fn drifting_things_move(&mut self) {
        if self.hero.on_water_plane(&self.topology) || self.hero.on_air_plane(&self.topology) {
            self.move_bubbles();
        } else if self.level.fumaroles {
            self.lava_gives_off_gas();
        }
    }

    /// Lava gives off gas in a few places.
    /// C: mkmaze.c:fumaroles()
    fn lava_gives_off_gas(&mut self) {
        let mut count = self.rng.below(3);
        let mut least_size = 5;
        if self.topology.is_named(self.hero.level, "fire") {
            count += 1;
            least_size += 5;
        }
        if self.level.temperature > 0 {
            count += 1;
            least_size += 5;
        }
        let (mut sound, mut loud) = (false, false);
        for _ in 0..count {
            let x = self.rng.range(COLNO as i32 - 4, 3) as i16;
            let y = self.rng.range(ROWNO as i32 - 4, 3) as i16;
            if self.level.terrain_at(x, y) == Terrain::LavaPool {
                let (size, damage) =
                    self.in_call_order(|g| g.rng.range(10, least_size), |g| g.rng.range(10, 5));
                self.create_gas_cloud(x, y, size, damage);
                if let Some(cloud) = self.level.regions.last_mut() {
                    cloud.player_flags |= crate::dungeon::region::REG_NOT_HEROS;
                }
                sound = true;
                loud |= self.hero.distance_to(x, y) < 15;
            }
        }
        if sound && !self.hero.deaf() {
            let loud = if loud { "loud " } else { "" };
            self.message_no_repeat(&format!("You hear a {loud}whoosh!"));
        }
    }

    /// Takes everything in bubble `index` off the map, and turns its places
    /// into water.
    /// C: mkmaze.c:movebubbles()
    fn load_bubble(&mut self, index: usize) -> Vec<Cargo> {
        /// C: MON_BUBBLEMOVE
        const MOVES_WITH_BUBBLE: i64 = 0x10;
        let water = self
            .topology
            .map_symbol_glyph(&self.hero, nethack_data::tables::ids::S_water);
        let mut cargo = Vec::new();
        for at in self.level.bubble_places(index) {
            let Coord { x, y } = at;
            if !crate::dungeon::level::is_on_map(x, y) {
                self.impossible(&format!("movebubbles: bad pos ({x},{y})"));
                continue;
            }
            // Pick up objects, monsters, hero, and traps.
            let cell = crate::dungeon::level::cell_index(x, y);
            let mut objects = self.objects.next_here_chain(self.level.objects_at[cell]);
            if !objects.is_empty() {
                for &object in &objects {
                    self.extract_object(object);
                }
                objects.reverse(); // They go back from the bottom up.
                cargo.push((at, Carried::Objects(objects)));
            }
            if let Some(monster) = self.level.monster_at_position(x, y) {
                cargo.push((at, Carried::Monster(monster)));
                if self.monsters.get(monster).worm_number != 0 {
                    self.remove_worm(monster);
                } else {
                    self.level.take_monster_off_map(x, y);
                }
                self.update_location(x, y); // Clean up old position.
                let m = self.monsters.get_mut(monster);
                m.position = Coord { x: 0, y: 0 };
                m.state |= MOVES_WITH_BUBBLE;
            }
            if !self.hero.swallowed && self.hero.is_at(x, y) {
                cargo.push((at, Carried::Hero));
                self.context.loop_state.hero_bubble = Some(index);
            }
            if let Some(trap) = self.level.trap_at(at) {
                cargo.push((at, Carried::Trap(trap)));
            }
            self.level.reset_place(at, Terrain::Water, water, false);
            self.display.block_point(x, y);
        }
        cargo.reverse(); // C puts each in front of the last.
        cargo
    }

    /// The bubbles of the Plane of Water, or the clouds of the Plane of Air,
    /// move, with what is in them.
    /// C: mkmaze.c:movebubbles()
    /// C: mkmaze.c:set_wportal()
    fn move_bubbles(&mut self) {
        self.recalculate_vision(2);
        self.context.loop_state.hero_bubble = None;
        let count = self.level.bubbles.len();
        let order = |forward: bool| -> Vec<usize> {
            if forward {
                (0..count).collect()
            } else {
                (0..count).rev().collect()
            }
        };
        let mut cargo: Vec<Vec<Cargo>> = vec![Vec::new(); count];
        let mut ball_holder = 0;
        let water = self.hero.on_water_plane(&self.topology);
        let punished = self.hero_extras.worn.ball.is_some();
        if water {
            // Keep attached ball and chain separate from bubble objects.
            if punished {
                ball_holder = self.lift_ball_and_chain_for();
            }
            for index in order(self.context.loop_state.bubbles_go_up) {
                cargo[index] = self.load_bubble(index);
            }
        } else {
            self.scatter_clouds();
        }
        // Every second time traverse down. This is because otherwise all the
        // junk that changes owners when bubbles overlap would eventually end
        // up in the last bubble in the chain.
        self.context.loop_state.bubbles_go_up = !self.context.loop_state.bubbles_go_up;
        for index in order(self.context.loop_state.bubbles_go_up) {
            let (roll_x, roll_y) = (self.rng.below(3), self.rng.below(3));
            let b = self.level.bubbles[index];
            let step = |d: i8, r: i32| {
                let back = if d == 0 { r } else { i32::from(r != 0) };
                (i32::from(d) + 1 - back) as i16
            };
            let contents = std::mem::take(&mut cargo[index]);
            self.move_bubble(
                index,
                step(b.dx, roll_x),
                step(b.dy, roll_y),
                false,
                contents,
            );
        }
        // Put attached ball and chain back.
        if water && punished {
            self.place_ball_and_chain_for(Some(ball_holder));
        }
        self.display.vision.full_recalc = true;
    }

    /// Air everywhere, with clouds along the edges.
    /// C: mkmaze.c:movebubbles()
    fn scatter_clouds(&mut self) {
        let cloud = self
            .topology
            .map_symbol_glyph(&self.hero, nethack_data::tables::ids::S_cloud);
        let (min_x, min_y, max_x, max_y) = self.level.bubble_bounds();
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let at = Coord { x, y };
                self.level.reset_place(at, Terrain::Air, cloud, true);
                self.recalculate_block_point(x, y);
                // All air or all cloud around the perimeter of the Air level
                // tends to look strange; break up the pattern.
                let side = x < min_x || x > max_x;
                let top_or_bottom = y < min_y || y > max_y;
                if (side || top_or_bottom) && self.rng.below(if side { 3 } else { 5 }) == 0 {
                    self.level
                        .cell_mut(at)
                        .expect("the loops stay on the map")
                        .terrain = Terrain::Cloud;
                    self.display.block_point(x, y);
                }
            }
        }
    }

    /// Puts down what a bubble that moved by (`dx`, `dy`) carried.
    /// C: mkmaze.c:mv_bubble()
    pub(crate) fn unload_bubble(&mut self, cargo: Vec<Cargo>, dx: i16, dy: i16) {
        for (from, what) in cargo {
            let (x, y) = (from.x + dx, from.y + dy);
            match what {
                Carried::Objects(objects) => {
                    for object in objects {
                        self.place_object(object, x, y);
                        self.stack_object(object);
                    }
                }
                Carried::Monster(monster) => {
                    if !self.move_monster_to(monster, Coord { x, y }, RLOC_NOMSG) {
                        self.monster_crowds_out_another(monster);
                    }
                }
                Carried::Hero => {
                    let monster = self.level.monster_at_position(x, y);
                    let old = self.hero.position;
                    // Change hero's position now; it'll be updated later.
                    self.hero_on_new_position(x, y);
                    self.update_location(old.x, old.y); // Clean up old position.
                    if let Some(monster) = monster {
                        self.move_monster_next_to_with(monster, RLOC_NOMSG);
                    }
                }
                Carried::Trap(trap) => self.level.traps[trap].position = Coord { x, y },
            }
        }
    }

    /// The bubble that the hero is in may follow their step.
    /// C: mkmaze.c:maybe_adjust_hero_bubble()
    pub(crate) fn hero_pushes_bubble(&mut self) {
        let (dx, dy) = (self.hero.dx, self.hero.dy);
        if self.hero.on_water_plane(&self.topology)
            && (dx, dy) != (0, 0)
            && let Some(index) = self.context.loop_state.hero_bubble
            && self.rng.below(2) == 0
        {
            let b = &mut self.level.bubbles[index];
            (b.dx, b.dy) = (dx as i8, dy as i8);
        }
    }

    /// On the Plane of Water, the water may push the hero aside as they move.
    /// C: mkmaze.c:water_friction()
    pub(crate) fn water_turbulence(&mut self) {
        if self.swimming() && self.rng.below(4) != 0 {
            return; // Natural swimmers have advantage.
        }
        let Coord { x, y } = self.hero.position;
        let blocked =
            |g: &Self, x: i16, y: i16| !crate::dungeon::level::is_on_map(x, y) || !g.is_pool(x, y);
        if self.hero.dx != 0 && self.rng.below(if self.hero.dy == 0 { 3 } else { 6 }) == 0 {
            // 1/3 chance or half that: cancel delta x and choose an arbitrary
            // delta y value.
            let dy = loop {
                let dy = self.rng.below(3) - 1;
                if dy == 0 || !blocked(self, x, y + dy as i16) {
                    break dy;
                }
            };
            (self.hero.dx, self.hero.dy) = (0, dy);
        } else if self.hero.dy != 0 && self.rng.below(if self.hero.dx == 0 { 3 } else { 5 }) == 0 {
            // 1/3 or 1/5*(5/6).
            let dx = loop {
                let dx = self.rng.below(3) - 1;
                if dx == 0 || !blocked(self, x + dx as i16, y) {
                    break dx;
                }
            };
            (self.hero.dx, self.hero.dy) = (dx, 0);
        } else {
            return;
        }
        self.print_message("Water turbulence affects your movements.");
    }

    /// On the Plane of Air, the hero may not get anywhere: whether so.
    /// C: hack.c:air_turbulence()
    pub(crate) fn air_turbulence(&mut self) -> bool {
        if !self.hero.on_air_plane(&self.topology)
            || self.rng.below(4) == 0
            || self.hero.levitation()
            || self.flying()
        {
            return false;
        }
        match self.rng.below(3) {
            0 => {
                self.you("tumble in place.");
                self.exercise(A_DEX, false);
            }
            1 => self.you_cant("control your movements very well."),
            _ => {
                self.print_message("It's hard to walk in thin air.");
                self.exercise(A_DEX, true);
            }
        }
        true
    }

    /// Whether `monster` may make room for another in the endgame.
    /// C: mon.c:ok_to_obliterate()
    fn can_be_crowded_out(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let has_role = m
            .extensions
            .as_ref()
            .is_some_and(|x| x.minion.is_some() || x.priest.is_some() || x.shopkeeper.is_some());
        m.species != PM_WIZARD_OF_YENDOR
            && !self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_rider()
            && !has_role
            && self.hero.stuck_to != Some(monster)
            && self.hero.steed != Some(monster)
    }

    /// There is no room for `monster` on a crowded level of the endgame, so it
    /// takes the place of another.
    /// C: mon.c:elemental_clog()
    pub(crate) fn monster_crowds_out_another(&mut self, monster: MonsterId) {
        if !self.topology.in_endgame(self.hero.level) {
            return;
        }
        let last = self.context.loop_state.besieged_at;
        if last == 0 || self.clock.moves - last > 200 {
            if last == 0 || self.rng.below(2) != 0 {
                self.you_feel("besieged.");
            }
            self.context.loop_state.besieged_at = self.clock.moves;
        }
        // Elementals first, those not at home before others; then the weakest
        // other monster, any other, and a pet last of all.
        let mut best: [Option<MonsterId>; 5] = [None; 5];
        let mut least_level = 0;
        for other in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(other);
            if m.is_dead()
                || other == monster
                || m.position == (Coord { x: 0, y: 0 })
                || self.monsters.monster_has_amulet(&self.objects, other)
                || !self.can_be_crowded_out(other)
            {
                continue;
            }
            let t = self.monsters.monster_type_of(&self.catalog, other);
            if t.symbol == S_ELEMENTAL {
                let rank = usize::from(self.hero.is_home_elemental(&self.topology, &t));
                best[rank].get_or_insert(other);
            } else if m.tameness != 0 {
                best[4] = Some(other);
                break;
            } else if least_level == 0 || m.level < least_level {
                least_level = m.level;
                best[2] = Some(other);
            } else {
                best[3].get_or_insert(other);
            }
        }
        if let Some(other) = best.into_iter().flatten().next() {
            /// C: MON_OBLITERATE
            const CROWDED_OUT: i64 = 0x80;
            let m = self.monsters.get_mut(other);
            m.state &= !crate::monster::TERRAIN_FALLOUT_MASK;
            m.state |= CROWDED_OUT;
            let (x, y) = (m.position.x, m.position.y);
            self.remove_monster(other);
            self.relocate_monster_to(monster, Coord { x, y });
        } else if !self.topology.is_named(self.hero.level, "astral") {
            // Last resort: migrate it to the next plane.
            /// C: MON_ENDGAME_MIGR
            const GOES_TO_NEXT_PLANE: i64 = 0x40;
            let mut next = self.hero.level;
            next.level -= 1;
            self.monsters.get_mut(monster).state |= GOES_TO_NEXT_PLANE;
            if self.monsters.get(monster).position.x != 0 {
                self.unstick_monster(monster);
                self.monster_drop_special_objects(monster);
            }
            self.migrate_to_level(monster, next, crate::monster::items::MIGR_RANDOM);
        }
    }

    /// The hero has reached the Astral Plane.
    /// C: do.c:final_level()
    pub(crate) fn reach_final_level(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if self.monsters.contains(monster) && !self.monsters.get(monster).is_dead() {
                self.reset_minion_hostility(monster);
            }
        }
        let count = self.rng.range(4, 3);
        self.make_player_monsters(count, true);
        self.gain_guardian_angel();
    }

    /// Lightning on a stormy level (the Plane of Air).
    /// C: timeout.c:do_storms()
    pub(crate) fn do_storms(&mut self) {
        if !self.level.stormy || self.rng.below(8) != 0 {
            return;
        }
        // The number of strikes is 8 - log2(strikes).
        let mut strikes = self.rng.roll(64);
        while strikes <= 64 {
            let mut tries = 0;
            let from = loop {
                let x = self.rng.roll(crate::dungeon::level::COLNO as i32 - 1) as i16;
                let y = self.rng.below(crate::dungeon::level::ROWNO as i32) as i16;
                tries += 1;
                if tries >= 100 {
                    break None;
                } else if self.level.terrain_at(x, y) == Terrain::Cloud {
                    break Some(Coord { x, y });
                }
            };
            if let Some(from) = from {
                let dx = self.rng.below(3) - 1;
                let dy = self.rng.below(3) - 1;
                if dx != 0 || dy != 0 {
                    self.ray_flies(crate::combat::rays::Ray {
                        kind: -15, // A monster's lightning bolt.
                        dice: 8,
                        from,
                        direction: (dx, dy),
                        report_hits: true,
                        report_misses: false,
                        misses: false,
                        shooter: None, // Unspecified attacker.
                        from_horn: false,
                    });
                }
            }
            strikes *= 2;
        }
        let here = self.hero.position;
        if self.level.terrain_at(here.x, here.y) == Terrain::Cloud {
            // Inside a cloud during a thunderstorm is deafening. Even if
            // already deaf, we sense the thunder's vibrations.
            self.print_message("Kaboom!!!  Boom!!  Boom!!");
            let turns = self.rng.range(20, 30);
            self.hero
                .increment_intrinsic_timeout(nethack_data::tables::ids::DEAF, turns.into());
            self.display.state.update_status = true;
            if !self.hero.invulnerable {
                self.stop_occupation();
                self.set_multi_turn(-3);
                self.context.loop_state.multi_reason = Some("hiding from thunderstorm".to_owned());
                self.context.loop_state.can_move_message = None;
            }
        } else {
            self.you_hear("a rumbling noise.");
        }
    }
}

impl Hero {
    fn on_water_plane(&self, topology: &DungeonTopology) -> bool {
        topology.is_named(self.level, "water")
    }

    fn on_air_plane(&self, topology: &DungeonTopology) -> bool {
        topology.is_named(self.level, "air")
    }
}

impl Level {
    /// The places that bubble `index` covers, column by column.
    fn bubble_places(&self, index: usize) -> Vec<Coord> {
        let b = self.bubbles[index];
        let mut places = Vec::new();
        for i in 0..i16::from(b.bitmap[0]) {
            for j in 0..i16::from(b.bitmap[1]) {
                if b.bitmap[j as usize + 2] & (1 << i) != 0 {
                    places.push(Coord {
                        x: b.top_left.x + i,
                        y: b.top_left.y + j,
                    });
                }
            }
        }
        places
    }

    /// Makes `at` a place of `terrain` with nothing special about it, which the
    /// hero remembers as `glyph`.
    fn reset_place(&mut self, at: Coord, terrain: Terrain, glyph: i32, lit: bool) {
        self.set_seen_angles(at, 0);
        self.set_was_lit(at, false);
        self.memory[crate::dungeon::level::cell_index(at.x, at.y)].glyph = glyph as _;
        let cell = self.cell_mut(at).expect(
            "callers pass the map's places or a bubble's, which the save codec keeps on the map",
        );
        *cell = crate::dungeon::level::Cell {
            terrain,
            lit,
            ..Default::default()
        };
    }
}

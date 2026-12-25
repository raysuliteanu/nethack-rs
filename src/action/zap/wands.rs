// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, detect.c, spell.c, lock.c,
// mhitu.c and invent.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) M. Stephenson 1988
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Zapping a wand or a spell: the command, wands that need no direction,
//! zapping oneself, up or down, and the effects of a directed wand.
//! C: zap.c
//! C: detect.c
//! C: spell.c
//! C: lock.c
//! C: mhitu.c
//! C: invent.c

use super::{ZT_FIRE, zap_position};
use crate::combat::explosions::{BlastLook, BlastSource};
use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::dungeon::level::{D_BROKEN, D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED};
use crate::game::{Game, ObjectId};
use crate::monster::body_parts::{FACE, FOOT, HEAD};
use crate::monster::traits::Creature;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::plural;
use crate::object::types::{IMMEDIATE, NODIR};
use crate::timer::{REVIVE_MON, ROT_CORPSE, TIMER_OBJECT, TimerArg};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// One in this many zaps of a cursed wand.
/// C: WAND_BACKFIRE_CHANCE
pub(in crate::action) const WAND_BACKFIRE_CHANCE: i32 = 100;
/// One in this many tries gets a last charge.
/// C: WAND_WREST_CHANCE
const WAND_WREST_CHANCE: i32 = 121;

/// C: zap.c:zap_ok()
fn zap_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).class == WAND_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

impl Game {
    /// Whether `wand` has a charge to zap, which is used up.
    /// C: zap.c:zappable()
    pub(in crate::action) fn zappable(&mut self, wand: ObjectId) -> bool {
        let special = self.objects.get(wand).special;
        if special < 0 || (special == 0 && self.rng.below(WAND_WREST_CHANCE) != 0) {
            return false;
        }
        if special == 0 {
            self.you("wrest one last charge from the worn-out wand.");
        }
        self.objects.get_mut(wand).special -= 1;
        true
    }

    /// Discovers wand `object`'s type, its effect having been observed.
    /// C: zap.c:learnwand()
    pub(crate) fn learn_wand(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.class == SPBOOK_CLASS {
            return;
        }
        let object_type = o.kind;
        if self.catalog.object_types.types[object_type.index()].name_known {
            self.observe_object(object);
        } else {
            if !self.hero.blind() {
                self.observe_object(object);
            }
            if self.objects.get(object).description_known {
                self.make_known(object_type);
            }
        }
        self.update_inventory();
    }

    /// Light hurts a gremlin hero for up to `amount`: how much
    /// it does, or would to others. `ordinary` if it was not a wand that broke.
    /// C: zap.c:lightdamage()
    pub(crate) fn light_hurts_gremlin_hero(&mut self, ordinary: bool, amount: i32) -> i32 {
        if amount == 0 || self.hero.current_species != PM_GREMLIN {
            return amount;
        }
        // Reduce high values (from destruction of wand with many charges).
        let mut damage = self.rng.roll(amount);
        if damage > 10 {
            damage = (10 + self.rng.roll(damage - 10)).min(20);
        }
        let end = if damage > 2 || self.hero.polymorph_hit_points <= 5 {
            '!'
        } else {
            '.'
        };
        self.print_message(&format!("Ow, that light hurts{end}"));
        // If fatal, the cause will always be "killed while stuck in creature
        // form".
        let damage_taken = self.hero.maybe_half_physical_damage(damage);
        let verb = if ordinary { "zapped" } else { "blasted" };
        let cause = format!("{verb} by light");
        self.lose_hit_points(damage_taken, crate::end_of_game::Killer::Plain(&cause));
        damage
    }

    /// Zaps wand (or spell) `object`, which needs no direction.
    /// C: zap.c:zapnodir()
    pub(in crate::action) fn zap_no_direction(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, description_known) = (o.kind, o.description_known);
        let mut known = false;
        match object_type {
            WAN_LIGHT | SPE_LIGHT => {
                known = description_known && !self.hero.blind();
                self.light_room(true, Some(object));
                self.light_hurts_gremlin_hero(true, 5);
            }
            WAN_SECRET_DOOR_DETECTION | SPE_DETECT_UNSEEN => {
                known = description_known;
                self.find_hidden();
            }
            WAN_STASIS => {
                let until = self.clock.moves + i64::from(self.rng.range(21, 10));
                self.level.stasis_until = self.level.stasis_until.max(until);
            }
            WAN_CREATE_MONSTER => {
                let count = if self.rng.below(23) != 0 {
                    1
                } else {
                    self.rng.range(7, 2)
                };
                if self.create_critters(count, None) {
                    known = description_known;
                }
            }
            WAN_WISHING => {
                if self.luck() + self.rng.below(5) < 0 {
                    self.print_message("Unfortunately, nothing happens.");
                } else {
                    known = self.objects.get(object).description_known;
                    self.make_wish();
                }
            }
            WAN_ENLIGHTENMENT => {
                known = self.objects.get(object).description_known;
                self.hero_gains_insight();
            }
            _ => {}
        }
        if known {
            if !self.catalog.object_types.types[object_type.index()].name_known {
                self.more_experienced(0, 10);
            }
            self.learn_wand(object);
        }
    }

    /// Finds hidden things around the hero.
    /// C: detect.c:findit()
    /// C: detect.c:findone()
    /// C: detect.c:detect_obj_traps()
    /// C: detect.c:sense_trap()
    pub(crate) fn find_hidden(&mut self) -> i32 {
        const BOLT_LIM: i32 = 8;
        const FOUND_FLASH_COUNT: i32 = 6;
        if self.hero.swallowed {
            return 0;
        }
        // Secret doors, corridors, traps and hidden monsters.
        let mut found = [0; 4];
        let mut unseen = 0;
        let mut kept_unseen = 0;
        let mut cleared = 0;
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        self.do_clear_area(hero_x, hero_y, BOLT_LIM, true, |g, x, y| {
            let at = Coord { x, y };
            let cell = *g
                .level
                .cell(at)
                .expect("do_clear_area() visits only spots on the map");
            if cell.terrain == Terrain::SecretDoor {
                let symbol = if cell.horizontal { S_hcdoor } else { S_vcdoor };
                let glyph = g.topology.map_symbol_glyph(&g.hero, symbol);
                g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                g.secret_door_to_door(at);
                g.recalculate_block_point(x, y);
                g.magic_map_background(x, y, false);
                let glyph = g.back_to_glyph(x, y);
                g.found_one(x, y, glyph);
                found[0] += 1;
            } else if cell.terrain == Terrain::SecretCorridor {
                let glyph = g.topology.map_symbol_glyph(&g.hero, S_corr);
                g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                g.level
                    .cell_mut(at)
                    .expect("do_clear_area() visits only spots on the map")
                    .terrain = Terrain::Corridor;
                g.display.unblock_point(x, y);
                g.magic_map_background(x, y, false);
                g.found_one(x, y, glyph);
                found[1] += 1;
            }
            let trap = g.level.trap_at(at).filter(|&t| {
                let t = &g.level.traps[t];
                !t.seen && i32::from(t.kind) != STATUE_TRAP
            });
            if let Some(t) = trap {
                let trap_type = i32::from(g.level.traps[t].kind);
                let glyph = g
                    .topology
                    .map_symbol_glyph(&g.hero, S_arrow_trap + trap_type as u32 - 1);
                g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                g.level.traps[t].seen = true;
                g.sense_trap(Some(t), trap_type, at, false);
                g.found_one(x, y, glyph);
                found[2] += 1;
            }
            let cell = g
                .level
                .cell(at)
                .expect("do_clear_area() visits only spots on the map");
            if g.level.closed_door(x, y) && cell.door_flags & D_TRAPPED != 0 {
                g.find_trapped(at, TRAPPED_DOOR, FOUND_FLASH_COUNT);
                found[2] += 1;
            }
            let monster = g.level.monster_at_position(x, y);
            let mut lists = vec![g.level.buried_objects, g.level.floor_objects];
            lists.extend(monster.map(|m| g.monsters.get(m).inventory));
            if g.hero.is_at(x, y) {
                lists.push(g.hero_extras.inventory);
            }
            for list in lists {
                found[2] += g.find_trapped_boxes(list, at, FOUND_FLASH_COUNT);
            }
            let hidden = monster.filter(|&m| {
                let it = g.monsters.get(m);
                !g.can_spot_monster(m) || it.undetected || it.appearance_kind() != 0
            });
            if let Some(monster) = hidden {
                let t = g.monsters.monster_type_of(&g.catalog, monster);
                let m = g.monsters.get(monster);
                let (mimics, undetected) = (m.appearance_kind() != 0, m.undetected);
                let hides = t.is_hider() || t.hides_under() || t.symbol == S_EEL;
                if mimics || (undetected && hides) {
                    let glyph = g.true_monster_glyph(monster);
                    g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                    if mimics {
                        g.reveal_mimic(monster);
                    } else {
                        g.monsters.get_mut(monster).undetected = false;
                        g.update_location(x, y);
                    }
                    found[3] += 1;
                }
                let marker = g.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
                if crate::display::glyph_is_invisible(marker) {
                    kept_unseen += 1;
                } else if !g.can_spot_monster(monster) {
                    g.flash_glyph_at(x, y, crate::display::GLYPH_INVISIBLE, FOUND_FLASH_COUNT);
                    g.map_invisible(x, y);
                    unseen += 1;
                }
            } else if g.unmap_invisible(x, y) {
                g.flash_glyph_at(x, y, crate::display::GLYPH_INVISIBLE, FOUND_FLASH_COUNT);
                cleared += 1;
            }
        });
        let mut what = Vec::new();
        for (n, one, many) in [
            (found[0], "a secret door", "secret doors"),
            (found[1], "a secret corridor", "secret corridors"),
            (found[2], "a trap", "traps"),
            (found[3], "a hidden monster", "hidden monsters"),
        ] {
            match n {
                0 => {}
                1 => what.push(one.to_owned()),
                n => what.push(format!("{n} {many}")),
            }
        }
        let mut count = found.iter().sum::<i32>();
        if !what.is_empty() {
            let what = match &what[..] {
                [a, b, c] => format!("{a}, {b}, and {c}"),
                [a, b, c, d] => format!("{a}, {b}, {c}, and {d}"),
                list => list.join(" and "),
            };
            self.you(&format!("reveal {what}!"));
        }
        if unseen != 0 {
            let what = match (unseen, kept_unseen != 0) {
                (1, true) => "another unseen monster".to_owned(),
                (1, false) => "an unseen monster".to_owned(),
                (n, true) => format!("{n} other unseen monsters"),
                (n, false) => format!("{n} unseen monsters"),
            };
            self.you(&format!("detect {what}!"));
            count += unseen;
        }
        if cleared != 0 && count == 0 {
            let somewhat = if kept_unseen != 0 { "somewhat " } else { "" };
            self.you_feel(&format!("{somewhat}less paranoid."));
        }
        if count + cleared == 0 {
            self.you("don't find anything.");
        }
        count + cleared
    }

    /// Shows a trapped door or chest, as `kind` says, at `at`.
    /// C: detect.c:sense_trap()
    fn find_trapped(&mut self, at: Coord, kind: i32, flashes: i32) {
        let glyph = self
            .topology
            .map_symbol_glyph(&self.hero, S_arrow_trap + kind as u32 - 1);
        self.flash_glyph_at(at.x, at.y, glyph, flashes);
        self.sense_trap(None, kind, at, false);
        self.found_one(at.x, at.y, glyph);
    }

    /// Finds the trapped boxes at `at` among the objects from `first` on and
    /// what they hold: how many.
    /// C: detect.c:detect_obj_traps()
    fn find_trapped_boxes(&mut self, first: Option<ObjectId>, at: Coord, flashes: i32) -> i32 {
        let mut count = 0;
        for object in self.objects.object_chain(first) {
            let o = self.objects.get(object);
            let trapped = matches!(o.kind, LARGE_BOX | CHEST) && o.trapped;
            let contents = o.contents;
            if !trapped && contents.is_none() {
                continue;
            }
            if self.contained_location(object) != Some((at.x, at.y)) {
                continue;
            }
            if trapped {
                self.objects.get_mut(object).trap_known = true;
                self.observe_object(object);
                self.find_trapped(at, TRAPPED_CHEST, flashes);
                count += 1;
            }
            if contents.is_some() {
                count += self.find_trapped_boxes(contents, at, flashes);
            }
        }
        count
    }

    /// Shows what was found at (`x`, `y`).
    /// C: detect.c:foundone()
    fn found_one(&mut self, x: i16, y: i16, glyph: i32) {
        if crate::display::glyph_is_map_symbol(glyph) {
            self.level.memory[crate::dungeon::level::cell_index(x, y)].seen_angles = 0xff;
        }
        let blind = self.hero.blind();
        let save = self.display.vision.could_see_bits_at(x, y);
        if !blind {
            use crate::display::vision::{COULD_SEE, IN_SIGHT};
            self.display
                .vision
                .set_could_see_bits_at(x, y, COULD_SEE | IN_SIGHT);
        }
        self.update_location(x, y);
        self.display.vision.set_could_see_bits_at(x, y, save);
    }

    /// Casts spell `pseudo`, which works as a wand does.
    /// C: spell.c:spelleffects()
    pub(crate) fn zap_spell(&mut self, pseudo: ObjectId, at_hero: bool) {
        let object_type = self.objects.get(pseudo).kind;
        if self.catalog.object_types.types[object_type.index()].direction == NODIR {
            self.wand_effects(pseudo);
            return;
        }
        if at_hero {
            self.hero.dx = 0;
            self.hero.dy = 0;
            self.hero.dz = 0;
        } else if !self.get_direction(None) {
            self.print_message_the("magical energy is released!");
        }
        if (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
            let mut damage = self.zap_yourself(pseudo, true);
            if damage != 0 {
                if object_type == SPE_FORCE_BOLT {
                    damage = self.hero.maybe_half_physical_damage(damage);
                }
                let him = if self.flags.female { "her" } else { "him" };
                let story = format!("zapped {him}self with a spell");
                self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
            }
        } else {
            self.wand_effects(pseudo);
        }
    }

    /// The `z` command.
    /// C: zap.c:dozap()
    pub(crate) fn zap_command(&mut self) -> CommandResult {
        if self.catalog.monster_types[self.hero.current_species.index()].has_no_hands() {
            self.you("aren't able to zap anything in your current form.");
            return CommandResult::OK;
        }
        if self.check_capacity(None) {
            return CommandResult::OK;
        }
        let Some(Chosen::Object(object)) = self.get_object("zap", zap_ok, false, false) else {
            return CommandResult::CANCEL;
        };
        self.charge_for_use(object, false);
        let o = self.objects.get(object);
        let (object_type, cursed) = (o.kind, o.cursed);
        let need_dir = self.catalog.object_types.types[object_type.index()].direction != NODIR;
        let mut wand = Some(object);
        if !self.zappable(object) {
            self.print_message("Nothing happens.");
        } else if cursed && self.rng.below(WAND_BACKFIRE_CHANCE) == 0 {
            self.backfire(object);
            self.exercise(A_STR, false);
            return CommandResult::TIME;
        } else if need_dir && !self.get_direction(None) {
            if !self.hero.blind() {
                let name = self.object_name(object);
                let name = self.catalog.the_upper(&mut self.program, &name);
                self.print_message(&format!("{name} glows and fades."));
            }
        } else if need_dir && (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
            // The effect might use up the wand, so name it first and track it
            // through current_wand, which freeing the wand clears.
            let him = if self.flags.female { "her" } else { "him" };
            let what = self.killer_object_name(object);
            let story = format!("zapped {him}self with {what}");
            self.context.loop_state.current_wand = Some(object);
            let damage = self.zap_yourself(object, true);
            wand = self.context.loop_state.current_wand.take();
            if damage != 0 {
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
            }
        } else {
            self.context.loop_state.current_wand = Some(object);
            self.wand_effects(object);
            wand = self.context.loop_state.current_wand.take();
        }
        match wand {
            Some(object) if self.objects.get(object).special < 0 => {
                let name = self.the_object_with_verb(object, Some("turn"));
                self.print_message(&format!("{name} to dust."));
                self.use_up_all(object);
            }
            _ => self.update_inventory(),
        }
        CommandResult::TIME
    }

    /// Cursed wand `object` blows up.
    /// C: zap.c:backfire()
    fn backfire(&mut self, object: ObjectId) {
        self.objects.get_mut(object).in_use = true;
        let name = self.object_name(object);
        let name = self.catalog.the_upper(&mut self.program, &name);
        self.print_message(&format!("{name} suddenly explodes!"));
        let n = i32::from(self.objects.get(object).special) + 2;
        let damage = self.rng.dice(n, 6);
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, "exploding wand");
        self.use_up_all(object);
    }

    /// Locks or unlocks the boxes the hero carries, with `object`.
    /// C: zap.c:boxlock_invent()
    fn box_lock_inventory(&mut self, object: ObjectId) {
        let mut boxing = false;
        for o in self.objects.object_chain(self.hero_extras.inventory) {
            if matches!(self.objects.get(o).kind, LARGE_BOX | CHEST) {
                self.box_lock(o, object);
                boxing = true;
            }
        }
        if boxing {
            self.update_inventory();
        }
    }

    /// Locks or unlocks `box_` with wand or spell `object`: whether that
    /// changed anything.
    /// C: lock.c:boxlock()
    pub(super) fn box_lock(&mut self, box_: ObjectId, object: ObjectId) -> bool {
        let lock = match self.objects.get(object).kind {
            WAN_LOCKING | SPE_WIZARD_LOCK => true,
            WAN_OPENING | SPE_KNOCK => false,
            _ => return false,
        };
        let changed = self.locks_box(box_, lock);
        if changed {
            self.context.abandon_lock_of(&self.objects, Some(box_));
        }
        changed
    }

    /// Locks or unlocks `box_` by magic; false if it was so already.
    /// C: lock.c:boxlock()
    pub(crate) fn locks_box(&mut self, box_: ObjectId, lock: bool) -> bool {
        let wizard = self.hero_extras.role.species == PM_WIZARD;
        let was_locked = self.objects.get(box_).locked;
        if was_locked == lock {
            if !lock {
                self.objects.get_mut(box_).lock_broken = false;
            }
            return false;
        }
        self.print_message(if lock { "Klunk!" } else { "Klick!" });
        let o = self.objects.get_mut(box_);
        o.locked = lock;
        if lock {
            o.lock_broken = false;
        }
        o.lock_known = wizard;
        true
    }

    /// Locking hides the doorway at (`x`, `y`) of the Rogue level, which can't
    /// have real locks, unless something is in it; says what that is unless
    /// `quietly`.
    /// C: lock.c:doorlock()
    fn rogue_doorway_vanishes(&mut self, x: i16, y: i16, quietly: bool) -> bool {
        let visible = self.display.vision.can_see_location(x, y);
        if visible {
            self.print_message("A cloud of dust springs up in the older, more primitive doorway.");
        } else {
            self.you_hear("a swoosh.");
        }
        if self.doorway_is_obstructed(x, y, quietly) {
            if visible {
                self.print_message_the("cloud quickly dissipates.");
            }
            return false;
        }
        self.display.block_point(x, y);
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("door_lock() is given a beam's spot, on the map");
        cell.terrain = Terrain::SecretDoor;
        cell.door_flags = D_NODOOR;
        if visible {
            self.print_message_the("doorway vanishes!");
        }
        self.update_location(x, y);
        true
    }

    /// Wand or spell `object` acts on the door at (`x`, `y`): whether that
    /// did anything.
    /// C: lock.c:doorlock()
    pub(crate) fn door_lock(&mut self, object: ObjectId, x: i16, y: i16) -> bool {
        let at = Coord { x, y };
        let o = self.objects.get(object);
        let object_type = o.kind;
        let quietly = o.class == WAND_CLASS && !o.description_known;
        let opening = matches!(object_type, WAN_OPENING | SPE_KNOCK);
        let locking = matches!(object_type, WAN_LOCKING | SPE_WIZARD_LOCK);
        let cell = *self
            .level
            .cell(at)
            .expect("door_lock() is given a beam's spot, on the map");
        if cell.terrain == Terrain::SecretDoor {
            if locking {
                return false;
            }
            let cell = self
                .level
                .cell_mut(at)
                .expect("door_lock() is given a beam's spot, on the map");
            cell.terrain = Terrain::Door;
            cell.door_flags = D_CLOSED | (cell.door_flags & D_TRAPPED);
            self.update_location(x, y);
            if self.display.vision.can_see_location(x, y) {
                self.print_message("A door appears in the wall!");
            }
            if opening {
                return true;
            }
        }
        let mask = self
            .level
            .cell(at)
            .expect("door_lock() is given a beam's spot, on the map")
            .door_flags;
        let mut msg = None;
        let mut result = true;
        let mut loudness = 0;
        if locking {
            if self.topology.is_named(self.hero.level, "rogue") {
                return self.rogue_doorway_vanishes(x, y, quietly);
            }
            if self.doorway_is_obstructed(x, y, quietly) {
                return false;
            }
            if self.level.trap_at(at).is_some() {
                self.print_message(
                    "A cloud of dust springs up in the doorway, but quickly dissipates.",
                );
                return false;
            }
            match mask & !D_TRAPPED {
                D_CLOSED => msg = Some("The door locks!"),
                D_ISOPEN => msg = Some("The door swings shut, and locks!"),
                D_BROKEN => msg = Some("The broken door reassembles and locks!"),
                D_NODOOR => {
                    msg = Some("A cloud of dust springs up and assembles itself into a door!");
                }
                _ => result = false,
            }
            self.display.block_point(x, y);
            let cell = self
                .level
                .cell_mut(at)
                .expect("door_lock() is given a beam's spot, on the map");
            cell.door_flags = D_LOCKED | (mask & D_TRAPPED);
            self.update_location(x, y);
        } else if opening {
            if mask & D_LOCKED != 0 {
                msg = Some("The door unlocks!");
                let cell = self
                    .level
                    .cell_mut(at)
                    .expect("door_lock() is given a beam's spot, on the map");
                cell.door_flags = D_CLOSED | (mask & D_TRAPPED);
            } else {
                result = false;
            }
        } else if mask & (D_LOCKED | D_CLOSED) != 0 {
            let trapped = mask & D_TRAPPED != 0;
            // It breaks, or blows up under a monster.
            let monster = self.level.monster_at_position(x, y).filter(|_| trapped);
            let sees = |g: &Game| match monster {
                Some(monster) => g.can_see_monster(monster),
                None => g.display.vision.can_see_location(x, y),
            };
            let saw = sees(self);
            let cell = self
                .level
                .cell_mut(at)
                .expect("door_lock() is given a beam's spot, on the map");
            cell.door_flags = if trapped { D_NODOOR } else { D_BROKEN };
            if trapped {
                self.display.unblock_point(x, y);
                self.update_location(x, y);
            } else {
                self.recalculate_block_point(x, y);
            }
            let saw = saw | sees(self);
            if !trapped {
                self.update_location(x, y);
            }
            if let Some(monster) = monster {
                self.door_explodes_on(monster, saw);
            } else {
                if self.flags.verbose {
                    if saw && !self.hero.unaware(&self.context) {
                        self.print_message(if trapped {
                            "KABOOM!!  You see a door explode."
                        } else {
                            "The door crashes open!"
                        });
                    } else if !self.hero.deaf() {
                        let how = if !trapped {
                            "crashing sound"
                        } else if self.hero.distance_to(x, y) > 7 * 7 {
                            "distant explosion"
                        } else {
                            "nearby explosion"
                        };
                        self.you_hear(&format!("a {how}."));
                    }
                }
                if !trapped && self.display.vision.full_recalc {
                    self.recalculate_vision(0);
                }
                loudness = if trapped { 40 } else { 20 };
            }
        } else {
            result = false;
        }
        if let Some(msg) = msg
            && self.display.vision.can_see_location(x, y)
        {
            self.print_message(msg);
        }
        if loudness > 0 {
            // Door was destroyed.
            self.wake_monsters_near(x, y, loudness);
            if self.level.shop_room_at(x, y) != 0 {
                self.add_damage(x, y, 0);
            }
        }
        if result && self.context.is_picking_lock_at(Coord { x, y }) {
            // Maybe unseen monster zaps unlocking while hero is picking.
            self.stop_occupation();
            self.context.reset_lock_work();
        }
        result
    }

    /// The hero zaps themselves with `object`: the damage.
    /// C: zap.c:zapyourself()
    /// C: zap.c:cancel_monst()
    /// C: mhitu.c:u_slow_down()
    pub(crate) fn zap_yourself(&mut self, object: ObjectId, ordinary: bool) -> i32 {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let o = self.objects.get(object);
        let (object_type, blessed, special) = (o.kind, o.blessed, i32::from(o.special));
        // zap_command() tracks the wand being zapped through current_wand.
        let tracked = self.context.loop_state.current_wand == Some(object);
        let mut learn_it = true;
        let mut damage = 0;
        match object_type {
            WAN_STRIKING | SPE_FORCE_BOLT => {
                if self.hero.has_property(ANTIMAGIC) {
                    self.shield_effect(x, y);
                    self.print_message("Boing!");
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                } else {
                    if ordinary {
                        self.you("bash yourself!");
                        damage = self.rng.dice(2, 12);
                    } else {
                        damage = self.rng.dice(1 + special, 6);
                    }
                    self.exercise(A_STR, false);
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                }
            }
            WAN_LIGHTNING => {
                let original = self.rng.dice(12, 6);
                if self.hero.has_property(SHOCK_RES) {
                    self.shield_effect(x, y);
                    self.you("zap yourself, but seem unharmed.");
                    self.monsters_notice_resistance(M_SEEN_ELEC);
                    self.golem_hero_absorbs(AD_ELEC, original);
                } else {
                    self.you("shock yourself!");
                    damage = original;
                    self.exercise(A_CON, false);
                    self.monsters_forget_resistance(M_SEEN_ELEC);
                }
                self.destroy_items(AD_ELEC, original);
                let n = self.rng.roll(100);
                self.flash_burn(i64::from(n), true);
            }
            SPE_FIREBALL => {
                self.you("explode a fireball on top of yourself!");
                let damage = self.rng.dice(6, 6);
                self.explode(
                    x,
                    y,
                    10 + ZT_FIRE,
                    damage,
                    BlastSource::Wand(WAN_FIRE),
                    BlastLook::Fiery,
                    false,
                );
            }
            WAN_FIRE | FIRE_HORN => {
                let original = self.rng.dice(12, 6);
                if self.hero.has_property(FIRE_RES) {
                    self.shield_effect(x, y);
                    self.you_feel("rather warm.");
                    self.monsters_notice_resistance(M_SEEN_FIRE);
                    self.golem_hero_absorbs(AD_FIRE, original);
                } else {
                    self.print_message("You've set yourself afire!");
                    damage = original;
                    self.monsters_forget_resistance(M_SEEN_FIRE);
                }
                self.burn_armor(Creature::Hero);
                self.destroy_items(AD_FIRE, original);
                self.ignite_items(self.hero_extras.inventory);
            }
            WAN_COLD | SPE_CONE_OF_COLD | FROST_HORN => {
                let original = self.rng.dice(12, 6);
                if self.hero.has_property(COLD_RES) {
                    self.shield_effect(x, y);
                    self.you_feel("a little chill.");
                    self.monsters_notice_resistance(M_SEEN_COLD);
                    self.golem_hero_absorbs(AD_COLD, original);
                } else {
                    self.you("imitate a popsicle!");
                    damage = original;
                    self.monsters_forget_resistance(M_SEEN_COLD);
                }
                self.destroy_items(AD_COLD, original);
            }
            WAN_MAGIC_MISSILE | SPE_MAGIC_MISSILE => {
                if self.hero.has_property(ANTIMAGIC) {
                    self.shield_effect(x, y);
                    self.print_message_the("missiles bounce!");
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                } else {
                    damage = self.rng.dice(4, 6);
                    self.print_message("Idiot!  You've shot yourself!");
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                }
            }
            WAN_POLYMORPH | SPE_POLYMORPH => {
                if !self.hero.unchanging() {
                    self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
                } else {
                    learn_it = false;
                }
            }
            WAN_CANCELLATION | SPE_CANCELLATION => {
                for o in self.objects.object_chain(self.hero_extras.inventory) {
                    self.cancel_item(o);
                }
                self.display.state.update_status = true;
                self.find_armor_class();
                if self.hero.is_polymorphed() {
                    self.cancel_hero_form();
                }
                learn_it = false;
            }
            SPE_DRAIN_LIFE => {
                // C's Drain_resistance.
                if self.hero.has_property(DRAIN_RES) {
                    learn_it = false;
                } else {
                    self.lose_experience_level(Some("life drainage"));
                }
            }
            WAN_MAKE_INVISIBLE => {
                learn_it = false;
                let blocked = !self.hero.properties[INVIS].blocked.is_empty();
                let msg = !self.hero.invisible() && !self.hero.blind() && !blocked;
                if blocked
                    && let Some(cloak) = self
                        .hero_extras
                        .worn
                        .cloak
                        .filter(|&c| self.objects.get(c).kind == MUMMY_WRAPPING)
                {
                    let name = self.your_object_name(cloak);
                    self.you_feel(&format!("rather itchy under {name}."));
                } else {
                    let n = self.rng.range(15, 31);
                    self.hero.increment_intrinsic_timeout(INVIS, i64::from(n));
                    if msg {
                        learn_it = true;
                        self.update_location(x, y);
                        self.self_invisibility_message();
                    }
                }
            }
            WAN_SPEED_MONSTER => {
                let n = self.rng.range(25, 50);
                self.speed_up(i64::from(n));
            }
            WAN_SLEEP | SPE_SLEEP => {
                if self.hero.has_property(SLEEP_RES) {
                    self.shield_effect(x, y);
                    self.you("don't feel sleepy!");
                    self.monsters_notice_resistance(M_SEEN_SLEEP);
                } else {
                    if ordinary {
                        self.print_message_the("sleep ray hits you!");
                    } else {
                        self.you("fall asleep!");
                    }
                    self.monsters_forget_resistance(M_SEEN_SLEEP);
                    let n = self.rng.roll(50);
                    self.fall_asleep(-n, true);
                }
            }
            WAN_SLOW_MONSTER | SPE_SLOW_MONSTER => {
                let fast = self.hero.properties[FAST].intrinsic;
                if fast & (crate::hero::attributes::TIMEOUT | INTRINSIC) != 0 {
                    self.hero.properties[FAST].intrinsic = 0;
                    if self.hero.fast() {
                        self.your("quickness feels less natural.");
                    } else {
                        self.you("slow down.");
                    }
                    self.exercise(A_DEX, false);
                } else {
                    learn_it = false;
                }
            }
            WAN_TELEPORTATION | SPE_TELEPORT_AWAY => {
                self.teleport_hero(None);
                let (x, y) = (self.hero.previous_position.x, self.hero.previous_position.y);
                learn_it = (self.hero.has_property(TELEPORT_CONTROL) && !self.hero.stunned())
                    || !self.display.vision.could_see(x, y)
                    || self.hero.distance_to(x, y) >= 16;
            }
            WAN_DEATH | SPE_FINGER_OF_DEATH => {
                let t = self.creature_type(Creature::Hero);
                if t.nonliving() || t.is_demon() {
                    learn_it = false;
                    self.print_message(if object_type == WAN_DEATH {
                        "The wand shoots an apparently harmless beam at you."
                    } else {
                        "You seem no deader than before."
                    });
                } else {
                    self.urgent_message("You irradiate yourself with pure energy!");
                    self.urgent_message("You die.");
                    let them = if self.flags.female { "her" } else { "him" };
                    self.hero_dies(
                        crate::end_of_game::Death::Died,
                        crate::end_of_game::Killer::Plain(&format!(
                            "shot {them}self with a death ray"
                        )),
                    );
                }
            }
            WAN_UNDEAD_TURNING | SPE_TURN_UNDEAD => {
                self.hero_is_unturned();
            }
            SPE_HEALING | SPE_EXTRA_HEALING => {
                let extra = object_type == SPE_EXTRA_HEALING;
                let n = self.rng.dice(6, if extra { 8 } else { 4 });
                self.heal_up(n, 0, false, blessed || extra);
                let much = if extra { "much " } else { "" };
                self.you_feel(&format!("{much}better."));
            }
            WAN_LIGHT | EXPENSIVE_CAMERA => {
                let mut n = if object_type == WAN_LIGHT {
                    self.rng.dice(special, 25)
                } else {
                    0
                };
                if n == 0 {
                    n = 5;
                }
                n = self.light_hurts_gremlin_hero(true, n);
                n += self.rng.roll(25);
                learn_it = self.flash_burn(i64::from(n), false);
            }
            WAN_OPENING | SPE_KNOCK => {
                learn_it = false;
                if self.hero.stuck_to.is_some() {
                    // Zapping either self or holder/holdee will release
                    // holder's grasp from the hero or hero's grasp from it.
                    self.release_hold();
                    learn_it = true;
                }
                if self.hero_extras.worn.ball.is_some() {
                    learn_it = true;
                    self.unpunish();
                }
                // The inventory is hit iff hero doesn't escape from a trap.
                if self.holding_trap_frees_hero() {
                    learn_it = true;
                } else {
                    self.box_lock_inventory(object);
                    // Trigger previously escaped trapdoor.
                    self.falling_trap_opens_under_hero(true, &mut learn_it);
                }
            }
            WAN_LOCKING | SPE_WIZARD_LOCK => {
                learn_it = false;
                // Similar logic to opening; the inventory is hit iff no trap
                // is triggered.
                if self.hero.trap_turns != 0 || !self.holding_trap_closes_on_hero(&mut learn_it) {
                    self.box_lock_inventory(object);
                }
            }
            WAN_DIGGING | SPE_DIG | SPE_DETECT_UNSEEN | WAN_NOTHING => learn_it = false,
            WAN_PROBING => {
                let things = self.objects.object_chain(self.hero_extras.inventory);
                self.probing_shows_objects(&things);
                self.update_inventory();
                self.report_hero_status();
            }
            SPE_STONE_TO_FLESH => {
                learn_it = false;
                if self.hero.properties[STONED].intrinsic != 0 {
                    learn_it = true;
                    self.fix_petrification();
                }
                for o in self.objects.object_chain(self.hero_extras.inventory) {
                    learn_it |= self.beam_hit_object(o, object) != 0;
                }
                // Some things may be alike now.
                while self.merge_some_inventory() {}
            }
            // Only a damaged file gives a wand another type.
            _ => {
                learn_it = false;
                self.impossible(&format!("zapyourself: object {} used?", object_type.0));
            }
        }
        // The effect might have used up the wand (freeing it clears
        // current_wand).
        if tracked && self.context.loop_state.current_wand.is_none() {
            learn_it = false;
        }
        if learn_it {
            self.learn_wand(object);
        }
        damage
    }

    /// Merges two of the hero's things that are now alike, if any are.
    fn merge_some_inventory(&mut self) -> bool {
        let list = self.objects.object_chain(self.hero_extras.inventory);
        for (i, &a) in list.iter().enumerate() {
            if !self.objects.get(a).worn_mask.is_empty() {
                continue;
            }
            for &b in &list[i + 1..] {
                if self.merged(a, b).is_some() {
                    return true;
                }
            }
        }
        false
    }

    /// Cancellation hits `trap`, which explodes if it is magical: whether the
    /// hero sees that.
    /// C: zap.c:maybe_explode_trap()
    fn cancelled_trap_explodes(&mut self, trap: usize) -> bool {
        let t = &self.level.traps[trap];
        let (kind, Coord { x, y }) = (i32::from(t.kind), t.position);
        let seen = self.display.vision.can_see_location(x, y);
        match kind {
            MAGIC_PORTAL | VIBRATING_SQUARE => {
                self.shield_effect(x, y);
                if seen {
                    self.level.traps[trap].seen = true;
                    self.update_location(x, y);
                }
                seen
            }
            TELEP_TRAP | LEVEL_TELEP | MAGIC_TRAP | ANTI_MAGIC | POLY_TRAP => {
                let damage = 20 + self.rng.dice(3, 6);
                self.explode(
                    x,
                    y,
                    -i32::from(WAN_CANCELLATION.0),
                    damage,
                    crate::combat::explosions::BlastSource::Trap,
                    crate::combat::explosions::BlastLook::Magical,
                    false,
                );
                if let Some(trap) = self.level.trap_at(Coord { x, y }) {
                    self.delete_trap(trap);
                }
                self.update_location(x, y);
                seen
            }
            _ => false,
        }
    }

    /// C: zap.c:revive_egg()
    pub(crate) fn revive_egg(&mut self, object: ObjectId) {
        let species = self.objects.get(object).corpse_species;
        if species != i32::from(NON_PM.0) && !self.catalog.dead_species(species, true) {
            self.attach_egg_hatch_timeout(object, 0);
        }
    }

    /// A flash, from `lightning` or not, blinds the hero for `duration`
    /// turns: whether the player notices.
    /// C: zap.c:flashburn()
    pub(crate) fn flash_burn(&mut self, duration: i64, lightning: bool) -> bool {
        if self.resists_blinding(Creature::Hero) {
            let shielded = !lightning && self.resists_blinding_by_artifact(Creature::Hero);
            if shielded {
                let hero = self.hero.position;
                self.shield_effect(hero.x, hero.y);
            }
            return shielded;
        }
        self.you("are blinded by the flash!");
        self.make_blinded(duration, false);
        if !self.hero.blind() {
            self.your("vision quickly clears.");
        }
        true
    }

    /// Cancels `object`.
    /// C: zap.c:cancel_item()
    pub(super) fn cancel_item(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, class, special) = (o.kind, o.class, o.special);
        let (worn, wet) = (o.worn_mask, o.blessed || o.cursed);
        if self.objects.carried(object) {
            let ring = worn.intersects(W_RING);
            let mut attributes: &[usize] = &[];
            match object_type {
                RIN_GAIN_STRENGTH if ring => attributes = &[A_STR],
                RIN_GAIN_CONSTITUTION if ring => attributes = &[A_CON],
                RIN_ADORNMENT if ring => attributes = &[A_CHA],
                RIN_INCREASE_ACCURACY if ring => self.hero.to_hit_bonus -= special,
                RIN_INCREASE_DAMAGE if ring => self.hero.damage_bonus -= special,
                RIN_PROTECTION if ring => self.display.state.update_status = true,
                GAUNTLETS_OF_DEXTERITY if worn.contains(W_ARMG) => attributes = &[A_DEX],
                HELM_OF_BRILLIANCE if worn.contains(W_ARMH) => attributes = &[A_INT, A_WIS],
                _ if worn.intersects(W_ARMOR) => self.display.state.update_status = true,
                _ => {}
            }
            for &a in attributes {
                self.hero.attribute_bonus.values[a] -= special;
                self.display.state.update_status = true;
            }
        }
        let enchanted = special != 0
            && (class == ARMOR_CLASS
                || class == WEAPON_CLASS
                || self.objects.is_weapon_tool(&self.catalog, object));
        if self.catalog.object_types.types[object_type.index()].magic
            || enchanted
            || object_type == POT_ACID
            || object_type == POT_SICKNESS
            || (object_type == POT_WATER && wet)
            || object_type == SPE_NOVEL
        {
            let cancelled = if class == WAND_CLASS || object_type == CRYSTAL_BALL {
                -1
            } else {
                0
            };
            use crate::shop::goods::Alteration;
            if special != cancelled
                && !matches!(
                    object_type,
                    WAN_CANCELLATION | MAGIC_LAMP | CANDELABRUM_OF_INVOCATION
                )
            {
                self.pay_for_alteration(object, Alteration::Cancel);
                self.objects.get_mut(object).special = cancelled;
            }
            let o = self.objects.get(object);
            let cost = match class {
                SCROLL_CLASS => Some(Alteration::Cancel),
                SPBOOK_CLASS
                    if object_type != SPE_CANCELLATION && object_type != SPE_BOOK_OF_THE_DEAD =>
                {
                    Some(Alteration::Cancel)
                }
                POTION_CLASS if object_type != POT_WATER => Some(Alteration::Cancel),
                POTION_CLASS if o.cursed => Some(Alteration::Uncurse),
                POTION_CLASS => Some(Alteration::Unbless),
                _ => None,
            };
            if let Some(cost) = cost {
                self.pay_for_alteration(object, cost);
            }
            let o = self.objects.get_mut(object);
            match class {
                SCROLL_CLASS => {
                    o.kind = SCR_BLANK_PAPER;
                    o.special = 0;
                }
                SPBOOK_CLASS
                    if object_type != SPE_CANCELLATION && object_type != SPE_BOOK_OF_THE_DEAD =>
                {
                    o.kind = SPE_BLANK_PAPER;
                    if object_type == SPE_NOVEL {
                        self.objects.blank_novel(&self.catalog, object);
                    }
                }
                POTION_CLASS => {
                    if object_type == POT_SICKNESS || object_type == POT_SEE_INVISIBLE {
                        o.kind = POT_FRUIT_JUICE;
                    } else {
                        o.kind = POT_WATER;
                        // C `odiluted`
                        o.erosion = 0;
                    }
                }
                _ => {}
            }
        }
        let o = self.objects.get(object);
        if o.kind == CORPSE
            && o.timer_count != 0
            && !self.catalog.monster_types[o.corpse_species as usize].is_rider()
        {
            let arg = TimerArg::Object(object);
            let timeout = self.level_extras.peek_timer(REVIVE_MON, arg);
            if timeout != 0 {
                self.stop_timer(REVIVE_MON, arg);
                self.start_timer(timeout, TIMER_OBJECT, ROT_CORPSE, arg);
            }
        }
        self.unbless(object);
        self.uncurse(object);
    }

    /// The hero zaps `object` up or down: whether the effect gives away
    /// what it is.
    /// C: zap.c:zap_updown()
    /// C: invent.c:display_binventory()
    fn zap_up_down(&mut self, object: ObjectId) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let dz = self.hero.dz;
        let object_type = self.objects.get(object).kind;
        let hero_level = self.hero.level;
        let on_planes = self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water");
        let mut disclose = false;
        match object_type {
            WAN_PROBING => {
                let mut found = false;
                if dz < 0 {
                    let ceiling = self.ceiling(Coord { x, y });
                    self.you(&format!("probe towards the {ceiling}."));
                } else {
                    let index = crate::dungeon::level::cell_index(x, y);
                    self.note_level_features();
                    let remembered = self.level.memory[index].last_seen_terrain;
                    found = self.beam_hit_pile(object, x, y, dz) != 0;
                    let surface = self.level.surface_at(x, y);
                    self.zap_map(x, y, object);
                    let surface_name = if surface == Terrain::Ice || surface.is_furniture() {
                        found |= self.level.memory[index].last_seen_terrain != remembered;
                        "it".to_owned()
                    } else {
                        format!("the {}", self.surface(x, y))
                    };
                    self.you(&format!("probe beneath {surface_name}."));
                    found |= self.display_buried_objects(x, y, true) != 0;
                }
                if !found {
                    self.your("probe reveals nothing.");
                }
                return true;
            }
            WAN_OPENING | SPE_KNOCK => {
                // Up or down, but at closed portcullis only.
                let on_quest_stairs = dz > 0
                    && self.level.stairs.iter().any(|s| {
                        !s.is_ladder
                            && !s.up
                            && s.destination.dungeon == hero_level.dungeon
                            && (s.position.x, s.position.y) == (x, y)
                    })
                    && self.topology.is_named(hero_level, "x-strt")
                    && !self.hero.may_go_on_quest(&self.hero_extras);
                if self.level.is_portcullis(x, y)
                    && let Some(span) = self.level.drawbridge_span(x, y)
                {
                    self.open_drawbridge(span);
                    disclose = true;
                } else if on_quest_stairs {
                    self.print_message_the("stairs seem to ripple momentarily.");
                    disclose = true;
                }
                if dz > 0 && self.hero.trap_turns != 0 {
                    // Down will release you from bear trap or web.
                    disclose |= self.holding_trap_frees_hero();
                } else if dz > 0 {
                    // Down will trigger trapdoor, hole, or [spiked-] pit.
                    self.falling_trap_opens_under_hero(false, &mut disclose);
                }
            }
            WAN_STRIKING | SPE_FORCE_BOLT | WAN_LOCKING | SPE_WIZARD_LOCK => {
                let striking = matches!(object_type, WAN_STRIKING | SPE_FORCE_BOLT);
                // Down at open bridge or up or down at open portcullis.
                let at_bridge = if self.level.terrain_at(x, y) == Terrain::DrawbridgeDown {
                    dz > 0
                } else {
                    self.level.is_drawbridge_wall(x, y) && !self.level.is_portcullis(x, y)
                };
                if let Some(span) = self.level.drawbridge_span(x, y).filter(|_| at_bridge) {
                    if striking {
                        self.destroy_drawbridge(span);
                    } else {
                        self.close_drawbridge(span);
                    }
                    disclose = true;
                } else if striking
                    && dz < 0
                    && self.rng.below(3) != 0
                    && !on_planes
                    && !self.underwater()
                    && !self.topology.is_named(hero_level, "x-strt")
                {
                    let ceiling = self.ceiling(Coord { x, y });
                    let head = self.hero.body_part(&self.catalog, HEAD);
                    self.print_message(&format!(
                        "A rock is dislodged from the {ceiling} and falls on your {head}."
                    ));
                    self.rock_falls();
                } else if dz > 0
                    && self.level.trap_at(Coord { x, y }).is_some()
                    && (striking || !self.holding_trap_closes_on_hero(&mut disclose))
                {
                    disclose |= self.zap_changes_hole(striking);
                }
            }
            SPE_STONE_TO_FLESH => {
                if on_planes
                    || self.underwater()
                    || (dz < 0 && self.topology.is_named(hero_level, "x-strt"))
                {
                    self.print_message("Nothing happens.");
                } else if dz < 0 {
                    let face = self.hero.body_part(&self.catalog, FACE);
                    self.print_message(&format!("Blood drips on your {face}."));
                } else if self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_none() {
                    let engraved = self.level.engraving_at(x, y).is_some_and(|e| {
                        self.level.engravings[e].kind == crate::action::engrave::ENGRAVE
                    });
                    if !engraved {
                        if self.is_pool(x, y) || self.level.is_ice(x, y) {
                            self.print_message("Nothing happens.");
                        } else {
                            let how = if self.level.is_lava(x, y) {
                                "boils"
                            } else {
                                "pools"
                            };
                            let place = if self.hero.levitation() {
                                "beneath"
                            } else {
                                "at"
                            };
                            let feet = plural(self.hero.body_part(&self.catalog, FOOT));
                            self.print_message(&format!("Blood {how} {place} your {feet}."));
                        }
                    }
                }
            }
            _ => {}
        }
        if dz > 0 {
            self.beam_hit_pile(object, x, y, dz);
            self.zap_map(x, y, object);
        }
        // A zap upward hits what the hero hides under.
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        if dz < 0
            && self.hero.undetected
            && you.hides_under()
            && let Some(top) = self.level.objects_at[crate::dungeon::level::cell_index(x, y)]
            && self.beam_hit_object(top, object) != 0
        {
            self.hero_hide_under();
            return true;
        }
        disclose
    }

    /// A rock falls on the hero's head.
    pub(in crate::action) fn rock_falls(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let hard = self
            .objects
            .hard_helmet(&self.catalog, self.hero_extras.worn.helmet);
        let damage = self.rng.roll(if hard { 2 } else { 6 });
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, "falling rock");
        let rock = self.make_object_at(ROCK, x, y, false, false);
        // C's xname() sees the rock.
        self.object_name(rock);
        self.stack_object(rock);
        self.update_location(x, y);
    }

    /// Wand or spell `object` takes effect, in the direction chosen.
    /// C: zap.c:weffects()
    /// C: zap.c:zapsetup()
    /// C: zap.c:zapwrapup()
    fn wand_effects(&mut self, object: ObjectId) {
        let object_type = self.objects.get(object).kind;
        let object_class = self.catalog.object_types.types[object_type.index()];
        let (dx, dy) = (self.hero.dx, self.hero.dy);
        // zap_command() tracks the wand being zapped through current_wand.
        let tracked = self.context.loop_state.current_wand == Some(object);
        self.exercise(A_WIS, true);
        let mut disclose = false;
        if self.hero.steed.is_some()
            && object_class.direction != NODIR
            && (dx, dy) == (0, 0)
            && self.hero.dz > 0
            && self.zap_steed(object)
        {
            disclose = true;
        } else if object_class.direction == IMMEDIATE {
            self.context.loop_state.object_zapped = false;
            if self.hero.swallowed {
                let engulfer = self
                    .hero
                    .stuck_to
                    .expect("a swallowed hero is held by the engulfer");
                self.zap_hits_monster(engulfer, object);
            } else if self.hero.dz != 0 {
                disclose = self.zap_up_down(object);
            } else {
                let range = self.rng.range(8, 6);
                self.beam_hit_wand(dx, dy, range, object);
            }
            if self.context.loop_state.object_zapped {
                self.you_feel("shuddering vibrations.");
            }
            self.context.loop_state.object_zapped = false;
        } else if object_class.direction == NODIR {
            self.zap_no_direction(object);
        } else {
            let level = self.hero.experience_level / 2 + 1;
            match object_type {
                WAN_DIGGING | SPE_DIG => self.zap_dig(),
                _ if (SPE_MAGIC_MISSILE..=SPE_FINGER_OF_DEATH).contains(&object_type) => {
                    self.hero_buzz(10 + i32::from(object_type.0 - SPE_MAGIC_MISSILE.0), level);
                }
                _ => {
                    let dice = if object_type == WAN_MAGIC_MISSILE {
                        2
                    } else {
                        6
                    };
                    self.hero_buzz(i32::from(object_type.0 - WAN_MAGIC_MISSILE.0), dice);
                }
            }
            disclose = true;
        }
        // Angering a temple priest brings down his god's lightning, which
        // might have destroyed the wand.
        if tracked && self.context.loop_state.current_wand.is_none() {
            disclose = false;
        }
        if disclose {
            self.learn_wand(object);
            if !object_class.name_known {
                self.more_experienced(0, 10);
            }
        }
    }

    /// Wand or spell `object` acts on what is along its way, for `range`
    /// spots.
    /// C: zap.c:bhit()
    fn beam_hit_wand(&mut self, dx: i32, dy: i32, range: i32, object: ObjectId) {
        let object_type = self.objects.get(object).kind;
        // zap_command() tracks the wand being zapped through current_wand.
        let tracked = self.context.loop_state.current_wand == Some(object);
        let mut range = range;
        let mut broke_shop_door = false;
        self.context.projectile_position = self.hero.position;
        while range > 0 {
            range -= 1;
            // What the beam did may have moved this elsewhere, such as the
            // debris of a drawbridge; as in C, it goes on from there.
            let from = self.context.projectile_position;
            let (x, y) = (from.x + dx as i16, from.y + dy as i16);
            if !crate::dungeon::level::is_on_map(x, y) {
                break;
            }
            self.context.projectile_position = Coord { x, y };
            self.zap_map(x, y, object);
            let terrain = self.level.terrain_at(x, y);
            let remembered_glyph = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
            if let Some(monster) = self.level.monster_at_position(x, y) {
                if self.zap_hits_monster(monster, object) {
                    return;
                }
                // Angering a temple priest brings down his god's lightning,
                // which might have destroyed the wand.
                if tracked && self.context.loop_state.current_wand.is_none() {
                    break;
                }
                range -= 3;
            } else if object_type == WAN_PROBING
                && crate::display::glyph_is_invisible(remembered_glyph)
            {
                self.unmap_object(x, y);
                self.update_location(x, y);
            }
            if self.beam_hit_pile(object, x, y, 0) != 0 {
                range -= 1;
            }
            let is_door = terrain == Terrain::Door || terrain == Terrain::SecretDoor;
            if is_door
                && matches!(
                    object_type,
                    WAN_OPENING
                        | WAN_LOCKING
                        | WAN_STRIKING
                        | SPE_KNOCK
                        | SPE_WIZARD_LOCK
                        | SPE_FORCE_BOLT
                )
                && self.door_lock(object, x, y)
            {
                if self.display.vision.can_see_location(x, y)
                    || (object_type == WAN_STRIKING && !self.hero.deaf())
                {
                    self.learn_wand(object);
                }
                let door = self
                    .level
                    .cell(Coord { x, y })
                    .expect("bhit() stops at the edge of the map");
                if door.door_flags == D_BROKEN && self.level.shop_room_at(x, y) != 0 {
                    broke_shop_door = true;
                    self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                }
            }
            if !zap_position(terrain) || self.level.closed_door(x, y) {
                self.context.projectile_position.x -= dx as i16;
                self.context.projectile_position.y -= dy as i16;
                break;
            }
        }
        if broke_shop_door {
            self.pay_for_damage("destroy", false);
        }
    }

    /// Wand or spell `object` acts on the map at (`x`, `y`).
    /// C: zap.c:zap_map()
    fn zap_map(&mut self, x: i16, y: i16, object: ObjectId) {
        let at = Coord { x, y };
        let object_type = self.objects.get(object).kind;
        let trap = self.level.trap_at(at);
        let mut learn_it = false;
        if let Some(trap) =
            trap.filter(|_| matches!(object_type, WAN_CANCELLATION | SPE_CANCELLATION))
        {
            learn_it |= self.cancelled_trap_explodes(trap);
        }
        if self.hero.dz > 0 {
            let engraving = self
                .level
                .engraving_at(x, y)
                .filter(|&e| self.level.engravings[e].kind != crate::action::engrave::HEADSTONE);
            if let Some(e) = engraving {
                match object_type {
                    WAN_POLYMORPH | SPE_POLYMORPH => {
                        self.level.delete_engraving_at(x, y);
                        let (text, pristine) = self.random_engraving();
                        let moves = self.clock.moves;
                        self.make_engraving_at(x, y, &text, Some(&pristine), moves, 0);
                    }
                    WAN_CANCELLATION | SPE_CANCELLATION | WAN_MAKE_INVISIBLE => {
                        self.level.delete_engraving_at(x, y);
                    }
                    WAN_TELEPORTATION | SPE_TELEPORT_AWAY => self.relocate_engraving(e),
                    SPE_STONE_TO_FLESH => {
                        if self.level.engravings[e].kind == crate::action::engrave::ENGRAVE {
                            self.print_message_the(if self.hero.hallucination() {
                                "floor runs like butter!"
                            } else {
                                "edges on the floor get smoother."
                            });
                            let n = self.rng.dice(2, 4);
                            self.level
                                .wipe_engraving_at(&mut self.rng, x, y, n as i16, true);
                        }
                    }
                    WAN_STRIKING | SPE_FORCE_BOLT => {
                        let n = self.rng.dice(2, 4);
                        self.level
                            .wipe_engraving_at(&mut self.rng, x, y, n as i16, true);
                    }
                    _ => {}
                }
            }
        } else if self.hero.dz == 0 {
            let terrain = self.level.terrain_at(x, y);
            if let Some(span) = self.level.drawbridge_span(x, y) {
                let seen = self.display.vision.can_see_location(span.x, span.y)
                    || self.display.vision.can_see_location(x, y);
                match object_type {
                    WAN_OPENING | SPE_KNOCK => {
                        // The 'closed door' of raised drawbridge.
                        if self.level.is_portcullis(x, y) {
                            learn_it |= seen;
                            self.open_drawbridge(span);
                        }
                    }
                    WAN_LOCKING | SPE_WIZARD_LOCK => {
                        // Span of lowered drawbridge.
                        learn_it |= seen
                            && self.level.terrain_at(span.x, span.y) == Terrain::DrawbridgeDown;
                        self.close_drawbridge(span);
                    }
                    // Not the spot in front of raised bridge, so either span of
                    // lowered bridge or portcullis.
                    WAN_STRIKING | SPE_FORCE_BOLT if terrain != Terrain::DrawbridgeUp => {
                        learn_it = true;
                        self.destroy_drawbridge(span);
                    }
                    _ => {}
                }
            }
        }
        if object_type == WAN_PROBING {
            let index = crate::dungeon::level::cell_index(x, y);
            let old_terrain = self.level.memory[index].last_seen_terrain;
            let old_glyph = self.glyph_at(x, y);
            self.show_map_spot(x, y, false);
            if self.level.memory[index].last_seen_terrain != old_terrain
                || self.glyph_at(x, y) != old_glyph
            {
                learn_it = true;
            }
            let surface = self.level.surface_at(x, y);
            if surface == Terrain::SecretDoor {
                self.secret_door_to_door(at);
                self.recalculate_block_point(x, y);
                self.update_location(x, y);
                if self.display.vision.can_see_location(x, y) {
                    self.print_message("Probing reveals a secret door.");
                    learn_it = true;
                }
            } else if surface == Terrain::SecretCorridor {
                self.level
                    .cell_mut(at)
                    .expect("zap_map() is given a beam's spot, on the map")
                    .terrain = Terrain::Corridor;
                self.display.unblock_point(x, y);
                self.update_location(x, y);
                self.print_message("Probing exposes a secret corridor.");
                learn_it = true;
            } else if (surface == Terrain::Ice || surface.is_furniture()) && self.hero.dz > 0 {
                self.force_decor(true);
                learn_it = true;
            }
            if let Some(t) = trap {
                let trap_type = self.level.traps[t].kind;
                let already = self.level.traps[t].seen;
                self.level.traps[t].seen = true;
                self.update_location(x, y);
                let hallucinating = self.hero.hallucination();
                if !already || hallucinating {
                    let name = self.trap_name(trap_type, false);
                    let the = hallucinating && self.rng.below(4) == 0;
                    let name = if the {
                        format!("{}!", self.catalog.the(&mut self.program, &name))
                    } else {
                        format!("{}.", crate::object::names::grammar::an(&name))
                    };
                    self.you(&format!("find {name}"));
                    learn_it = !hallucinating;
                }
            }
        }
        if learn_it {
            self.learn_wand(object);
        }
    }

    /// The map at (`x`, `y`) becomes known, unless `confused` misses it.
    /// C: detect.c:show_map_spot()
    pub(in crate::action) fn show_map_spot(&mut self, x: i16, y: i16, confused: bool) {
        if confused && self.rng.below(7) != 0 {
            return;
        }
        let at = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        self.level.memory[index].seen_angles = 0xff;
        if self.level.terrain_at(x, y) == Terrain::SecretCorridor {
            self.level
                .cell_mut(at)
                .expect("show_map_spot() is given a spot on the map")
                .terrain = Terrain::Corridor;
            self.display.unblock_point(x, y);
        }
        let old_glyph = self.glyph_at(x, y);
        if self.level.hero_memory {
            self.magic_map_background(x, y, false);
            self.update_location(x, y);
        } else {
            self.magic_map_background(x, y, true);
        }
        if crate::display::glyph_is_invisible(old_glyph)
            && self.level.monster_at_position(x, y).is_none()
        {
            // A remembered, unseen monster that is not there goes; if the hero
            // remembered an object here, that memory is gone too.
            self.unmap_invisible(x, y);
        }
        if !self.level.terrain_at(x, y).is_furniture() {
            let trap = self.level.trap_at(at).filter(|&t| self.level.traps[t].seen);
            if let Some(t) = trap {
                self.map_trap(t, true);
            } else if let Some(e) = self.level.engraving_at(x, y).filter(|_| !confused) {
                self.map_engraving(e, true);
            } else if crate::display::glyph_is_trap(old_glyph)
                || crate::interface::pick_position::glyph_is_object(old_glyph)
            {
                self.show_glyph(x, y, old_glyph);
                if self.level.hero_memory {
                    self.level.memory[index].glyph = old_glyph;
                }
            }
        }
        // Possibly update #overview.
        let room = self
            .level
            .cell(at)
            .expect("show_map_spot() is given a spot on the map")
            .room_no;
        if !confused && room >= crate::dungeon::level::ROOM_OFFSET {
            self.note_room(usize::from(room - crate::dungeon::level::ROOM_OFFSET));
        }
    }
}

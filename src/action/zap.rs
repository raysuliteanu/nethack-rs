// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from zap.c, detect.c, spell.c, lock.c,
// mhitu.c, invent.c, mkobj.c, dothrow.c, trap.c, teleport.c, worn.c, dig.c,
// mthrowu.c, muse.c and apply.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) M. Stephenson 1988
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2012.
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (C) 1990 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! Wands, rays and spells that work like them (`zap.c`).
//! C: zap.c

use crate::combat::explosions::{BlastLook, BlastSource};
use crate::command::item_actions::plural;
use crate::command::{ECMD_CANCEL, ECMD_OK, ECMD_TIME};
use crate::display::{DISP_BEAM, DISP_END};
use crate::dungeon::level::{Coord, Terrain};
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::traits::Creature;
use crate::object::erosion::{EF_GREASE, ErosionOutcome, ErosionType};
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::{FACE, FOOT, HEAD};
use crate::object::types::{IMMEDIATE, NODIR};
use crate::object::{OBJ_FLOOR, OBJ_INVENT};
use crate::tables::ids::*;
use crate::timer::{REVIVE_MON, ROT_CORPSE, TIMER_OBJECT, TimerArg};

/// One in this many zaps of a cursed wand.
/// C: WAND_BACKFIRE_CHANCE
pub const WAND_BACKFIRE_CHANCE: i32 = 100;
/// One in this many tries gets a last charge.
/// C: WAND_WREST_CHANCE
const WAND_WREST_CHANCE: i32 = 121;

/// The state of a door.
/// C: D_*
pub(crate) const D_NODOOR: u8 = 0;
pub(crate) const D_BROKEN: u8 = 1;
const D_ISOPEN: u8 = 2;
const D_CLOSED: u8 = 4;
const D_LOCKED: u8 = 8;
const D_TRAPPED: u8 = 16;

/// Kinds of ray, as remainders of a type by 10. Types 0 to 9 are wands', 10
/// to 19 spells' and 20 to 29 breath.
/// C: ZT_*
pub(crate) const ZT_MAGIC_MISSILE: i32 = 0;
pub(crate) const ZT_FIRE: i32 = 1;
pub(crate) const ZT_POISON_GAS: i32 = 6;
pub(crate) const ZT_ACID: i32 = 7;
pub(crate) const ZT_COLD: i32 = 2;
pub(crate) const ZT_SLEEP: i32 = 3;
pub(crate) const ZT_DEATH: i32 = 4;
pub(crate) const ZT_LIGHTNING: i32 = 5;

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

/// How one thing and several are destroyed, and what that kills.
/// C: destroy_strings[]
pub(crate) const DESTROY_STRINGS: [[&str; 3]; 7] = [
    [
        "freezes and shatters",
        "freeze and shatter",
        "shattered potion",
    ],
    ["boils and explodes", "boil and explode", "boiling potion"],
    [
        "ignites and explodes",
        "ignite and explode",
        "exploding potion",
    ],
    [
        "catches fire and burns",
        "catch fire and burn",
        "burning scroll",
    ],
    ["catches fire and burns", "", "burning book"],
    ["turns to dust and vanishes", "", ""],
    ["breaks apart and explodes", "", "exploding wand"],
];

/// C: materialnm[]
pub const MATERIALNM: [&str; 22] = [
    "mysterious",
    "liquid",
    "wax",
    "organic",
    "flesh",
    "paper",
    "cloth",
    "leather",
    "wooden",
    "bone",
    "dragonhide",
    "iron",
    "metal",
    "copper",
    "silver",
    "gold",
    "platinum",
    "mithril",
    "plastic",
    "glass",
    "gemstone",
    "stone",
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

/// C: zap.c:zap_ok()
fn zap_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).class == WAND_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

/// Rays pass through.
/// C macro: rm.h:ZAP_POS()
pub(crate) fn zap_position(terrain: Terrain) -> bool {
    !terrain.is_obstructed()
}

impl Game {
    /// Whether `wand` has a charge to zap, which is used up.
    /// C: zap.c:zappable()
    pub fn zappable(&mut self, wand: ObjectId) -> bool {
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
    pub fn learn_wand(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.class == SPBOOK_CLASS {
            return;
        }
        let object_type = o.kind;
        if self.object_types.types[object_type as usize].name_known {
            self.observe_object(object);
        } else {
            if !self.blind() {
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
        let damage_taken = self.maybe_half_physical_damage(damage);
        let verb = if ordinary { "zapped" } else { "blasted" };
        let cause = format!("{verb} by light");
        self.lose_hit_points(damage_taken, crate::end_of_game::Killer::Plain(&cause));
        damage
    }

    /// Zaps wand (or spell) `object`, which needs no direction.
    /// C: zap.c:zapnodir()
    pub fn zap_no_direction(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, description_known) = (o.kind, o.description_known);
        let mut known = false;
        match object_type {
            WAN_LIGHT | SPE_LIGHT => {
                known = description_known && !self.blind();
                self.light_room(true, Some(object));
                self.light_hurts_gremlin_hero(true, 5);
            }
            WAN_SECRET_DOOR_DETECTION | SPE_DETECT_UNSEEN => {
                known = description_known;
                self.find_hidden();
            }
            WAN_STASIS => {
                let until = self.moves + i64::from(self.rng.range(21, 10));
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
            if !self.object_types.types[object_type as usize].name_known {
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
            let cell = *g.level.cell(at).expect("on the map");
            if cell.terrain == Terrain::SecretDoor {
                let symbol = if cell.horizontal { S_hcdoor } else { S_vcdoor };
                let glyph = g.map_symbol_glyph(symbol);
                g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                g.secret_door_to_door(at);
                g.recalculate_block_point(x, y);
                g.magic_map_background(x, y, false);
                let glyph = g.back_to_glyph(x, y);
                g.found_one(x, y, glyph);
                found[0] += 1;
            } else if cell.terrain == Terrain::SecretCorridor {
                let glyph = g.map_symbol_glyph(S_corr);
                g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                g.level.cell_mut(at).expect("on the map").terrain = Terrain::Corridor;
                g.unblock_point(x, y);
                g.magic_map_background(x, y, false);
                g.found_one(x, y, glyph);
                found[1] += 1;
            }
            let trap = g.trap_at(at).filter(|&t| {
                let t = &g.level.traps[t];
                !t.seen && i32::from(t.kind) != STATUE_TRAP
            });
            if let Some(t) = trap {
                let trap_type = i32::from(g.level.traps[t].kind);
                let glyph = g.map_symbol_glyph(S_arrow_trap + trap_type as u32 - 1);
                g.flash_glyph_at(x, y, glyph, FOUND_FLASH_COUNT);
                g.level.traps[t].seen = true;
                g.sense_trap(Some(t), trap_type, at, false);
                g.found_one(x, y, glyph);
                found[2] += 1;
            }
            let cell = g.level.cell(at).expect("on the map");
            if g.closed_door(x, y) && cell.door_flags & D_TRAPPED != 0 {
                g.find_trapped(at, TRAPPED_DOOR, FOUND_FLASH_COUNT);
                found[2] += 1;
            }
            let monster = g.monster_at_position(x, y);
            let mut lists = vec![g.level.buried_objects, g.level.floor_objects];
            lists.extend(monster.map(|m| g.monsters.get(m).inventory));
            if g.hero_at(x, y) {
                lists.push(g.inventory);
            }
            for list in lists {
                found[2] += g.find_trapped_boxes(list, at, FOUND_FLASH_COUNT);
            }
            let hidden = monster.filter(|&m| {
                let it = g.monsters.get(m);
                !g.can_spot_monster(m) || it.undetected || it.appearance_kind() != 0
            });
            if let Some(monster) = hidden {
                let t = g.monster_type_of(monster);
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
        let glyph = self.map_symbol_glyph(S_arrow_trap + kind as u32 - 1);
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
        let blind = self.blind();
        let save = self.vision.vision_array(x, y);
        if !blind {
            use crate::display::vision::{COULD_SEE, IN_SIGHT};
            self.vision.set_vision_array(x, y, COULD_SEE | IN_SIGHT);
        }
        self.update_location(x, y);
        self.vision.set_vision_array(x, y, save);
    }

    /// Casts spell `pseudo`, which works as a wand does.
    /// C: spell.c:spelleffects()
    pub fn zap_spell(&mut self, pseudo: ObjectId, at_hero: bool) {
        let object_type = self.objects.get(pseudo).kind;
        if self.object_types.types[object_type as usize].direction == NODIR {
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
                    damage = self.maybe_half_physical_damage(damage);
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
    pub fn zap_command(&mut self) -> i32 {
        if self.monster_types[self.hero.current_species as usize].has_no_hands() {
            self.you("aren't able to zap anything in your current form.");
            return ECMD_OK;
        }
        if self.check_capacity(None) {
            return ECMD_OK;
        }
        let Some(Chosen::Object(object)) = self.get_object("zap", zap_ok, false, false) else {
            return ECMD_CANCEL;
        };
        self.charge_for_use(object, false);
        let o = self.objects.get(object);
        let (object_type, cursed) = (o.kind, o.cursed);
        let need_dir = self.object_types.types[object_type as usize].direction != NODIR;
        let mut wand = Some(object);
        if !self.zappable(object) {
            self.print_message("Nothing happens.");
        } else if cursed && self.rng.below(WAND_BACKFIRE_CHANCE) == 0 {
            self.backfire(object);
            self.exercise(A_STR, false);
            return ECMD_TIME;
        } else if need_dir && !self.get_direction(None) {
            if !self.blind() {
                let name = self.object_name(object);
                let name = self.the_upper(&name);
                self.print_message(&format!("{name} glows and fades."));
            }
        } else if need_dir && (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
            let damage = self.zap_yourself(object, true);
            if damage != 0 {
                let damage = self.maybe_half_physical_damage(damage);
                let him = if self.flags.female { "her" } else { "him" };
                let what = self.killer_object_name(object);
                let story = format!("zapped {him}self with {what}");
                self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
            }
        } else {
            self.loop_state.current_wand = Some(object);
            self.wand_effects(object);
            wand = self.loop_state.current_wand.take();
        }
        match wand {
            Some(object) if self.objects.get(object).special < 0 => {
                let name = self.the_object_with_verb(object, Some("turn"));
                self.print_message(&format!("{name} to dust."));
                self.use_up_all(object);
            }
            _ => self.update_inventory(),
        }
        ECMD_TIME
    }

    /// Cursed wand `object` blows up.
    /// C: zap.c:backfire()
    fn backfire(&mut self, object: ObjectId) {
        self.objects.get_mut(object).in_use = true;
        let name = self.object_name(object);
        let name = self.the_upper(&name);
        self.print_message(&format!("{name} suddenly explodes!"));
        let n = i32::from(self.objects.get(object).special) + 2;
        let damage = self.rng.dice(n, 6);
        let damage = self.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, "exploding wand");
        self.use_up_all(object);
    }

    /// Locks or unlocks the boxes the hero carries, with `object`.
    /// C: zap.c:boxlock_invent()
    fn box_lock_inventory(&mut self, object: ObjectId) {
        let mut boxing = false;
        for o in self.objects.object_chain(self.inventory) {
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
    pub fn box_lock(&mut self, box_: ObjectId, object: ObjectId) -> bool {
        let lock = match self.objects.get(object).kind {
            WAN_LOCKING | SPE_WIZARD_LOCK => true,
            WAN_OPENING | SPE_KNOCK => false,
            _ => return false,
        };
        let changed = self.locks_box(box_, lock);
        if changed {
            self.abandon_lock_of(Some(box_));
        }
        changed
    }

    /// Locks or unlocks `box_` by magic; false if it was so already.
    /// C: lock.c:boxlock()
    pub(crate) fn locks_box(&mut self, box_: ObjectId, lock: bool) -> bool {
        let wizard = self.role.species == PM_WIZARD;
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
        let visible = self.vision.can_see_location(x, y);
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
        self.block_point(x, y);
        let cell = self.level.cell_mut(Coord { x, y }).expect("on the map");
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
        let cell = *self.level.cell(at).expect("on the map");
        if cell.terrain == Terrain::SecretDoor {
            if locking {
                return false;
            }
            let cell = self.level.cell_mut(at).expect("on the map");
            cell.terrain = Terrain::Door;
            cell.door_flags = D_CLOSED | (cell.door_flags & D_TRAPPED);
            self.update_location(x, y);
            if self.vision.can_see_location(x, y) {
                self.print_message("A door appears in the wall!");
            }
            if opening {
                return true;
            }
        }
        let mask = self.level.cell(at).expect("on the map").door_flags;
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
            if self.trap_at(at).is_some() {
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
            self.block_point(x, y);
            let cell = self.level.cell_mut(at).expect("on the map");
            cell.door_flags = D_LOCKED | (mask & D_TRAPPED);
            self.update_location(x, y);
        } else if opening {
            if mask & D_LOCKED != 0 {
                msg = Some("The door unlocks!");
                let cell = self.level.cell_mut(at).expect("on the map");
                cell.door_flags = D_CLOSED | (mask & D_TRAPPED);
            } else {
                result = false;
            }
        } else if mask & (D_LOCKED | D_CLOSED) != 0 {
            let trapped = mask & D_TRAPPED != 0;
            // It breaks, or blows up under a monster.
            let monster = self.monster_at_position(x, y).filter(|_| trapped);
            let sees = |g: &Game| match monster {
                Some(monster) => g.can_see_monster(monster),
                None => g.vision.can_see_location(x, y),
            };
            let saw = sees(self);
            let cell = self.level.cell_mut(at).expect("on the map");
            cell.door_flags = if trapped { D_NODOOR } else { D_BROKEN };
            if trapped {
                self.unblock_point(x, y);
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
                    if saw && !self.unaware() {
                        self.print_message(if trapped {
                            "KABOOM!!  You see a door explode."
                        } else {
                            "The door crashes open!"
                        });
                    } else if !self.deaf() {
                        let how = if !trapped {
                            "crashing sound"
                        } else if self.distance_to_hero(x, y) > 7 * 7 {
                            "distant explosion"
                        } else {
                            "nearby explosion"
                        };
                        self.you_hear(&format!("a {how}."));
                    }
                }
                if !trapped && self.vision.full_recalc {
                    self.recalculate_vision(0);
                }
                loudness = if trapped { 40 } else { 20 };
            }
        } else {
            result = false;
        }
        if let Some(msg) = msg
            && self.vision.can_see_location(x, y)
        {
            self.print_message(msg);
        }
        if loudness > 0 {
            // Door was destroyed.
            self.wake_monsters_near(x, y, loudness);
            if self.shop_room_at(x, y) != 0 {
                self.add_damage(x, y, 0);
            }
        }
        if result && self.is_picking_lock_at(x, y) {
            // Maybe unseen monster zaps unlocking while hero is picking.
            self.stop_occupation();
            self.reset_lock_work();
        }
        result
    }

    /// The hero zaps themselves with `object`: the damage.
    /// C: zap.c:zapyourself()
    /// C: zap.c:cancel_monst()
    /// C: mhitu.c:u_slow_down()
    pub fn zap_yourself(&mut self, object: ObjectId, ordinary: bool) -> i32 {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let o = self.objects.get(object);
        let (object_type, blessed, special) = (o.kind, o.blessed, i32::from(o.special));
        let mut learn_it = true;
        let mut damage = 0;
        match object_type {
            WAN_STRIKING | SPE_FORCE_BOLT => {
                if self.has_property(ANTIMAGIC) {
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
                if self.has_property(SHOCK_RES) {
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
                if self.has_property(FIRE_RES) {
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
                self.ignite_items(self.inventory);
            }
            WAN_COLD | SPE_CONE_OF_COLD | FROST_HORN => {
                let original = self.rng.dice(12, 6);
                if self.has_property(COLD_RES) {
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
                if self.has_property(ANTIMAGIC) {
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
                if !self.unchanging() {
                    self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
                } else {
                    learn_it = false;
                }
            }
            WAN_CANCELLATION | SPE_CANCELLATION => {
                for o in self.objects.object_chain(self.inventory) {
                    self.cancel_item(o);
                }
                self.display_state.update_status = true;
                self.find_armor_class();
                if self.hero_polymorphed() {
                    self.cancel_hero_form();
                }
                learn_it = false;
            }
            SPE_DRAIN_LIFE => {
                // C's Drain_resistance.
                if self.has_property(DRAIN_RES) {
                    learn_it = false;
                } else {
                    self.lose_experience_level(Some("life drainage"));
                }
            }
            WAN_MAKE_INVISIBLE => {
                learn_it = false;
                let blocked = self.hero.properties[INVIS].blocked != 0;
                let msg = !self.invisible() && !self.blind() && !blocked;
                if blocked
                    && let Some(cloak) = self
                        .worn
                        .cloak
                        .filter(|&c| self.objects.get(c).kind == MUMMY_WRAPPING)
                {
                    let name = self.your_object_name(cloak);
                    self.you_feel(&format!("rather itchy under {name}."));
                } else {
                    let n = self.rng.range(15, 31);
                    self.increment_intrinsic_timeout(INVIS, i64::from(n));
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
                if self.has_property(SLEEP_RES) {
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
                    if self.fast() {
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
                let (x, y) = (self.hero.previous_x, self.hero.previous_y);
                learn_it = (self.has_property(TELEPORT_CONTROL) && !self.stunned())
                    || !self.vision.could_see(x, y)
                    || self.distance_to_hero(x, y) >= 16;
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
                if self.worn.ball.is_some() {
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
                let things = self.objects.object_chain(self.inventory);
                self.probe_objects(&things);
                self.update_inventory();
                self.report_hero_status();
            }
            SPE_STONE_TO_FLESH => {
                learn_it = false;
                if self.hero.properties[STONED].intrinsic != 0 {
                    learn_it = true;
                    self.fix_petrification();
                }
                for o in self.objects.object_chain(self.inventory) {
                    learn_it |= self.beam_hit_object(o, object) != 0;
                }
                // Some things may be alike now.
                while self.merge_some_inventory() {}
            }
            _ => panic!("zapyourself: object {object_type} used?"),
        }
        if learn_it {
            self.learn_wand(object);
        }
        damage
    }

    /// Merges two of the hero's things that are now alike, if any are.
    fn merge_some_inventory(&mut self) -> bool {
        let list = self.objects.object_chain(self.inventory);
        for (i, &a) in list.iter().enumerate() {
            if self.objects.get(a).worn_mask != 0 {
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
        let seen = self.vision.can_see_location(x, y);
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
                    -i32::from(WAN_CANCELLATION),
                    damage,
                    crate::combat::explosions::BlastSource::Trap,
                    crate::combat::explosions::BlastLook::Magical,
                    false,
                );
                if let Some(trap) = self.trap_at(Coord { x, y }) {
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
        if species != i32::from(NON_PM) && !self.dead_species(species, true) {
            self.attach_egg_hatch_timeout(object, 0);
        }
    }

    /// A flash, from `lightning` or not, blinds the hero for `duration`
    /// turns: whether the player notices.
    /// C: zap.c:flashburn()
    pub fn flash_burn(&mut self, duration: i64, lightning: bool) -> bool {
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
        if !self.blind() {
            self.your("vision quickly clears.");
        }
        true
    }

    /// Cancels `object`.
    /// C: zap.c:cancel_item()
    pub fn cancel_item(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, class, special) = (o.kind, o.class, o.special);
        let (worn, wet) = (o.worn_mask, o.blessed || o.cursed);
        if self.carried(object) {
            let ring = worn & W_RING != 0;
            let mut attributes: &[usize] = &[];
            match object_type {
                RIN_GAIN_STRENGTH if ring => attributes = &[A_STR],
                RIN_GAIN_CONSTITUTION if ring => attributes = &[A_CON],
                RIN_ADORNMENT if ring => attributes = &[A_CHA],
                RIN_INCREASE_ACCURACY if ring => self.hero.to_hit_bonus -= special,
                RIN_INCREASE_DAMAGE if ring => self.hero.damage_bonus -= special,
                RIN_PROTECTION if ring => self.display_state.update_status = true,
                GAUNTLETS_OF_DEXTERITY if worn & W_ARMG != 0 => attributes = &[A_DEX],
                HELM_OF_BRILLIANCE if worn & W_ARMH != 0 => attributes = &[A_INT, A_WIS],
                _ if worn & W_ARMOR != 0 => self.display_state.update_status = true,
                _ => {}
            }
            for &a in attributes {
                self.hero.attribute_bonus.values[a] -= special;
                self.display_state.update_status = true;
            }
        }
        let enchanted = special != 0
            && (class == ARMOR_CLASS || class == WEAPON_CLASS || self.is_weapon_tool(object));
        if self.object_types.types[object_type as usize].magic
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
                        self.blank_novel(object);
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
            && !self.monster_types[o.corpse_species as usize].is_rider()
        {
            let arg = TimerArg::Object(object);
            let timeout = self.peek_timer(REVIVE_MON, arg);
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
                    let ceiling = self.ceiling(x, y);
                    self.you(&format!("probe towards the {ceiling}."));
                } else {
                    let index = crate::dungeon::level::cell_index(x, y);
                    self.note_level_features();
                    let remembered = self.level.memory[index].last_seen_terrain;
                    found = self.beam_hit_pile(object, x, y, dz) != 0;
                    let surface = self.surface_at(x, y);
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
                    && !self.may_go_on_quest();
                if self.is_portcullis(x, y)
                    && let Some(span) = self.drawbridge_span(x, y)
                {
                    self.open_drawbridge(span.x, span.y);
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
                let at_bridge = if self.terrain_at(x, y) == Terrain::DrawbridgeDown {
                    dz > 0
                } else {
                    self.is_drawbridge_wall(x, y) && !self.is_portcullis(x, y)
                };
                if let Some(span) = self.drawbridge_span(x, y).filter(|_| at_bridge) {
                    if striking {
                        self.destroy_drawbridge(span.x, span.y);
                    } else {
                        self.close_drawbridge(span.x, span.y);
                    }
                    disclose = true;
                } else if striking
                    && dz < 0
                    && self.rng.below(3) != 0
                    && !on_planes
                    && !self.underwater()
                    && !self.topology.is_named(hero_level, "x-strt")
                {
                    let ceiling = self.ceiling(x, y);
                    let head = self.body_part(HEAD);
                    self.print_message(&format!(
                        "A rock is dislodged from the {ceiling} and falls on your {head}."
                    ));
                    self.rock_falls();
                } else if dz > 0
                    && self.trap_at(Coord { x, y }).is_some()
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
                    let face = self.body_part(FACE);
                    self.print_message(&format!("Blood drips on your {face}."));
                } else if self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_none() {
                    let engraved = self.engraving_at(x, y).is_some_and(|e| {
                        self.level.engravings[e].kind == crate::action::engrave::ENGRAVE
                    });
                    if !engraved {
                        if self.is_pool(x, y) || self.is_ice(x, y) {
                            self.print_message("Nothing happens.");
                        } else {
                            let how = if self.is_lava(x, y) { "boils" } else { "pools" };
                            let place = if self.levitation() { "beneath" } else { "at" };
                            let feet = plural(self.body_part(FOOT));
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
        let you = &self.monster_types[self.hero.current_species as usize];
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
    fn rock_falls(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let hard = self.hard_helmet(self.worn.helmet);
        let damage = self.rng.roll(if hard { 2 } else { 6 });
        let damage = self.maybe_half_physical_damage(damage);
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
    pub fn wand_effects(&mut self, object: ObjectId) {
        let object_type = self.objects.get(object).kind;
        let object_class = self.object_types.types[object_type as usize];
        let (dx, dy) = (self.hero.dx, self.hero.dy);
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
            self.loop_state.object_zapped = false;
            if self.hero.swallowed {
                let engulfer = self.hero.stuck_to.expect("what swallowed the hero");
                self.zap_hits_monster(engulfer, object);
            } else if self.hero.dz != 0 {
                disclose = self.zap_up_down(object);
            } else {
                let range = self.rng.range(8, 6);
                self.beam_hit_wand(dx, dy, range, object);
            }
            if self.loop_state.object_zapped {
                self.you_feel("shuddering vibrations.");
            }
            self.loop_state.object_zapped = false;
        } else if object_class.direction == NODIR {
            self.zap_no_direction(object);
        } else {
            let level = self.hero.experience_level / 2 + 1;
            match object_type {
                WAN_DIGGING | SPE_DIG => self.zap_dig(),
                SPE_MAGIC_MISSILE..=SPE_FINGER_OF_DEATH => {
                    self.hero_buzz(10 + i32::from(object_type - SPE_MAGIC_MISSILE), level);
                }
                _ => {
                    let dice = if object_type == WAN_MAGIC_MISSILE {
                        2
                    } else {
                        6
                    };
                    self.hero_buzz(i32::from(object_type - WAN_MAGIC_MISSILE), dice);
                }
            }
            disclose = true;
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
        let mut range = range;
        let mut broke_shop_door = false;
        self.projectile_position = self.hero.position;
        while range > 0 {
            range -= 1;
            // What the beam did may have moved this elsewhere, such as the
            // debris of a drawbridge; as in C, it goes on from there.
            let from = self.projectile_position;
            let (x, y) = (from.x + dx as i16, from.y + dy as i16);
            if !crate::dungeon::teleport::is_on_map(x, y) {
                break;
            }
            self.projectile_position = Coord { x, y };
            self.zap_map(x, y, object);
            let terrain = self.terrain_at(x, y);
            let remembered_glyph = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
            if let Some(monster) = self.monster_at_position(x, y) {
                if self.zap_hits_monster(monster, object) {
                    return;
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
                if self.vision.can_see_location(x, y)
                    || (object_type == WAN_STRIKING && !self.deaf())
                {
                    self.learn_wand(object);
                }
                let door = self.level.cell(Coord { x, y }).expect("on the map");
                if door.door_flags == D_BROKEN && self.shop_room_at(x, y) != 0 {
                    broke_shop_door = true;
                    self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                }
            }
            if !zap_position(terrain) || self.closed_door(x, y) {
                self.projectile_position.x -= dx as i16;
                self.projectile_position.y -= dy as i16;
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
        let trap = self.trap_at(at);
        let mut learn_it = false;
        if let Some(trap) =
            trap.filter(|_| matches!(object_type, WAN_CANCELLATION | SPE_CANCELLATION))
        {
            learn_it |= self.cancelled_trap_explodes(trap);
        }
        if self.hero.dz > 0 {
            let engraving = self
                .engraving_at(x, y)
                .filter(|&e| self.level.engravings[e].kind != crate::action::engrave::HEADSTONE);
            if let Some(e) = engraving {
                match object_type {
                    WAN_POLYMORPH | SPE_POLYMORPH => {
                        self.delete_engraving_at(x, y);
                        let (text, pristine) = self.random_engraving();
                        let moves = self.moves;
                        self.make_engraving_at(x, y, &text, Some(&pristine), moves, 0);
                    }
                    WAN_CANCELLATION | SPE_CANCELLATION | WAN_MAKE_INVISIBLE => {
                        self.delete_engraving_at(x, y);
                    }
                    WAN_TELEPORTATION | SPE_TELEPORT_AWAY => self.relocate_engraving(e),
                    SPE_STONE_TO_FLESH => {
                        if self.level.engravings[e].kind == crate::action::engrave::ENGRAVE {
                            self.print_message_the(if self.hallucination() {
                                "floor runs like butter!"
                            } else {
                                "edges on the floor get smoother."
                            });
                            let n = self.rng.dice(2, 4);
                            self.wipe_engraving_at(x, y, n as i16, true);
                        }
                    }
                    WAN_STRIKING | SPE_FORCE_BOLT => {
                        let n = self.rng.dice(2, 4);
                        self.wipe_engraving_at(x, y, n as i16, true);
                    }
                    _ => {}
                }
            }
        } else if self.hero.dz == 0 {
            let terrain = self.terrain_at(x, y);
            if let Some(span) = self.drawbridge_span(x, y) {
                let seen = self.vision.can_see_location(span.x, span.y)
                    || self.vision.can_see_location(x, y);
                match object_type {
                    WAN_OPENING | SPE_KNOCK => {
                        // The 'closed door' of raised drawbridge.
                        if self.is_portcullis(x, y) {
                            learn_it |= seen;
                            self.open_drawbridge(span.x, span.y);
                        }
                    }
                    WAN_LOCKING | SPE_WIZARD_LOCK => {
                        // Span of lowered drawbridge.
                        learn_it |=
                            seen && self.terrain_at(span.x, span.y) == Terrain::DrawbridgeDown;
                        self.close_drawbridge(span.x, span.y);
                    }
                    // Not the spot in front of raised bridge, so either span of
                    // lowered bridge or portcullis.
                    WAN_STRIKING | SPE_FORCE_BOLT if terrain != Terrain::DrawbridgeUp => {
                        learn_it = true;
                        self.destroy_drawbridge(span.x, span.y);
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
            let surface = self.surface_at(x, y);
            if surface == Terrain::SecretDoor {
                self.secret_door_to_door(at);
                self.recalculate_block_point(x, y);
                self.update_location(x, y);
                if self.vision.can_see_location(x, y) {
                    self.print_message("Probing reveals a secret door.");
                    learn_it = true;
                }
            } else if surface == Terrain::SecretCorridor {
                self.level.cell_mut(at).expect("on the map").terrain = Terrain::Corridor;
                self.unblock_point(x, y);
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
                let hallucinating = self.hallucination();
                if !already || hallucinating {
                    let name = self.trap_name(trap_type, false);
                    let the = hallucinating && self.rng.below(4) == 0;
                    let name = if the {
                        format!("{}!", self.the(&name))
                    } else {
                        format!("{}.", crate::object::names::an(&name))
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
    pub fn show_map_spot(&mut self, x: i16, y: i16, confused: bool) {
        if confused && self.rng.below(7) != 0 {
            return;
        }
        let at = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        self.level.memory[index].seen_angles = 0xff;
        if self.terrain_at(x, y) == Terrain::SecretCorridor {
            self.level.cell_mut(at).expect("on the map").terrain = Terrain::Corridor;
            self.unblock_point(x, y);
        }
        let old_glyph = self.glyph_at(x, y);
        if self.level.hero_memory {
            self.magic_map_background(x, y, false);
            self.update_location(x, y);
        } else {
            self.magic_map_background(x, y, true);
        }
        if !self.terrain_at(x, y).is_furniture() {
            let trap = self.trap_at(at).filter(|&t| self.level.traps[t].seen);
            if let Some(t) = trap {
                self.map_trap(t, true);
            } else if let Some(e) = self.engraving_at(x, y).filter(|_| !confused) {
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
        let room = self.level.cell(at).expect("on the map").room_no;
        if !confused && room >= crate::dungeon::level::ROOM_OFFSET {
            self.note_room(usize::from(room - crate::dungeon::level::ROOM_OFFSET));
        }
    }

    /// Wand or spell `wand` acts on the objects at (`x`, `y`): how many
    /// it affected.
    /// C: zap.c:bhitpile()
    /// C: mkobj.c:recreate_pile_at()
    pub(crate) fn beam_hit_pile(&mut self, wand: ObjectId, x: i16, y: i16, dz: i32) -> i32 {
        let index = crate::dungeon::level::cell_index(x, y);
        if self.level.objects_at[index].is_none() {
            return 0;
        }
        // Under the top item, zapping up hits only that, and down skips it.
        let hides =
            dz != 0 && self.hero.undetected && self.creature_type(Creature::Hero).hides_under();
        let mut first = true;
        let object_type = self.objects.get(wand).kind;
        if matches!(object_type, SPE_FORCE_BOLT | WAN_STRIKING) {
            let top = self.level.objects_at[index];
            // Not left to break_statue(), which might change the next object.
            if let Some(trap) = self.trap_at(Coord { x, y })
                && i32::from(self.level.traps[trap].kind) == STATUE_TRAP
                && self
                    .statue_trap_goes_off(trap, Coord { x, y }, true)
                    .is_some()
            {
                self.learn_wand(wand);
            }
            if self.level.objects_at[index] != top {
                first = false; // The top item was the statue.
            }
        }
        self.loop_state.polymorph_zapped = None;
        let mut hit = 0;
        let mut next = self.level.objects_at[index];
        while let Some(object) = next {
            let o = self.objects.get(object);
            next = o.next_here;
            if hides {
                let is_first = std::mem::take(&mut first);
                if is_first == (dz > 0) {
                    continue;
                }
            }
            if o.location == OBJ_FLOOR && (o.x, o.y) == (x, y) {
                hit += self.beam_hit_object(object, wand);
            }
        }
        if let Some(material) = self.loop_state.polymorph_zapped.take() {
            self.create_polymorph_monster(index, material);
        }
        // Boulders belong on top.
        let mut previous_type = BOULDER;
        let pile = self.objects.next_here_chain(self.level.objects_at[index]);
        for &o in &pile {
            let object_type = self.objects.get(o).kind;
            if object_type == BOULDER && previous_type != BOULDER {
                for &o in &pile {
                    self.extract_object(o);
                }
                for &o in pile.iter().rev() {
                    self.place_object(o, x, y);
                }
                break;
            }
            previous_type = object_type;
        }
        if hides {
            self.maybe_unhide_at(x, y); // The pile may be gone.
        }
        self.fill_pit(x, y);
        hit
    }

    /// Wand or spell `wand` acts on `object`: 1 if it has an effect.
    /// C: zap.c:bhito()
    /// C: dothrow.c:hero_breaks()
    /// C: dothrow.c:breaks()
    pub(crate) fn beam_hit_object(&mut self, object: ObjectId, wand: ObjectId) -> i32 {
        if object == wand {
            return 0;
        }
        if self.objects.get(object).bypass {
            if self.action_context.bypasses {
                return 0;
            }
            self.objects.get_mut(object).bypass = false;
        }
        if Some(object) == self.worn.ball {
            return 0;
        }
        if Some(object) == self.worn.chain {
            if !matches!(self.objects.get(wand).kind, WAN_OPENING | SPE_KNOCK) {
                return 0;
            }
            self.unpunish();
            self.learn_wand(wand);
            return 1;
        }
        let o = self.objects.get(object);
        let (object_type, x, y) = (o.kind, o.x, o.y);
        let boxy = matches!(object_type, LARGE_BOX | CHEST);
        let mut result = 1;
        let mut learn_it = false;
        match self.objects.get(wand).kind {
            WAN_POLYMORPH | SPE_POLYMORPH => {
                if self.object_unpolymorphable(object) {
                    result = 0;
                } else {
                    if self.first_breach(|c| &mut c.polymorphed_objects) {
                        let text = format!("polymorphed {} first object", self.hero_his());
                        self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
                    }
                    if self.object_shudders(object) {
                        let hero = self.hero.position;
                        let top = self.level.objects_at
                            [crate::dungeon::level::cell_index(hero.x, hero.y)];
                        let you = &self.monster_types[self.hero.current_species as usize];
                        let cover =
                            top == Some(object) && self.hero.undetected && you.hides_under();
                        learn_it = self.vision.can_see_location(x, y);
                        self.object_shock(object);
                        if cover {
                            self.hero_hide_under(); // The hero's cover might have been blown.
                        }
                    } else {
                        let new = self.polymorph_object(object, STRANGE_OBJECT);
                        let o = self.objects.get(new.expect("on the floor"));
                        let (x, y) = (o.x, o.y);
                        self.update_location(x, y);
                    }
                }
            }
            WAN_PROBING => {
                result = i32::from(!self.objects.get(object).description_known);
                self.observe_object(object);
                if Self::is_container(object_type) || object_type == STATUE {
                    self.probe_container(object);
                    result = 1;
                } else if object_type == TIN {
                    let o = self.objects.get_mut(object);
                    if !o.known || !o.contents_known {
                        result = 1;
                    }
                    o.known = true;
                    o.contents_known = true;
                } else if object_type == EGG {
                    let o = self.objects.get_mut(object);
                    if !o.known && o.corpse_species != i32::from(NON_PM) {
                        result = 1;
                    }
                    o.known = true;
                }
                learn_it = result != 0;
            }
            WAN_STRIKING | SPE_FORCE_BOLT => {
                learn_it = self.vision.can_see_location(x, y) || !self.deaf();
                if object_type == BOULDER {
                    if self.vision.can_see_location(x, y) {
                        self.print_message_the("boulder falls apart.");
                    } else {
                        self.you_hear("a crumbling sound.");
                    }
                    self.fracture_rock(object);
                } else if object_type == STATUE {
                    if !self.break_statue(object) {
                        // It came to life instead.
                    } else if !self.vision.can_see_location(x, y) {
                        self.you_hear("a crumbling sound.");
                    } else if self.hallucination() {
                        let name = self.random_monster_name();
                        self.print_message_the(&format!("{name} shatters."));
                    } else {
                        self.print_message_the("statue shatters.");
                    }
                } else {
                    let by_hero = !self.action_context.monster_moving;
                    let mut broke = self.break_test(object);
                    if broke {
                        let in_view = !self.blind() && self.vision.can_see_location(x, y);
                        self.break_message(object, in_view);
                        let breaker = if by_hero {
                            crate::action::stairs_and_dropping::Breaker::Hero
                        } else {
                            crate::action::stairs_and_dropping::Breaker::Other
                        };
                        broke = self.break_object(object, x, y, breaker);
                    }
                    if broke {
                        self.update_location_forced(x, y);
                    } else {
                        learn_it = false;
                    }
                    result = 0;
                }
            }
            WAN_CANCELLATION | SPE_CANCELLATION => {
                self.cancel_item(object);
                self.update_location(x, y);
            }
            SPE_DRAIN_LIFE => {
                self.drain_item(object, true);
            }
            WAN_TELEPORTATION | SPE_TELEPORT_AWAY => {
                self.relocate_object(object);
            }
            WAN_MAKE_INVISIBLE => {}
            WAN_UNDEAD_TURNING | SPE_TURN_UNDEAD => match object_type {
                EGG => self.revive_egg(object),
                CORPSE => match self.zap_revives_corpse(object) {
                    None => result = 0, // No monster implies corpse was left intact.
                    Some(learn) => {
                        learn_it = learn;
                        if learn_it {
                            self.exercise(A_WIS, true);
                        }
                    }
                },
                _ => {}
            },
            WAN_OPENING | SPE_KNOCK | WAN_LOCKING | SPE_WIZARD_LOCK => {
                learn_it = boxy && self.box_lock(object, wand);
                result = i32::from(learn_it);
            }
            SPE_STONE_TO_FLESH => result = self.stone_to_flesh_object(object),
            WAN_SLOW_MONSTER | SPE_SLOW_MONSTER | WAN_SPEED_MONSTER | WAN_NOTHING | SPE_HEALING
            | SPE_EXTRA_HEALING => result = 0,
            object_type => panic!("What an interesting effect ({object_type})"),
        }
        if learn_it {
            self.learn_wand(wand);
        }
        result
    }

    /// Probing shows what is in `object`.
    /// C: zap.c:bhito()
    /// C: invent.c:display_cinventory()
    fn probe_container(&mut self, object: ObjectId) {
        let o = self.objects.get_mut(object);
        o.contents_known = true;
        o.lock_known = true;
        let boxy = matches!(o.kind, LARGE_BOX | CHEST);
        let (trap_known, was_trapped, contained) = (o.trap_known, o.trapped, o.contents);
        if boxy && !trap_known {
            if was_trapped {
                let name = self.the_object_with_verb(object, Some("are"));
                self.print_message(&format!("{name} trapped!"));
            }
            self.objects.get_mut(object).trap_known = true;
        }
        if contained.is_none() {
            let name = self.the_object_with_verb(object, Some("are"));
            self.print_message(&format!("{name} empty."));
        } else if self.is_schroedingers_box(object) {
            let name = self.object_name(object);
            let name = self.the(&name);
            let cat = if self.hallucination() {
                self.random_monster_name()
            } else {
                "cat".to_owned()
            };
            let cat = crate::object::names::an(&cat);
            self.you(&format!(
                "aren't sure whether {name} has {cat} or its corpse inside."
            ));
            self.objects.get_mut(object).contents_known = false;
        } else {
            let contents = self.objects.object_chain(contained);
            for &o in &contents {
                self.observe_object(o);
            }
            let name = self
                .fit_name(
                    object,
                    "Contents of :".len(),
                    Game::probed_container_name,
                    Game::a_simple_object_name,
                )
                .unwrap_or_else(|| "that".to_owned());
            let flags = crate::object::pickup::ObjectListFlags {
                in_inventory_order: true,
                ..Default::default()
            };
            let prompt = format!("Contents of {name}:");
            self.query_object_list(
                &prompt,
                &contents,
                flags,
                crate::interface::window_helpers::PICK_NONE,
            );
            self.objects.get_mut(object).contents_known = true;
        }
    }

    /// The name of `container` while its contents are shown, which says that it
    /// is trapped.
    /// C: invent.c:cinv_doname()
    /// C: invent.c:cinv_ansimpleoname()
    fn probed_container_name(&mut self, container: ObjectId) -> String {
        let name = self.full_object_name(container);
        if !self.objects.get(container).trapped {
            return name;
        }
        // Upstream bug UB-072 (docs/upstream-bugs.md): bug-compatible with C,
        // which says "trapped" again if the full name says it already, and
        // never adds it to the short name, used if this one is too long.
        let name = if name.contains(" locked ") {
            name.replacen(" locked ", " trapped locked ", 1)
        } else {
            name.replacen(" unlocked ", " trapped unlocked ", 1)
        };
        name.replacen("an trapped ", "a trapped ", 1)
    }

    /// An egg that the hero laid turns into `new`, which becomes another.
    /// C: zap.c:poly_obj()
    fn lay_polymorphed_egg(&mut self, new: ObjectId) {
        // First, turn into a generic egg.
        if self.objects.get(new).kind == EGG {
            self.kill_egg(new);
        } else {
            self.objects.get_mut(new).kind = EGG;
            let weight = self.weight(new) as u32;
            self.objects.get_mut(new).weight = weight;
        }
        let o = self.objects.get_mut(new);
        o.corpse_species = NON_PM.into();
        o.special = 0;
        // Now change it into something laid by the hero.
        for _ in 0..100 {
            let species = self.rng.below(i32::from(NUMMONS));
            let species = self.can_be_hatched(species);
            if species != i32::from(NON_PM) && !self.dead_species(species, true) {
                self.objects.get_mut(new).special = 1; // Laid by hero.
                self.set_corpse_species(new, species); // Also sets hatch timer.
                break;
            }
        }
    }

    /// Boulder or statue `object` falls to rocks.
    /// C: zap.c:fracture_rock()
    /// C: trap.c:sokoban_guilt()
    pub fn fracture_rock(&mut self, object: ObjectId) {
        if !self.action_context.monster_moving
            && let Some((x, y)) = self.object_location(object)
            && self.is_costly_spot(x, y)
            && let room = self.shop_room_at(x, y)
            && let (true, Some(shopkeeper)) = self.can_bill(None, object, room, false)
        {
            let whose = self.shopkeeper_name(shopkeeper);
            let whose = crate::monster::death::possessive(&whose);
            let name = self.object_name(object);
            self.you(&format!("fracture {whose} {name}."));
            self.charge_for_broken_object(
                object,
                x,
                y,
                crate::action::stairs_and_dropping::Breaker::Hero,
            );
        }
        if self.objects.get(object).kind == BOULDER
            && !self.action_context.monster_moving
            && self.topology.in_sokoban(self.hero.level)
        {
            self.hero.conduct.sokoban_cheats += 1;
            self.change_luck(-1);
        }
        let quantity = self.rng.range(60, 7);
        let o = self.objects.get_mut(object);
        o.kind = ROCK;
        o.class = GEM_CLASS;
        o.quantity = i64::from(quantity);
        o.description_known = false;
        o.buc_known = false;
        o.erosion_proof_known = false;
        o.extensions = None;
        let (x, y, floor) = (o.x, o.y, o.location == OBJ_FLOOR);
        let known = !self.object_types.types[ROCK as usize].uses_known;
        let weight = self.weight(object) as u32;
        let o = self.objects.get_mut(object);
        o.weight = weight;
        o.known = known;
        if floor {
            self.extract_object(object);
            self.place_object(object, x, y);
            if self.does_block(x, y) == 0 {
                self.unblock_point(x, y);
                self.recalculate_vision(0);
            }
            if self.vision.can_see_location(x, y) {
                self.update_location(x, y);
            }
        }
    }

    /// Statue `object` breaks, spilling what is in it, unless it comes to
    /// life.
    /// C: zap.c:break_statue()
    pub(crate) fn break_statue(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (x, y, special) = (o.x, o.y, o.special);
        if let Some(trap) = self.trap_at(Coord { x, y })
            && i32::from(self.level.traps[trap].kind) == STATUE_TRAP
            && self
                .statue_trap_goes_off(trap, Coord { x, y }, true)
                .is_some()
        {
            return false;
        }
        while let Some(item) = self.objects.get(object).contents {
            self.extract_object(item);
            self.place_object(item, x, y);
        }
        const CORPSTAT_HISTORIC: i8 = 0x04;
        if !self.action_context.monster_moving
            && self.role.species == PM_ARCHEOLOGIST
            && special & CORPSTAT_HISTORIC != 0
        {
            self.you_feel("guilty about damaging such a historic statue.");
            self.adjust_alignment(-1);
        }
        self.objects.get_mut(object).special = 0;
        self.fracture_rock(object);
        true
    }

    /// Drains a point of enchantment or charge from `object`.
    /// C: zap.c:drain_item()
    pub fn drain_item(&mut self, object: ObjectId, by_hero: bool) -> bool {
        let o = self.objects.get(object);
        let object_class = self.object_types.types[o.kind as usize];
        let weapon = matches!(o.class, WEAPON_CLASS | ARMOR_CLASS) || self.is_weapon_tool(object);
        if (!object_class.charged && !weapon) || o.special <= 0 {
            return false;
        }
        if self.defends(AD_DRLI as u8, object)
            || self.defends_when_carried(AD_DRLI as u8, object)
            || self.object_resists(object, 10, 90)
        {
            return false;
        }
        if by_hero {
            self.pay_for_alteration(object, crate::shop::goods::Alteration::Drain);
        }
        // Drain the object and any implied effects.
        self.objects.get_mut(object).special -= 1;
        let o = self.objects.get(object);
        let (kind, mask) = (o.kind, o.worn_mask);
        let worn = &self.worn;
        let ring = worn.left_ring == Some(object) || worn.right_ring == Some(object);
        let helmet = worn.helmet == Some(object);
        let gloves = worn.gloves == Some(object);
        let mut drained = |attribute: usize| {
            self.hero.attribute_bonus.values[attribute] -= 1;
            self.display_state.update_status = true;
        };
        match kind {
            RIN_GAIN_STRENGTH if ring => drained(A_STR),
            RIN_GAIN_CONSTITUTION if ring => drained(A_CON),
            RIN_ADORNMENT if ring => drained(A_CHA),
            RIN_INCREASE_ACCURACY if ring => self.hero.to_hit_bonus -= 1,
            RIN_INCREASE_DAMAGE if ring => self.hero.damage_bonus -= 1,
            RIN_PROTECTION if ring => self.display_state.update_status = true,
            HELM_OF_BRILLIANCE if helmet && mask & W_ARMH != 0 => {
                drained(A_INT);
                drained(A_WIS);
            }
            GAUNTLETS_OF_DEXTERITY if gloves && mask & W_ARMG != 0 => drained(A_DEX),
            _ => {}
        }
        if self.display_state.update_status {
            self.update_status_lines();
        }
        if self.objects.get(object).location == OBJ_INVENT {
            self.update_inventory();
        }
        true
    }

    /// Floor object `object` goes to a random place.
    /// C: teleport.c:rloco()
    pub fn relocate_object(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let is_rider = o.kind == CORPSE && self.monster_types[o.corpse_species as usize].is_rider();
        if is_rider && self.revive_corpse(object) {
            return false;
        }
        let o = self.objects.get(object);
        let (object_x, object_y) = (o.x, o.y);
        self.extract_object(object);
        // What falls from above lands where the hero would.
        let area = self.down_destination;
        let restricted = object_x == 0 && area.low_x != 0;
        let was_in_tower = self.in_wizards_tower(object_x, object_y);
        let allowed = |g: &Game, x: i16, y: i16| {
            // Things stay in or out of the Wizard's Tower.
            if g.in_wizards_tower(x, y) != was_in_tower {
                return false;
            }
            let inside = |low_x, low_y, high_x, high_y| {
                (low_x..=high_x).contains(&x) && (low_y..=high_y).contains(&y)
            };
            !restricted
                || (inside(area.low_x, area.low_y, area.high_x, area.high_y)
                    && !(area.excluded_low_x != 0
                        && inside(
                            area.excluded_low_x,
                            area.excluded_low_y,
                            area.excluded_high_x,
                            area.excluded_high_y,
                        )))
        };
        let mut try_limit = 4000;
        let (x, y) = loop {
            let x = self.rng.range(crate::dungeon::level::COLNO as i32 - 3, 2) as i16;
            let y = self.rng.below(crate::dungeon::level::ROWNO as i32) as i16;
            try_limit -= 1;
            if try_limit == 0 || (self.good_position(x, y, None, 0) && allowed(self, x, y)) {
                break (x, y);
            }
        };
        let gone = self.floor_effects(object, x, y);
        if (object_x, object_y) != (0, 0) {
            if !gone {
                self.shop_goods_teleport(object, (object_x, object_y), (x, y));
            }
            self.update_location(object_x, object_y);
        }
        if !gone {
            self.place_object(object, x, y);
            self.update_location(x, y);
        }
        !gone
    }

    /// Settles with the shopkeeper when `object` teleports from `from` to
    /// `to`: theft, or a change to the bill.
    /// C: teleport.c:rloco()
    fn shop_goods_teleport(&mut self, object: ObjectId, from: (i16, i16), to: (i16, i16)) {
        let Some(shopkeeper) = self.owner_of(object, from.0, from.1) else {
            return;
        };
        let unpaid = self.objects.get(object).unpaid;
        if !self.is_costly_spot(from.0, from.1)
            && !(unpaid && self.is_costly_adjacent(shopkeeper, from.0, from.1))
        {
            return;
        }
        let hero = self.hero.position;
        let hero_shop = self.shop_room_at(hero.x, hero.y);
        let m = self.monsters.get(shopkeeper);
        let (keeper_x, keeper_y) = (m.x, m.y);
        let hero_in_shop = hero_shop != 0
            && self
                .level
                .in_rooms(keeper_x, keeper_y, None)
                .contains(&hero_shop);
        let old_room = self.level.in_rooms(from.0, from.1, None).first().copied();
        let same_shop = hero_in_shop
            && old_room.is_some_and(|room| self.level.in_rooms(to.0, to.1, None).contains(&room));
        if same_shop && self.is_costly_spot(to.0, to.1) {
            if unpaid {
                self.take_off_bill(object, shopkeeper);
            }
        } else if same_shop && self.is_costly_adjacent(shopkeeper, to.0, to.1) {
            if !unpaid {
                self.add_to_bill(object, false, false, false);
            }
        } else {
            self.steal_from_shop(object, from.0, from.1, false, false);
        }
    }

    /// `object` cannot be polymorphed.
    /// C: zap.c:obj_unpolyable()
    pub fn object_unpolymorphable(&mut self, object: ObjectId) -> bool {
        // C macro: unpolyable()
        matches!(
            self.objects.get(object).kind,
            WAN_POLYMORPH | SPE_POLYMORPH | POT_POLYMORPH | AMULET_OF_UNCHANGING
        ) || Some(object) == self.worn.ball
            || self.object_resists(object, 5, 95)
    }

    /// Whether polymorphing `object` destroys it.
    /// C: zap.c:obj_shudders()
    fn object_shudders(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if self.action_context.bypasses && o.bypass {
            return false;
        }
        let mut odds = if o.class == WAND_CLASS || o.cursed {
            3
        } else if o.blessed {
            12
        } else {
            8
        };
        if o.quantity > 4 {
            odds /= 2;
        }
        self.rng.below(odds) == 0
    }

    /// Polymorphing destroys `object`, or some of it.
    /// C: zap.c:do_osshock()
    fn object_shock(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, quantity) = (o.kind, o.quantity);
        if object_type == SCR_MAIL {
            return;
        }
        self.loop_state.object_zapped = true;
        if self.loop_state.polymorph_zapped.is_none() {
            let luck = self.luck();
            for _ in 0..quantity {
                if self.rng.below(luck + 45) == 0 {
                    self.loop_state.polymorph_zapped =
                        Some(self.object_types.types[object_type as usize].material);
                    break;
                }
            }
        }
        let object = if quantity > 1 {
            let n = self.rng.roll(quantity as i32 - 1);
            self.split_object(object, i64::from(n))
        } else {
            object
        };
        self.charge_for_zapped_goods(object);
        self.destroy_object(object);
    }

    /// Zapping destroys `object`: if it was a shop's, the hero owes for it.
    /// C: zap.c:do_osshock()
    /// C: zap.c:polyuse()
    fn charge_for_zapped_goods(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (x, y) = (o.x, o.y);
        if !self.is_costly_spot(x, y) {
            return;
        }
        if self.hero.shops[0] != 0 {
            self.add_to_bill(object, false, false, false);
        } else {
            self.steal_from_shop(object, x, y, false, false);
        }
    }

    /// Polymorphed things of `material` at cell `index` meld into a
    /// golem, or the golem would if monsters could be made.
    /// C: zap.c:create_polymon()
    /// C: zap.c:polyuse()
    fn create_polymorph_monster(&mut self, index: usize, material: u8) {
        let pile = self.objects.next_here_chain(self.level.objects_at[index]);
        let bypasses = self.action_context.bypasses;
        let pile: Vec<ObjectId> = pile
            .into_iter()
            .skip_while(|&o| bypasses && self.objects.get(o).bypass)
            .collect();
        match pile[..] {
            [] => return,
            [only] if self.objects.get(only).quantity == 1 => return,
            _ => {}
        }
        let species = match material {
            IRON | METAL | MITHRIL => PM_IRON_GOLEM,
            COPPER | SILVER | PLATINUM | GEMSTONE | MINERAL => {
                if self.rng.below(2) != 0 {
                    PM_STONE_GOLEM
                } else {
                    PM_CLAY_GOLEM
                }
            }
            0 | FLESH => PM_FLESH_GOLEM,
            WOOD => PM_WOOD_GOLEM,
            LEATHER => PM_LEATHER_GOLEM,
            CLOTH => PM_ROPE_GOLEM,
            BONE => PM_SKELETON,
            GOLD => PM_GOLD_GOLEM,
            GLASS => PM_GLASS_GOLEM,
            PAPER => PM_PAPER_GOLEM,
            _ => PM_STRAW_GOLEM,
        };
        let o = self.objects.get(pile[0]);
        let (x, y) = (o.x, o.y);
        // A genocided golem leaves room for anything.
        let born = (!self.genocided(species)).then_some(species);
        let golem = self.make_monster(born, x, y, MM_NOMSG);
        let mut min_weight = self.monster_types[species as usize].corpse_weight as i32;
        for object in pile {
            if min_weight <= 0 {
                break;
            }
            let o = self.objects.get(object);
            let (object_type, quantity) = (o.kind, o.quantity);
            if (bypasses && o.bypass)
                || [self.worn.ball, self.worn.chain].contains(&Some(object))
                || self.object_resists(object, 0, 0)
                || object_type == SCR_MAIL
            {
                continue;
            }
            let same = self.object_types.types[object_type as usize].material == material;
            if same == (self.rng.below(min_weight + 1) != 0) {
                self.charge_for_zapped_goods(object);
                min_weight -= quantity as i32;
                self.destroy_object(object);
            }
        }
        if let Some(golem) = golem {
            let m = self.monsters.get(golem);
            if self.vision.can_see_location(m.x, m.y) {
                let what = match species {
                    PM_IRON_GOLEM => "metal ",
                    PM_STONE_GOLEM | PM_CLAY_GOLEM => "lithic ",
                    PM_FLESH_GOLEM => "organic ",
                    PM_WOOD_GOLEM => "wood ",
                    PM_LEATHER_GOLEM => "leather ",
                    PM_ROPE_GOLEM => "cloth ",
                    PM_SKELETON => "bony ",
                    PM_GOLD_GOLEM => "gold ",
                    PM_GLASS_GOLEM => "glassy ",
                    PM_PAPER_GOLEM => "paper ",
                    _ => "",
                };
                let name = self.a_monster_name(golem);
                self.print_message(&format!(
                    "Some {what}objects meld, and {name} arises from the pile!"
                ));
            }
        }
    }

    /// Polymorphs `object` into something like it, or into an `id`: what it
    /// becomes, unless that is gone.
    /// C: zap.c:poly_obj()
    /// C: mkobj.c:fixup_oil()
    pub fn polymorph_object(&mut self, object: ObjectId, id: i16) -> Option<ObjectId> {
        let o = self.objects.get(object).clone();
        let any = id == STRANGE_OBJECT;
        if o.kind == BOULDER && self.topology.in_sokoban(self.hero.level) {
            self.hero.conduct.sokoban_cheats += 1;
            self.change_luck(-1);
        }
        let new = if any {
            let mut magic = self.object_types.types[o.kind as usize].magic;
            // C `degraded_horn`
            if o.kind == UNICORN_HORN && o.lock_broken {
                magic = false;
            }
            let mut try_limit = 3;
            loop {
                let new = self.make_random_object(o.class, false);
                try_limit -= 1;
                let object_type = self.objects.get(new).kind;
                if try_limit == 0 || self.object_types.types[object_type as usize].magic == magic {
                    break new;
                }
                self.destroy_object(new);
            }
        } else {
            let new = self.make_object(id, false, false);
            if matches!(o.kind, CORPSE | STATUE | FIGURINE)
                && matches!(id, CORPSE | STATUE | FIGURINE)
            {
                self.set_corpse_species(new, o.corpse_species);
            }
            new
        };
        let carried = o.location == OBJ_INVENT;
        if o.kind == EGG && o.special != 0 {
            self.lay_polymorphed_egg(new);
        }
        let n = self.objects.get_mut(new);
        n.quantity = o.quantity;
        n.no_charge = o.no_charge;
        if carried {
            n.inventory_letter = o.inventory_letter;
        }
        if o.kind == SCR_MAIL {
            n.kind = SCR_MAIL;
            n.special = 1;
        }
        if matches!(n.class, WAND_CLASS | WEAPON_CLASS | ARMOR_CLASS) {
            n.special = o.special;
        }
        n.recharge_count = o.recharge_count;
        n.cursed = o.cursed;
        n.blessed = o.blessed;
        if self.erosion_matters(new) {
            if self.is_flammable(new) || self.is_rust_prone(new) || self.is_crackable(new) {
                self.objects.get_mut(new).erosion = o.erosion;
            }
            if self.is_corrodeable(new) || self.is_rottable(new) {
                self.objects.get_mut(new).corrosion = o.corrosion;
            }
            if self.is_damageable(new) {
                self.objects.get_mut(new).erosion_proof = o.erosion_proof;
            }
        }
        // C `otrapped` and `opoisoned`
        let new_type = self.objects.get(new).kind;
        if o.trapped
            && ((matches!(o.kind, LARGE_BOX | CHEST) && matches!(new_type, LARGE_BOX | CHEST))
                || self.is_poisonable(new))
        {
            self.objects.get_mut(new).trapped = true;
        }
        let n = self.objects.get_mut(new);
        if any && o.kind == CORPSE && o.corpse_species == i32::from(PM_CROCODILE) {
            n.kind = LOW_BOOTS;
            n.class = ARMOR_CLASS;
            n.special = 0;
            n.erosion = 0;
            n.erosion_proof = true;
            n.quantity = 1;
            n.cursed = false;
        }
        if o.kind == LEASH && o.corpse_species != 0 {
            if new_type == LEASH {
                self.objects.get_mut(new).corpse_species = o.corpse_species;
                // So that deleting it does not release the pet.
                self.objects.get_mut(object).corpse_species = 0;
            } else {
                self.release_leash(object);
            }
        }
        if self.objects.get(new).contents.is_some() {
            self.delete_contents(new);
        }
        let n = self.objects.get(new);
        let (new_type, new_quantity) = (n.kind, n.quantity);
        if new_quantity > 1
            && (!self.object_types.types[new_type as usize].merge
                || (any && new_quantity > i64::from(self.rng.below(1000))))
        {
            self.objects.get_mut(new).quantity = 1;
        }
        match self.objects.get(new).class {
            TOOL_CLASS => {
                let n = self.objects.get_mut(new);
                if n.kind == MAGIC_LAMP {
                    n.kind = OIL_LAMP;
                    n.age = 1500;
                } else if n.kind == MAGIC_MARKER {
                    n.recharge_count = 1;
                }
            }
            WAND_CLASS => {
                while matches!(self.objects.get(new).kind, WAN_WISHING | WAN_POLYMORPH) {
                    let object_type = self.random_type_in_range(WAN_LIGHT, WAN_LIGHTNING);
                    self.objects.get_mut(new).kind = object_type;
                }
                if i32::from(self.objects.get(new).recharge_count) < self.rng.below(7) {
                    self.objects.get_mut(new).recharge_count += 1;
                }
            }
            POTION_CLASS => {
                while self.objects.get(new).kind == POT_POLYMORPH {
                    let object_type = self.random_type_in_range(POT_GAIN_ABILITY, POT_WATER);
                    self.objects.get_mut(new).kind = object_type;
                }
                const MAX_OIL_IN_FLASK: i64 = 400;
                let moves = self.moves;
                let n = self.objects.get_mut(new);
                if n.kind == POT_OIL {
                    n.age = if o.kind == POT_OIL {
                        o.age
                    } else {
                        MAX_OIL_IN_FLASK
                    };
                } else if o.kind == POT_OIL {
                    if n.age == o.age {
                        n.age = moves;
                    }
                    if o.age < MAX_OIL_IN_FLASK {
                        // C `odiluted`
                        n.erosion = 1;
                    }
                }
            }
            SPBOOK_CLASS => {
                while self.objects.get(new).kind == SPE_POLYMORPH {
                    let first = self.object_types.bases[SPBOOK_CLASS as usize] as i16;
                    let object_type = self.random_type_in_range(first, SPE_BLANK_PAPER);
                    self.objects.get_mut(new).kind = object_type;
                }
                let n = self.objects.get_mut(new);
                if n.kind != SPE_BLANK_PAPER && n.kind != SPE_NOVEL {
                    // C `spestudied`
                    n.use_count = o.use_count + 1;
                    const MAX_SPELL_STUDY: i32 = 3;
                    if n.use_count > MAX_SPELL_STUDY {
                        n.kind = SPE_BLANK_PAPER;
                        let studied = n.use_count;
                        let studied = self.rng.below(studied);
                        self.objects.get_mut(new).use_count = studied;
                    }
                }
            }
            GEM_CLASS => {
                let quantity = self.objects.get(new).quantity;
                let mineral = |g: &Game, object_type: i16| {
                    g.object_types.types[object_type as usize].material == MINERAL
                };
                if quantity > i64::from(self.rng.roll(4))
                    && mineral(self, o.kind)
                    && !mineral(self, self.objects.get(new).kind)
                {
                    let n = self.objects.get_mut(new);
                    n.kind = ROCK;
                    n.quantity /= 2;
                }
            }
            _ => {}
        }
        let weight = self.weight(new) as u32;
        self.objects.get_mut(new).weight = weight;
        let old_worn_mask = o.worn_mask & !(W_ART | W_ARTI);
        self.replace_object(object, new);
        let mut result = Some(new);
        if carried {
            self.remove_from_inventory_core(object);
            self.add_to_inventory_core1(new);
            self.add_to_inventory_core2(new);
            if old_worn_mask != 0 {
                result = self.wear_polymorphed(object, new, old_worn_mask);
            }
        } else if o.location == OBJ_FLOOR {
            let (x, y) = (o.x, o.y);
            let new_type = self.objects.get(new).kind;
            if o.kind == BOULDER && new_type != BOULDER {
                if self.does_block(x, y) == 0 {
                    self.unblock_point(x, y);
                }
            } else if o.kind != BOULDER && new_type == BOULDER && self.does_block(x, y) != 0 {
                self.block_point(x, y);
            }
        }
        self.shopkeeper_resents_change(object, result);
        self.destroy_object(object);
        result
    }

    /// A shopkeeper sees that `object`, perhaps theirs, has turned into `new`,
    /// if that is still there.
    /// C: zap.c:poly_obj()
    fn shopkeeper_resents_change(&mut self, object: ObjectId, new: Option<ObjectId>) {
        let o = self.objects.get(object);
        let (unpaid, no_charge, contents) = (o.unpaid, o.no_charge, o.contents);
        if !new.is_some_and(|new| !self.carried(new)) && !unpaid {
            return;
        }
        let Some((x, y)) = new.and_then(|new| self.contained_location(new)) else {
            return;
        };
        if !self.is_costly_spot(x, y) {
            return;
        }
        let Some(shopkeeper) = self.shopkeeper_of(self.shop_room_at(x, y)) else {
            return;
        };
        let owned = !no_charge
            || (contents.is_some() && self.contents_price(object, shopkeeper, false, false) != 0);
        if !owned || !self.in_his_shop(shopkeeper) {
            return;
        }
        let name = self.shopkeeper_name_upper(shopkeeper);
        let m = self.monsters.get(shopkeeper);
        if !m.peaceful {
            self.message_no_repeat(&format!("{name} is furious!"));
            return;
        }
        let hero = self.hero.position;
        let rooms = |g: &Self, x: i16, y: i16| g.level.in_rooms(x, y, None).first().copied();
        if self.hero.shops[0] != 0
            && rooms(self, hero.x, hero.y) == rooms(self, m.x, m.y)
            && !self.is_costly_spot(hero.x, hero.y)
        {
            self.anger_shopkeeper(shopkeeper);
        } else {
            self.print_message(&format!("{name} gets angry!"));
            self.shopkeeper_pursues(shopkeeper);
        }
    }

    /// Worn `object` has turned into `new`, which the hero now wears if it
    /// goes in the same place: what it is, unless it is gone.
    /// C: zap.c:poly_obj()
    fn wear_polymorphed(
        &mut self,
        object: ObjectId,
        new: ObjectId,
        old_worn_mask: i64,
    ) -> Option<ObjectId> {
        let was_two_handed = self.bimanual(object);
        let was_two_weapon = self.hero.two_weapon;
        let new_worn_mask = if old_worn_mask & (W_WEP | W_SWAPWEP | W_QUIVER) != 0 {
            old_worn_mask
        } else {
            self.wear_slot(new) & old_worn_mask
        };
        self.remove_worn_item_or_chain(object, true);
        if new_worn_mask & W_WEP != 0 {
            if was_two_handed || !self.bimanual(new) || self.worn.shield.is_none() {
                self.set_weapon(Some(new));
            }
            if was_two_weapon && self.worn.weapon.is_some_and(|w| !self.bimanual(w)) {
                self.set_two_weapon(true);
            }
        } else if new_worn_mask & W_SWAPWEP != 0 {
            if was_two_handed || !self.bimanual(new) {
                self.set_swap_weapon(Some(new));
            }
            if was_two_weapon && self.worn.swap_weapon.is_some() {
                self.set_two_weapon(true);
            }
        } else if new_worn_mask & W_QUIVER != 0 {
            self.set_quiver(Some(new));
        } else if new_worn_mask != 0 {
            self.set_worn(Some(new), new_worn_mask);
            self.set_wear(new);
            if self.objects.get(new).worn_mask & new_worn_mask == 0 {
                return None;
            }
        }
        Some(new)
    }

    /// Where `object` can be worn; C `W_*`.
    /// C: worn.c:wearslot()
    fn wear_slot(&self, object: ObjectId) -> i64 {
        let o = self.objects.get(object);
        let object_class = &self.object_types.types[o.kind as usize];
        match o.class {
            AMULET_CLASS => W_AMUL,
            RING_CLASS => W_RING,
            ARMOR_CLASS => match object_class.subtype {
                ARM_SUIT => W_ARM,
                ARM_SHIELD => W_ARMS,
                ARM_HELM => W_ARMH,
                ARM_GLOVES => W_ARMG,
                ARM_BOOTS => W_ARMF,
                ARM_CLOAK => W_ARMC,
                ARM_SHIRT => W_ARMU,
                _ => 0,
            },
            TOOL_CLASS if matches!(o.kind, BLINDFOLD | TOWEL | LENSES) => W_TOOL,
            FOOD_CLASS if o.kind == MEAT_RING => W_RING,
            // C also tells what can be wielded and quivered, which its
            // callers handle themselves.
            _ => 0,
        }
    }

    /// `new` takes `object`'s place.
    /// C: mkobj.c:replace_object()
    fn replace_object(&mut self, object: ObjectId, new: ObjectId) {
        let o = self.objects.get(object);
        let (where_, object_count, next_here) = (o.location, o.next, o.next_here);
        let (x, y) = (o.x, o.y);
        let n = self.objects.get_mut(new);
        n.location = where_;
        n.next = object_count;
        self.objects.get_mut(object).next = Some(new);
        if where_ == OBJ_INVENT {
            let mut head = self.inventory;
            self.extract_from_chain(object, &mut head);
            self.inventory = head;
        } else if let Some(carrier) = self.objects.get(object).carrier
            && where_ == crate::object::OBJ_MINVENT
        {
            self.objects.get_mut(new).carrier = Some(carrier);
            let mut head = self.monsters.get(carrier).inventory;
            self.extract_from_chain(object, &mut head);
            self.monsters.get_mut(carrier).inventory = head;
        } else {
            let n = self.objects.get_mut(new);
            n.next_here = next_here;
            n.x = x;
            n.y = y;
            self.objects.get_mut(object).next_here = Some(new);
            let mut head = self.level.floor_objects;
            self.extract_from_chain(object, &mut head);
            self.level.floor_objects = head;
            let index = crate::dungeon::level::cell_index(x, y);
            let mut head = self.level.objects_at[index];
            self.extract_next_here(object, &mut head);
            self.level.objects_at[index] = head;
        }
    }

    /// Statue or figurine `object` comes to life by magic, or a statue turns
    /// into a corpse: 1 if it does anything.
    /// C: zap.c:stone_to_flesh_obj()
    fn stone_comes_to_life(&mut self, object: ObjectId) -> i32 {
        let Some((x, y)) = self.object_location(object) else {
            return 0;
        };
        let o = self.objects.get(object);
        let species = o.corpse_species as i16;
        let golem = self.monster_types[species as usize].is_golem();
        let turns_to_flesh = golem && species != PM_FLESH_GOLEM;
        let born = if o.kind == STATUE {
            // This forces all golems to become flesh golems.
            self.animate_statue(
                object,
                Coord { x, y },
                crate::dungeon::statue_traps::AnimationCause::Spell,
            )
            .ok()
        } else {
            let form = if turns_to_flesh {
                PM_FLESH_GOLEM
            } else {
                species
            };
            let born = self.make_monster(Some(form), x, y, NO_MINVENT | MM_NOMSG);
            if let Some(born) = born {
                let o = self.objects.get(object);
                let (timed, carried) = (o.timer_count != 0, self.carried(object));
                let owned = if carried { o.unpaid } else { !o.no_charge };
                if owned && self.is_costly_spot(x, y) {
                    let shopkeeper = self.shopkeeper_of(self.shop_room_at(x, y));
                    let peaceful = shopkeeper.is_some_and(|s| self.monsters.get(s).peaceful);
                    self.steal_from_shop(object, x, y, peaceful, false);
                }
                if timed {
                    self.object_stop_timers(object);
                }
                if carried {
                    self.use_up(object);
                } else {
                    self.destroy_object(object);
                }
                let m = self.monsters.get(born);
                if self.vision.can_see_location(m.x, m.y) {
                    let how = if turns_to_flesh {
                        "turns to flesh and "
                    } else {
                        ""
                    };
                    self.print_message_the(&format!("figurine {how}animates!"));
                }
            }
            born
        };
        if born.is_some() {
            return 1;
        }
        let flags = self.monster_types[species as usize].generation_flags;
        if flags & (G_NOCORPSE | G_UNIQ) != 0 {
            return 0; // Didn't revive but can't leave corpse either.
        }
        // Unlikely to get here; drop statue's contents.
        for item in self.objects.object_chain(self.objects.get(object).contents) {
            // Make stone-to-flesh miss it.
            self.objects.get_mut(item).bypass = true;
            self.action_context.bypasses = true;
            self.extract_object(item);
            self.place_object(item, x, y);
        }
        self.polymorph_object(object, CORPSE);
        1
    }

    /// Stone `object` turns to flesh: 1 if it does.
    /// C: zap.c:stone_to_flesh_obj()
    fn stone_to_flesh_object(&mut self, object: ObjectId) -> i32 {
        let o = self.objects.get(object);
        let object_type = o.kind;
        let object_class = self.object_types.types[object_type as usize];
        if !matches!(object_class.material, MINERAL | GEMSTONE)
            || self.object_resists(object, 2, 98)
        {
            return 0;
        }
        let position = self.object_location(object);
        let id = match object_class.class {
            ROCK_CLASS | TOOL_CLASS => match object_type {
                BOULDER => ENORMOUS_MEATBALL,
                STATUE | FIGURINE => {
                    let species = self.objects.get(object).corpse_species;
                    let monster_type = &self.monster_types[species as usize];
                    // Don't animate monsters that aren't flesh.
                    if monster_type.is_golem() || !monster_type.vegetarian() {
                        return self.stone_comes_to_life(object);
                    }
                    MEATBALL
                }
                _ => return 0,
            },
            RING_CLASS => MEAT_RING,
            WAND_CLASS => MEAT_STICK,
            GEM_CLASS => MEATBALL,
            _ => return 0,
        };
        self.polymorph_object(object, id);
        let herbivore = self.role.species == PM_MONK
            || self.hero.conduct.unvegetarian == 0
            || !self.creature_type(Creature::Hero).carnivorous();
        self.message_no_repeat(if herbivore {
            "You smell the odor of meat."
        } else {
            "You smell a delicious smell."
        });
        if let Some((x, y)) = position {
            self.update_location(x, y);
        }
        1
    }

    /// The hero digs with magic, in the direction chosen.
    /// C: dig.c:zap_dig()
    fn zap_dig(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let hero_level = self.hero.level;
        if self.hero.swallowed {
            let engulfer = self.hero.stuck_to.expect("what swallowed the hero");
            let t = self.monster_type_of(engulfer);
            if !t.is_whirly() {
                if t.digests() {
                    let whose = crate::monster::death::possessive(&self.monster_name(engulfer));
                    let stomach = self.monster_body_part(engulfer, crate::object::names::STOMACH);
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
            if dig_depth < 0 || !crate::dungeon::teleport::is_on_map(x, y) {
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
            let passes = |x, y| {
                crate::dungeon::teleport::is_on_map(x, y) && zap_position(g.terrain_at(x, y))
            };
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
    pub fn hero_reflects(&mut self, before: &str, after: &str) -> bool {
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
    pub fn zap_over_floor(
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
                    self.dissolve_bars(x, y);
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
            crate::dungeon::teleport::is_on_map(x, y) && g.terrain_at(x, y).is_wall()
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

    /// Fire burns paper on the floor at (`x`, `y`), which the hero is told
    /// `with_message` and pays for if `by_hero`: whether any burned.
    /// C: zap.c:burn_floor_objects()
    pub fn burn_floor_objects(
        &mut self,
        x: i16,
        y: i16,
        with_message: bool,
        by_hero: bool,
    ) -> bool {
        let index = crate::dungeon::level::cell_index(x, y);
        let here = self.hero_at(x, y);
        let mut burned = false;
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            let o = self.objects.get(object);
            let (object_type, count) = (o.kind, o.quantity);
            if !(matches!(o.class, SCROLL_CLASS | SPBOOK_CLASS)
                || object_type == GLOB_OF_GREEN_SLIME)
                || object_type == SCR_FIRE
                || object_type == SPE_FIREBALL
                || self.object_resists(object, 2, 100)
            {
                continue;
            }
            let mut destroyed_count = 0;
            for _ in 0..count {
                if self.rng.below(3) == 0 {
                    destroyed_count += 1;
                }
            }
            if destroyed_count == 0 {
                continue;
            }
            burned = true;
            // Save name before potential deletion.
            let mut names = [String::new(), String::new()];
            if with_message {
                for (name, quantity) in names.iter_mut().zip([1, 2]) {
                    self.objects.get_mut(object).quantity = quantity;
                    *name = if here {
                        self.object_name(object)
                    } else {
                        self.distant_name(object, Game::object_name)
                    };
                }
                self.objects.get_mut(object).quantity = count;
            }
            // It charges, only if hero caused damage.
            if by_hero {
                self.use_up_count(object, destroyed_count);
            } else if destroyed_count < count {
                self.objects.get_mut(object).quantity -= destroyed_count;
                let weight = self.weight(object) as u32;
                self.objects.get_mut(object).weight = weight;
            } else {
                self.destroy_object(object);
            }
            if with_message {
                if destroyed_count > 1 {
                    let name = &names[1];
                    self.print_message(&format!("{destroyed_count} {name} burn."));
                } else {
                    let name = crate::object::names::an_upper(&names[0]);
                    self.print_message(&format!("{name} burns."));
                }
            }
        }
        // This also ignites floor items, but does not count them because they
        // weren't consumed.
        self.ignite_floor(index);
        burned
    }

    /// Things on the floor at cell `index` that can burn catch fire.
    fn ignite_floor(&mut self, index: usize) {
        for object in self.objects.next_here_chain(self.level.objects_at[index]) {
            self.catch_lit_if_free(object);
        }
    }

    /// Things in the list from `head` that can burn catch fire.
    /// C: trap.c:ignite_items()
    pub fn ignite_items(&mut self, head: Option<ObjectId>) {
        for object in self.objects.object_chain(head) {
            self.catch_lit_if_free(object);
        }
    }

    fn catch_lit_if_free(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if !o.lit && !o.in_use {
            self.catch_lit(object);
        }
    }

    /// Lamp, candle or oil `object` catches fire: whether it does.
    /// C: apply.c:catch_lit()
    pub fn catch_lit(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (object_type, special, age, cursed) = (o.kind, o.special, o.age, o.cursed);
        let carried = o.location == OBJ_INVENT;
        let fueled = matches!(
            object_type,
            OIL_LAMP | CANDELABRUM_OF_INVOCATION | TALLOW_CANDLE | WAX_CANDLE | POT_OIL
        );
        if o.lit || !(fueled || (object_type == MAGIC_LAMP && special > 0)) {
            return false;
        }
        let Some((x, y)) = self.object_location(object) else {
            return false;
        };
        if (object_type == CANDELABRUM_OF_INVOCATION && (special == 0 || cursed))
            || (fueled && age == 0)
        {
            return false;
        }
        if matches!(object_type, OIL_LAMP | MAGIC_LAMP) && cursed && self.rng.below(2) == 0 {
            return false;
        }
        if carried || self.vision.can_see_location(x, y) {
            let name = self.your_object_name_capitalized(object);
            let msg = if self.blind() {
                format!("{name} {} warm.", self.object_tense(object, "feel"))
            } else {
                format!("{name} {} light!", self.object_tense(object, "catch"))
            };
            self.print_message(&msg);
        }
        if object_type == POT_OIL {
            self.make_known(POT_OIL);
        }
        let hero = self.hero.position;
        if carried && self.objects.get(object).unpaid && self.is_costly_spot(hero.x, hero.y) {
            // If it catches while you have it, then it's your tough luck.
            self.charge_for_use(object, false);
            let name = self.your_object_name(object);
            let itself = if self.objects.get(object).quantity == 1 {
                "itself"
            } else {
                "themselves"
            };
            self.verbalize(&format!(
                "That's in addition to the cost of {name} {itself}, of course."
            ));
            self.bill_dummy_object(object);
        }
        self.begin_burn(object, false);
        true
    }

    /// Fire burns `victim`'s armor: whether it gets at what they carry.
    /// C: trap.c:burnarmor()
    pub fn burn_armor(&mut self, victim: Creature) -> bool {
        let carried = match victim {
            Creature::Hero => self.inventory,
            Creature::Monster(monster) => self.monsters.get(monster).inventory,
        };
        // It may dry a wet towel.
        for towel in self.objects.object_chain(carried) {
            let o = self.objects.get(towel);
            if o.kind == TOWEL && o.special > 0 {
                let old = o.special;
                let n = self.rng.below(i32::from(old) + 1);
                self.dry_a_towel(towel, n as i8, true);
                if self.objects.get(towel).special != old {
                    break;
                }
            }
        }
        loop {
            let worn = |g: &Game, mask| g.creature_armor(victim, mask);
            let (item, name) = match self.rng.below(5) {
                0 => {
                    let helmet = worn(self, W_ARMH);
                    let name = helmet.map_or_else(String::new, |h| {
                        let object_type = self.objects.get(h).kind;
                        let material = self.object_types.types[object_type as usize].material;
                        let helm = self.armor_simple_name(h);
                        format!("{} {helm}", MATERIALNM[material as usize])
                    });
                    (helmet, name)
                }
                1 => {
                    if let Some(cloak) = worn(self, W_ARMC) {
                        let name = self.armor_simple_name(cloak);
                        self.erode_object(cloak, Some(&name), ErosionType::Burn, EF_GREASE);
                    } else if let Some(suit) = worn(self, W_ARM) {
                        let name = self.object_name(suit);
                        self.erode_object(suit, Some(&name), ErosionType::Burn, EF_GREASE);
                    } else if let Some(shirt) = worn(self, W_ARMU) {
                        self.erode_object(shirt, Some("shirt"), ErosionType::Burn, EF_GREASE);
                    }
                    return true;
                }
                2 => (worn(self, W_ARMS), "wooden shield".to_owned()),
                3 => (worn(self, W_ARMG), "gloves".to_owned()),
                _ => (worn(self, W_ARMF), "boots".to_owned()),
            };
            let hit = item.is_some_and(|o| {
                self.erode_object(o, Some(&name), ErosionType::Burn, EF_GREASE)
                    != ErosionOutcome::Nothing
            });
            if hit {
                return false;
            }
        }
    }

    /// Damage `damage` of kind `damage_type` destroys some of what the hero
    /// carries.
    pub fn destroy_items(&mut self, damage_type: i32, damage: i32) {
        self.destroy_carried_items(Creature::Hero, damage_type, damage);
    }

    /// Damage `damage` of kind `damage_type` destroys some of what `monster`
    /// carries; what more that hurts them.
    pub fn destroy_monster_items(
        &mut self,
        monster: MonsterId,
        damage_type: i32,
        damage: i32,
    ) -> i32 {
        self.destroy_carried_items(Creature::Monster(monster), damage_type, damage)
    }

    /// C: zap.c:destroy_items()
    /// C: zap.c:destroyable()
    pub(crate) fn destroy_carried_items(
        &mut self,
        carrier: Creature,
        damage_type: i32,
        damage: i32,
    ) -> i32 {
        const DMG_DESTROY_SCALE: i32 = 5;
        const MAX_ITEMS_DESTROYED: i32 = 20;
        let mut limit = damage / DMG_DESTROY_SCALE;
        if damage % DMG_DESTROY_SCALE > self.rng.below(DMG_DESTROY_SCALE) {
            limit += 1;
        }
        let limit = limit.min(MAX_ITEMS_DESTROYED) as usize;
        if limit < 1 {
            return 0;
        }
        let carried = |g: &Game| {
            let head = match carrier {
                Creature::Hero => g.inventory,
                Creature::Monster(m) => g.monsters.get(m).inventory,
            };
            g.objects.object_chain(head)
        };
        let is_hero = carrier == Creature::Hero;
        let mut doomed: Vec<ObjectId> = Vec::new();
        let mut eligible = 0;
        for object in carried(self) {
            // The zap that causes this won't hit what falls, nor the corpses
            // it leaves.
            self.bypass_object(object);
            let o = self.objects.get(object);
            if o.artifact != 0 || (o.in_use && o.quantity == 1) {
                continue;
            }
            let destroyable = match damage_type {
                AD_FIRE => {
                    o.kind != SCR_FIRE
                        && o.kind != SPE_FIREBALL
                        && (o.kind == GLOB_OF_GREEN_SLIME
                            || matches!(o.class, POTION_CLASS | SCROLL_CLASS | SPBOOK_CLASS))
                }
                AD_COLD => o.class == POTION_CLASS && o.kind != POT_OIL,
                AD_ELEC => {
                    matches!(o.class, RING_CLASS | WAND_CLASS)
                        && o.kind != RIN_SHOCK_RESISTANCE
                        && o.kind != WAN_LIGHTNING
                }
                _ => false,
            };
            if !destroyable {
                continue;
            }
            let i = if eligible < limit {
                eligible
            } else {
                self.rng.below(eligible as i32) as usize
            };
            eligible += 1;
            if i < doomed.len() {
                doomed[i] = object;
            } else if i < limit {
                doomed.push(object);
            }
        }
        // What keeps the hero up or changes their form goes last.
        let deferred = |g: &Game, object: ObjectId| {
            let o = g.objects.get(object);
            let prop = g.object_types.types[o.kind as usize].property;
            let turns_lycanthrope = o.kind == POT_WATER
                && g.hero.lycanthropy >= LOW_PM
                && if g.hero_polymorphed() {
                    o.blessed
                } else {
                    o.cursed
                };
            let keeps_up = o.worn_mask != 0 && (prop == LEVITATION || prop == FLYING);
            is_hero && (keeps_up || turns_lycanthrope)
        };
        let (last, first): (Vec<_>, Vec<_>) = doomed.into_iter().partition(|&o| deferred(self, o));
        let mut hurt = 0;
        for object in first.into_iter().chain(last) {
            if carried(self).contains(&object) {
                hurt += self.maybe_destroy_item(carrier, object, damage_type);
            }
        }
        for object in carried(self) {
            self.objects.get_mut(object).bypass = false;
        }
        hurt
    }

    /// Damage of kind `damage_type` may destroy some of `object`, which `carrier`
    /// has; how much that hurts them.
    /// C: zap.c:maybe_destroy_item()
    fn maybe_destroy_item(&mut self, carrier: Creature, object: ObjectId, damage_type: i32) -> i32 {
        let is_hero = carrier == Creature::Hero;
        let seen = match carrier {
            Creature::Hero => false,
            Creature::Monster(m) => self.can_see_monster(m),
        };
        // Does an external worn item protect the inventory?
        if is_hero && self.inventory_resistance_check(damage_type) {
            return 0;
        }
        let o = self.objects.get(object);
        let (object_type, class, worn) = (o.kind, o.class, o.worn_mask);
        let mut quantity = o.quantity;
        let mut extra_resistance = false;
        let (description_index, damage) = match (damage_type, class) {
            (AD_COLD, _) => (0, self.rng.roll(4)),
            (AD_FIRE, _) => {
                extra_resistance = class != POTION_CLASS
                    && object_type != GLOB_OF_GREEN_SLIME
                    && self.resists_fire(carrier);
                match class {
                    _ if object_type == SPE_BOOK_OF_THE_DEAD => {
                        if if is_hero { !self.blind() } else { seen } {
                            let name = if is_hero {
                                self.object_name(object)
                            } else {
                                self.distant_name(object, Game::object_name)
                            };
                            let name = self.the_upper(&name);
                            let color = self.hallucination_color(Some("dark red"));
                            self.print_message(&format!(
                                "{name} glows a strange {color}, but remains intact."
                            ));
                        }
                        return 0;
                    }
                    POTION_CLASS => (if object_type == POT_OIL { 2 } else { 1 }, self.rng.roll(6)),
                    SCROLL_CLASS => (3, 1),
                    SPBOOK_CLASS => (4, 1),
                    _ => (1, (self.objects.get(object).weight as i32 + 19) / 20),
                }
            }
            (_, RING_CLASS) => {
                let shielded = worn & W_RING != 0
                    && self.worn.gloves.is_some_and(|g| {
                        let object_type = self.objects.get(g).kind;
                        let material = self.object_types.types[object_type as usize].material;
                        !(IRON..=MITHRIL).contains(&material)
                    });
                if shielded || object_type == RIN_SHOCK_RESISTANCE {
                    return 0;
                }
                if self.object_types.types[object_type as usize].charged && self.rng.below(3) != 0 {
                    if is_hero {
                        self.recharge(object, 0); // C only handles the hero's.
                    }
                    return 0;
                }
                (5, 0)
            }
            _ => {
                extra_resistance = self.resists_shock(carrier);
                (6, self.rng.roll(10))
            }
        };
        if self.objects.get(object).in_use {
            quantity -= 1;
        }
        let mut count = 0;
        for _ in 0..quantity {
            if self.rng.below(3) == 0 {
                count += 1;
            }
        }
        if count == 0 {
            return 0;
        }
        if is_hero || seen {
            let multiplier = match (count, quantity) {
                (1, 1) => "",
                (1, _) => "One of ",
                _ if count < quantity => "Some of ",
                (_, 2) => "Both of ",
                _ => "All of ",
            };
            let name = if multiplier.is_empty() {
                self.your_object_name_capitalized(object)
            } else {
                self.your_object_name(object)
            };
            let how = DESTROY_STRINGS[description_index][usize::from(count > 1)];
            self.print_message(&format!("{multiplier}{name} {how}!"));
        }
        let Creature::Monster(monster) = carrier else {
            return self.hero_item_destroyed(
                object,
                damage_type,
                description_index,
                damage,
                count,
                extra_resistance,
            );
        };
        for _ in 0..count {
            self.monster_uses_up(monster, object);
        }
        if damage != 0 && extra_resistance {
            0
        } else {
            damage
        }
    }

    /// The rest of what happens to the hero as `count` of `object` are
    /// destroyed, as `DESTROY_STRINGS[kind]` tells.
    /// C: zap.c:maybe_destroy_item()
    fn hero_item_destroyed(
        &mut self,
        object: ObjectId,
        damage_type: i32,
        description_index: usize,
        damage: i32,
        count: i64,
        extra_resistance: bool,
    ) -> i32 {
        let o = self.objects.get(object);
        let (class, worn) = (o.class, o.worn_mask);
        let t = self.creature_type(crate::monster::traits::Creature::Hero);
        if class == POTION_CLASS && damage_type != AD_COLD && (!t.breathless() || t.has_eyes()) {
            self.potion_vapors(object);
        }
        if worn != 0 {
            if worn & W_RING != 0 {
                self.ring_off(object, true);
            } else {
                self.set_not_worn(Some(object));
            }
        }
        if self.loop_state.current_wand == Some(object) {
            self.loop_state.current_wand = None;
        }
        for _ in 0..count {
            self.use_up(object);
        }
        if damage != 0 {
            if extra_resistance {
                self.you("aren't hurt!");
            } else {
                let what = if damage_type == AD_FIRE && class == FOOD_CLASS {
                    "exploding glob of slime"
                } else {
                    DESTROY_STRINGS[description_index][2]
                };
                if count == 1 {
                    self.lose_hit_points(damage, what);
                } else {
                    let what = crate::object::names::make_plural(what.as_bytes());
                    let what = String::from_utf8_lossy(&what).into_owned();
                    self.lose_hit_points(damage, crate::end_of_game::Killer::By(&what));
                }
                self.exercise(A_STR, false);
            }
        }
        damage
    }

    /// Monster `monster` uses up one of `object`, which they carry.
    /// C: mthrowu.c:m_useup()
    /// C: mthrowu.c:m_useupall()
    pub fn monster_uses_up(&mut self, monster: MonsterId, object: ObjectId) {
        if self.objects.get(object).quantity > 1 {
            self.objects.get_mut(object).quantity -= 1;
            let weight = self.weight(object) as u32;
            self.objects.get_mut(object).weight = weight;
        } else {
            self.extract_from_monster_inventory(monster, object, true);
            self.delete_object(object, None);
        }
    }
}

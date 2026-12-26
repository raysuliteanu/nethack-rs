// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, muse.c, mthrowu.c, mcastu.c,
// uhitm.c and trap.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (C) 1990 by Ken Arromdee
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Rays that fly and bounce about, whoever sends them: the hero's and
//! monsters' wands, spells and breath; and the items monsters attack with.
//!
//! C: zap.c
//! C: muse.c
//! C: mthrowu.c
//! C: mcastu.c

use crate::action::zap::terrain_effects::FLASH_TYPES;
use crate::action::zap::{
    ZT_ACID, ZT_COLD, ZT_DEATH, ZT_FIRE, ZT_LIGHTNING, ZT_MAGIC_MISSILE, ZT_POISON_GAS, ZT_SLEEP,
    zap_position,
};
use crate::combat::explosions::{BlastLook, BlastSource};
use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::combat::monster_missiles::exclamation;
use crate::display::{DISP_BEAM, DISP_CHANGE, DISP_END, zap_direction_glyph};
use crate::dungeon::level::{Level, Terrain};
use crate::dungeon::teleport::RLOC_MSG;
use crate::end_of_game::{Death, Killer};
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::{ARM, EYE};
use crate::monster::items::{Mishap, Offense};
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::erosion::ErosionType;
use crate::object::names::formatting::the_unique_monster;
use crate::object::names::grammar::an;
use crate::object::names::grammar::plural;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Attack;
use nethack_data::tables::DamageType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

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

/// The hero's fireball.
/// C: ZT_SPELL(ZT_FIRE)
const FIREBALL: i32 = 10 + ZT_FIRE;
/// Breath of disintegration, the hero's.
/// C: ZT_BREATH(ZT_DEATH)
const DISINTEGRATION: i32 = 20 + ZT_DEATH;

/// C: breathwep[]
const BREATHS: [&str; 10] = [
    "fragments",
    "fire",
    "frost",
    "sleep gas",
    "a disintegration blast",
    "lightning",
    "poison gas",
    "acid",
    "strange breath #8",
    "strange breath #9",
];

/// A ray about to fly.
/// C: the parameters of dobuzz(), gb.buzzer and gc.current_wand
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ray {
    /// Wands are 0 to 9, spells 10 to 19 and breath 20 to 29; monsters' are
    /// -30 to -39, -10 to -19 and -20 to -29.
    pub(crate) kind: i32,
    /// Its strength.
    /// C: nd
    pub(crate) dice: i32,
    pub(crate) from: Coord,
    pub(crate) direction: (i32, i32),
    /// Hits and misses out of sight are told of.
    pub(crate) report_hits: bool,
    pub(crate) report_misses: bool,
    /// It misses everyone.
    pub(crate) misses: bool,
    /// The monster that sent it.
    pub(crate) shooter: Option<MonsterId>,
    /// It comes from a horn.
    pub(crate) from_horn: bool,
}

/// What a ray does to a monster.
enum RayDamage {
    /// So many hit points.
    Points(i32),
    /// This armor is to be destroyed, and nothing else.
    Armor(ObjectId),
    /// C: MAGIC_COOKIE
    Disintegrates,
}

/// `kind` without who sent it: 0 to 29.
/// C: zap.c:zaptype()
fn ray_type(kind: i32) -> i32 {
    if (-39..=-30).contains(&kind) {
        (kind + 30).abs()
    } else {
        kind.abs()
    }
}

/// The remainder of C's ray types for damage `damage_type`.
/// C: BZ_OFS_AD()
pub(crate) fn ray_of_damage(damage_type: DamageType) -> i32 {
    (i32::from(damage_type.0) - i32::from(AD_MAGM.0)).abs() % 10
}

impl Game {
    /// The hero's ray of type `beam_type`, of `dice_count` dice.
    /// C: zap.c:ubuzz()
    pub(crate) fn hero_buzz(&mut self, beam_type: i32, dice_count: i32) {
        self.ray_flies(Ray {
            kind: beam_type,
            dice: dice_count,
            from: self.hero.position,
            direction: (self.hero.dx, self.hero.dy),
            report_hits: true,
            report_misses: false,
            misses: false,
            shooter: None,
            // Horns get handled as wands by the caller.
            from_horn: self
                .context
                .loop_state
                .current_wand
                .is_some_and(|w| self.objects.get(w).class == TOOL_CLASS),
        });
    }

    /// `ray` flies and bounces about.
    /// C: zap.c:dobuzz()
    /// C: zap.c:buzz()
    pub(crate) fn ray_flies(&mut self, ray: Ray) {
        let flash = ray_type(ray.kind);
        let damage_type = flash % 10;
        let by_hero = ray.kind >= 0;
        let mut fireball = ray.kind == FIREBALL;
        let (mut x, mut y) = (ray.from.x, ray.from.y);
        let (mut dx, mut dy) = ray.direction;
        let look = if self.hero.hallucination() {
            self.rng.below(6)
        } else {
            damage_type
        };
        if self.hero.swallowed {
            if by_hero {
                self.ray_hits_engulfer(&ray, flash);
            }
            return;
        }
        if !by_hero {
            let hero = self.hero.position;
            self.update_location(hero.x, hero.y);
        }
        let mut range = self.rng.range(7, 7);
        if dx == 0 && dy == 0 {
            range = 1; // If it's straight up or down, it won't go far.
        }
        let position_before = self.context.projectile_position;
        let mut shop_damage = false;
        self.temporary_glyph_at(DISP_BEAM, zap_direction_glyph(dx, dy, look) as i16);
        while range > 0 {
            range -= 1;
            let (last_x, last_y) = (x, y);
            x += dx as i16;
            y += dy as i16;
            let came_in_sight = |g: &Game| {
                crate::dungeon::level::is_on_map(last_x, last_y)
                    && g.display.vision.can_see_location(last_x, last_y)
            };
            let mut bounces = self.level.terrain_or_stone(x, y) == Terrain::Stone;
            if !bounces {
                let mut monster = self.level.monster_at_position(x, y);
                if self.display.vision.can_see_location(x, y) {
                    // Reveal/unreveal invisible monsters before tmp_at().
                    match monster {
                        Some(m) if !self.can_spot_monster(m) => self.map_invisible(x, y),
                        Some(_) => {}
                        None => {
                            self.unmap_invisible(x, y);
                        }
                    }
                    if zap_position(self.level.terrain_at(x, y)) || came_in_sight(self) {
                        self.temporary_glyph_at(x, y);
                    }
                    self.window.delay_output(); // Wait a little.
                }
                self.context.projectile_position = Coord { x, y };
                // Fireballs only damage when they explode; poison gas leaves a
                // trail of clouds, but not where it is reflected.
                let mut gas_hit = damage_type == ZT_POISON_GAS;
                if !fireball && !gas_hit {
                    let (range_change, damaged) = self.zap_over_floor(x, y, ray.kind, true, None);
                    range += range_change;
                    shop_damage |= damaged;
                    // Zap with fire -> melt ice -> drown monster, so monster
                    // found and cached above might not be here any more.
                    monster = self.level.monster_at_position(x, y);
                }
                if let Some(monster) = monster {
                    if fireball {
                        break;
                    }
                    if by_hero {
                        self.monsters.get_mut(monster).strategy &= !STRAT_WAITMASK;
                    }
                    match self.ray_meets_monster(&ray, monster, flash) {
                        RayMeets::Missed => {}
                        RayMeets::Hit => range -= 2,
                        RayMeets::Reflected => {
                            range -= 2;
                            (dx, dy) = (-dx, -dy);
                            if self.display.vision.can_see_location(x, y) {
                                gas_hit = false;
                            }
                        }
                        RayMeets::Absorbed => break,
                    }
                } else if self.hero.is_at(x, y) && range >= 0 {
                    self.set_multi_turn(0);
                    // A ray may hit the steed instead.
                    let steed = self
                        .hero
                        .steed
                        .filter(|_| self.rng.below(3) == 0)
                        .filter(|&steed| !self.monster_reflects(steed));
                    if let Some(steed) = steed {
                        match self.ray_meets_monster(&ray, steed, flash) {
                            RayMeets::Missed => {}
                            RayMeets::Hit => range -= 2,
                            RayMeets::Reflected => {
                                range -= 2;
                                (dx, dy) = (-dx, -dy);
                                if self.display.vision.can_see_location(x, y) {
                                    gas_hit = false;
                                }
                            }
                            RayMeets::Absorbed => break,
                        }
                    } else {
                        if !ray.misses
                            && self.zap_hit(i32::from(self.hero.armor_class), ObjectTypeId(0))
                        {
                            range -= 2;
                            let what = self.hero.flash_text(&mut self.rng, flash);
                            let what = self.catalog.the_upper(&mut self.program, &what);
                            self.print_message(&format!("{what} hits you!"));
                            if self.hero.has_property(REFLECTING) {
                                if self.hero.blind() {
                                    self.print_message("For some reason you are not affected.");
                                } else {
                                    self.hero_reflects("But it reflects from your", "!");
                                }
                                self.monsters_notice_resistance(M_SEEN_REFL);
                                (dx, dy) = (-dx, -dy);
                                self.shield_effect(x, y);
                                gas_hit = false;
                            } else {
                                self.ray_hits_hero(&ray, flash);
                                self.monsters_forget_resistance(M_SEEN_REFL);
                            }
                        } else if !self.hero.blind() {
                            let what = self.hero.flash_text(&mut self.rng, flash);
                            let what = self.catalog.the_upper(&mut self.program, &what);
                            self.print_message(&format!("{what} whizzes by you!"));
                        } else if damage_type == ZT_LIGHTNING {
                            let arm = self.hero.body_part(&self.catalog, ARM);
                            self.your(&format!("{arm} tingles."));
                        }
                        if damage_type == ZT_LIGHTNING {
                            let turns = self.rng.dice(ray.dice, 50);
                            self.flash_burn(i64::from(turns), true);
                        }
                        self.stop_occupation();
                        self.set_multi_turn(0);
                    }
                }
                if gas_hit {
                    shop_damage |= self.zap_over_floor(x, y, ray.kind, true, None).1;
                }
                bounces = !zap_position(self.level.terrain_at(x, y))
                    || (self.level.closed_door(x, y) && range >= 0);
            }
            if bounces {
                let here = self.level.terrain_or_stone(x, y);
                let chance = if here == Terrain::Stone {
                    10
                } else if self.topology.in_mines(self.hero.level) && here.is_wall() {
                    20
                } else {
                    75
                };
                range -= 1;
                if (range > 0 && came_in_sight(self)) || fireball {
                    if self.topology.is_named(self.hero.level, "air") {
                        // Nothing to bounce off of.
                        let what = self.hero.flash_text(&mut self.rng, flash);
                        self.print_message_the(&format!("{what} vanishes into the aether!"));
                        fireball = false; // Skip pending fireball.
                        break;
                    }
                    if fireball {
                        (x, y) = (last_x, last_y);
                        break; // Fireballs explode before the obstacle.
                    }
                    let what = self.hero.flash_text(&mut self.rng, flash);
                    self.print_message_the(&format!("{what} bounces!"));
                }
                (dx, dy) = self
                    .level
                    .bounce_direction(&mut self.rng, x, y, dx, dy, chance);
                self.temporary_glyph_at(DISP_CHANGE, zap_direction_glyph(dx, dy, look) as i16);
            }
        }
        self.temporary_glyph_at(DISP_END, 0);
        if fireball {
            let damage = self.rng.dice(12, 6);
            self.explode(
                x,
                y,
                ray.kind,
                damage,
                BlastSource::Magic,
                BlastLook::Fiery,
                false,
            );
        }
        if shop_damage {
            let how = match damage_type {
                ZT_FIRE => "burn away",
                ZT_COLD => "shatter",
                ZT_ACID => "damage", // Indicates wall rather than door.
                ZT_DEATH => "disintegrate",
                _ => "destroy",
            };
            self.pay_for_damage(how, false);
        }
        self.context.projectile_position = position_before;
    }

    /// The hero's `ray` hits what has engulfed them.
    /// C: zap.c:dobuzz()
    fn ray_hits_engulfer(&mut self, ray: &Ray, flash: i32) {
        let engulfer = self
            .hero
            .stuck_to
            .expect("a swallowed hero is held by the engulfer");
        let damage = self.ray_damages_monster(engulfer, ray);
        if self.hero.stuck_to.is_none() {
            self.hero.swallowed = false;
            return;
        }
        let what = self.hero.flash_text(&mut self.rng, flash);
        let what = self.catalog.the_upper(&mut self.program, &what);
        let name = self.monster_name(engulfer);
        // C passes the amount even where armor was all that was hit.
        let end = match damage {
            RayDamage::Points(n) => exclamation(n),
            RayDamage::Armor(_) => exclamation(0),
            RayDamage::Disintegrates => exclamation(1000),
        };
        self.print_message(&format!("{what} rips into {name}{end}"));
        // Using disintegration from the inside only makes a hole...
        if matches!(damage, RayDamage::Disintegrates) {
            self.monsters.get_mut(engulfer).hit_points = 0;
        }
        if self.monsters.get(engulfer).is_dead() {
            self.hero_killed(engulfer);
        }
    }

    /// `ray` comes to monster `monster`, at the end of its path.
    /// C: zap.c:dobuzz()
    /// C: uhitm.c:disguised_as_non_mon()
    fn ray_meets_monster(&mut self, ray: &Ray, monster: MonsterId, flash: i32) -> RayMeets {
        let by_hero = ray.kind >= 0;
        let damage_type = flash % 10;
        let spell = if (10..20).contains(&ray.kind) {
            ObjectTypeId(SPE_MAGIC_MISSILE.0 + damage_type as i16)
        } else {
            ObjectTypeId(0)
        };
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.context.not_on_head = Coord { x, y } != self.context.projectile_position;
        let hits = !ray.misses && {
            let armor_class = self.monster_armor_class(monster);
            self.zap_hit(armor_class, spell)
        };
        if !hits {
            let disguised = !self.senses_monster(monster)
                && matches!(
                    self.monsters.get(monster).appearance_kind(),
                    crate::monster::creation::APPEARANCE_FURNITURE
                        | crate::monster::creation::APPEARANCE_OBJECT
                );
            if ray.report_misses || (self.can_see_monster(monster) && !disguised) {
                let what = self.hero.flash_text(&mut self.rng, flash);
                self.report_missile(&what, monster, "miss", ".");
            }
            return RayMeets::Missed;
        }
        if self.monster_reflects(monster) {
            if self.display.vision.can_see_location(x, y) {
                let what = self.hero.flash_text(&mut self.rng, flash);
                self.report_missile(&what, monster, "hit", exclamation(0));
                self.shield_effect(x, y);
                self.report_reflection(monster, "But it reflects from ", "!");
            }
            return RayMeets::Reflected;
        }
        let could_move = self.monsters.get(monster).can_move;
        let damage = self.ray_damages_monster(monster, ray);
        let species = self.monsters.get(monster).species;
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_rider()
            && ray.kind.abs() == DISINTEGRATION
        {
            if self.can_see_monster(monster) {
                let what = self.hero.flash_text(&mut self.rng, flash);
                self.report_missile(&what, monster, "hit", ".");
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} disintegrates."));
                let whose =
                    crate::object::names::grammar::possessive(&self.monster_name_upper(monster));
                let eyes = plural(self.hero.body_part(&self.catalog, EYE));
                self.print_message(&format!("{whose} body reintegrates before your {eyes}!"));
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} resurrects!"));
            }
            let m = self.monsters.get_mut(monster);
            m.hit_points = m.max_hit_points;
            return RayMeets::Absorbed;
        }
        if species == PM_DEATH && damage_type == ZT_DEATH {
            if self.can_see_monster(monster) {
                let what = self.hero.flash_text(&mut self.rng, flash);
                self.report_missile(&what, monster, "hit", ".");
                let name = self.monster_name_upper(monster);
                let what = if ray.kind == DISINTEGRATION {
                    "blast"
                } else {
                    "ray"
                };
                self.print_message(&format!("{name} absorbs the deadly {what}!"));
                self.print_message("It seems even stronger than before.");
            }
            return RayMeets::Absorbed;
        }
        match damage {
            RayDamage::Disintegrates => {
                let what = self.hero.flash_text(&mut self.rng, flash);
                self.disintegrate_monster(monster, by_hero, &what);
            }
            _ if self.monsters.get(monster).is_dead() => {
                if by_hero {
                    // Highly flammable monsters leave no corpse.
                    let burns = damage_type == ZT_FIRE
                        && self
                            .monsters
                            .monster_type_of(&self.catalog, monster)
                            .completely_burns();
                    let flags = crate::monster::death::XKILL_GIVEMSG
                        | if burns {
                            crate::monster::death::XKILL_NOCORPSE
                        } else {
                            0
                        };
                    self.hero_kills_monster(monster, flags);
                } else {
                    let what = self.hero.flash_text(&mut self.rng, flash);
                    self.monster_killed(monster, Some(&what), i32::from(AD_RBRE.0));
                }
            }
            _ => {
                if let RayDamage::Armor(armor) = damage {
                    // Some armor was destroyed; no damage done.
                    if self.can_see_monster(monster) {
                        let whose = crate::object::names::grammar::possessive(
                            &self.monster_name_upper(monster),
                        );
                        let what = self.distant_name(armor, Game::object_name);
                        self.print_message(&format!("{whose} {what} is disintegrated!"));
                    }
                    self.monster_uses_up(monster, armor);
                } else if ray.report_hits || self.can_see_monster(monster) {
                    // Normal non-fatal hit.
                    let points = match damage {
                        RayDamage::Points(n) => n,
                        _ => 0,
                    };
                    let what = self.hero.flash_text(&mut self.rng, flash);
                    self.report_missile(&what, monster, "hit", exclamation(points));
                }
                if could_move && !self.monsters.get(monster).can_move {
                    self.sleeper_lets_go(monster);
                }
                if damage_type != ZT_SLEEP {
                    self.wake_up(monster, by_hero);
                }
            }
        }
        RayMeets::Hit
    }

    /// `ray` hits monster `monster`, whose hit points it takes.
    /// C: zap.c:zhitm()
    fn ray_damages_monster(&mut self, monster: MonsterId, ray: &Ray) -> RayDamage {
        let victim = Creature::Monster(monster);
        let dice_count = ray.dice;
        let damage_type = ray_type(ray.kind) % 10;
        let spell = (10..20).contains(&ray.kind);
        // C clears `type` where there is to be no saving throw.
        let mut saves = ray.kind >= 0;
        let mut shielded = false;
        let mut damage = 0;
        let roll = |g: &mut Game| {
            let damage = g.rng.dice(dice_count, 6);
            if spell {
                g.spell_damage_with_bonus(damage)
            } else {
                damage
            }
        };
        match damage_type {
            ZT_MAGIC_MISSILE => {
                if self.resists_magic(victim) || self.is_defended(victim, AD_MAGM) {
                    shielded = true;
                } else {
                    damage = roll(self);
                }
            }
            ZT_FIRE => {
                if self.resists_fire(victim) || self.is_defended(victim, AD_FIRE) {
                    shielded = true;
                } else {
                    damage = roll(self);
                    let original = damage;
                    if self.resists_cold(victim) {
                        damage += 7;
                    }
                    if self.burn_armor(victim) && self.rng.below(3) == 0 {
                        damage += self.destroy_monster_items(monster, AD_FIRE, original);
                        self.ignite_items(self.monsters.get(monster).inventory);
                    }
                }
            }
            ZT_COLD => {
                if self.resists_cold(victim) || self.is_defended(victim, AD_COLD) {
                    shielded = true;
                } else {
                    damage = roll(self);
                    let original = damage;
                    if self.resists_fire(victim) {
                        damage += self.rng.dice(dice_count, 3);
                    }
                    if self.rng.below(3) == 0 {
                        damage += self.destroy_monster_items(monster, AD_COLD, original);
                    }
                }
            }
            ZT_SLEEP => {
                // Resistance and shield effect and revealing concealed mimic
                // are handled there.
                let turns = self.rng.dice(dice_count, 25);
                let class = if ray.kind == ZT_SLEEP { WAND_CLASS } else { 0 };
                self.put_monster_to_sleep(monster, turns, Some(class));
            }
            ZT_DEATH if ray.kind.abs() != DISINTEGRATION => {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                let m = self.monsters.get(monster);
                if m.species == PM_DEATH {
                    let most = m.max_hit_points;
                    self.monsters.heal_monster(monster, most * 3 / 2, most / 2);
                    let m = self.monsters.get_mut(monster);
                    m.max_hit_points = m.max_hit_points.min(999); // Not a C MAGIC_COOKIE.
                } else if t.nonliving()
                    || t.is_demon()
                    || m.is_vampire_shapeshifter()
                    || self.resists_magic(victim)
                {
                    shielded = true; // Similar to player.
                } else {
                    saves = false; // So they don't get saving throws.
                    damage = self.monsters.get(monster).hit_points + 1;
                }
            }
            ZT_DEATH => {
                let worn = self.monsters.get(monster).worn_mask;
                if self.resists_disintegration(victim) || self.is_defended(victim, AD_DISN) {
                    shielded = true;
                } else if worn.contains(W_ARMS) {
                    // Destroy shield; victim survives. A damaged file's worn
                    // mask can name armor the monster lacks: C then destroys
                    // nothing and does no damage.
                    let shield = self.monsters.which_armor(&self.objects, monster, W_ARMS);
                    return shield.map_or(RayDamage::Points(0), RayDamage::Armor);
                } else if worn.contains(W_ARM) {
                    // Destroy suit, also cloak if present.
                    let suit = self.monsters.which_armor(&self.objects, monster, W_ARM);
                    if let Some(cloak) = self.monsters.which_armor(&self.objects, monster, W_ARMC) {
                        self.monster_uses_up(monster, cloak);
                    }
                    return suit.map_or(RayDamage::Points(0), RayDamage::Armor);
                } else {
                    // No suit, victim dies; destroy cloak and shirt now in
                    // case target gets life-saved.
                    for mask in [W_ARMC, W_ARMU] {
                        if let Some(armor) = self.monsters.which_armor(&self.objects, monster, mask)
                        {
                            self.monster_uses_up(monster, armor);
                        }
                    }
                    self.monsters.get_mut(monster).hit_points -= 1000;
                    return RayDamage::Disintegrates;
                }
                saves = false;
            }
            ZT_LIGHTNING => {
                damage = roll(self);
                let original = damage;
                if self.resists_shock(victim) || self.is_defended(victim, AD_ELEC) {
                    shielded = true;
                    damage = 0; // Can still blind the monster.
                }
                if !self.resists_blinding(victim)
                    && !(ray.kind > 0 && self.hero.is_engulfed_by(monster))
                    && dice_count > 2
                {
                    // Sufficiently powerful lightning blinds monsters.
                    let turns = self.rng.roll(50);
                    let m = self.monsters.get_mut(monster);
                    m.can_see = false;
                    m.blinded_timeout = (i32::from(m.blinded_timeout) + turns).min(127) as u8;
                }
                if self.rng.below(3) == 0 {
                    damage += self.destroy_monster_items(monster, AD_ELEC, original);
                }
            }
            ZT_POISON_GAS => {
                if self.resists_poison(victim) || self.is_defended(victim, AD_DRST) {
                    shielded = true;
                } else {
                    damage = self.rng.dice(dice_count, 6);
                }
            }
            ZT_ACID => {
                if self.resists_acid(victim) || self.is_defended(victim, AD_ACID) {
                    shielded = true;
                } else {
                    damage = self.rng.dice(dice_count, 6);
                    if self.rng.below(6) == 0
                        && let Some(weapon) = self.monsters.get(monster).weapon
                    {
                        self.acid_damages(weapon);
                    }
                    if self.rng.below(6) == 0 {
                        self.erode_monster_armor(monster, ErosionType::Corrode);
                    }
                }
            }
            _ => {}
        }
        if shielded {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.shield_effect(x, y);
        }
        // A Knight's spells are stronger with the Magic Mirror.
        if spell
            && self.hero_extras.role.species == PM_KNIGHT
            && self.hero.special_items.quest_artifact
        {
            damage *= 2;
        }
        if damage > 0 && saves {
            let class = if ray.kind < 10 { WAND_CLASS } else { 0 };
            if self.monster_resists(monster, class, 0, false) {
                damage /= 2;
            }
        }
        let damage = damage.max(0); // Don't allow negative damage.
        self.monsters.get_mut(monster).hit_points -= damage;
        RayDamage::Points(damage)
    }

    /// Monster `monster` is disintegrated by `flash`, with most of what it has.
    /// C: zap.c:disintegrate_mon()
    fn disintegrate_monster(&mut self, monster: MonsterId, by_hero: bool, flash: &str) {
        let amulet = self.monster_life_saver(monster);
        if self.can_see_monster(monster) {
            if amulet.is_none() {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} is disintegrated!"));
            } else {
                self.report_missile(flash, monster, "hit", "!");
            }
        }
        // Worn amulet of life saving must be preserved in order to operate.
        for object in self
            .objects
            .object_chain(self.monsters.get(monster).inventory)
        {
            let kind = self.objects.get(object).kind.index();
            let resists = self.catalog.object_types.types[kind].property == DISINT_RES
                || self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 5, 50)
                || self.objects.is_quest_artifact(&self.hero_extras, object)
                || amulet == Some(object);
            if !resists {
                self.extract_from_monster_inventory(monster, object, true);
                self.delete_object(object, None);
            }
        }
        if by_hero {
            self.hero_kills_monster(
                monster,
                crate::monster::death::XKILL_NOMSG | crate::monster::death::XKILL_NOCORPSE,
            );
        } else {
            self.monster_killed(monster, None, -i32::from(AD_RBRE.0));
        }
    }

    /// The hero's breath `attack` hits the hero.
    /// C: zap.c:ubreatheu()
    pub(crate) fn hero_breathes_on_self(&mut self, attack: &nethack_data::tables::Attack) {
        let flash = 20 + i32::from(attack.damage_type.0) - 1;
        let ray = Ray {
            kind: flash,
            dice: i32::from(attack.dice_count),
            from: self.hero.position,
            direction: (0, 0),
            report_hits: true,
            report_misses: true,
            misses: false,
            shooter: None,
            from_horn: false,
        };
        self.ray_hits_hero(&ray, flash);
    }

    /// `ray` hits the hero, who does not reflect it.
    /// C: zap.c:zhitu()
    fn ray_hits_hero(&mut self, ray: &Ray, flash: i32) {
        let Coord { x, y } = self.hero.position;
        let dice_count = ray.dice;
        // For the story of the hero's death, never hallucinated.
        let what = crate::action::zap::terrain_effects::FLASH_TYPES[flash as usize];
        let mut damage = 0;
        match flash % 10 {
            ZT_MAGIC_MISSILE => {
                if self.hero.has_property(ANTIMAGIC) {
                    self.shield_effect(x, y);
                    self.print_message_the("missiles bounce off!");
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                } else {
                    damage = self.rng.dice(dice_count, 6);
                    self.exercise(A_STR, false);
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                }
            }
            ZT_FIRE => {
                let original = self.rng.dice(dice_count, 6);
                if self.hero.has_property(FIRE_RES) {
                    self.shield_effect(x, y);
                    self.you("don't feel hot!");
                    self.monsters_notice_resistance(M_SEEN_FIRE);
                } else {
                    damage = original;
                    self.monsters_forget_resistance(M_SEEN_FIRE);
                }
                self.burn_away_slime();
                if self.burn_armor(Creature::Hero) {
                    // "Body hit".
                    if self.rng.below(3) == 0 {
                        self.destroy_items(AD_FIRE, original);
                    }
                    if self.rng.below(3) == 0 {
                        self.ignite_items(self.hero_extras.inventory);
                    }
                }
            }
            ZT_COLD => {
                let original = self.rng.dice(dice_count, 6);
                if self.hero.has_property(COLD_RES) {
                    self.shield_effect(x, y);
                    self.you("don't feel cold.");
                    self.monsters_notice_resistance(M_SEEN_COLD);
                } else {
                    damage = original;
                    self.monsters_forget_resistance(M_SEEN_COLD);
                }
                if self.rng.below(3) == 0 {
                    self.destroy_items(AD_COLD, original);
                }
            }
            ZT_SLEEP => {
                if self.hero.has_property(SLEEP_RES) {
                    self.shield_effect(x, y);
                    self.you("don't feel sleepy.");
                    self.monsters_notice_resistance(M_SEEN_SLEEP);
                } else {
                    self.monsters_forget_resistance(M_SEEN_SLEEP);
                    let turns = self.rng.dice(dice_count, 25);
                    self.fall_asleep(-turns, true);
                }
            }
            ZT_DEATH => {
                if !self.death_ray_kills_hero(flash) {
                    return self.ray_costs_hit_points(ray, flash, what, 0);
                }
                // When killed by disintegration breath, don't leave corpse.
                self.hero.rises_as = if ray.kind == -DISINTEGRATION {
                    crate::persistence::bones::LEAVES_NO_CORPSE
                } else {
                    NON_PM.0
                };
                self.hero_dies(Death::Died, Killer::An(what));
                return; // Lifesaved.
            }
            ZT_LIGHTNING => {
                let original = self.rng.dice(dice_count, 6);
                if self.hero.has_property(SHOCK_RES) {
                    self.shield_effect(x, y);
                    self.you("aren't affected.");
                    self.monsters_notice_resistance(M_SEEN_ELEC);
                } else {
                    damage = original;
                    self.exercise(A_CON, false);
                    self.monsters_forget_resistance(M_SEEN_ELEC);
                }
                if self.rng.below(3) == 0 {
                    self.destroy_items(AD_ELEC, original);
                }
            }
            ZT_POISON_GAS => {
                self.hero_is_poisoned("blast", A_DEX, Killer::An("poisoned blast"), 15, false);
            }
            ZT_ACID => {
                let acid = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "acid");
                if self.hero.has_property(ACID_RES) {
                    self.print_message_the(&format!("{acid} doesn't hurt."));
                    self.monsters_notice_resistance(M_SEEN_ACID);
                } else {
                    self.print_message_the(&format!("{acid} burns!"));
                    damage = self.rng.dice(dice_count, 6);
                    self.exercise(A_STR, false);
                    self.monsters_forget_resistance(M_SEEN_ACID);
                }
                // Using two weapons at once makes both of them more vulnerable.
                let two = self.hero.two_weapon;
                if self.rng.below(if two { 3 } else { 6 }) == 0
                    && let Some(weapon) = self.hero_extras.worn.weapon
                {
                    self.acid_damages(weapon);
                }
                if two
                    && self.rng.below(3) == 0
                    && let Some(weapon) = self.hero_extras.worn.swap_weapon
                {
                    self.acid_damages(weapon);
                }
                if self.rng.below(6) == 0 {
                    self.erode_hero_armor(ErosionType::Corrode);
                }
            }
            _ => {}
        }
        self.ray_costs_hit_points(ray, flash, what, damage);
    }

    /// The hero loses `damage` hit points to `ray`, which the story calls
    /// `what`.
    /// C: zap.c:zhitu()
    fn ray_costs_hit_points(&mut self, ray: &Ray, flash: i32, what: &str, damage: i32) {
        let verb = match flash {
            0..10 if ray.from_horn => "played",
            0..10 => "zapped",
            10..20 => "cast",
            _ => "exhaled",
        };
        let story = match ray.shooter {
            Some(shooter) => self
                .monsters
                .death_by_monster(&self.catalog, what, verb, shooter),
            None if ray.kind < 0 => what.to_owned(),
            None => {
                let him = if self.flags.female { "her" } else { "him" };
                format!("{what} {verb} by {him}self")
            }
        };
        // Half_spell_damage protection yields half-damage for wands & spells,
        // including hero's own ricochets; breath attacks do full damage.
        let damage = if damage != 0 && self.hero.has_property(HALF_SPDAM) && flash < 20 {
            (damage + 1) / 2
        } else {
            damage
        };
        self.lose_hit_points(damage, Killer::An(&story));
    }

    /// Whether the hero dies of a death ray or of breath of disintegration,
    /// `flash`.
    /// C: zap.c:zhitu()
    fn death_ray_kills_hero(&mut self, flash: i32) -> bool {
        let Coord { x, y } = self.hero.position;
        if flash == DISINTEGRATION {
            let protected = self.inventory_resistance_check(AD_DISN);
            if self.hero.has_property(DISINT_RES) {
                self.you("are not disintegrated.");
                self.monsters_notice_resistance(M_SEEN_DISINT);
                return false;
            }
            if protected {
                return false;
            }
            self.monsters_forget_resistance(M_SEEN_DISINT);
            let worn = self.hero_extras.worn;
            if worn.shield.is_some() {
                // Destroy shield; other possessions are safe.
                self.disintegrate_arm(worn.shield);
                return false;
            }
            if worn.body_armor.is_some() {
                // Destroy suit; if present, cloak goes too.
                if worn.cloak.is_some() {
                    self.disintegrate_arm(worn.cloak);
                }
                self.disintegrate_arm(worn.body_armor);
                return false;
            }
            // No shield or suit, you're dead; wipe out cloak and/or shirt in
            // case of life-saving or bones.
            for armor in [worn.cloak, worn.shirt] {
                if armor.is_some() {
                    self.disintegrate_arm(armor);
                }
            }
        } else {
            let t = self.creature_type(Creature::Hero);
            if t.nonliving() || t.is_demon() {
                self.shield_effect(x, y);
                self.you("seem unaffected.");
                return false;
            }
            if self.hero.has_property(ANTIMAGIC) {
                self.shield_effect(x, y);
                self.monsters_notice_resistance(M_SEEN_MAGR);
                self.you("aren't affected.");
                return false;
            }
        }
        self.monsters_forget_resistance(M_SEEN_MAGR);
        true
    }

    /// Spellcaster `monster` sends a ray at the hero from afar.
    /// C: mcastu.c:buzzmu()
    pub(super) fn monster_casts_ray(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        // Don't print constant stream of curse messages for 'normal'
        // spellcasting monsters at range.
        let damage_type = attack.damage_type;
        if !(AD_MAGM..=AD_SPC2).contains(&damage_type) {
            return AttackOutcome::MISSED;
        }
        let m = self.monsters.get(monster);
        let resisted =
            crate::monster::monster_type::damage_type_seen_resistance(attack.damage_type);
        if m.cancelled || m.seen_resistances & resisted != 0 {
            self.report_curse(monster, false);
            return AttackOutcome::MISSED;
        }
        let Some((dx, dy)) = self.line_to_hero(monster) else {
            return AttackOutcome::MISSED;
        };
        if self.rng.below(3) == 0 {
            return AttackOutcome::MISSED;
        }
        self.set_multi_turn(0);
        let kind = ray_of_damage(damage_type);
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            let what = self.hero.flash_text(&mut self.rng, kind);
            self.print_monster_message(Some(monster), &format!("{name} zaps you with a {what}!"));
        }
        let direction = (i32::from(dx.signum()), i32::from(dy.signum()));
        let ray =
            self.monsters
                .monster_ray(monster, -10 - kind, i32::from(attack.dice_count), direction);
        self.ray_flies(ray);
        AttackOutcome::HIT
    }

    /// Monster `monster` breathes at the hero.
    /// C: mthrowu.c:breamu()
    pub(super) fn monster_breathes_at_hero(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        self.monster_breathes(monster, attack, None)
    }

    /// Monster `monster` breathes at monster `target`: whether it hit.
    /// C: mthrowu.c:breamm()
    pub(super) fn monster_breathes_at_monster(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        target: MonsterId,
    ) -> bool {
        self.monster_breathes(monster, attack, Some(target)) != AttackOutcome::MISSED
    }

    /// Monster `monster` breathes at monster `target`, or at the hero.
    /// C: mthrowu.c:breamm()
    /// C: mthrowu.c:breathwep_name()
    fn monster_breathes(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        target: Option<MonsterId>,
    ) -> AttackOutcome {
        let damage_type =
            crate::monster::monster_type::attack_damage_type(attack.damage_type, &mut self.rng);
        let line = match target {
            Some(target) => self.line_to_monster(monster, target),
            None => self.line_to_hero(monster),
        };
        let Some((dx, dy)) = line else {
            return AttackOutcome::HIT;
        };
        if self.monsters.get(monster).cancelled {
            if !self.hero.deaf() {
                if self.can_see_monster(monster) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} coughs."));
                } else {
                    self.you_hear("a cough.");
                }
            }
            return AttackOutcome::MISSED;
        }
        // If we've seen the actual resistance, don't bother, or if we're close
        // by and they reflect, just jump the player.
        let resisted =
            crate::monster::monster_type::damage_type_seen_resistance(damage_type) | M_SEEN_REFL;
        if target.is_none() && self.monsters.get(monster).seen_resistances & resisted != 0 {
            return AttackOutcome::HIT;
        }
        if self.monsters.get(monster).special_attack_timeout != 0 || self.rng.below(3) == 0 {
            return AttackOutcome::MISSED;
        }
        let kind = ray_of_damage(damage_type);
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            let what = if self.hero.hallucination() {
                hallucinatory_blast(&mut self.rng).to_owned()
            } else {
                BREATHS[kind as usize].to_owned()
            };
            self.print_message(&format!("{name} breathes {what}!"));
        }
        let direction = (i32::from(dx.signum()), i32::from(dy.signum()));
        let mut ray =
            self.monsters
                .monster_ray(monster, -20 - kind, i32::from(attack.dice_count), direction);
        ray.report_hits = target.is_none();
        ray.report_misses = target.is_none();
        self.ray_flies(ray);
        self.set_multi_turn(0);
        // Breath runs out sometimes. Also, give monster some cunning; don't
        // breath if the target fell asleep.
        if target.is_some() || self.rng.below(3) == 0 {
            let turns = 8 + self.rng.below(18);
            self.monsters.get_mut(monster).special_attack_timeout = turns;
        }
        if target.is_none() && damage_type == AD_SLEE && !self.hero.has_property(SLEEP_RES) {
            let turns = self.rng.roll(20);
            self.monsters.get_mut(monster).special_attack_timeout += turns;
        }
        // If this is a pet, it'll get hungry.
        if let Some(pet) = self.monsters.tame_pet_memory_mut(monster)
            && pet.hungry_time >= 10
        {
            pet.hungry_time -= 10;
        }
        AttackOutcome::HIT
    }

    /// A ray of kind `ray` and `dice` strength hits `monster`: how many hit
    /// points that took, leaving it to the caller to kill it.
    /// C: zap.c:zhitm()
    pub(crate) fn ray_burns_monster(&mut self, monster: MonsterId, ray: i32, dice: i32) -> i32 {
        let ray = Ray {
            kind: ray,
            dice,
            from: self.hero.position,
            direction: (0, 0),
            report_hits: false,
            report_misses: false,
            misses: false,
            shooter: None,
            from_horn: false,
        };
        match self.ray_damages_monster(monster, &ray) {
            RayDamage::Points(points) => points,
            RayDamage::Armor(_) | RayDamage::Disintegrates => 0,
        }
    }

    /// Monster `monster` plays horn `horn` at the hero, or `at_itself`.
    /// C: muse.c:mplayhorn()
    pub(crate) fn monster_plays_horn(
        &mut self,
        monster: MonsterId,
        horn: ObjectId,
        at_itself: bool,
    ) {
        if at_itself && self.can_see_monster(monster) {
            self.observe_object(horn);
            let what = format!("a {} directed at", self.object_name(horn));
            let name = self.monster_name_upper(monster);
            let action = self.monster_verb_itself(monster, &name, "play", Some(&what));
            self.print_message(&format!("{action}!"));
            let kind = self.objects.get(horn).kind;
            self.make_known(kind);
        } else if self.can_see_monster(monster) {
            self.observe_object(horn);
            let name = self.monster_name_upper(monster);
            let what = an(&self.object_name(horn));
            self.print_message(&format!("{name} plays {what} directed at you!"));
            let kind = self.objects.get(horn).kind;
            self.make_known(kind);
            self.stop_occupation();
        } else {
            let place = if self.sounds_near(monster) {
                "nearby"
            } else {
                "in the distance"
            };
            self.you_hear(&format!("a horn being played {place}."));
            self.objects.unknow_object(&self.catalog, horn); // Hero loses info when unseen obj is used.
        }
        self.objects.get_mut(horn).special -= 1; // Use a charge.
    }

    /// Monster `monster` attacks the hero with an item: 0 if it can go on, 1
    /// if it died, 2 if that was its move.
    /// C: muse.c:use_offensive()
    /// C: muse.c:buzz_force_miss()
    pub(super) fn use_offensive_item(
        &mut self,
        monster: MonsterId,
        item: (Offense, ObjectId),
    ) -> i32 {
        let (offense, object) = item;
        // Offensive potions are not drunk, they're thrown.
        if offense != Offense::Potion {
            match self.item_mishap(monster, Some(object)) {
                Mishap::None => {}
                Mishap::Died => return 1,
                Mishap::TookTurn => return 2,
                Mishap::Destroyed => return 0, // I.e. an exploded wand.
            }
        }
        let seen = self.can_see_monster(monster);
        let kind = self.objects.get(object).kind;
        // If a monster has never used an attack wand before, it takes them
        // some time to get used to holding that much power, so the first shot
        // always misses.
        let misses = !self.monsters.get(monster).wand_experienced;
        let outcome = |g: &Game| {
            if g.monsters.get(monster).is_dead() {
                1
            } else {
                2
            }
        };
        match offense {
            Offense::RayWand | Offense::Horn => {
                let (ray, dice) = if offense == Offense::Horn {
                    self.monster_plays_horn(monster, object, false);
                    let ray = if kind == FROST_HORN { ZT_COLD } else { ZT_FIRE };
                    (ray, self.rng.range(6, 6))
                } else {
                    self.monster_zaps_wand(monster, object, false);
                    if seen {
                        self.make_known(kind);
                    }
                    let dice = if kind == WAN_MAGIC_MISSILE { 2 } else { 6 };
                    (i32::from(kind.0 - WAN_MAGIC_MISSILE.0), dice)
                };
                self.context.fight_state.monster_uses_item = true;
                let direction = self.monsters.toward_believed_hero(monster);
                let mut ray = self
                    .monsters
                    .monster_ray(monster, -30 - ray, dice, direction);
                ray.misses = misses;
                ray.from_horn = offense == Offense::Horn;
                self.ray_flies(ray);
                self.context.fight_state.monster_uses_item = false;
                self.monsters.get_mut(monster).wand_experienced = true;
                outcome(self)
            }
            Offense::TeleportWand | Offense::UndeadTurning | Offense::StrikingWand => {
                self.context.fight_state.zap_seen = seen;
                self.monster_zaps_wand(monster, object, false);
                self.context.fight_state.monster_uses_item = true;
                let range = self.rng.range(8, 6);
                self.monster_beam(monster, range, object);
                self.context.fight_state.monster_uses_item = false;
                if offense == Offense::StrikingWand {
                    self.monsters.get_mut(monster).wand_experienced = true;
                }
                2
            }
            Offense::EarthScroll => {
                self.monster_reads_earth(monster, object, seen);
                outcome(self)
            }
            Offense::Camera => {
                if self.hero.hallucination() {
                    self.verbalize("Say cheese!");
                } else if !self.hero.blind() {
                    let name = self.monster_name_upper(monster);
                    let what = an(&self.object_name(object));
                    self.print_message(&format!("{name} takes a picture of you with {what}!"));
                }
                if !self.hero.blind() && !self.resists_blinding(Creature::Hero) {
                    self.you("are blinded by the flash of light!");
                    let turns = i64::from(self.rng.roll(1 + 50));
                    let before = self.hero.intrinsic_timeout_of(BLINDED);
                    self.make_blinded(before + turns, false);
                }
                self.light_hurts_gremlin_hero(true, 5);
                self.objects.get_mut(object).special -= 1;
                1
            }
            Offense::Potion => {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                let range = nethack_data::support::util::chebyshev_distance(
                    Coord { x, y },
                    m.believed_hero_position,
                );
                if self.display.vision.can_see_location(x, y) {
                    self.observe_object(object);
                    let name = self.monster_name_upper(monster);
                    let what = self.singular(object, Game::full_object_name);
                    self.print_monster_message(Some(monster), &format!("{name} hurls {what}!"));
                }
                let (dx, dy) = self.monsters.toward_believed_hero(monster);
                self.missile_flies(monster, x, y, dx as i16, dy as i16, range, object);
                2
            }
        }
    }

    /// Monster `monster` zaps wand `wand` at the hero, whose beam goes `range`
    /// squares.
    /// C: muse.c:mbhit()
    /// C: muse.c:fhito_loc()
    pub(crate) fn monster_beam(&mut self, monster: MonsterId, range: i32, wand: ObjectId) {
        let kind = self.objects.get(wand).kind;
        let m = self.monsters.get(monster);
        self.context.projectile_position = m.position;
        let (dx, dy) = self.monsters.toward_believed_hero(monster);
        let (dx, dy) = (dx as i16, dy as i16);
        let mut range = range;
        while range > 0 {
            range -= 1;
            // What the beam did may have moved this elsewhere, such as the
            // debris of a drawbridge; as in C, it goes on from there.
            let from = self.context.projectile_position;
            let (x, y) = (from.x + dx, from.y + dy);
            if !crate::dungeon::level::is_on_map(x, y) {
                break;
            }
            self.context.projectile_position = Coord { x, y };
            if self.hero.is_at(x, y) {
                self.monster_beam_hits(monster, None, wand);
                range -= 3;
            } else if let Some(target) = self.level.monster_at_position(x, y) {
                if self.display.vision.can_see_location(x, y) && !self.can_spot_monster(target) {
                    self.map_invisible(x, y);
                }
                self.monster_beam_hits(monster, Some(target), wand);
                range -= 3;
            }
            let Coord { x, y } = self.context.projectile_position;
            let mut hit = 0;
            let index = crate::dungeon::level::cell_index(x, y);
            // Hitting an object can move it down the pile, to be hit again.
            let mut next = self.level.objects_at[index];
            while let Some(object) = next {
                let o = self.objects.get(object);
                next = o.next_here;
                if o.location == crate::object::OBJ_FLOOR && o.position == (Coord { x, y }) {
                    hit += self.beam_hit_object(object, wand);
                }
            }
            if hit != 0 {
                range -= 1;
            }
            let terrain = self.level.terrain_at(x, y);
            if kind == WAN_STRIKING {
                if terrain == Terrain::DrawbridgeDown || self.level.is_drawbridge_wall(x, y) {
                    // This might kill the monster that zaps.
                    if let Some(span) = self.level.drawbridge_span(x, y) {
                        self.destroy_drawbridge(span);
                    }
                }
                if matches!(terrain, Terrain::Door | Terrain::SecretDoor)
                    && self.door_lock(wand, x, y)
                {
                    if self.context.fight_state.zap_seen {
                        self.make_known(kind);
                    }
                    // If a shop door gets broken, add it to the shk's fix list
                    // (no cost to player).
                    let door = self
                        .level
                        .cell(Coord { x, y })
                        .expect("the beam stays on the map");
                    if door.door_flags == crate::dungeon::level::D_BROKEN
                        && self.level.shop_room_at(x, y) != 0
                    {
                        self.add_damage(x, y, 0);
                    }
                }
            }
            let Coord { x, y } = self.context.projectile_position;
            if !zap_position(terrain)
                || (matches!(terrain, Terrain::Door) && self.level.closed_door(x, y))
            {
                self.context.projectile_position.x -= dx;
                self.context.projectile_position.y -= dy;
                break;
            }
        }
    }

    /// The beam of monster `monster`'s wand `wand` hits monster `target`, or
    /// the hero.
    /// C: muse.c:mbhitm()
    fn monster_beam_hits(&mut self, monster: MonsterId, target: Option<MonsterId>, wand: ObjectId) {
        let kind = self.objects.get(wand).kind;
        let seen = self.context.fight_state.zap_seen;
        let mut reveals = false;
        if let Some(target) = target
            && kind != WAN_UNDEAD_TURNING
        {
            self.monsters.get_mut(target).sleeping = false;
            if self.monsters.get(target).appearance_kind() != 0 {
                self.reveal_mimic(target);
            }
        }
        match (kind, target) {
            (WAN_STRIKING, None) => {
                reveals = true;
                let Coord { x, y } = self.hero.position;
                let mut learn = true;
                if self.hero.has_property(ANTIMAGIC) {
                    self.monsters_notice_resistance(M_SEEN_MAGR);
                    self.shield_effect(x, y);
                    self.print_message("Boing!");
                } else if self.rng.roll(20) < 10 + i32::from(self.hero.armor_class)
                    && self.monsters.get(monster).wand_experienced
                {
                    self.monsters_forget_resistance(M_SEEN_MAGR);
                    self.print_message_the("wand hits you!");
                    let mut damage = self.rng.dice(2, 12);
                    if self.hero.has_property(HALF_SPDAM) {
                        damage = (damage + 1) / 2;
                    }
                    self.lose_hit_points(damage, "wand");
                } else {
                    self.print_message_the("wand misses you.");
                    learn = false;
                }
                self.stop_occupation();
                self.set_multi_turn(0);
                if learn && seen {
                    self.make_known(WAN_STRIKING);
                }
            }
            (WAN_STRIKING, Some(target)) => {
                reveals = true;
                let m = self.monsters.get(target);
                let (x, y) = (m.position.x, m.position.y);
                let mut learn = true;
                if self.resists_magic(Creature::Monster(target)) {
                    self.shield_effect(x, y);
                    self.print_message("Boing!");
                } else {
                    let roll = self.rng.roll(20);
                    if roll < 10 + self.monster_armor_class(target) {
                        let damage = self.rng.dice(2, 12);
                        self.report_missile("wand", target, "hit", exclamation(damage));
                        self.monster_resists(target, WAND_CLASS, damage, true);
                    } else {
                        self.report_missile("wand", target, "miss", ".");
                        learn = false;
                    }
                }
                // Need to see the wand being zapped and also the spot where
                // the target is hit; don't have to see the target itself.
                if learn && seen && self.display.vision.can_see_location(x, y) {
                    self.make_known(WAN_STRIKING);
                }
            }
            (WAN_TELEPORTATION, None) => {
                self.teleport_hero(None);
                if self.context.fight_state.zap_seen {
                    self.make_known(WAN_TELEPORTATION);
                }
            }
            (WAN_TELEPORTATION, Some(target)) => {
                // For consistency with zap.c, don't identify.
                let m = self.monsters.get(target);
                let (x, y, priest) = (m.position.x, m.position.y, m.is_priest);
                let temple = crate::dungeon::level::RoomKind::Temple;
                if priest && !self.level.in_rooms(x, y, Some(temple)).is_empty() {
                    if self.display.vision.can_see_location(x, y) {
                        let name = self.monster_name_upper(target);
                        self.print_monster_message(
                            Some(target),
                            &format!("{name} resists the magic!"),
                        );
                    }
                } else if !self.teleport_restricted(target) {
                    self.relocate_monster_with(target, RLOC_MSG);
                }
            }
            (WAN_UNDEAD_TURNING, None) => {
                self.hero_is_unturned();
                if seen {
                    self.make_known(WAN_UNDEAD_TURNING);
                }
            }
            (WAN_UNDEAD_TURNING, Some(target)) => {
                let mut wake = self.unturn_dead(Some(target)) != 0;
                let t = self.monsters.monster_type_of(&self.catalog, target);
                if t.is_undead() || self.monsters.get(target).is_vampire_shapeshifter() {
                    wake = true;
                    reveals = true;
                    self.context.action.bypasses = true; // For make_corpse().
                    let damage = self.rng.roll(8);
                    self.monster_resists(target, WAND_CLASS, damage, false);
                }
                if wake {
                    if !self.monsters.get(target).is_dead() {
                        self.wake_up(target, false);
                    }
                    if seen {
                        self.make_known(WAN_UNDEAD_TURNING);
                    }
                }
            }
            _ => {}
        }
        let at = self.context.projectile_position;
        if reveals
            && let Some(target) = target
            && !self.monsters.get(target).is_dead()
            && self.display.vision.can_see_location(at.x, at.y)
            && !self.can_spot_monster(target)
        {
            self.map_invisible(at.x, at.y);
        }
    }

    /// Undead turning hits the hero.
    /// C: zap.c:unturn_you()
    pub(crate) fn hero_is_unturned(&mut self) {
        self.unturn_dead(None); // Hit carried corpses and eggs.
        if self.creature_type(Creature::Hero).is_undead() {
            let more = if self.hero.stunned() {
                "even more "
            } else {
                ""
            };
            self.you_feel(&format!("frightened and {more}stunned."));
            let turns = self.hero.intrinsic_timeout_of(STUNNED) + i64::from(self.rng.roll(30));
            self.make_stunned(turns, false);
        } else {
            self.you("shudder in dread.");
        }
    }

    /// Monster `monster` reads scroll of earth `scroll`, seen by the hero or
    /// not.
    /// C: muse.c:use_offensive(), for a scroll of earth
    fn monster_reads_earth(&mut self, monster: MonsterId, scroll: ObjectId, seen: bool) {
        // Don't use monster fields after killing it.
        let m = self.monsters.get(monster);
        let (at_x, at_y, confused, invisible) =
            (m.position.x, m.position.y, m.confused, m.invisible);
        let o = self.objects.get(scroll);
        let (cursed, blessed) = (o.cursed, o.blessed);
        self.report_reading(monster, scroll);
        // Identify the scroll.
        let ceiling = self.ceiling(Coord { x: at_x, y: at_y });
        if self.can_spot_monster(monster) {
            let place = if blessed { "around" } else { "above" };
            let name = self.monster_name(monster);
            self.print_message_the(&format!("{ceiling} rumbles {place} {name}!"));
            if seen {
                self.make_known(SCR_EARTH);
            }
        } else if self.display.vision.can_see_location(at_x, at_y) {
            self.print_message_the(&format!("{ceiling} rumbles in the middle of nowhere!"));
            if invisible {
                self.map_invisible(at_x, at_y);
            }
            if seen {
                self.make_known(SCR_EARTH);
            }
        }
        // Could be fatal to monster, so use up the scroll before there's a
        // chance that monster's inventory will be dropped.
        self.monster_uses_up(monster, scroll);
        // Loop through the surrounding squares.
        for x in at_x - 1..=at_x + 1 {
            for y in at_y - 1..=at_y + 1 {
                // Is this a suitable spot?
                let hit = if (x, y) == (at_x, at_y) {
                    !blessed
                } else {
                    !cursed
                };
                if hit && !self.hero.is_at(x, y) && self.level.boulder_can_fall(x, y) {
                    self.drop_boulder_on_monster(x, y, confused, false);
                }
            }
        }
        // Attack the player.
        let hero = self.hero.position;
        if nethack_data::support::util::chebyshev_distance(Coord { x: at_x, y: at_y }, hero) == 1
            && !cursed
        {
            self.drop_boulder_on_player(confused, true, true);
        }
    }

    /// Acid splashes on `object`, which may corrode, or fade.
    /// C: trap.c:acid_damage()
    pub(crate) fn acid_damages(&mut self, object: ObjectId) {
        use crate::object::erosion::{EF_GREASE, EF_VERBOSE};
        let o = self.objects.get(object);
        let (greased, kind, class) = (o.greased, o.kind, o.class);
        let carrier = o
            .carrier
            .filter(|_| o.location == crate::object::OBJ_MINVENT);
        let by_hero = self.objects.carried(object);
        if by_hero && self.inventory_resistance_check(AD_ACID) {
            return;
        }
        if greased {
            self.grease_protect(object, None);
        } else if class == SCROLL_CLASS && kind != SCR_BLANK_PAPER {
            if kind != SCR_MAIL && !self.hero.blind() {
                let what = self.object_name_with_verb(object, Some("fade"));
                if by_hero {
                    self.your(&format!("{what}."));
                } else if let Some(carrier) = carrier
                    && self.can_see_monster(carrier)
                {
                    let whose = crate::object::names::grammar::possessive(
                        &self.monster_name_upper(carrier),
                    );
                    self.print_message(&format!("{whose} {what}."));
                }
            }
            let o = self.objects.get_mut(object);
            o.kind = SCR_BLANK_PAPER;
            o.special = 0;
            o.description_known = false;
        } else {
            self.erode_object(object, None, ErosionType::Corrode, EF_GREASE | EF_VERBOSE);
        }
    }

    /// Whether a ray hits something with armor class `armor_class`; it is that of the
    /// hero's spell `spell`, or 0.
    /// C: zap.c:zap_hit()
    pub(crate) fn zap_hit(&mut self, armor_class: i32, spell: ObjectTypeId) -> bool {
        let chance = self.rng.below(20);
        let bonus = if spell != ObjectTypeId(0) {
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

    /// Whether something of the hero's reflects an attack; says so between
    /// `before` and `after`.
    /// C: muse.c:ureflects()
    pub(crate) fn hero_reflects(&mut self, before: &str, after: &str) -> bool {
        // Check from outermost to innermost objects.
        let from = self.hero.properties[REFLECTING].extrinsic;
        let (what, kind) = if from.contains(W_ARMS) {
            ("shield", Some(SHIELD_OF_REFLECTION))
        } else if from.contains(W_WEP) {
            ("weapon", None) // Due to wielded artifact weapon.
        } else if from.contains(W_AMUL) {
            ("medallion", Some(AMULET_OF_REFLECTION))
        } else if from.contains(W_ARM) {
            let skin = self.hero_extras.worn.skin.is_some();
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
}

impl MonsterStore {
    /// How the story tells of `what` that monster `monster` did to the hero,
    /// with `verb` for what it did.
    /// C: mcastu.c:death_inflicted_by()
    pub(crate) fn death_by_monster(
        &self,
        catalog: &Catalog,
        what: &str,
        verb: &str,
        monster: MonsterId,
    ) -> String {
        let m = self.get(monster);
        let shown = catalog.monster_types[m.species.index()];
        let real = if (LOW_PM.0..NUMMONS).contains(&m.shapeshifter_species.0) {
            catalog.monster_types[m.shapeshifter_species.index()]
        } else {
            shown
        };
        let unique = the_unique_monster(&shown);
        let mut name = species_name(&real, m.female).to_owned();
        if !real.type_is_proper_name() && !unique {
            name = an(&name);
        }
        let the = if unique { "the " } else { "" };
        let mut story = format!("{what} {verb} by {the}{name}");
        if real.index != shown.index {
            let shown = an(species_name(&shown, m.female));
            story.push_str(&format!(" imitating {shown}"));
        }
        story
    }
}

impl Hero {
    /// What a ray of type `beam_type` is called.
    /// C: zap.c:flash_str()
    pub(crate) fn flash_text(&self, rng: &mut GameRng, beam_type: i32) -> String {
        if self.hallucination() {
            format!("blast of {}", hallucinatory_blast(rng))
        } else {
            FLASH_TYPES[beam_type as usize].to_owned()
        }
    }
}

/// What a hallucinating hero takes a ray for.
/// C: mthrowu.c:rnd_hallublast()
pub(crate) fn hallucinatory_blast(rng: &mut GameRng) -> &'static str {
    HALLUBLASTS[rng.below(HALLUBLASTS.len() as i32) as usize]
}

impl MonsterStore {
    /// Where monster `monster` sends what it aims at the hero.
    fn toward_believed_hero(&self, monster: MonsterId) -> (i32, i32) {
        let m = self.get(monster);
        (
            i32::from((m.believed_hero_position.x - m.position.x).signum()),
            i32::from((m.believed_hero_position.y - m.position.y).signum()),
        )
    }

    /// Monster `monster` sends a ray of `kind` and `dice` dice, in `direction`.
    fn monster_ray(&self, monster: MonsterId, kind: i32, dice: i32, direction: (i32, i32)) -> Ray {
        let m = self.get(monster);
        Ray {
            kind,
            dice,
            from: m.position,
            direction,
            report_hits: true,
            report_misses: false,
            misses: false,
            shooter: Some(monster),
            from_horn: false,
        }
    }
}

impl Level {
    /// The terrain at (`x`, `y`), off the map stone.
    fn terrain_or_stone(&self, x: i16, y: i16) -> Terrain {
        if crate::dungeon::level::is_on_map(x, y) {
            self.terrain_at(x, y)
        } else {
            Terrain::Stone
        }
    }

    /// The direction a ray going (`dx`, `dy`) bounces off (`start_x`, `start_y`).
    /// C: zap.c:bounce_dir()
    pub(crate) fn bounce_direction(
        &self,
        rng: &mut GameRng,
        start_x: i16,
        start_y: i16,
        dx: i32,
        dy: i32,
        bounces_back: i32,
    ) -> (i32, i32) {
        if dx == 0 || dy == 0 || rng.below(bounces_back) == 0 {
            return (-dx, -dy);
        }
        let (last_x, last_y) = (start_x - dx as i16, start_y - dy as i16);
        // Whether the ray could go on from (`x`, `y`), past it to
        // (`x2`, `y2`).
        let open = |level: &Level, x: i16, y: i16, x2: i16, y2: i16| {
            let passes = |x, y| {
                crate::dungeon::level::is_on_map(x, y) && zap_position(level.terrain_at(x, y))
            };
            passes(x, y)
                && !level.closed_door(x, y)
                && (level.terrain_at(x, y).is_room() || passes(x2, y2))
        };
        let mut bounce = 0;
        if open(self, start_x, last_y, start_x + dx as i16, last_y) {
            bounce = 1;
        }
        if open(self, last_x, start_y, last_x, start_y + dy as i16)
            && (bounce == 0 || rng.below(2) != 0)
        {
            bounce = 2;
        }
        match bounce {
            0 => (-dx, -dy),
            1 => (dx, -dy),
            _ => (-dx, dy),
        }
    }
}

/// How a ray fares with a monster in its way.
enum RayMeets {
    Missed,
    Hit,
    /// It flies back.
    Reflected,
    /// It ends here.
    Absorbed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    /// C's zaptype() in zap.c: a monster's wand (-39..-30) becomes the
    /// hero's (0..9); every other type loses its sign.
    #[test]
    fn a_ray_type_loses_who_sent_it() {
        for (kind, plain) in [
            (0, 0),
            (9, 9),
            (15, 15),
            (29, 29),
            (-1, 1),
            (-10, 10),
            (-19, 19),
            (-20, 20),
            (-29, 29),
            (-30, 0),
            (-35, 5),
            (-39, 9),
            (-40, 40),
        ] {
            assert_eq!(ray_type(kind), plain, "{kind}");
        }
    }

    /// C's BZ_OFS_AD() in hack.h: |damage type - AD_MAGM| % 10, so that
    /// magic missile is 0 and AD_SPC2 is 9; AD_PHYS wraps to 1 and
    /// AD_BLND to 0.
    #[test]
    fn a_damage_type_has_its_place_among_the_rays() {
        for (damage_type, place) in [
            (AD_MAGM, 0),
            (AD_FIRE, 1),
            (AD_COLD, 2),
            (AD_SLEE, 3),
            (AD_DISN, 4),
            (AD_ELEC, 5),
            (AD_DRST, 6),
            (AD_ACID, 7),
            (AD_SPC1, 8),
            (AD_SPC2, 9),
            (AD_PHYS, 1),
            (AD_BLND, 0),
        ] {
            assert_eq!(ray_of_damage(damage_type), place, "{damage_type:?}");
        }
    }

    /// C's death_inflicted_by() in mcastu.c: "a"/"an" before the true
    /// form's name unless it is a personal name, "the " for a unique
    /// shown form, and " imitating ..." for a shapeshifter. The names
    /// follow the monster's gender; a high priest is not "the" one
    /// (the_unique_pm() in objnam.c).
    #[test]
    fn the_story_names_who_inflicted_the_death() {
        // (species, true form of a shapeshifter, female, story)
        let cases = [
            (PM_LICH, NON_PM, false, "a lich"),
            (PM_ARCH_LICH, NON_PM, false, "an arch-lich"),
            (PM_DWARF_LEADER, NON_PM, false, "a dwarf lord"),
            (PM_DWARF_LEADER, NON_PM, true, "a dwarf lady"),
            (PM_MEDUSA, NON_PM, true, "Medusa"),
            (PM_ORACLE, NON_PM, true, "the Oracle"),
            (PM_WIZARD_OF_YENDOR, NON_PM, false, "the Wizard of Yendor"),
            (PM_HIGH_CLERIC, NON_PM, false, "a high priest"),
            (
                PM_DINGO,
                PM_CHAMELEON,
                false,
                "a chameleon imitating a dingo",
            ),
            (
                PM_ORACLE,
                PM_CHAMELEON,
                false,
                "the chameleon imitating an Oracle",
            ),
        ];
        let catalog = Catalog::default();
        let mut store = MonsterStore::default();
        for (i, (species, true_form, female, story)) in cases.into_iter().enumerate() {
            let monster = store.insert(Monster {
                id: i as u32 + 1,
                species,
                shapeshifter_species: true_form,
                female,
                ..Monster::default()
            });
            assert_eq!(
                store.death_by_monster(&catalog, "touch of death", "inflicted", monster),
                format!("touch of death inflicted by {story}")
            );
        }
    }
}

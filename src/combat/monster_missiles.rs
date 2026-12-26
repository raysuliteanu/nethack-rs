// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mthrowu.c, zap.c, hacklib.c, objnam.c,
// dothrow.c and uhitm.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What monsters throw, shoot and spit, and missiles that hit the hero or
//! monsters.
//!
//! C: mthrowu.c

use crate::action::potion::thrown::PotionSource;
use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::display::{BACKTRACK, DISP_END, DISP_FLASH, DISP_TETHER};
use crate::dungeon::level::Terrain;
use crate::game::Catalog;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::{ARM, EYE, FACE, FOOT, HAND};
use crate::monster::creation::{APPEARANCE_MONSTER, APPEARANCE_NOTHING};
use crate::monster::death::XKILL_NOMSG;
use crate::monster::movement::{NEED_RANGED_WEAPON, NEED_WEAPON};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::erosion::{EF_GREASE, ErosionType};
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{an, capitalized, make_plural, verb_tense};
use nethack_data::support::coord::Coord;
use nethack_data::support::util::{chebyshev_distance, distance_squared, sign_of};
use nethack_data::tables::Attack;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// From this distance ranged attacks will be made.
/// C: BOLT_LIM
const BOLT_RANGE: i32 = 8;
/// How far monsters can use polearms, squared.
/// C: MON_POLE_DIST
const POLEARM_RANGE: i32 = 5;
/// Within which pets shoot, squared.
/// C: PET_MISSILE_RANGE2
const PET_MISSILE_RANGE: i32 = 36;

/// A volley of missiles in flight.
/// C: struct multishot
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Volley {
    /// How many there are; 0 for none.
    /// C: n
    pub(crate) count: i32,
    /// Which of them is flying, from 1.
    /// C: i
    pub(crate) index: i32,
    /// What they are, if the hero sees who sent them.
    /// C: o
    pub(crate) kind: Option<ObjectTypeId>,
    /// They were shot, not thrown.
    /// C: s
    pub(crate) shot: bool,
}

/// The end of a message about a blow that does `force` damage.
/// C: zap.c:exclam()
pub(crate) fn exclamation(force: i32) -> &'static str {
    match force {
        ..0 => "?",
        0..=4 => ".",
        _ => "!",
    }
}

/// C: hacklib.c:ordin()
pub(super) fn ordinal_suffix(n: i32) -> &'static str {
    match (n % 10, n % 100 / 10) {
        (_, 1) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

impl Game {
    /// The name of missile `object`, as "the 2nd arrow" in a volley.
    /// C: objnam.c:mshot_xname()
    pub(super) fn missile_name(&mut self, object: ObjectId) -> String {
        let name = self.object_name(object);
        let volley = self.context.fight_state.volley;
        if volley.count > 1 && volley.kind == Some(self.objects.get(object).kind) {
            let n = volley.index;
            format!("the {n}{} {name}", ordinal_suffix(n))
        } else {
            name
        }
    }

    /// `name` of `object` with the article it takes.
    fn with_article(&mut self, object: ObjectId, name: &str) -> String {
        if self.object_is_proper_name(object) {
            self.catalog.the(&mut self.program, name)
        } else {
            an(name)
        }
    }

    /// Whether something that flies with to-hit `level` hits the hero, for
    /// `damage`. `name` is what it is called, if not by `object`'s name.
    /// C: mthrowu.c:thitu()
    pub(crate) fn missile_hits_hero(
        &mut self,
        level: i32,
        damage: i32,
        object: Option<ObjectId>,
        name: Option<&str>,
    ) -> bool {
        let quantity = object.map_or(1, |o| self.objects.get(o).quantity);
        let (called, killer) = match (name, object) {
            (Some(name), _) => (name.to_owned(), name.to_owned()),
            (None, Some(object)) => {
                let called = if quantity > 1 {
                    self.full_object_name(object)
                } else {
                    self.missile_name(object)
                };
                (called, self.killer_object_name(object))
            }
            (None, None) => unreachable!("a missile has a name or is an object"),
        };
        let what = match object {
            Some(object) if self.object_is_proper_name(object) => {
                self.catalog.the(&mut self.program, &called)
            }
            Some(_) if quantity > 1 => called,
            _ => an(&called),
        };
        let acid = object.is_some_and(|o| self.objects.get(o).kind == ACID_VENOM);
        let terse = self.hero.blind() || !self.flags.verbose;
        let chance = i32::from(self.hero.armor_class) + level;
        let roll = self.rng.roll(20);
        if chance <= roll {
            self.context.fight_state.missile_reported = true;
            if terse {
                self.print_message("It misses.");
            } else if chance <= roll - 2 {
                let verb = verb_tense(Some(&what), "miss");
                let what = capitalized(what);
                self.print_message(&format!("{what} {verb} you."));
            } else {
                self.you(&format!("are almost hit by {what}."));
            }
            return false;
        }
        let mark = exclamation(damage);
        if terse {
            self.you(&format!("are hit{mark}"));
        } else {
            self.you(&format!("are hit by {what}{mark}"));
        }
        let stony = object.is_some_and(|o| self.objects.is_stone_missile(&self.catalog, o));
        if acid && self.resists_acid(Creature::Hero) {
            self.print_message("It doesn't seem to hurt you.");
            self.monsters_notice_resistance(M_SEEN_ACID);
        } else if stony && self.creature_type(Creature::Hero).passes_rocks() {
            self.print_message(if name.is_some() {
                "It passes harmlessly through you."
            } else {
                "It doesn't harm you."
            });
        } else {
            if object.is_some_and(|o| self.objects.material(&self.catalog, o) == SILVER)
                && self.hero_hates_silver()
            {
                self.print_message_the("silver sears your flesh!");
                self.exercise(A_CON, false);
            }
            if acid {
                self.print_message("It burns!");
                self.monsters_forget_resistance(M_SEEN_ACID);
            }
            let killer = if name.is_none() {
                crate::end_of_game::Killer::By(&killer)
            } else {
                crate::end_of_game::Killer::An(&killer)
            };
            self.lose_hit_points(damage, killer);
            self.exercise(A_STR, false);
        }
        true
    }

    /// Whether `object` breaks for having hit something.
    /// C: dothrow.c:should_mulch_missile()
    pub(super) fn missile_breaks(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (kind, class, blessed, special) = (o.kind, o.class, o.blessed, i32::from(o.special));
        let t = &self.catalog.object_types.types[kind.index()];
        let (magic, tough) = (t.magic, t.tough);
        // Only ammo (excluding magic stones) or missiles will break.
        if !(self.objects.is_ammo(&self.catalog, object)
            || self.objects.is_missile(&self.catalog, object))
            || kind == BOOMERANG
            || magic
        {
            return false;
        }
        let chance = 3 + self.objects.greatest_erosion(object) - special;
        let mut broken = if chance > 1 {
            self.rng.below(chance) != 0
        } else {
            self.rng.below(4) == 0
        };
        if blessed {
            let survives = if self.context.action.monster_moving {
                self.rng.below(3) == 0
            } else {
                let luck = self.luck();
                self.rng.luck_adjusted(4, luck) == 0
            };
            if survives {
                broken = false;
            }
        }
        // Flint and hard gems don't break easily.
        if ((class == GEM_CLASS && tough) || kind == FLINT) && self.rng.below(2) == 0 {
            broken = false;
        }
        broken
    }

    /// Missile `object` ends at `at`, where it hit something if `hit`;
    /// true if it is gone.
    /// C: mthrowu.c:drop_throw()
    fn missile_lands(&mut self, object: ObjectId, hit: bool, at: Coord) -> bool {
        let Coord { x, y } = at;
        let o = self.objects.get(object);
        let (kind, class) = (o.kind, o.class);
        let mut gone = kind == CREAM_PIE
            || class == VENOM_CLASS
            || (hit && kind == EGG)
            || (hit && self.missile_breaks(object));
        if gone {
            self.destroy_object(object);
        } else {
            if self.down_gate(Coord { x, y }).is_some() {
                gone = self.ship_object(object, x, y, false);
            }
            if !gone {
                let monster = self.level.monster_at_position(x, y);
                gone = self.floor_effects_with(object, x, y, "fall");
                if !gone {
                    self.place_object(object, x, y);
                    if hit {
                        let creature = match monster {
                            Some(monster) => Some(Creature::Monster(monster)),
                            None => self.hero.is_at(x, y).then_some(Creature::Hero),
                        };
                        if let Some(creature) = creature {
                            self.defender_affects_object(creature, object, None);
                        }
                    }
                    self.stack_object(object);
                }
            }
        }
        self.context.loop_state.thrown_object = None;
        gone
    }

    /// What touching `creature` does to `object`.
    /// C: uhitm.c:passive_obj()
    pub(super) fn defender_affects_object(
        &mut self,
        creature: Creature,
        object: ObjectId,
        attack: Option<&Attack>,
    ) {
        let t = self.creature_type(creature);
        let attack = match attack {
            Some(attack) => *attack,
            None => match t.attacks.iter().find(|a| a.kind == AT_NONE) {
                Some(attack) => *attack,
                None => return,
            },
        };
        let cancelled = creature
            .monster()
            .is_some_and(|m| self.monsters.get(m).cancelled);
        match attack.damage_type {
            AD_FIRE => {
                // Steam vortex: fire resist applies, fire damage doesn't.
                if self.rng.below(6) == 0 && !cancelled && t.index != i32::from(PM_STEAM_VORTEX.0) {
                    self.erode_object(object, None, ErosionType::Burn, 0);
                }
            }
            AD_ACID => {
                if self.rng.below(6) == 0 {
                    self.erode_object(object, None, ErosionType::Corrode, EF_GREASE);
                }
            }
            AD_RUST if !cancelled => {
                self.erode_object(object, None, ErosionType::Rust, EF_GREASE);
            }
            AD_CORR if !cancelled => {
                self.erode_object(object, None, ErosionType::Corrode, EF_GREASE);
            }
            AD_ENCH if !cancelled => {
                let drained = self.drain_item(object, false);
                let o = self.objects.get(object);
                if drained && self.objects.carried(object) && (o.known || o.class == ARMOR_CLASS) {
                    let what = self.your_object_with_verb_capitalized(object, Some("seem"));
                    self.print_message(&format!("{what} less effective."));
                }
            }
            _ => {}
        }
        if self.objects.carried(object) {
            self.update_inventory();
        }
    }

    /// How many of `object` monster `monster` throws, or shoots with `weapon`.
    /// C: mthrowu.c:monmulti()
    fn volley_size(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        weapon: Option<ObjectId>,
    ) -> i32 {
        let o = self.objects.get(object);
        let (kind, class, quantity, cursed) = (o.kind, o.class, o.quantity, o.cursed);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let matching = weapon.is_some_and(|w| {
            self.objects.object_skill(&self.catalog, object)
                == -self.objects.object_skill(&self.catalog, w)
        });
        let fires = self.objects.is_ammo(&self.catalog, object) && matching;
        let able = if self.objects.is_ammo(&self.catalog, object) {
            matching
        } else {
            class == WEAPON_CLASS
        };
        let mut count = 1;
        if quantity > 1 && able && !self.monsters.get(monster).confused {
            // Assumes lots of trickery not present in "modern" NetHack.
            if t.is_prince() {
                count += 2;
            } else if t.is_lord() || t.is_player_monster() {
                count += 1;
            }
            let launcher = weapon.map(|w| {
                let w = self.objects.get(w);
                (w.kind, w.cursed, i32::from(w.special))
            });
            if kind == ELVEN_ARROW && !cursed {
                count += 1;
            }
            if let Some((launcher_kind, launcher_cursed, special)) = launcher.filter(|_| fires) {
                if launcher_kind == ELVEN_BOW && !launcher_cursed {
                    count += 1;
                }
                if special > 1 {
                    count += crate::action::eat::round_divide(i64::from(special), 3);
                }
            }
            // Some randomness.
            count = self.rng.roll(count);
            let launcher_kind = launcher.map(|l| l.0);
            count += self.objects.volley_bonus(
                &self.catalog,
                Species(t.index as i16),
                object,
                launcher_kind,
            );
            // Racial bonus.
            if (t.is_elf() && kind == ELVEN_ARROW && launcher_kind == Some(ELVEN_BOW))
                || (t.is_orc() && kind == ORCISH_ARROW && launcher_kind == Some(ORCISH_BOW))
                || (t.is_gnome() && kind == CROSSBOW_BOLT && launcher_kind == Some(CROSSBOW))
            {
                count += 1;
            }
        }
        (count as i64).min(quantity).max(1) as i32
    }

    /// How many more missiles someone of `species` sends.
    /// A unicorn hero catches thrown `gem`, if it is one.
    /// C: mthrowu.c:ucatchgem()
    fn unicorn_hero_catches_gem(&mut self, thrower: MonsterId, gem: ObjectId) -> bool {
        let o = self.objects.get(gem);
        let kind = o.kind;
        if o.class != GEM_CLASS
            || kind > LAST_GLASS_GEM
            || !self.creature_type(Creature::Hero).is_unicorn()
        {
            return false;
        }
        let name = self.object_name(gem);
        let whose = possessive(&self.monster_name(thrower));
        if kind >= FIRST_GLASS_GEM {
            self.you(&format!("catch the {name}."));
            self.you(&format!("are not interested in {whose} junk."));
            self.make_known(kind);
            self.drop_free(gem, false);
        } else {
            self.you(&format!(
                "accept {whose} gift in the spirit in which it was intended."
            ));
            let dropped = format!("You catch, but drop, {name}.");
            self.hold_another_object(gem, Some(&dropped), Some("You catch:"));
        }
        true
    }

    /// Monster `monster` throws `object`, or shoots it with `weapon`, at
    /// `target` or at the hero.
    /// C: mthrowu.c:monshoot()
    fn monster_shoots(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        weapon: Option<ObjectId>,
        target: Option<MonsterId>,
    ) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let (target_x, target_y) = match target {
            Some(target) => {
                let t = self.monsters.get(target);
                (t.position.x, t.position.y)
            }
            None => (m.believed_hero_position.x, m.believed_hero_position.y),
        };
        let distance = chebyshev_distance(
            Coord { x, y },
            Coord {
                x: target_x,
                y: target_y,
            },
        );
        let count = self.volley_size(monster, object, weapon);
        let mut volley = Volley {
            count,
            ..Volley::default()
        };
        if self.can_see_monster(monster) {
            let what = if count > 1 {
                format!("{count} {}", self.object_name(object))
            } else {
                let name = self.singular(object, Game::object_name);
                self.with_article(object, &name)
            };
            volley.shot = self
                .objects
                .ammo_and_launcher(&self.catalog, object, weapon);
            let at = match target {
                Some(target) => format!(" at {}", self.monster_name_or_someone(target)),
                None => String::new(),
            };
            self.interface.set_message_location(x, y);
            let name = self.monster_name_upper(monster);
            let verb = if volley.shot { "shoots" } else { "throws" };
            self.print_message(&format!("{name} {verb} {what}{at}!"));
            volley.kind = Some(self.objects.get(object).kind);
        }
        self.context.fight_state.volley = volley;
        let dx = sign_of(i32::from(target_x - x)) as i16;
        let dy = sign_of(i32::from(target_y - y)) as i16;
        for index in 1..=count {
            self.context.fight_state.volley.index = index;
            self.missile_flies(monster, x, y, dx, dy, distance, object);
            // Conceptually all N missiles are in flight at once, but if mtmp
            // gets killed (shot kills adjacent gas spore and triggers
            // explosion, perhaps), inventory will be dropped and otmp might go
            // away via merging into another stack.
            if self.monsters.get(monster).is_dead() && index < count {
                break;
            }
        }
        self.context.fight_state.volley = Volley::default();
    }

    /// Missile `object` reaches monster `monster`, `range` squares before its
    /// end; true if it stops there.
    /// C: mthrowu.c:ohitmon()
    pub(crate) fn missile_reaches_monster(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        range: i32,
        verbose: bool,
    ) -> bool {
        let creature = Creature::Monster(monster);
        let archer = self.context.fight_state.archer;
        let aimed = self.context.fight_state.missile_target;
        let at = self.context.projectile_position;
        let m = self.monsters.get(monster);
        self.context.not_on_head = (at.x, at.y) != (m.position.x, m.position.y);
        let mimic = !matches!(m.appearance_kind(), APPEARANCE_NOTHING | APPEARANCE_MONSTER);
        let visible = self.display.vision.can_see_location(at.x, at.y);
        let heard = verbose && aimed.is_none();
        if visible {
            self.observe_object(object);
        }
        let mut chance = 5 + self.monster_armor_class(monster);
        chance += self.missile_adjustment(monster, object, false);
        if let Some(archer) = archer.filter(|_| aimed == Some(monster)) {
            let a = self.monsters.get(archer);
            let (level, launcher) = (i32::from(a.level), a.weapon);
            if level > 5 {
                chance += level - 5;
            }
            if let Some(launcher) = launcher.filter(|&l| self.objects.get(l).artifact != 0) {
                chance += self.artifact_to_hit_bonus(launcher, creature);
            }
        }
        let o = self.objects.get(object);
        let (kind, class) = (o.kind, o.class);
        if chance < self.rng.roll(20) {
            if !mimic {
                if visible {
                    let name = self.distant_name(object, Game::missile_name);
                    self.report_missile(&name, monster, "miss", ".");
                } else if heard {
                    self.print_message("It is missed.");
                }
            }
            if range == 0 {
                // Last position; object drops.
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.missile_lands(object, false, Coord { x, y });
                return true;
            }
            return false;
        }
        if class == POTION_CLASS {
            if self.monsters.get(monster).appearance_kind() != 0 {
                self.reveal_mimic(monster);
            }
            self.monsters.get_mut(monster).sleeping = false;
            // Probably thrown by a monster rather than 'other', but the
            // distinction only matters when hitting the hero.
            self.potion_hits(creature, object, PotionSource::Other);
            return true;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let harmless = self.objects.is_stone_missile(&self.catalog, object) && t.passes_rocks();
        let mut damage = self.weapon_damage(object, creature);
        if kind == ACID_VENOM && self.resists_acid(creature) {
            damage = 0;
        }
        if mimic {
            self.reveal_mimic(monster);
        }
        self.monsters.get_mut(monster).sleeping = false;
        if visible {
            if kind == EGG {
                let o = self.objects.get(object);
                let what = if o.known {
                    let egg = self.catalog.monster_types[o.corpse_species as usize];
                    an(crate::monster::names::species_name(&egg, false))
                } else {
                    "an".to_owned()
                };
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("Splat!  {name} is hit with {what} egg!"));
            } else {
                let how = if harmless {
                    let him = self.monster_him(monster);
                    format!(" but passes harmlessly through {him}.")
                } else {
                    exclamation(damage).to_owned()
                };
                let name = self.distant_name(object, Game::missile_name);
                self.report_missile(&name, monster, "hit", &how);
            }
        } else if heard {
            let splat = if kind == EGG { "Splat!  " } else { "" };
            let name = self.monster_name_upper(monster);
            let mark = exclamation(damage);
            self.print_message(&format!("{splat}{name} is hit{mark}"));
        }
        if self.objects.get(object).poisoned() && self.objects.is_poisonable(&self.catalog, object)
        {
            if self.resists_poison(creature) {
                if visible {
                    let name = self.monster_name(monster);
                    self.print_message_the(&format!("poison doesn't seem to affect {name}."));
                }
            } else if self.rng.below(30) != 0 {
                damage += self.rng.roll(6);
            } else {
                if visible {
                    self.print_message_the("poison was deadly...");
                }
                damage = self.monsters.get(monster).hit_points;
            }
        }
        if self.objects.material(&self.catalog, object) == SILVER
            && self.creature_hates_silver(creature)
        {
            let flesh = !t.noncorporeal() && !t.amorphous();
            if visible {
                let mut name = self.monster_name(monster);
                if flesh {
                    name = format!("{} flesh", possessive(&name));
                }
                self.print_message_the(&format!("silver sears {name}!"));
            } else if heard {
                self.print_message(if flesh {
                    "Its flesh is seared!"
                } else {
                    "It is seared!"
                });
            }
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if kind == ACID_VENOM && self.display.vision.can_see_location(x, y) {
            if self.resists_acid(creature) {
                if visible || heard {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} is unaffected."));
                }
            } else if visible {
                let (acid, name) = self.in_call_order(
                    |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "acid"),
                    |g| g.monster_name(monster),
                );
                self.print_message_the(&format!("{acid} burns {name}!"));
            } else if heard {
                self.print_message("It is burned!");
            }
        }
        if kind == EGG {
            let species = self.objects.get(object).corpse_species;
            if self.catalog.monster_types[species as usize].touch_petrifies() {
                if !self.monster_cures_stoning(monster, false) {
                    self.petrify_monster(monster, false);
                }
                if self.resists_stoning(creature) {
                    damage = 0;
                }
            }
        }
        if !harmless && !self.monsters.get(monster).is_dead() {
            self.monsters.get_mut(monster).hit_points -= damage;
            if self.monsters.get(monster).is_dead() {
                self.missile_kills_monster(monster, object, range, visible || heard);
            }
        }
        if !self.monsters.get(monster).is_dead() {
            self.missile_blinds_monster(monster, object, visible);
        }
        if !self.monsters.get(monster).is_dead() && !self.context.action.monster_moving {
            self.make_monster_angry(monster, true);
        }
        let at = self.context.projectile_position;
        let gone = self.missile_lands(object, true, at);
        if !gone && range == -1 {
            // Special case: an object rolling on the ground, which isn't
            // stopped; it continues.
            self.extract_object(object);
            return false;
        }
        true
    }

    /// C: mthrowu.c:ohitmon()
    fn missile_kills_monster(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        range: i32,
        report: bool,
    ) {
        if report {
            let name = self.monster_name_upper(monster);
            let destroyed = self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .nonliving()
                || self.monsters.get(monster).is_vampire_shapeshifter()
                || !self.can_spot_monster(monster);
            let how = if destroyed { "destroyed" } else { "killed" };
            self.print_message(&format!("{name} is {how}!"));
        }
        // Don't blame hero for unknown rolling boulder trap.
        let o = self.objects.get(object);
        if !self.context.action.monster_moving && (o.kind != BOULDER || range >= 0 || o.trapped) {
            self.hero_kills_monster(monster, XKILL_NOMSG);
        } else {
            self.monster_dies(monster);
        }
    }

    /// C: mthrowu.c:ohitmon()
    fn missile_blinds_monster(&mut self, monster: MonsterId, object: ObjectId, visible: bool) {
        let o = self.objects.get(object);
        let (kind, class) = (o.kind, o.class);
        let how = if kind == BLINDING_VENOM {
            AT_SPIT
        } else {
            AT_WEAP
        };
        if !self.can_blind(None, Creature::Monster(monster), how, Some(object)) {
            return;
        }
        if visible && self.monsters.get(monster).can_see {
            let name = self.monster_name_upper(monster);
            let what = if class == VENOM_CLASS {
                "the venom".to_owned()
            } else if kind == CREAM_PIE {
                "the pie".to_owned()
            } else {
                let what = self.object_name(object);
                self.catalog.the(&mut self.program, &what)
            };
            self.print_message(&format!("{name} is blinded by {what}."));
        }
        let turns = self.rng.roll(25) + 20;
        let m = self.monsters.get_mut(monster);
        m.can_see = false;
        m.blinded_timeout = (i32::from(m.blinded_timeout) + turns).min(127) as _;
    }

    /// Says that `what` hits or misses monster `monster`.
    /// C: zap.c:hit()
    /// C: zap.c:miss()
    pub(crate) fn report_missile(&mut self, what: &str, monster: MonsterId, verb: &str, end: &str) {
        let at = self.context.projectile_position;
        let known = self.flags.verbose
            && (self.display.vision.can_see_location(at.x, at.y)
                || self.can_spot_monster(monster)
                || (verb == "hit" && self.hero.is_engulfed_by(monster)));
        let misses = verb == "miss";
        let verb = verb_tense(Some(what), verb);
        let the = self.catalog.the_upper(&mut self.program, what);
        let whom = if known {
            if misses && self.monsters.get(monster).tameness != 0 {
                self.monster_name_never_it(monster)
            } else {
                self.monster_name(monster)
            }
        } else {
            "it".to_owned()
        };
        self.print_message(&format!("{the} {verb} {whom}{end}"));
    }

    /// How much more likely `object` is to hit `monster`, which may notice it
    /// if `notices`.
    /// C: dothrow.c:omon_adj()
    pub(crate) fn missile_adjustment(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        notices: bool,
    ) -> i32 {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        // Size of target affects the chance of hitting.
        let mut bonus = i32::from(t.size) - i32::from(MZ_MEDIUM);
        if m.sleeping {
            bonus += 2;
        }
        // Ditto for immobilized target.
        if !m.can_move || t.speed == 0 {
            bonus += 4;
            if notices && t.speed != 0 && self.rng.below(10) == 0 {
                let m = self.monsters.get_mut(monster);
                m.can_move = true;
                m.frozen_timeout = 0;
            }
        }
        // Some objects are more likely to hit than others.
        match self.objects.get(object).kind {
            HEAVY_IRON_BALL => {
                if self.hero_extras.worn.ball != Some(object) {
                    bonus += 2;
                }
            }
            BOULDER => bonus += 6,
            _ => {
                if matches!(self.objects.get(object).class, WEAPON_CLASS | GEM_CLASS)
                    || self.objects.is_weapon_or_tool(&self.catalog, object)
                {
                    bonus += self.weapon_to_hit(object, Creature::Monster(monster));
                }
            }
        }
        bonus
    }

    /// Whether missile `object` stops before the next square, hitting bars
    /// there for certain if `force`; `None` if it broke on them. `start`: it
    /// has not left yet.
    /// C macro: mthrowu.c:MT_FLIGHTCHECK()
    fn flight_ends(
        &mut self,
        object: ObjectId,
        dx: i16,
        dy: i16,
        start: bool,
        force: bool,
    ) -> bool {
        let at = self.context.projectile_position;
        let (x, y) = (at.x + dx, at.y + dy);
        if !crate::dungeon::level::is_on_map(x, y)
            || self.level.terrain_at(x, y).is_obstructed()
            || self.level.closed_door(x, y)
        {
            return true;
        }
        if self.level.terrain_at(x, y) == Terrain::IronBars
            && self.missile_hits_bars(object, Coord { x, y }, !start && force)
        {
            return true;
        }
        !start && self.level.terrain_at(at.x, at.y) == Terrain::Sink
    }

    /// Whether `object` hits the iron bars at `at` instead of going
    /// through, for certain if `always`.
    /// C: mthrowu.c:hits_bars(), for a monster's missile
    pub(crate) fn missile_hits_bars(&mut self, object: ObjectId, at: Coord, always: bool) -> bool {
        let Coord { x, y } = at;
        let hits = self.objects.hits_bars(&self.catalog, object, always);
        if hits {
            self.missile_strikes_bars(object, x, y);
        }
        hits
    }

    /// Monster's missile `object` hits iron bars at (`x`, `y`); false if it
    /// broke.
    /// C: mthrowu.c:hit_bars(), for a monster's missile
    /// C: dothrow.c:breaks()
    fn missile_strikes_bars(&mut self, object: ObjectId, x: i16, y: i16) -> bool {
        if self
            .objects
            .break_test(&self.catalog, &mut self.rng, object)
        {
            let acid = self.objects.get(object).kind == POT_ACID;
            let Coord {
                x: from_x,
                y: from_y,
            } = self.context.projectile_position;
            let in_view =
                !self.hero.blind() && self.display.vision.can_see_location(from_x, from_y);
            self.break_message(object, in_view);
            self.break_object(object, from_x, from_y, crate::action::drop::Breaker::Other);
            if acid {
                self.acid_hits_bars(x, y);
            }
            return false;
        }
        if self.bars_clang(object) {
            self.wake_monsters_near(x, y, 4 * 4);
        }
        true
    }

    /// A broken potion of acid dissolves the iron bars at (`x`, `y`) if it
    /// can.
    /// C: mthrowu.c:hit_bars()
    pub(crate) fn acid_hits_bars(&mut self, x: i16, y: i16) {
        use crate::dungeon::level::W_NONDIGGABLE;
        let cell = self
            .level
            .cell(Coord { x, y })
            .expect("acid_hits_bars() is given bars, which are on the map");
        let dissolves = cell.door_flags & W_NONDIGGABLE == 0;
        if self.display.vision.can_see_location(x, y) && dissolves {
            self.print_message_the("iron bars are dissolved!");
        } else {
            self.you_hear(if self.hero.hallucination() {
                "angry snakes!"
            } else {
                "a hissing noise."
            });
        }
        if dissolves {
            self.dissolve_iron_bars(x, y);
        }
    }

    /// The sound of `object` on iron bars; true if it is loud.
    /// C: mthrowu.c:hit_bars()
    pub(crate) fn bars_clang(&mut self, object: ObjectId) -> bool {
        let kind = self.objects.get(object).kind;
        let material = self.objects.material(&self.catalog, object);
        let harmless = self.objects.is_harmless_missile(&self.catalog, object);
        let flimsy = self.objects.is_flimsy(&self.catalog, object);
        if !self.hero.deaf() {
            let sound = if matches!(kind, BOULDER | HEAVY_IRON_BALL) {
                "Whang"
            } else if harmless {
                "Whap"
            } else if flimsy {
                "Flapp"
            } else if matches!(material, GOLD | SILVER) {
                "Clink"
            } else {
                "Clonk"
            };
            self.print_message(&format!("{sound}!"));
        }
        !harmless && !flimsy
    }

    /// Monster `monster` sends one of `object` from (`x`, `y`) in direction
    /// (`dx`, `dy`) for at most `range` squares.
    /// C: mthrowu.c:m_throw()
    #[allow(clippy::too_many_arguments)] // C's parameters
    pub(super) fn missile_flies(
        &mut self,
        monster: MonsterId,
        x: i16,
        y: i16,
        dx: i16,
        dy: i16,
        range: i32,
        object: ObjectId,
    ) {
        let (mut dx, mut dy) = (dx, dy);
        let returning = self.objects.returning_weapon(object);
        let wielded = self.monsters.get(monster).weapon == Some(object);
        let tethered = wielded && returning.is_some_and(|r| r.tethered);
        self.context.projectile_position = Coord { x, y };
        self.context.not_on_head = false; // Reset potentially stale value.
        let missile = if self.objects.get(object).quantity == 1 {
            // Remove object from minvent; this cannot be done later on; what if
            // the player dies before then, leaving the monster with 0 daggers?
            // (This caused the infamous 2^32-1 orcish dagger bug).
            if wielded {
                self.set_not_wielded(monster, Some(object));
            }
            self.extract_object(object);
            object
        } else {
            let one = self.split_object(object, 1);
            self.extract_object(one);
            one
        };
        // Global pointer for missile object in OBJ_FREE state.
        self.context.loop_state.thrown_object = Some(missile);
        self.objects.get_mut(missile).worn_mask = WornSlots::empty();
        if !self.can_see_monster(monster) {
            self.objects.clear_description_known(&self.catalog, missile);
        }
        let o = self.objects.get(missile);
        if (o.cursed || o.greased) && (dx != 0 || dy != 0) && self.rng.below(7) == 0 {
            if self.can_see_monster(monster) && self.flags.verbose {
                if self.objects.is_ammo(&self.catalog, missile) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} misfires!"));
                } else {
                    let slips = self.the_object_with_verb(missile, Some("slip"));
                    let name = self.monster_name(monster);
                    self.print_message(&format!("{slips} as {name} throws it!"));
                }
            }
            dx = self.rng.below(3) as i16 - 1;
            dy = self.rng.below(3) as i16 - 1;
            if dx == 0 && dy == 0 {
                self.missile_lands(missile, false, Coord { x, y });
                return;
            }
        }
        if self.flight_ends(missile, dx, dy, true, false) {
            self.missile_lands(missile, false, Coord { x, y });
            return;
        }
        self.context.fight_state.missile_reported = false; // A 'missile misses' message has not yet been shown.
        let glyph = self.object_to_glyph(missile) as i16;
        self.temporary_glyph_at(if tethered { DISP_TETHER } else { DISP_FLASH }, glyph);
        let mut range = range;
        let mut blinded = 0;
        let mut returns = false;
        while range > 0 {
            range -= 1; // Actually the loop is always exited by break.
            self.context.projectile_position.x += dx;
            self.context.projectile_position.y += dy;
            let at = self.context.projectile_position;
            let o = self.objects.get_mut(missile);
            o.position = Coord { x: at.x, y: at.y };
            if self.display.vision.can_see_location(at.x, at.y) {
                self.observe_object(missile);
            }
            let target = self.level.monster_at_position(at.x, at.y);
            let thrower = Creature::Monster(monster);
            let passes = target.is_some_and(|t| {
                self.misses_shade(thrower, Creature::Monster(t), Some(missile), true, true)
            });
            if passes {
                // Shade: no effect.
            } else if let Some(target) = target {
                if self.missile_reaches_monster(target, missile, range, true) {
                    break;
                }
            } else if self.hero.is_at(at.x, at.y) {
                if self.context.multi_turn != 0 {
                    self.set_multi_turn(0);
                }
                if self.unicorn_hero_catches_gem(monster, missile) {
                    break;
                }
                if !tethered && self.hero_catches(missile) {
                    break;
                }
                if self.objects.get(missile).class == POTION_CLASS {
                    self.potion_hits(Creature::Hero, missile, PotionSource::Monster);
                    break;
                }
                let hit = self.missile_reaches_hero(monster, missile);
                self.stop_occupation();
                if let Some(turns) = hit {
                    blinded = turns;
                    if tethered {
                        returns = true;
                    } else {
                        let hero = self.hero.position;
                        self.missile_lands(missile, true, hero);
                    }
                    break;
                }
            }
            let force = self.rng.below(5) == 0;
            if range == 0 || self.flight_ends(missile, dx, dy, false, force) {
                if !self.objects.contains(missile) {
                    break; // It broke on iron bars.
                }
                self.report_missile_end(missile, range, at);
                if tethered {
                    returns = true;
                } else {
                    self.missile_lands(missile, false, at);
                }
                break;
            }
            self.temporary_glyph_at(at.x, at.y);
            self.window.delay_output();
        }
        let at = self.context.projectile_position;
        self.temporary_glyph_at(at.x, at.y);
        self.window.delay_output();
        if returning.is_some() && returns {
            self.missile_returns(monster, missile, tethered);
        } else {
            self.temporary_glyph_at(DISP_END, 0);
        }
        self.context.fight_state.missile_reported = false;
        if blinded != 0 {
            self.hero.creamed += blinded as u32;
            let already =
                self.hero.properties[BLINDED].intrinsic & crate::hero::attributes::TIMEOUT;
            self.make_blinded(already + i64::from(blinded), false);
            if !self.hero.blind() {
                self.your("vision quickly clears.");
            }
        }
        // Note: all early returns follow drop_throw() which clears thrownobj.
        self.context.loop_state.thrown_object = None;
    }

    /// Missile `missile` drops at `at`.
    /// C: mthrowu.c:m_throw()
    fn report_missile_end(&mut self, missile: ObjectId, range: i32, at: Coord) {
        let seen = self.display.vision.can_see_location(at.x, at.y);
        if range != 0 && seen && self.level.terrain_at(at.x, at.y) == Terrain::Sink {
            let verb = if self.hero.hallucination() {
                "plop"
            } else {
                "drop"
            };
            let name = self.missile_name(missile);
            let the = self.catalog.the_upper(&mut self.program, &name);
            let verb = self.objects.object_tense(&self.catalog, missile, verb);
            self.print_message(&format!("{the} {verb} onto the sink."));
        } else if self.context.fight_state.volley.count > 1
            && (!self.context.fight_state.missile_reported || !self.hero.is_at(at.x, at.y))
            && (seen
                || self
                    .context
                    .fight_state
                    .archer
                    .is_some_and(|archer| self.can_see_monster(archer)))
        {
            let name = self.missile_name(missile);
            let the = self.catalog.the_upper(&mut self.program, &name);
            self.print_message(&format!("{the} misses."));
        }
    }

    /// The hero may catch `missile`.
    /// C: mthrowu.c:u_catch_thrown_obj()
    fn hero_catches(&mut self, missile: ObjectId) -> bool {
        let quick = matches!(self.hero_extras.role.species, PM_MONK | PM_ROGUE);
        let chance = 100 - i32::from(self.current_attribute(A_DEX)) - if quick { 20 } else { 0 };
        let o = self.objects.get(missile);
        let (class, weight) = (o.class, o.weight as i32);
        if self.hero.blind()
            || self.hero.confusion()
            || self.hero.stunned()
            || self.hero.has_property(FUMBLING)
            || self.hero.unaware(&self.context)
            || class == VENOM_CLASS
            || self.creature_type(Creature::Hero).has_no_hands()
            || !self.freehand()
            || self.calculate_capacity(weight) > 1 // More than burdened.
            || self.rng.below(chance) != 0
        {
            return false;
        }
        let name = self.simple_object_names(missile);
        self.hold_another_object(
            missile,
            Some(&format!("You catch, but drop, the {name}.")),
            Some(&format!("You catch the {name}!")),
        );
        true
    }

    /// `missile` of monster `monster` comes to the hero: `None` if it misses,
    /// else for how many turns it blinds them (0 if not).
    /// C: mthrowu.c:m_throw()
    fn missile_reaches_hero(&mut self, monster: MonsterId, missile: ObjectId) -> Option<i32> {
        let o = self.objects.get(missile);
        let (kind, special) = (o.kind, i32::from(o.special));
        let deaths = self.hero.deaths;
        let hit = match kind {
            EGG | CREAM_PIE | BLINDING_VENOM => self.missile_hits_hero(8, 0, Some(missile), None),
            _ => {
                let mut damage = self.weapon_damage(missile, Creature::Hero);
                let m = self.monsters.get(monster);
                let (monster_x, monster_y, weapon) = (m.position.x, m.position.y, m.weapon);
                let hero = self.hero.position;
                let mut chance = (3 - chebyshev_distance(
                    hero,
                    Coord {
                        x: monster_x,
                        y: monster_y,
                    },
                ))
                .max(-4);
                if self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .is_elf()
                    && self.objects.object_skill(&self.catalog, missile) == -P_BOW.0
                {
                    chance += 1;
                    if weapon.is_some_and(|w| self.objects.get(w).kind == ELVEN_BOW) {
                        chance += 1;
                    }
                    if kind == ELVEN_ARROW {
                        damage += 1;
                    }
                }
                if self.creature_type(Creature::Hero).is_big() {
                    chance += 1;
                }
                chance += 8 + special;
                damage = damage.max(1);
                if kind != ACID_VENOM {
                    damage = self.hero.maybe_half_physical_damage(damage);
                }
                self.missile_hits_hero(chance, damage, Some(missile), None)
            }
        };
        if !hit {
            return None;
        }
        let mut blinded = 0;
        if self.objects.get(missile).poisoned()
            && self.objects.is_poisonable(&self.catalog, missile)
        {
            let name = self.object_name(missile);
            let killer = self.killer_object_name(missile);
            // If the damage triggered life-saving, the poison only weakens.
            let fatal = if self.hero.deaths > deaths { 0 } else { 10 };
            self.hero_is_poisoned(
                &name,
                A_STR,
                crate::end_of_game::Killer::By(&killer),
                fatal,
                true,
            );
        }
        let how = if kind == BLINDING_VENOM {
            AT_SPIT
        } else {
            AT_WEAP
        };
        if self.can_blind(None, Creature::Hero, how, Some(missile)) {
            blinded = self.rng.roll(25);
            if kind == CREAM_PIE {
                if self.hero.blind() {
                    let face = self.hero.body_part(&self.catalog, FACE);
                    self.print_message(&format!("There's something sticky all over your {face}."));
                } else {
                    self.print_message("Yecch!  You've been creamed.");
                }
            } else if kind == BLINDING_VENOM {
                if self.hero.blind() {
                    let eyes = make_plural(self.hero.body_part(&self.catalog, EYE).as_bytes());
                    let eyes = String::from_utf8_lossy(&eyes).into_owned();
                    let sting = verb_tense(Some(&eyes), "sting");
                    self.your(&format!("{eyes} {sting}."));
                } else {
                    self.print_message_the("venom blinds you.");
                }
            }
        }
        if kind == EGG
            && self.hero.properties[STONED].intrinsic == 0
            && !self.resists_stoning(Creature::Hero)
            && !self.stone_makes_golem()
        {
            // C names no killer.
            self.make_stoned(5, None, Some(crate::end_of_game::Killer::By("")));
        }
        Some(blinded)
    }

    /// `missile`, thrown by monster `monster`, flies back to it.
    /// C: mthrowu.c:return_from_mtoss()
    fn missile_returns(&mut self, monster: MonsterId, mut missile: ObjectId, tethered: bool) {
        assert!(tethered, "returns is set only for a tethered weapon");
        let m = self.monsters.get(monster);
        let impaired = m.confused || m.stunned || m.blinded_timeout != 0;
        let (mut x, mut y) = (
            self.context.projectile_position.x,
            self.context.projectile_position.y,
        );
        let mut damage = 0;
        if self.rng.below(100) != 0 {
            // It made it back.
            self.temporary_glyph_at(DISP_END, BACKTRACK);
            let m = self.monsters.get(monster);
            (x, y) = (m.position.x, m.position.y);
            if !impaired && self.rng.below(100) != 0 {
                // Monster's weapon returning is mentioned now and then.
                let last = self.context.fight_state.return_reported;
                if last == 0 || self.clock.moves - last > 500 {
                    let returns = self.the_object_with_verb(missile, Some("return"));
                    let whose = possessive(&self.monster_name(monster));
                    let hand = self
                        .monsters
                        .monster_body_part(&self.catalog, monster, HAND);
                    self.print_message(&format!("{returns} to {whose} {hand}!"));
                    self.context.fight_state.return_reported = self.clock.moves;
                }
                self.add_to_monster_inventory(monster, missile);
                self.monsters.get_mut(monster).weapon = Some(missile);
                self.objects.get_mut(missile).worn_mask |= W_WEP;
                if self.display.vision.can_see_location(x, y) {
                    // C does so again as it returns.
                    self.update_location(x, y);
                    self.update_location(x, y);
                }
                return;
            }
            damage = self.rng.below(2);
            let seen = self.can_see_monster(monster);
            if damage == 0 {
                if seen {
                    let returns = self.the_object_with_verb(missile, Some("return"));
                    let name = self.monster_name(monster);
                    let his = self.monster_his(monster);
                    let feet = make_plural(
                        self.monsters
                            .monster_body_part(&self.catalog, monster, FOOT)
                            .as_bytes(),
                    );
                    let feet = String::from_utf8_lossy(&feet).into_owned();
                    self.print_message(&format!(
                        "{returns} back to {name}, landing at {his} {feet}."
                    ));
                } else if !self.hero.deaf() {
                    let name = self.monster_name(monster);
                    self.you_hear(&format!("Something land near {name}."));
                }
            } else {
                damage += self.rng.roll(3);
                if seen {
                    let flies = self.the_object_with_verb(missile, Some("fly"));
                    let name = self.monster_name(monster);
                    let his = self.monster_his(monster);
                    let arm = self.hero.body_part(&self.catalog, ARM);
                    self.print_message(&format!(
                        "{flies} back toward {name}, hitting {his} {arm}!"
                    ));
                } else if !self.hero.deaf() {
                    let name = self.monster_name(monster);
                    self.you_hear(&format!("something hit {name} with a thud!"));
                }
            }
        } else {
            self.temporary_glyph_at(DISP_END, 0);
            self.you_hear("a loud snap!");
        }
        if damage != 0 {
            if self.objects.get(missile).artifact != 0 {
                self.artifact_hits(None, Creature::Monster(monster), missile, &mut damage, 0);
            }
            let m = self.monsters.get_mut(monster);
            m.hit_points -= damage;
            if m.is_dead() {
                let how = self.can_spot_monster(monster).then_some("");
                self.monster_killed(monster, how, i32::from(AD_PHYS.0));
            }
        }
        if !self.ship_object(missile, x, y, false) {
            if self.floor_effects_with(missile, x, y, "drop") {
                if self.display.vision.can_see_location(x, y) {
                    self.update_location(x, y);
                }
                return;
            }
            self.place_object(missile, x, y);
            missile = self.stack_object(missile);
        }
        if !self.hero.deaf() && !self.underwater() && self.is_pool(x, y) {
            let heavy = self.objects.weight(&self.catalog, missile) > 9;
            self.print_message(if heavy { "Splash!" } else { "Plop!" });
        }
        if self.display.vision.can_see_location(x, y) {
            self.update_location(x, y);
        }
    }

    /// Monster `thrower` throws or shoots something at `target`, if it can.
    /// C: mthrowu.c:thrwmm()
    pub(super) fn monster_throws_at_monster(
        &mut self,
        thrower: MonsterId,
        target: MonsterId,
    ) -> bool {
        // Polearms won't be applied by monsters against other monsters.
        if self.monsters.needs_ranged_weapon(thrower) && self.monster_wields_item(thrower) {
            return false;
        }
        // Pick a weapon.
        let Some(object) = self.select_ranged_weapon(thrower) else {
            return false;
        };
        if self.objects.is_polearm(&self.catalog, object)
            || !self.line_to_monster(thrower, target).is_some()
        {
            return false;
        }
        let (m, t) = (self.monsters.get(thrower), self.monsters.get(target));
        let (x, y, target_x, target_y, weapon) = (
            m.position.x,
            m.position.y,
            t.position.x,
            t.position.y,
            m.weapon,
        );
        let chance = (BOLT_RANGE
            - chebyshev_distance(
                Coord { x, y },
                Coord {
                    x: target_x,
                    y: target_y,
                },
            ))
        .max(1);
        if t.fleeing && self.rng.below(chance) != 0 {
            return false;
        }
        if self
            .objects
            .ammo_and_launcher(&self.catalog, object, weapon)
            && distance_squared(
                Coord { x, y },
                Coord {
                    x: target_x,
                    y: target_y,
                },
            ) > PET_MISSILE_RANGE
        {
            return false; // Out of range.
        }
        // Set target monster.
        self.context.fight_state.missile_target = Some(target);
        self.context.fight_state.archer = Some(thrower);
        self.monster_shoots(thrower, object, weapon, Some(target)); // Multishot shooting or throwing.
        self.context.fight_state.archer = None;
        self.context.fight_state.missile_target = None;
        self.set_multi_turn(0);
        true
    }

    /// The offset from monster `monster` to monster `target`, if they are in
    /// line.
    /// C: mthrowu.c:m_lined_up(), for a monster
    pub(super) fn line_to_monster(
        &mut self,
        monster: MonsterId,
        target: MonsterId,
    ) -> Option<(i16, i16)> {
        let (m, t) = (self.monsters.get(monster), self.monsters.get(target));
        let (x, y, target_x, target_y) = (m.position.x, m.position.y, t.position.x, t.position.y);
        self.line_to(target_x, target_y, x, y, 0)
    }

    /// Monster `monster` throws, shoots or applies a polearm at the hero.
    /// C: mthrowu.c:thrwmu()
    pub(super) fn monster_throws_at_hero(&mut self, monster: MonsterId) {
        if self.monsters.needs_ranged_weapon(monster) && self.monster_wields_item(monster) {
            return;
        }
        let Some(object) = self.select_ranged_weapon(monster) else {
            return;
        };
        let m = self.monsters.get(monster);
        let (x, y, believed_x, believed_y) = (
            m.position.x,
            m.position.y,
            m.believed_hero_position.x,
            m.believed_hero_position.y,
        );
        let weapon = m.weapon;
        let range = distance_squared(
            Coord { x, y },
            Coord {
                x: believed_x,
                y: believed_y,
            },
        );
        let mut always = false;
        if self.objects.is_polearm(&self.catalog, object) {
            if Some(object) != weapon {
                return; // Polearm must be wielded.
            }
            if range > POLEARM_RANGE || !self.display.vision.could_see(x, y) {
                return; // Out of range, or intervening wall.
            }
            self.polearm_reaches_hero(monster, object, range);
            return;
        } else if let Some(returning) = self.objects.returning_weapon(object)
            && !self.objects.is_welded_to_monster(&self.catalog, object)
        {
            if range > returning.range || !self.display.vision.could_see(x, y) {
                return;
            }
            always = true;
        }
        // If you are coming toward the monster, the monster should try to soften
        // you up with missiles. If you are going away, you are probably hurt or
        // running. Give chase, but if you are getting too far away, throw.
        if !self.monster_lined_up(monster) {
            return;
        }
        let h = &self.hero;
        let retreating = chebyshev_distance(h.position, Coord { x, y })
            > chebyshev_distance(h.previous_position, Coord { x, y });
        if retreating && !always {
            let chance = BOLT_RANGE
                - chebyshev_distance(
                    Coord { x, y },
                    Coord {
                        x: believed_x,
                        y: believed_y,
                    },
                );
            if self.rng.below(chance) != 0 {
                return;
            }
        }
        let weapon = self.monsters.get(monster).weapon; // Wielded weapon.
        self.monster_shoots(monster, object, weapon, None);
        self.set_multi_turn(0);
    }

    /// C: mthrowu.c:thrwmu()
    fn polearm_reaches_hero(&mut self, monster: MonsterId, weapon: ObjectId, range: i32) {
        if self.can_see_monster(monster) {
            let what = self.object_name(weapon);
            let what = self.with_article(weapon, &what);
            let name = self.monster_name_upper(monster);
            let verb = self
                .objects
                .swing_verb(&self.catalog, &mut self.rng, weapon, range <= 2);
            self.print_monster_message(Some(monster), &format!("{name} {verb} {what}."));
        }
        let damage = self.weapon_damage(weapon, Creature::Hero).max(1);
        let m = self.monsters.get(monster);
        let hero = self.hero.position;
        let mut chance = (3 - chebyshev_distance(hero, m.position)).max(-4);
        if self.creature_type(Creature::Hero).is_big() {
            chance += 1;
        }
        chance += 8 + i32::from(self.objects.get(weapon).special);
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.missile_hits_hero(chance, damage, Some(weapon), None);
        self.stop_occupation();
    }

    /// Monster `monster` spits venom at `target`, or at the hero.
    /// C: mthrowu.c:spitmm()
    fn monster_spits(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        target: Option<MonsterId>,
    ) -> bool {
        if self.monsters.get(monster).cancelled {
            if !self.hero.deaf()
                && self.monsters.monster_distance_to_hero(&self.hero, monster)
                    < BOLT_RANGE * BOLT_RANGE
            {
                if self.can_spot_monster(monster) {
                    let whose = possessive(&self.monster_name(monster));
                    self.print_message(&format!("A dry rattle comes from {whose} throat."));
                } else {
                    self.you_hear("a dry rattle nearby.");
                }
            }
            return false;
        }
        let lined_up = match target {
            Some(target) => self.line_to_monster(monster, target).is_some(),
            None => self.monster_lined_up(monster),
        };
        if !lined_up {
            return false;
        }
        let venom = match attack.damage_type {
            AD_BLND | AD_DRST => BLINDING_VENOM,
            _ => ACID_VENOM,
        };
        let venom = self.make_object(venom, true, false);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let (target_x, target_y) = match target {
            Some(target) => {
                let t = self.monsters.get(target);
                (t.position.x, t.position.y)
            }
            None => (m.believed_hero_position.x, m.believed_hero_position.y),
        };
        let distance = chebyshev_distance(
            Coord { x, y },
            Coord {
                x: target_x,
                y: target_y,
            },
        );
        if self.rng.below(BOLT_RANGE - distance) != 0 {
            self.free_object(venom);
            return false;
        }
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} spits venom!"));
        }
        self.context.fight_state.missile_target = target;
        let dx = sign_of(i32::from(target_x - x)) as i16;
        let dy = sign_of(i32::from(target_y - y)) as i16;
        self.missile_flies(monster, x, y, dx, dy, distance, venom);
        self.context.fight_state.missile_target = None;
        self.set_multi_turn(0);
        // If this is a pet, it'll get hungry. Minions and spell beings won't
        // hunger.
        if let Some(memory) = self.monsters.tame_pet_memory_mut(monster)
            && memory.hungry_time > 1
        {
            memory.hungry_time -= 5;
        }
        true
    }

    /// C: mthrowu.c:spitmm()
    pub(super) fn monster_spits_at_monster(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        target: MonsterId,
    ) -> bool {
        self.monster_spits(monster, attack, Some(target))
    }

    /// C: mthrowu.c:spitmu()
    pub(super) fn monster_spits_at_hero(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
    ) -> AttackOutcome {
        if self.monster_spits(monster, attack, None) {
            AttackOutcome::HIT
        } else {
            AttackOutcome::MISSED
        }
    }

    /// The offset from (`from_x`, `from_y`) to (`target_x`, `target_y`) if they are in line and
    /// near enough for a missile. `boulders` says what boulders do: 0 block,
    /// 1 are ignored, 2 may block.
    /// C: mthrowu.c:linedup()
    pub(crate) fn line_to(
        &mut self,
        target_x: i16,
        target_y: i16,
        from_x: i16,
        from_y: i16,
        boulders: i32,
    ) -> Option<(i16, i16)> {
        let (dx, dy) = (target_x - from_x, target_y - from_y);
        // Sometimes displacement makes a monster think that you're at its own
        // location; prevent it from throwing and zapping in that case.
        if (dx, dy) == (0, 0)
            || !(dx == 0 || dy == 0 || dx.abs() == dy.abs()) // Straight line or diagonal.
            || chebyshev_distance(Coord { x: dx, y: dy }, Coord { x: 0, y: 0 }) >= BOLT_LIM
        {
            return None;
        }
        let clear = if self.hero.is_at(target_x, target_y) {
            self.display.vision.could_see(from_x, from_y)
        } else {
            self.display.vision.clear_path(
                i32::from(target_x),
                i32::from(target_y),
                i32::from(from_x),
                i32::from(from_y),
            )
        };
        if clear {
            return Some((dx, dy));
        }
        // Don't have line of sight, but might still be lined up if that lack
        // of sight is due solely to boulders.
        if boulders == 0 {
            return None;
        }
        let (step_x, step_y) = (dx.signum(), dy.signum());
        let (mut x, mut y, mut boulder_spots) = (from_x, from_y, 0);
        loop {
            // <bx,by> is guaranteed to eventually converge with <ax,ay>.
            x += step_x;
            y += step_y;
            if self.level.blocks_missiles(x, y) {
                return None;
            }
            boulder_spots += i32::from(self.level.object_kind_at(&self.objects, BOULDER, x, y));
            if (x, y) == (target_x, target_y) {
                break;
            }
        }
        // Reached target position without encountering obstacle.
        (boulders == 1 || self.rng.below(2 + boulder_spots) < 2).then_some((dx, dy))
    }
}

impl ObjectStore {
    /// C macro: obj.h:stone_missile()
    pub(super) fn is_stone_missile(&self, catalog: &Catalog, object: ObjectId) -> bool {
        matches!(self.material(catalog, object), GEMSTONE | MINERAL)
            && self.get(object).class != RING_CLASS
    }

    /// C: dothrow.c:multishot_class_bonus()
    pub(super) fn volley_bonus(
        &self,
        catalog: &Catalog,
        species: Species,
        object: ObjectId,
        launcher: Option<ObjectTypeId>,
    ) -> i32 {
        let skill = self.object_skill(catalog, object);
        let samurai = self.get(object).kind == YA && launcher == Some(YUMI);
        match species {
            PM_CAVE_DWELLER => i32::from(skill == -P_SLING.0 || skill == P_SPEAR.0),
            PM_MONK => i32::from(skill == -P_SHURIKEN.0),
            PM_RANGER => i32::from(skill != P_DAGGER.0),
            PM_ROGUE => i32::from(skill == P_DAGGER.0),
            PM_NINJA => {
                i32::from(skill == -P_SHURIKEN.0 || skill == -P_DART.0) + i32::from(samurai)
            }
            PM_SAMURAI => i32::from(samurai),
            _ => 0,
        }
    }

    /// Whether `object` is too big to fly between iron bars, or hits them
    /// `always`.
    /// C: mthrowu.c:hits_bars()
    pub(super) fn hits_bars(&self, catalog: &Catalog, object: ObjectId, always: bool) -> bool {
        let o = self.get(object);
        let (kind, class, species) = (o.kind, o.class, o.corpse_species);
        let bigger_than_tiny =
            || species >= 0 && catalog.monster_types[species as usize].size > MZ_TINY;
        let skill = self.object_skill(catalog, object);
        always
            || match class {
                WEAPON_CLASS => {
                    // But not dagger.
                    skill != -P_BOW.0
                        && skill != -P_CROSSBOW.0
                        && skill != -P_DART.0
                        && skill != -P_SHURIKEN.0
                        && skill != P_SPEAR.0
                        && skill != P_KNIFE.0
                }
                ARMOR_CLASS => skill != ARM_GLOVES,
                TOOL_CLASS => !matches!(
                    kind,
                    SKELETON_KEY
                        | LOCK_PICK
                        | CREDIT_CARD
                        | TALLOW_CANDLE
                        | WAX_CANDLE
                        | LENSES
                        | TIN_WHISTLE
                        | MAGIC_WHISTLE
                ),
                ROCK_CLASS => kind != STATUE || bigger_than_tiny(),
                FOOD_CLASS => {
                    (kind == CORPSE && bigger_than_tiny())
                        || matches!(kind, MEAT_STICK | ENORMOUS_MEATBALL)
                }
                SPBOOK_CLASS | WAND_CLASS | BALL_CLASS | CHAIN_CLASS => true,
                _ => false,
            }
    }

    /// Whether `object` does no harm when it hits.
    /// C: dothrow.c:harmless_missile()
    pub(super) fn is_harmless_missile(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        match o.kind {
            SLING | EUCALYPTUS_LEAF | KELP_FROND | SPRIG_OF_WOLFSBANE | FORTUNE_COOKIE
            | PANCAKE => true,
            RUBBER_HOSE | BAG_OF_TRICKS => o.special < 1,
            SACK | OILSKIN_SACK | BAG_OF_HOLDING => o.contents.is_none(),
            // Scrolls but not all paper objects.
            _ => o.class == SCROLL_CLASS || self.material(catalog, object) == CLOTH,
        }
    }
}

impl MonsterStore {
    /// Whether monster `monster` should look for something to throw.
    fn needs_ranged_weapon(&mut self, monster: MonsterId) -> bool {
        // Rearranged beginning so monsters can use polearms not in a line.
        let m = self.get_mut(monster);
        let needs = m.weapon_check == NEED_WEAPON || m.weapon.is_none();
        if needs {
            m.weapon_check = NEED_RANGED_WEAPON;
        }
        needs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;

    /// Adds an object of type `kind` with id `id` to `store`.
    fn add(store: &mut ObjectStore, catalog: &Catalog, id: u32, kind: ObjectTypeId) -> ObjectId {
        store.insert(Object {
            id,
            kind,
            class: catalog.object_types.types[kind.index()].class,
            quantity: 1,
            corpse_species: NON_PM.0.into(),
            ..Object::default()
        })
    }

    /// C's exclam() in zap.c: "?" for negative force, "." up to 4, "!"
    /// above.
    #[test]
    fn a_blow_ends_with_its_force() {
        for (force, end) in [
            (i32::MIN, "?"),
            (-1, "?"),
            (0, "."),
            (4, "."),
            (5, "!"),
            (100, "!"),
        ] {
            assert_eq!(exclamation(force), end, "force {force}");
        }
    }

    /// C's ordin() in hacklib.c: "th" for the teens and for 0 and 4 to 9
    /// in the units, else "st", "nd" and "rd".
    #[test]
    fn ordinals_take_their_suffixes() {
        for (n, suffix) in [
            (0, "th"),
            (1, "st"),
            (2, "nd"),
            (3, "rd"),
            (4, "th"),
            (9, "th"),
            (10, "th"),
            (11, "th"),
            (12, "th"),
            (13, "th"),
            (14, "th"),
            (21, "st"),
            (22, "nd"),
            (23, "rd"),
            (101, "st"),
            (111, "th"),
            (112, "th"),
            (1003, "rd"),
        ] {
            assert_eq!(ordinal_suffix(n), suffix, "{n}");
        }
    }

    /// C's multishot_class_bonus() in dothrow.c: each role's favourite
    /// missiles fly one more at a time; a Ninja also gets the Samurai's
    /// bonus for ya shot from a yumi.
    #[test]
    fn roles_shoot_more_of_their_own_missiles() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        let cases = [
            (PM_CAVE_DWELLER, ROCK, None, 1),
            (PM_CAVE_DWELLER, SPEAR, None, 1),
            (PM_CAVE_DWELLER, ARROW, Some(BOW), 0),
            (PM_CAVE_DWELLER, SLING, None, 0),
            (PM_MONK, SHURIKEN, None, 1),
            (PM_MONK, DART, None, 0),
            (PM_RANGER, ARROW, Some(BOW), 1),
            (PM_RANGER, DART, None, 1),
            (PM_RANGER, DAGGER, None, 0),
            (PM_ROGUE, DAGGER, None, 1),
            (PM_ROGUE, KNIFE, None, 0),
            (PM_NINJA, SHURIKEN, None, 1),
            (PM_NINJA, DART, None, 1),
            (PM_NINJA, YA, Some(YUMI), 1),
            (PM_NINJA, YA, Some(BOW), 0),
            (PM_NINJA, DAGGER, None, 0),
            (PM_SAMURAI, YA, Some(YUMI), 1),
            (PM_SAMURAI, YA, None, 0),
            (PM_SAMURAI, ARROW, Some(YUMI), 0),
            (PM_SAMURAI, SHURIKEN, None, 0),
            (PM_VALKYRIE, DAGGER, None, 0),
        ];
        for (i, (role, kind, launcher, bonus)) in cases.into_iter().enumerate() {
            let object = add(&mut store, &catalog, i as u32 + 1, kind);
            assert_eq!(
                store.volley_bonus(&catalog, role, object, launcher),
                bonus,
                "{role:?} {kind:?} {launcher:?}"
            );
        }
    }

    /// C's hits_bars() in mthrowu.c: what is small enough to pass iron
    /// bars, by class: ammunition, darts, shuriken, spears and knives (but
    /// not daggers), gloves, small tools, tiny statues and corpses, and
    /// any ring, potion, gem or coin. `always_hit` stops everything.
    #[test]
    fn small_things_pass_between_iron_bars() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        // (kind, species of a statue or corpse, hits)
        let cases = [
            (ARROW, NON_PM, false),
            (CROSSBOW_BOLT, NON_PM, false),
            (DART, NON_PM, false),
            (SHURIKEN, NON_PM, false),
            (SPEAR, NON_PM, false),
            (JAVELIN, NON_PM, false),
            (KNIFE, NON_PM, false),
            (DAGGER, NON_PM, true),
            (LONG_SWORD, NON_PM, true),
            (BOOMERANG, NON_PM, true),
            (BOW, NON_PM, true),
            (LEATHER_GLOVES, NON_PM, false),
            (HELMET, NON_PM, true),
            (SKELETON_KEY, NON_PM, false),
            (LOCK_PICK, NON_PM, false),
            (CREDIT_CARD, NON_PM, false),
            (WAX_CANDLE, NON_PM, false),
            (LENSES, NON_PM, false),
            (MAGIC_WHISTLE, NON_PM, false),
            (PICK_AXE, NON_PM, true),
            (BLINDFOLD, NON_PM, true),
            (BOULDER, NON_PM, true),
            (STATUE, PM_NEWT, false),
            (STATUE, PM_HUMAN, true),
            (CORPSE, PM_NEWT, false),
            (CORPSE, PM_HUMAN, true),
            (MEAT_STICK, NON_PM, true),
            (ENORMOUS_MEATBALL, NON_PM, true),
            (APPLE, NON_PM, false),
            (SPE_FORCE_BOLT, NON_PM, true),
            (WAN_STRIKING, NON_PM, true),
            (HEAVY_IRON_BALL, NON_PM, true),
            (IRON_CHAIN, NON_PM, true),
            (RIN_CONFLICT, NON_PM, false),
            (POT_WATER, NON_PM, false),
            (RUBY, NON_PM, false),
            (SCR_LIGHT, NON_PM, false),
            (GOLD_PIECE, NON_PM, false),
        ];
        for (i, (kind, species, hits)) in cases.into_iter().enumerate() {
            let object = add(&mut store, &catalog, i as u32 + 1, kind);
            store.get_mut(object).corpse_species = species.0.into();
            assert_eq!(store.hits_bars(&catalog, object, false), hits, "{kind:?}");
            assert!(store.hits_bars(&catalog, object, true), "{kind:?} always");
        }
    }

    /// C's harmless_missile() in dothrow.c: a few light things, an empty
    /// rubber hose or bag of tricks, an empty sack, scrolls and anything
    /// of cloth.
    #[test]
    fn some_missiles_do_no_harm() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        let inside = add(&mut store, &catalog, 1000, APPLE);
        // (kind, enchantment or charges, holds something, harmless)
        let cases = [
            (SLING, 0, false, true),
            (EUCALYPTUS_LEAF, 0, false, true),
            (KELP_FROND, 0, false, true),
            (SPRIG_OF_WOLFSBANE, 0, false, true),
            (FORTUNE_COOKIE, 0, false, true),
            (PANCAKE, 0, false, true),
            (RUBBER_HOSE, 0, false, true),
            (RUBBER_HOSE, 1, false, false),
            (BAG_OF_TRICKS, -1, false, true),
            (BAG_OF_TRICKS, 5, false, false),
            (SACK, 0, false, true),
            (SACK, 0, true, false),
            (OILSKIN_SACK, 0, true, false),
            (BAG_OF_HOLDING, 0, false, true),
            (SCR_LIGHT, 0, false, true),
            (ELVEN_CLOAK, 0, false, true),
            (HAWAIIAN_SHIRT, 0, false, true),
            (TOWEL, 0, false, true),
            (SPE_FORCE_BOLT, 0, false, false),
            (DAGGER, 0, false, false),
            (APPLE, 0, false, false),
            (LEATHER_GLOVES, 0, false, false),
        ];
        for (i, (kind, special, full, harmless)) in cases.into_iter().enumerate() {
            let object = add(&mut store, &catalog, i as u32 + 1, kind);
            let o = store.get_mut(object);
            o.special = special;
            o.contents = full.then_some(inside);
            assert_eq!(
                store.is_harmless_missile(&catalog, object),
                harmless,
                "{kind:?} {special} full {full}"
            );
        }
    }

    /// C's stone_missile() in obj.h: gemstone or mineral, but no ring.
    #[test]
    fn stone_missiles_are_gems_and_minerals_but_not_rings() {
        let catalog = Catalog::default();
        let mut store = ObjectStore::default();
        for (i, (kind, stone)) in [
            (ROCK, true),
            (RUBY, true),
            (LUCKSTONE, true),
            (BOULDER, true),
            (WORTHLESS_WHITE_GLASS, false),
            (RIN_CONFLICT, false),
            (RIN_GAIN_STRENGTH, false),
            (DAGGER, false),
        ]
        .into_iter()
        .enumerate()
        {
            let object = add(&mut store, &catalog, i as u32 + 1, kind);
            assert_eq!(store.is_stone_missile(&catalog, object), stone, "{kind:?}");
        }
    }
}

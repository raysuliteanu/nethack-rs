// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from muse.c, steal.c, mthrowu.c, trap.c,
// music.c, artifact.c, mhitu.c, mondata.c, o_init.c and mhitm.c. The Git
// history records each change and its date.
//
// Copyright (C) 1990 by Ken Arromdee
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Pasi Kallinen, 2016.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Monsters using what they carry (`muse.c`): to get away or heal, against the
//! hero, and for their own good.
//!
//! C: muse.c
//! C: steal.c

use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{Level, Terrain};
use crate::dungeon::teleport::RLOC_MSG;
use crate::dungeon::trap::{is_hole, is_pit};
use crate::end_of_game::game_panic;
use crate::game::Catalog;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::HAND;
use crate::monster::creation::monster_uses_items;
use crate::monster::monster_type::NATTK;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::creation::{is_container, is_magic_bag};
use crate::object::names::grammar::an;
use crate::object::worn::MFAST;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::{chebyshev_distance, distance_squared, sign_of};
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::DamageType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// How a migrating monster arrives, as `migrate_to_level()` takes it and
/// `Monster::track[0].x` holds it: `i16`, the width of that coordinate.
/// Objects store the same values in their `i64` worn mask, so
/// `action::drop` has those of them as `i64`. They stay integers because
/// they live inside fields of other families (coordinates, worn mask).
/// C: MIGR_RANDOM
pub(crate) const MIGR_RANDOM: i16 = 0;
/// C: MIGR_PORTAL
pub(super) const MIGR_PORTAL: i16 = 8;
pub(super) const MIGR_APPROX_XY: i16 = 1;
pub(crate) const MIGR_EXACT_XY: i16 = 2;
pub(super) const MIGR_STAIRS_UP: i16 = 3;
pub(super) const MIGR_STAIRS_DOWN: i16 = 4;
pub(super) const MIGR_LADDER_UP: i16 = 5;
pub(super) const MIGR_LADDER_DOWN: i16 = 6;
pub(super) const MIGR_SSTAIRS: i16 = 7;
/// C: MIGR_WITH_HERO
pub(super) const MIGR_WITH_HERO: i16 = 9;
/// Grab what else migrated for its kind.
/// C: MIGR_LEFTOVERS
pub(super) const LEFTOVERS: i16 = 8192;

/// A value of `ObjectType::direction`.
/// C: RAY
const RAY: i32 = 3;

/// C: WAND_BACKFIRE_CHANCE
const WAND_BACKFIRE_CHANCE: i32 = 100;

/// How a monster means to get out of trouble.
/// C: MUSE_SCR_TELEPORTATION
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Defense {
    TeleportScroll,
    TeleportSelf,
    Healing,
    ExtraHealing,
    FullHealing,
    Dig,
    Trapdoor(Coord),
    TeleportTrap(Coord),
    Upstairs,
    Downstairs,
    /// Stairs to another dungeon.
    BranchStairs,
    UpLadder,
    DownLadder,
    CreateMonsterWand,
    CreateMonsterScroll,
    TeleportOther,
    Bugle,
    UnicornHorn,
    LizardCorpse,
    UndeadTurning,
}

/// What a monster means to use against the hero.
/// C: MUSE_WAN_DEATH
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Offense {
    /// A wand that shoots a ray.
    RayWand,
    Horn,
    StrikingWand,
    TeleportWand,
    UndeadTurning,
    /// A potion to hurl.
    Potion,
    EarthScroll,
    Camera,
}

/// What else a monster means to do with its things.
/// C: MUSE_POT_GAIN_LEVEL
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MiscUse {
    GainLevel,
    MakeInvisible,
    Invisibility,
    PolymorphTrap(Coord),
    PolymorphWand,
    SpeedPotion,
    SpeedWand,
    Bullwhip,
    PolymorphPotion,
    Bag,
}

/// What an item did before it could be used.
/// C: the result of precheck()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mishap {
    /// Go ahead.
    /// C: 0
    None,
    /// C: 1
    Died,
    /// C: 2
    TookTurn,
    /// The wand exploded, so there is nothing to use. C clears `gm.m.has_*`.
    Destroyed,
}

impl Game {
    /// Whether monster `monster` sounds near, for what the hero hears.
    pub(crate) fn sounds_near(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let range = if self.display.vision.could_see(m.position.x, m.position.y) {
            BOLT_LIM + 1
        } else {
            BOLT_LIM - 3
        };
        self.monsters.monster_distance_to_hero(&self.hero, monster) <= range * range
    }

    /// What happens to monster `monster` before it uses `object`: something
    /// comes out of the bottle, or the wand explodes.
    /// C: muse.c:precheck()
    pub(crate) fn item_mishap(&mut self, monster: MonsterId, object: Option<ObjectId>) -> Mishap {
        let Some(object) = object else {
            return Mishap::None;
        };
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let seen = self.display.vision.can_see_location(x, y);
        let class = self.objects.get(object).class;
        if class == POTION_CLASS {
            for (look, species) in [("milky", PM_GHOST), ("smoky", PM_DJINNI)] {
                let vitals = self.catalog.monster_vitals[species.index()];
                if !self.objects.looks_like(&self.catalog, object, look)
                    || vitals.flags.intersects(G_GONE)
                    || self.rng.below(13 + 2 * i32::from(vitals.born)) != 0
                {
                    continue;
                }
                let Some(spot) = self.nearby_position(Coord { x, y }, species) else {
                    return Mishap::None;
                };
                self.report_quaffing(monster, object);
                self.monster_uses_up(monster, object);
                let guest = self.make_monster(Some(species), spot, MM_NOMSG);
                self.bottled_monster_appears(monster, species, guest, seen);
                return Mishap::TookTurn;
            }
        }
        let o = self.objects.get(object);
        if class == WAND_CLASS && o.cursed && self.rng.below(WAND_BACKFIRE_CHANCE) == 0 {
            let dice = i32::from(self.objects.get(object).special) + 2;
            let damage = self.rng.dice(dice, 6);
            // Monster zaps wand, which explodes.
            if seen {
                let name = self.monster_name_upper(monster);
                let what = an(&self.object_name(object));
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} zaps {what}, which suddenly explodes!"),
                );
            } else {
                let place = if self.sounds_near(monster) {
                    "nearby"
                } else {
                    "in the distance"
                };
                self.you_hear(&format!("a zap and an explosion {place}."));
            }
            self.monster_uses_up(monster, object);
            let m = self.monsters.get_mut(monster);
            m.hit_points -= damage;
            if m.is_dead() {
                self.monster_killed(monster, Some(""), i32::from(AD_RBRE.0));
                return Mishap::Died;
            }
            return Mishap::Destroyed;
        }
        Mishap::None
    }

    /// `guest`, a ghost or djinni of type `species`, comes out of the potion
    /// that monster `monster` opened, if it could be made.
    /// C: muse.c:precheck()
    fn bottled_monster_appears(
        &mut self,
        monster: MonsterId,
        species: Species,
        guest: Option<MonsterId>,
        seen: bool,
    ) {
        let Some(guest) = guest else {
            if seen {
                self.print_message("The potion turns out to be empty.");
            }
            return;
        };
        if species == PM_GHOST {
            if seen {
                let (name, what) = self.in_call_order(
                    |g| g.monster_name(monster),
                    |g| {
                        if g.hero.hallucination() {
                            g.program.random_monster_name(&g.catalog, &mut g.rng)
                        } else {
                            "ghost".to_owned()
                        }
                    },
                );
                self.print_message(&format!(
                    "As {name} opens the bottle, an enormous {what} emerges!"
                ));
                let name = self.monster_name_upper(monster);
                self.print_message(&format!(
                    "{name} is frightened to death, and unable to move."
                ));
            }
            self.monsters.paralyze_monster(monster, 3);
            return;
        }
        if seen {
            let name = self.a_monster_name(guest);
            self.print_monster_message(
                Some(guest),
                &format!("In a cloud of smoke, {name} emerges!"),
            );
        }
        let name = if seen {
            self.monster_name_upper(guest)
        } else {
            "Something".to_owned()
        };
        self.print_message(&format!("{name} speaks."));
        // I suspect few players will be upset that monsters can't wish for
        // wands of death here....
        if self.rng.below(2) != 0 {
            self.verbalize("You freed me!");
            self.monsters.get_mut(guest).peaceful = true;
            self.set_malign(guest);
        } else {
            self.verbalize("It is about time.");
            if seen {
                let name = self.monster_name_upper(guest);
                self.print_message(&format!("{name} vanishes."));
            }
            self.remove_monster(guest);
        }
    }

    /// When a monster zaps a wand give a message, deduct a charge, and if it
    /// isn't directly seen, remove hero's memory of the number of charges.
    /// C: muse.c:mzapwand()
    pub(crate) fn monster_zaps_wand(
        &mut self,
        monster: MonsterId,
        wand: ObjectId,
        at_itself: bool,
    ) {
        let charges = self.objects.get(wand).special;
        if charges < 1 {
            self.impossible(&format!("Mon zapping wand with {charges} charges?"));
            return;
        }
        if !self.can_see_monster(monster) {
            let how = if self.sounds_near(monster) {
                "nearby"
            } else {
                "distant"
            };
            self.you_hear(&format!("a {how} zap."));
            self.objects.unknow_object(&self.catalog, wand); // Hero loses info when unseen obj is used.
        } else if at_itself {
            let name = self.monster_name_upper(monster);
            let action = self.monster_verb_itself(monster, &name, "zap", None);
            let what = self.full_object_name(wand);
            self.print_message(&format!("{action} with {what}!"));
        } else {
            let name = self.monster_name_upper(monster);
            let what = an(&self.object_name(wand));
            self.print_monster_message(Some(monster), &format!("{name} zaps {what}!"));
            self.stop_occupation();
        }
        self.objects.get_mut(wand).special -= 1;
    }

    /// Monster `monster` reads scroll `scroll`, for the hero to see or hear.
    /// C: muse.c:mreadmsg()
    pub(crate) fn report_reading(&mut self, monster: MonsterId, scroll: ObjectId) {
        use crate::monster::names::{
            AUGMENT_IT, Article, SUPPRESS_INVISIBLE, SUPPRESS_IT, SUPPRESS_SADDLE,
        };
        let seen = self.can_see_monster(monster);
        if !seen && self.hero.deaf() {
            return; // No feedback.
        }
        self.observe_object(scroll); // Seeing or hearing it read reveals its label.
        let what = self.singular(
            scroll,
            if seen {
                Game::full_object_name
            } else {
                Game::a_simple_object_name
            },
        );
        if seen {
            // Directly see the monster reading the scroll.
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} reads {what}!"));
        } else {
            // !Deaf, otherwise we wouldn't reach here.
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            let hero = self.creature_type(Creature::Hero);
            let similar = crate::monster::monster_type::same_race(&hero, &t);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            let unique = t.generation_flags.intersects(G_UNIQ) || m.is_shopkeeper;
            let recognize = !self.hero.hallucination() && (m.ever_seen || (similar && !unique));
            let confused = m.confused;
            let flags = SUPPRESS_INVISIBLE
                | SUPPRESS_SADDLE
                | if recognize { SUPPRESS_IT } else { AUGMENT_IT };
            let senses = self.senses_monster(monster);
            if !senses
                && self.display.vision.could_see(x, y)
                && self.monsters.monster_distance_to_hero(&self.hero, monster) <= 10 * 10
            {
                self.map_invisible(x, y);
            }
            let action = nethack_data::support::util::substitute(
                format!("reading {what}").as_bytes(),
                b"reading a scroll labeled",
                if confused {
                    b"attempting to incant"
                } else {
                    b"incant"
                },
            );
            let action = String::from_utf8_lossy(&action).into_owned();
            let name = self.monster_name_with(monster, Article::A, None, flags, false);
            self.you_hear(&format!("{name} {action}."));
            if senses {
                self.flash_monster(monster);
            }
        }
        if self.monsters.get(monster).confused {
            let who = if seen {
                self.monster_name(monster)
            } else {
                self.monster_he(monster).to_owned()
            };
            self.print_message(&format!(
                "Being confused, {who} mispronounces the magic words..."
            ));
        }
    }

    /// Monster `monster` drinks `potion`, for the hero to see or hear.
    /// C: muse.c:mquaffmsg()
    fn report_quaffing(&mut self, monster: MonsterId, potion: ObjectId) {
        if self.can_see_monster(monster) {
            self.observe_object(potion);
            let name = self.monster_name_upper(monster);
            let what = self.singular(potion, Game::full_object_name);
            self.print_monster_message(Some(monster), &format!("{name} drinks {what}!"));
        } else if !self.hero.deaf() {
            self.you_hear("a chugging sound.");
        }
    }

    /// Whether monster `monster`, a soldier, sees one near that is asleep.
    /// C: muse.c:m_sees_sleepy_soldier()
    fn sees_sleeping_soldier(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        // Distance is arbitrary. What we really want to do is have the soldier
        // play the bugle when it sees or remembers soldiers nearby...
        (m.position.x - 3..=m.position.x + 3).any(|x| {
            (m.position.y - 3..=m.position.y + 3).any(|y| {
                is_on_map(x, y)
                    && (x, y) != (m.position.x, m.position.y)
                    && self.level.monster_at_position(x, y).is_some_and(|other| {
                        let t = self.monsters.monster_type_of(&self.catalog, other);
                        t.is_mercenary()
                            && t.index != i32::from(PM_GUARD.0)
                            && self.monsters.get(other).is_helpless()
                    })
            })
        })
    }

    /// Whether monster `monster` is kept in place only by other monsters,
    /// rather than by terrain. Monsters that cannot move count as terrain,
    /// those that can as a crowd, even in a sealed pocket.
    /// C: muse.c:m_blocked_by_monsters()
    fn is_blocked_by_monsters(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        if m.is_dead()
            || m.is_off_map()
            || m.trapped
            || self.monsters.monster_type_of(&self.catalog, monster).speed == 0
        {
            return false;
        }
        let flags = self.monster_allow_flags(monster) | super::positions::IGNORE_MONSTERS;
        let positions = self.find_monster_positions(monster, flags);
        if positions.is_empty() {
            return false; // Terrain or another rule blocks too.
        }
        let mut has_mobile = false;
        for position in positions {
            let blocker = self.level.monster_at_position(position.at.x, position.at.y);
            match blocker {
                // An empty spot or the worm's own tail means monsters are not
                // the only obstacle.
                None => return false,
                Some(blocker) if blocker == monster => return false,
                // A blocking monster which can move may vacate its spot and
                // eventually let it out.
                Some(blocker) => {
                    if self.monsters.monster_type_of(&self.catalog, blocker).speed > 0 {
                        has_mobile = true;
                    }
                }
            }
        }
        has_mobile
    }

    /// What monster `monster` could use to get away or heal, if it needs to,
    /// or, with `trying_to_flee`, because it has nowhere to go.
    /// C: muse.c:find_defensive()
    pub(super) fn find_defensive_item(
        &mut self,
        monster: MonsterId,
        trying_to_flee: bool,
    ) -> Option<(Defense, Option<ObjectId>)> {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let creature = Creature::Monster(monster);
        let stuck = self.hero.stuck_to == Some(monster);
        if t.is_animal() || t.mindless() {
            return None;
        }
        let distance = distance_squared(m.position, m.believed_hero_position);
        if !trying_to_flee && distance > 25 {
            return None;
        }
        if trying_to_flee
            && !self.monsters.monster_next_to_hero(&self.hero, monster)
            && self.is_blocked_by_monsters(monster)
        {
            return None;
        }
        if self.hero.swallowed && stuck {
            return None;
        }
        let carried = self.objects.object_chain(m.inventory);
        let has_hands = !t.has_no_hands();

        // Since unicorn horns don't get used up, the monster would look silly
        // trying to use the same cursed horn round after round.
        if m.confused || m.stunned || !m.can_see {
            let horn = carried.iter().copied().find(|&o| {
                let o = self.objects.get(o);
                has_hands && o.kind == UNICORN_HORN && !o.cursed
            });
            if horn.is_some() || t.is_unicorn() || m.species == PM_KI_RIN {
                return Some((Defense::UnicornHorn, horn));
            }
        }
        if m.confused || m.stunned {
            let mut tin = None;
            for &id in &carried {
                let o = self.objects.get(id);
                if o.corpse_species == i32::from(PM_LIZARD.0) {
                    if o.kind == CORPSE {
                        return Some((Defense::LizardCorpse, Some(id)));
                    } else if o.kind == TIN {
                        tin = Some(id);
                    }
                }
            }
            // Confused or stunned monster might not be able to open tin.
            if tin.is_some() && self.could_open_tin(monster) && self.rng.below(3) != 0 {
                return Some((Defense::LizardCorpse, tin));
            }
        }
        // It so happens there are two unrelated cases when we might want to
        // check specifically for healing alone. The first is when a monster is
        // blind (healing cures blindness). The second is when a monster is
        // peaceful; then we don't want to flee the player, and by coincidence
        // healing is all there is that doesn't involve fleeing. These would be
        // hard to combine because of the control flow. Pestilence won't use
        // healing even when blind.
        if !m.can_see
            && has_hands
            && m.species != PM_PESTILENCE
            && let Some(potion) = self.monsters.find_healing_potion(&self.objects, monster)
        {
            return Some(potion);
        }
        // Monsters aren't given wands of undead turning but if they happen to
        // have picked one up, use it against corpse wielder; when applicable,
        // use it now even if 'mtmp' isn't wounded.
        let hero_wields_cockatrice = self.hero_extras.worn.weapon.is_some_and(|w| {
            let o = self.objects.get(w);
            o.kind == CORPSE
                && self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()
        });
        let golem_genocided = self.catalog.monster_vitals[PM_STONE_GOLEM.index()]
            .flags
            .intersects(G_GENOD);
        if !m.peaceful
            && has_hands
            && hero_wields_cockatrice
            && !t.polymorphs_when_stoned(golem_genocided)
            && !self.resists_stoning(creature)
            && self.monster_lined_up(monster)
        {
            let wand = carried.iter().copied().find(|&o| {
                let o = self.objects.get(o);
                o.kind == WAN_UNDEAD_TURNING && o.special > 0
            });
            if wand.is_some() {
                return Some((Defense::UndeadTurning, wand));
            }
        }
        // Is the monster wounded enough to justify healing?
        let fraction = match self.hero.experience_level {
            ..10 => 5,
            10..14 => 4,
            _ => 3,
        };
        let wounded_enough = !(m.hit_points >= m.max_hit_points
            || (m.hit_points >= 10 && m.hit_points * fraction >= m.max_hit_points));
        if !trying_to_flee {
            if !wounded_enough {
                return None;
            }
            if m.peaceful {
                return if has_hands {
                    self.monsters.find_healing_potion(&self.objects, monster)
                } else {
                    None
                };
            }
        }
        let mut found = self.find_way_out(monster, stuck);
        if !has_hands {
            // Can't use objects.
            return found;
        }
        if t.is_mercenary()
            && let Some(bugle) = self.monsters.monster_carries(&self.objects, monster, BUGLE)
            && self.sees_sleeping_soldier(monster)
        {
            found = Some((Defense::Bugle, Some(bugle)));
        }
        // Use immediate physical escape prior to attempting magic.
        if found.is_some() {
            return found; // Stairs, trap door or tele-trap, bugle alert.
        }

        // Kludge to cut down on trap destruction (particularly portals).
        let trap = self.level.trap_at(m.position).is_some_and(|t| {
            let kind = i32::from(self.level.traps[t].kind);
            !(is_pit(kind) || kind == WEB || kind == BEAR_TRAP)
        });
        let terrain = self.level.terrain_at(m.position.x, m.position.y);
        let may_dig_hole = !stuck
            && !trap
            && !m.is_shopkeeper
            && !m.is_guard
            && !m.is_priest
            && !t.is_floater()
            // Monsters digging in Sokoban can ruin things.
            && !self.sokoban_rules()
            // Digging wouldn't be effective; assume they know that.
            && self.level.door_flags_at(m.position.x, m.position.y) & crate::dungeon::level::W_NONDIGGABLE == 0
            && !(self.topology.is_bottom_level(self.hero.level)
                || self.topology.in_endgame(self.hero.level))
            && !(terrain == Terrain::Ice || self.is_pool(m.position.x, m.position.y) || self.level.is_lava(m.position.x, m.position.y))
            && !((m.species == PM_VLAD_THE_IMPALER
                || m.shapeshifter_species == PM_VLAD_THE_IMPALER)
                && self.topology.in_v_tower(self.hero.level));
        let teleport_works = !self.no_teleport_level(monster) || !m.monster_knows_traps(TELEP_TRAP);
        for id in carried {
            // Nomore() breaks the loop when the best defense is found.
            if found.is_some() && self.rng.below(3) == 0 {
                break;
            }
            let using = |found: &Option<(Defense, Option<ObjectId>)>, d: Defense| {
                found.is_some_and(|(f, _)| f == d)
            };
            if using(&found, Defense::Dig) {
                break;
            }
            let o = self.objects.get(id);
            let (kind, charged, cursed) = (o.kind, o.special > 0, o.cursed);
            if kind == WAN_DIGGING && charged && may_dig_hole {
                found = Some((Defense::Dig, Some(id)));
            }
            if using(&found, Defense::TeleportSelf) || using(&found, Defense::TeleportOther) {
                continue;
            }
            if kind == WAN_TELEPORTATION && charged && teleport_works {
                // Use the TELEP_TRAP bit to determine if they know about
                // noteleport on this level or not. Avoids ineffective
                // re-use of teleportation. This does mean if the monster
                // leaves the level, they'll know about teleport traps.
                let how = if self.monsters.monster_has_amulet(&self.objects, monster) {
                    Defense::TeleportOther
                } else {
                    Defense::TeleportSelf
                };
                found = Some((how, Some(id)));
            }
            if using(&found, Defense::TeleportScroll) {
                continue;
            }
            if kind == SCR_TELEPORTATION
                && m.can_see
                && t.has_eyes()
                && (!cursed
                    || (!(m.is_shopkeeper && self.in_own_shop(monster))
                        && !m.is_guard
                        && !m.is_priest))
                && teleport_works
            {
                // See WAN_TELEPORTATION case above.
                found = Some((Defense::TeleportScroll, Some(id)));
            }
            // Pestilence is healed by sickness, not by healing.
            let pestilence = m.species == PM_PESTILENCE;
            let full_healing = if pestilence {
                POT_SICKNESS
            } else {
                POT_FULL_HEALING
            };
            let order: &[(Defense, ObjectTypeId)] = if pestilence {
                &[
                    (Defense::FullHealing, POT_SICKNESS),
                    (Defense::CreateMonsterWand, WAN_CREATE_MONSTER),
                ]
            } else {
                &[
                    (Defense::FullHealing, POT_FULL_HEALING),
                    (Defense::ExtraHealing, POT_EXTRA_HEALING),
                    (Defense::CreateMonsterWand, WAN_CREATE_MONSTER),
                    (Defense::Healing, POT_HEALING),
                ]
            };
            debug_assert_eq!(order[0].1, full_healing);
            let mut best_so_far = false;
            for &(defense, wanted) in order {
                if using(&found, defense) {
                    best_so_far = true;
                    break;
                }
                let wanted_now = if wanted == WAN_CREATE_MONSTER {
                    !trying_to_flee && charged
                } else {
                    wounded_enough
                };
                if kind == wanted && wanted_now {
                    found = Some((defense, Some(id)));
                }
            }
            if best_so_far || using(&found, Defense::CreateMonsterScroll) {
                continue;
            }
            if !trying_to_flee && kind == SCR_CREATE_MONSTER {
                found = Some((Defense::CreateMonsterScroll, Some(id)));
            }
        }
        found
    }

    /// The stairs, ladder, hole or teleportation trap by which monster
    /// `monster` could leave.
    /// C: muse.c:find_defensive()
    fn find_way_out(
        &mut self,
        monster: MonsterId,
        stuck: bool,
    ) -> Option<(Defense, Option<ObjectId>)> {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let (x, y) = (m.position.x, m.position.y);
        if stuck || t.speed == 0 || m.trapped {
            return None; // Fleeing by stairs or traps is not possible.
        }
        let floats = t.is_floater();
        let terrain = self.level.terrain_at(x, y);
        if matches!(terrain, Terrain::Stairs | Terrain::Ladder) {
            let stairs = self.level.stairs[self.level.stairway_at(x, y)?].clone();
            let same_dungeon = stairs.destination.dungeon == self.hero.level.dungeon;
            if !stairs.up && floats {
                return None;
            }
            let way = match (same_dungeon, stairs.up, terrain) {
                (false, ..) => Defense::BranchStairs,
                (true, true, Terrain::Stairs) => Defense::Upstairs,
                (true, false, Terrain::Stairs) => Defense::Downstairs,
                (true, true, _) => Defense::UpLadder,
                (true, false, _) => Defense::DownLadder,
            };
            return Some((way, None));
        }
        // Note: trap doors take precedence over teleport traps.
        let ignore_boulders = self.monsters.ignores_boulders(&self.catalog, monster);
        let diagonals = !cannot_go_diagonally(m.species);
        // Gather locations to check, with the monster's own first.
        let mut spots = vec![(x, y)];
        for xx in x - 1..=x + 1 {
            for yy in y - 1..=y + 1 {
                if is_on_map(xx, yy) && (xx, yy) != (x, y) {
                    spots.push((xx, yy));
                }
            }
        }
        let mut found = None;
        for (xx, yy) in spots {
            // Skip if it's hero's location or a diagonal spot and monster
            // can't move diagonally or some other monster is there.
            if self.hero.is_at(xx, yy)
                || (xx != x && yy != y && !diagonals)
                || ((xx, yy) != (x, y) && self.level.monster_at_position(xx, yy).is_some())
            {
                continue;
            }
            // Skip if there's no trap or can't/won't move onto trap.
            let Some(trap) = self.level.trap_at(Coord { x: xx, y: yy }) else {
                continue;
            };
            if (!ignore_boulders && self.level.object_kind_at(&self.objects, BOULDER, xx, yy))
                || self.is_scary_square(xx, yy, monster)
            {
                continue;
            }
            let kind = i32::from(self.level.traps[trap].kind);
            // Use trap if it's the correct type.
            if is_hole(kind)
                && !floats
                && !m.is_shopkeeper
                && !m.is_guard
                && !m.is_priest
                && self.level.can_fall_through(&self.topology, self.hero.level)
            {
                // No need to look at any other spots.
                return Some((Defense::Trapdoor(Coord { x: xx, y: yy }), None));
            } else if kind == TELEP_TRAP {
                found = Some((Defense::TeleportTrap(Coord { x: xx, y: yy }), None));
            }
        }
        found
    }

    /// Monster `monster` uses what [`Game::find_defensive_item`] found; false
    /// if it still has its turn.
    /// C: muse.c:use_defensive()
    pub(super) fn use_defensive_item(
        &mut self,
        monster: MonsterId,
        (defense, object): (Defense, Option<ObjectId>),
    ) -> bool {
        match self.item_mishap(monster, object) {
            Mishap::None => {}
            Mishap::Destroyed => return false,
            Mishap::Died | Mishap::TookTurn => return true,
        }
        let m = self.monsters.get(monster).clone();
        let (x, y) = (m.position.x, m.position.y);
        let seen_place = self.display.vision.can_see_location(x, y);
        let seen = self.can_see_monster(monster);
        let object_seen = object.is_some() && seen;
        // When using defensive choice to run away, we want monster to avoid
        // rushing right straight back; don't override if already scared.
        let flee_time = if m.fleeing {
            0
        } else {
            33 - 30 * m.hit_points / m.max_hit_points
        };
        let flees = matches!(
            defense,
            Defense::TeleportSelf
                | Defense::TeleportScroll
                | Defense::Dig
                | Defense::Trapdoor(_)
                | Defense::TeleportTrap(_)
                | Defense::Upstairs
                | Defense::Downstairs
                | Defense::UpLadder
                | Defense::DownLadder
                | Defense::BranchStairs
        );
        let bound = m.is_guard || m.is_priest;
        match defense {
            Defense::TeleportSelf if bound || (m.is_shopkeeper && self.in_own_shop(monster)) => {
                return true;
            }
            Defense::TeleportScroll if bound || m.is_shopkeeper => return true,
            Defense::Trapdoor(_) if self.topology.is_bottom_level(self.hero.level) => {
                return false;
            }
            _ => {}
        }
        if flees && flee_time != 0 && !m.is_wizard {
            self.monster_flees(monster, flee_time, false, false);
        }
        // C's text, typos included; the other defenses take no item.
        let missing = match defense {
            Defense::Bugle => "bugle",
            Defense::TeleportSelf | Defense::TeleportOther => "wand of teleportation",
            Defense::TeleportScroll => "scroll of teleportation",
            Defense::Dig => "wand of digging",
            Defense::UndeadTurning => "wand of undead turning",
            Defense::CreateMonsterWand => "wand of create monster",
            Defense::CreateMonsterScroll => "scroll of create monster",
            Defense::Healing => "potioh of healing",
            Defense::ExtraHealing => "potioh of extra healing",
            Defense::FullHealing => "potioh of full healing",
            Defense::LizardCorpse => "lizard corpse",
            _ => "",
        };
        let need = |object: Option<ObjectId>| {
            object.unwrap_or_else(|| game_panic(format_args!("use_defensive: no {missing}")))
        };
        match defense {
            Defense::UnicornHorn => {
                if seen {
                    if object.is_some() {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} uses a unicorn horn!"),
                        );
                    } else {
                        let name = self.monster_name(monster);
                        self.print_message_the(&format!("tip of {name}'s horn glows!"));
                    }
                }
                if !m.can_see {
                    self.cure_monster_blindness(monster, seen);
                } else {
                    self.steady_monster(monster, seen);
                }
            }
            Defense::Bugle => {
                let bugle = need(object);
                if seen {
                    let name = self.monster_name_upper(monster);
                    let what = self.full_object_name(bugle);
                    self.print_monster_message(Some(monster), &format!("{name} plays {what}!"));
                } else if !self.hero.deaf() {
                    self.you_hear("a bugle playing reveille!");
                }
                self.awaken_soldiers(Creature::Monster(monster));
            }
            Defense::TeleportSelf => {
                self.monster_zaps_wand(monster, need(object), true);
                self.monster_teleports(monster, seen, object_seen, Some(WAN_TELEPORTATION));
            }
            Defense::TeleportOther | Defense::UndeadTurning => {
                let wand = need(object);
                self.context.fight_state.zap_seen = object_seen;
                self.monster_zaps_wand(monster, wand, false);
                self.context.fight_state.monster_uses_item = true;
                let range = self.rng.range(8, 6);
                self.monster_beam(monster, range, wand);
                // It learns that teleportation isn't useful here.
                if matches!(defense, Defense::TeleportOther) && self.no_teleport_level(monster) {
                    self.monsters
                        .get_mut(monster)
                        .monster_learns_traps(TELEP_TRAP);
                }
                self.context.fight_state.monster_uses_item = false;
            }
            Defense::TeleportScroll => {
                self.monster_reads_teleportation(monster, need(object), seen, object_seen);
            }
            Defense::Dig => self.monster_digs_hole(monster, need(object), seen, object_seen),
            Defense::CreateMonsterWand => {
                let wand = need(object);
                // Pm: 0 => random, eel => aquatic, croc => amphibious.
                let spot = self.nearby_position(Coord { x, y }, self.summoned_swimmer(x, y));
                let Some(spot) = spot else {
                    return false;
                };
                self.monster_zaps_wand(monster, wand, false);
                let made = self.make_monster(None, spot, NO_MM_FLAGS);
                if made.is_some_and(|m| self.can_spot_monster(m)) && object_seen {
                    self.make_known(WAN_CREATE_MONSTER);
                }
            }
            Defense::CreateMonsterScroll => {
                self.monster_reads_create_monster(monster, need(object));
            }
            Defense::Trapdoor(spot) | Defense::TeleportTrap(spot) => {
                let hole = matches!(defense, Defense::Trapdoor(_));
                self.monster_enters_trap(monster, spot, seen_place, hole);
                if hole {
                    let below = self.hero.level_below();
                    self.migrate_to_level(monster, below, MIGR_RANDOM);
                } else {
                    self.monster_teleports(monster, seen, false, None);
                }
            }
            Defense::Upstairs
            | Defense::Downstairs
            | Defense::UpLadder
            | Defense::DownLadder
            | Defense::BranchStairs => return self.monster_leaves_by(monster, defense, seen),
            Defense::Healing | Defense::ExtraHealing | Defense::FullHealing => {
                self.monster_drinks_healing(monster, need(object), defense, seen, object_seen);
            }
            Defense::LizardCorpse => self.monster_eats_cure(monster, need(object), false, false),
        }
        true
    }

    /// Monster `monster` is no longer confused or stunned.
    fn steady_monster(&mut self, monster: MonsterId, seen: bool) {
        let m = self.monsters.get_mut(monster);
        if !m.confused && !m.stunned {
            self.impossible("No need for unicorn horn?");
            return;
        }
        m.confused = false;
        m.stunned = false;
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} seems steadier now."));
        }
    }

    /// What nearby_position() looks for a place for: a swimmer, when the spot
    /// is in water.
    fn summoned_swimmer(&self, x: i16, y: i16) -> Species {
        if !self.is_pool(x, y) {
            NON_PM
        } else if self.hero.underwater {
            PM_GIANT_EEL
        } else {
            PM_CROCODILE
        }
    }

    /// C: muse.c:use_defensive(), for a scroll of create monster
    fn monster_reads_create_monster(&mut self, monster: MonsterId, scroll: ObjectId) {
        let m = self.monsters.get(monster);
        let (x, y, confused) = (m.position.x, m.position.y, m.confused);
        let cursed = self.objects.get(scroll).cursed;
        let mut count = 1;
        if self.rng.below(73) == 0 {
            count += self.rng.roll(4);
        }
        if confused || cursed {
            count += 12;
        }
        let (species, place_for) = if confused {
            (Some(PM_ACID_BLOB), PM_ACID_BLOB)
        } else {
            (None, self.summoned_swimmer(x, y))
        };
        self.report_reading(monster, scroll);
        let mut known = false;
        for _ in 0..count {
            let Some(spot) = self.nearby_position(Coord { x, y }, place_for) else {
                break;
            };
            let made = self.make_monster(species, spot, NO_MM_FLAGS);
            known |= made.is_some_and(|m| self.can_spot_monster(m));
        }
        // The only case where we don't use oseen. For wands, you have to be
        // able to see the monster zap the wand to know what type it is. For
        // teleport scrolls, you have to see the monster to know it
        // teleported. But here you can see the monsters appear.
        if known {
            self.make_known(SCR_CREATE_MONSTER);
        } else {
            self.try_call(scroll);
        }
        self.monster_uses_up(monster, scroll);
    }

    /// C: muse.c:use_defensive(), for a scroll of teleportation
    fn monster_reads_teleportation(
        &mut self,
        monster: MonsterId,
        scroll: ObjectId,
        seen: bool,
        object_seen: bool,
    ) {
        /// No specific message.
        /// C: PLNMSG_enum
        const PLNMSG_NONE: i32 = 12;
        let cursed = self.objects.get(scroll).cursed;
        let scroll = if self.objects.get(scroll).quantity > 1 {
            self.split_object(scroll, 1)
        } else {
            scroll
        };
        self.extract_from_monster_inventory(monster, scroll, false);
        // 'last_msg' will be changed to PLNMSG_UNKNOWN if any messages are
        // given.
        self.options.instance_flags.last_msg = PLNMSG_NONE;
        self.report_reading(monster, scroll);
        if cursed || self.monsters.get(monster).confused {
            let here = self.hero.level;
            let depth = self
                .hero
                .random_teleport_level(&self.topology, &mut self.rng);
            let stays = if self.monsters.monster_has_amulet(&self.objects, monster)
                || self.topology.in_endgame(here)
            {
                Some("seems very disoriented")
            } else if depth == self.topology.depth(here) {
                Some("shudders")
            } else {
                None
            };
            if let Some(what) = stays {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(
                        Some(monster),
                        &format!("{name} {what} for a moment."),
                    );
                }
            } else {
                let to = self.topology.get_level(here, depth);
                self.migrate_to_level(monster, to, MIGR_RANDOM as _);
            }
        } else {
            self.monster_teleports(monster, seen, object_seen, Some(SCR_TELEPORTATION));
        }
        // M_tele() handles makeknown().
        if self.objects.get(scroll).description_known
            && self.options.instance_flags.last_msg != PLNMSG_NONE
        {
            self.try_call(scroll);
        }
        // Already removed from mtmp->minvent so not m_useup(mtmp, otmp).
        self.free_object_tree(scroll);
    }

    /// Monster `monster` teleports by what `how` is, or by the trap where it
    /// is.
    /// C: muse.c:m_tele()
    fn monster_teleports(
        &mut self,
        monster: MonsterId,
        seen: bool,
        object_seen: bool,
        how: Option<ObjectTypeId>,
    ) {
        if self.teleport_restricted(monster) {
            // Mysterious force...
            if let Some(how) = how.filter(|_| seen) {
                self.make_known(how);
            }
            // Monster learns that teleportation isn't useful here.
            if self.no_teleport_level(monster) {
                self.monsters
                    .get_mut(monster)
                    .monster_learns_traps(TELEP_TRAP);
            }
        } else if (self.monsters.monster_has_amulet(&self.objects, monster)
            || self.hero.is_wizards_tower_level(&self.topology))
            && self.rng.below(3) == 0
        {
            if seen {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} seems disoriented for a moment."),
                );
            }
        } else if let Some(how) = how {
            if object_seen {
                self.make_known(how);
            }
            self.relocate_monster_with(monster, RLOC_MSG);
        } else {
            self.trigger_monster_trap(monster, crate::monster::trap_effects::FORCETRAP);
        }
    }

    /// Monster `monster` goes to the trap at `spot` on purpose.
    /// C: muse.c:use_defensive()
    /// C: muse.c:reveal_trap()
    fn monster_enters_trap(
        &mut self,
        monster: MonsterId,
        spot: Coord,
        seen_place: bool,
        hole: bool,
    ) {
        let trap = self
            .level
            .trap_at(spot)
            .expect("find_defensive_item() chose the spot for its trap");
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if seen_place {
            let verb = crate::object::names::grammar::verb_tense(None, t.locomotion("jump"));
            let kind = self.level.traps[trap].kind;
            let (name, what) = self.in_call_order(
                |g| g.monster_name_upper(monster),
                |g| g.trap_name(kind, false),
            );
            let into = if hole { "into" } else { "onto" };
            self.print_monster_message(Some(monster), &format!("{name} {verb} {into} a {what}!"));
        }
        let cell = self
            .level
            .cell_mut(spot)
            .expect("find_defensive_item() looks only at spots on the map");
        if cell.terrain == Terrain::SecretCorridor {
            // Set rm.flags to 0.
            cell.terrain = Terrain::Corridor;
            cell.door_flags = 0;
            self.display.unblock_point(spot.x, spot.y);
        }
        if seen_place {
            self.see_trap(trap);
        }
        let m = self.monsters.get(monster);
        let (x, y, worm) = (m.position.x, m.position.y, m.worm_number != 0);
        self.level.take_monster_off_map(x, y);
        self.update_location(x, y);
        self.monsters
            .place_monster(&mut self.level, monster, spot.x, spot.y);
        if worm {
            self.worm_moves(monster);
        }
        if !hole {
            self.maybe_unhide_at(spot.x, spot.y);
        }
        self.update_location(spot.x, spot.y);
    }

    /// Monster `monster` takes the stairs or ladder; false if there is none.
    /// C: muse.c:use_defensive()
    /// C: muse.c:mon_escape()
    fn monster_leaves_by(&mut self, monster: MonsterId, way: Defense, seen: bool) -> bool {
        let m = self.monsters.get(monster).clone();
        let Some(stairs) = self
            .level
            .stairway_at(m.position.x, m.position.y)
            .map(|s| self.level.stairs[s].clone())
        else {
            return false;
        };
        let first_level = self.hero.level.dungeon == 0 && self.hero.level.level == 1;
        if first_level && matches!(way, Defense::Upstairs | Defense::BranchStairs) {
            // Monster upstairs escapes the dungeon.
            if self
                .monsters
                .monster_has_special_item(&self.objects, monster)
                || (m.is_wizard && self.context.action.wizard_count < 2)
            {
                return false;
            }
            if seen {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} escapes the dungeon!"));
            }
            self.remove_monster(monster);
            return true;
        }
        if way == Defense::Upstairs
            && self.topology.in_hell(self.hero.level)
            && self.monsters.monster_has_amulet(&self.objects, monster)
            && self.rng.below(4) == 0
            && i32::from(self.hero.level.level)
                < i32::from(self.topology.dungeons[self.hero.level.dungeon as usize].level_count)
                    - 3
        {
            if seen {
                let name = self.monster_name(monster);
                let him = self.monster_him(monster);
                self.print_message(&format!(
                    "As {name} climbs the stairs, a mysterious force momentarily surrounds {him}..."
                ));
            }
            let mut below = self.hero.level;
            below.level += 1;
            self.migrate_to_level(monster, below, MIGR_RANDOM);
            return true;
        }
        let (how, arrival) = match way {
            Defense::Upstairs => ("upstairs", MIGR_STAIRS_DOWN),
            Defense::Downstairs => ("downstairs", MIGR_STAIRS_UP),
            Defense::UpLadder => ("up the ladder", MIGR_LADDER_DOWN),
            Defense::DownLadder => ("down the ladder", MIGR_LADDER_UP),
            _ if stairs.up => ("upstairs", MIGR_SSTAIRS),
            _ => ("downstairs", MIGR_SSTAIRS),
        };
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} escapes {how}!"));
        }
        self.migrate_to_level(monster, stairs.destination, arrival);
        true
    }

    /// C: muse.c:use_defensive(), for a wand of digging
    fn monster_digs_hole(
        &mut self,
        monster: MonsterId,
        wand: ObjectId,
        seen: bool,
        object_seen: bool,
    ) {
        self.monster_zaps_wand(monster, wand, false);
        if object_seen {
            self.make_known(WAN_DIGGING);
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let seen_place = self.display.vision.can_see_location(x, y);
        let terrain = self.level.terrain_at(x, y);
        if terrain.is_furniture()
            || matches!(terrain, Terrain::DrawbridgeUp | Terrain::DrawbridgeDown)
            || self.level.is_drawbridge_wall(x, y)
            || self.level.stairway_at(x, y).is_some()
        {
            // Can_dig_down check below.
            self.print_message_the("digging ray is ineffective.");
            return;
        }
        let floor = self.surface(x, y);
        let can_dig = self.level.cell(Coord { x, y }).is_ok_and(|c| c.can_dig);
        if !self.level.can_dig_down(&self.topology, self.hero.level) && !can_dig {
            // Can't dig further if there's already a pit (or other trap)
            // here, or if pit creation fails for some reason.
            let pit = if self.level.trap_at(Coord { x, y }).is_some() {
                None
            } else {
                self.make_trap(Coord { x, y }, PIT)
            };
            let Some(pit) = pit else {
                if seen {
                    self.print_message_the(&format!("{floor} here is too hard to dig in."));
                }
                return;
            };
            if seen_place {
                self.see_trap(pit);
                let name = self.monster_name_upper(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} has made a pit in the {floor}."),
                );
            }
            self.fill_pit(x, y);
            self.recalculate_block_point(x, y);
            self.trigger_monster_trap(monster, crate::monster::trap_effects::FORCEBUNGLE);
            return;
        }
        let Some(hole) = self.make_trap(Coord { x, y }, HOLE) else {
            return;
        };
        self.recalculate_block_point(x, y);
        self.see_trap(hole);
        if seen_place {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} has made a hole in the {floor}."),
            );
            let name = self.monster_name_upper(monster);
            let how = if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_flyer()
            {
                "dives"
            } else {
                "falls"
            };
            self.print_monster_message(Some(monster), &format!("{name} {how} through..."));
        } else if !self.hero.deaf() {
            self.you_hear(&format!("something crash through the {floor}."));
        }
        // We made sure that there is a level for mtmp to go to.
        self.fill_pit(x, y);
        let below = self.hero.level_below();
        self.migrate_to_level(monster, below, MIGR_RANDOM);
    }

    /// C: muse.c:use_defensive(), for potions of healing
    fn monster_drinks_healing(
        &mut self,
        monster: MonsterId,
        potion: ObjectId,
        defense: Defense,
        seen: bool,
        object_seen: bool,
    ) {
        self.report_quaffing(monster, potion);
        let o = self.objects.get(potion);
        let (cursed, kind) = (o.cursed, o.kind);
        let mut blessed = o.blessed;
        let dice = 6 + 2 * (i32::from(blessed) - i32::from(cursed));
        let blind = !self.monsters.get(monster).can_see;
        let (known, look) = match defense {
            Defense::Healing => {
                let amount = self.rng.dice(dice, 4);
                self.monsters.heal_monster(monster, amount, 1);
                if !cursed && blind {
                    self.cure_monster_blindness(monster, seen);
                }
                (POT_HEALING, "better")
            }
            Defense::ExtraHealing => {
                let amount = self.rng.dice(dice, 8);
                self.monsters
                    .heal_monster(monster, amount, if blessed { 5 } else { 2 });
                if blind {
                    self.cure_monster_blindness(monster, seen);
                }
                (POT_EXTRA_HEALING, "much better")
            }
            _ => {
                if kind == POT_SICKNESS {
                    self.unbless(potion); // Pestilence.
                    blessed = false;
                }
                let maximum = self.monsters.get(monster).max_hit_points;
                self.monsters
                    .heal_monster(monster, maximum, if blessed { 8 } else { 4 });
                if blind && kind != POT_SICKNESS {
                    self.cure_monster_blindness(monster, seen);
                }
                (kind, "completely healed")
            }
        };
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} looks {look}."));
        }
        if object_seen {
            self.make_known(known);
        }
        self.monster_uses_up(monster, potion);
    }

    /// Monster `monster` sees again, with a message if `message`.
    /// C: muse.c:mcureblindness()
    pub(crate) fn cure_monster_blindness(&mut self, monster: MonsterId, message: bool) {
        let m = self.monsters.get_mut(monster);
        if m.can_see {
            return;
        }
        m.can_see = true;
        m.blinded_timeout = 0;
        if message
            && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .has_eyes()
        {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} can see again."));
        }
    }

    /// Whether monster `monster` wants what lies at `at`.
    /// C: muse.c:mon_likes_objpile_at()
    fn likes_objects_at(&self, monster: MonsterId, at: Coord) -> bool {
        let Coord { x, y } = at;
        if !is_on_map(x, y) {
            return false;
        }
        let here = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let pile = self.objects.next_here_chain(here);
        // A pile of 3 or more is worth a look whatever it is.
        pile.len() >= 3 || pile.iter().any(|&o| self.monster_wants_item(monster, o))
    }

    /// What monster `monster` could use against the hero.
    /// C: muse.c:find_offensive()
    /// C: muse.c:m_use_undead_turning()
    pub(crate) fn find_offensive_item(
        &mut self,
        monster: MonsterId,
    ) -> Option<(Offense, ObjectId)> {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        if m.peaceful || t.is_animal() || t.mindless() || t.has_no_hands() {
            return None;
        }
        if self.hero.swallowed || self.monster_in_hero_sanctuary(monster) {
            return None;
        }
        let w = &self.hero_extras.worn;
        let undressed = [
            w.weapon,
            w.shirt,
            w.body_armor,
            w.helmet,
            w.shield,
            w.gloves,
            w.cloak,
            w.boots,
        ]
        .iter()
        .all(Option::is_none);
        // Nurses won't.
        if t.has_damage_type(AD_HEAL) && undressed {
            return None;
        }
        // All offensive items require orthogonal or diagonal targeting.
        if !self.monster_lined_up(monster) {
            return None;
        }
        let (from_x, from_y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        let saw = |bit: u64| m.seen_resistances & bit != 0;
        let no_rays = saw(M_SEEN_REFL)
            || self.monsters.is_near_monster(
                monster,
                Coord {
                    x: from_x,
                    y: from_y,
                },
            );
        let helmet = self.monsters.which_armor(&self.objects, monster, W_ARMH);
        let hero = self.hero.position;
        let adjacent = distance_squared(
            m.position,
            Coord {
                x: from_x,
                y: from_y,
            },
        ) <= 2;
        let mut found: Option<(ObjectTypeId, Offense, ObjectId)> = None;
        'items: for id in self.objects.object_chain(m.inventory) {
            let o = self.objects.get(id);
            let (kind, charged) = (o.kind, o.special > 0);
            // C's nomore(): an item as good as the one found ends the search
            // of this one.
            macro_rules! consider {
                ($kind:expr, $offense:expr, $condition:expr) => {
                    if found.is_some_and(|(k, ..)| k == $kind) {
                        continue 'items;
                    }
                    if kind == $kind && $condition {
                        found = Some(($kind, $offense, id));
                    }
                };
            }
            if !no_rays {
                let blows = self.can_blow(Creature::Monster(monster));
                consider!(WAN_DEATH, Offense::RayWand, charged && !saw(M_SEEN_MAGR));
                consider!(
                    WAN_SLEEP,
                    Offense::RayWand,
                    charged && self.context.multi_turn >= 0 && !saw(M_SEEN_SLEEP)
                );
                consider!(WAN_FIRE, Offense::RayWand, charged && !saw(M_SEEN_FIRE));
                consider!(
                    FIRE_HORN,
                    Offense::Horn,
                    charged && blows && !saw(M_SEEN_FIRE)
                );
                consider!(WAN_COLD, Offense::RayWand, charged && !saw(M_SEEN_COLD));
                consider!(
                    FROST_HORN,
                    Offense::Horn,
                    charged && blows && !saw(M_SEEN_COLD)
                );
                consider!(
                    WAN_LIGHTNING,
                    Offense::RayWand,
                    charged && !saw(M_SEEN_ELEC)
                );
                consider!(
                    WAN_MAGIC_MISSILE,
                    Offense::RayWand,
                    charged && !saw(M_SEEN_MAGR)
                );
            }
            consider!(
                WAN_UNDEAD_TURNING,
                Offense::UndeadTurning,
                charged
                    && (self.hero_extras.carrying(&self.objects, CORPSE).is_some()
                        || self.corpse_in_line(monster))
            );
            consider!(
                WAN_STRIKING,
                Offense::StrikingWand,
                charged && !saw(M_SEEN_MAGR)
            );
            consider!(
                WAN_TELEPORTATION,
                Offense::TeleportWand,
                charged
                    // Don't give controlled hero a free ride.
                    && !self.hero.has_property(TELEPORT_CONTROL)
                    // Do try to move hero to a more vulnerable spot.
                    && (!self.no_teleport_level(monster) || !m.monster_knows_traps(TELEP_TRAP))
                    && (self.is_scary_square(hero.x, hero.y, monster)
                        || (self.monsters.hero_behind_chokepoint(&self.level, monster)
                            && self.monsters.has_hostile_neighbor(&self.level, monster))
                        || self.likes_objects_at(monster, hero)
                        || self.level.stairway_at(hero.x, hero.y).is_some())
            );
            consider!(POT_PARALYSIS, Offense::Potion, self.context.multi_turn >= 0);
            consider!(POT_BLINDNESS, Offense::Potion, !t.has_attack_type(AT_GAZE));
            consider!(POT_CONFUSION, Offense::Potion, true);
            consider!(POT_SLEEPING, Offense::Potion, !saw(M_SEEN_SLEEP));
            consider!(POT_ACID, Offense::Potion, !saw(M_SEEN_ACID));
            // We can safely put this scroll here since the locations that are
            // in a 1 square radius are a subset of the locations that are in
            // wand or throwing range (in other words, always lined_up()).
            let sheltered = self.objects.hard_helmet(&self.catalog, helmet)
                || m.confused
                || t.amorphous()
                || t.passes_walls()
                || t.noncorporeal()
                || t.unsolid();
            consider!(
                SCR_EARTH,
                Offense::EarthScroll,
                (sheltered || self.rng.below(10) == 0)
                    && adjacent
                    && m.can_see
                    && t.has_eyes()
                    && !self.topology.is_named(self.hero.level, "rogue")
                    && (!self.topology.in_endgame(self.hero.level)
                        || self.topology.is_named(self.hero.level, "earth"))
            );
            consider!(
                EXPENSIVE_CAMERA,
                Offense::Camera,
                ((!self.hero.blind() && !self.resists_blinding(Creature::Hero))
                    || self.creature_type(Creature::Hero).hates_light())
                    && adjacent
                    && charged
                    && self.rng.below(6) == 0
            );
        }
        found.map(|(_, offense, object)| (offense, object))
    }

    /// Whether a corpse lies between monster `monster` and the hero, or just
    /// beyond.
    /// C: mthrowu.c:linedup_callback()
    /// C: muse.c:linedup_chk_corpse()
    fn corpse_in_line(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (dx, dy) = (
            m.believed_hero_position.x - m.position.x,
            m.believed_hero_position.y - m.position.y,
        );
        let hero = self.hero.position;
        let target_x = hero.x + sign_of(i32::from(dx)) as i16 * 3;
        let target_y = hero.y + sign_of(i32::from(dy)) as i16 * 3;
        let (dx, dy) = (target_x - m.position.x, target_y - m.position.y);
        if (dx, dy) == (0, 0)
            || !(dx == 0 || dy == 0 || dx.abs() == dy.abs())
            || chebyshev_distance(Coord { x: dx, y: dy }, Coord { x: 0, y: 0 }) >= BOLT_LIM
        {
            return false;
        }
        let (step_x, step_y) = (dx.signum(), dy.signum());
        let (mut x, mut y) = (m.position.x, m.position.y);
        loop {
            x += step_x;
            y += step_y;
            if self.level.blocks_missiles(x, y) {
                return false;
            }
            if self.level.object_kind_at(&self.objects, CORPSE, x, y) {
                return true;
            }
            if (x, y) == (target_x, target_y) {
                return false;
            }
        }
    }

    /// Whether monster `monster` is lined up with where it thinks the hero is.
    /// C: mthrowu.c:lined_up()
    /// C: mthrowu.c:m_lined_up()
    pub(crate) fn monster_lined_up(&mut self, monster: MonsterId) -> bool {
        self.line_to_hero(monster).is_some()
    }

    /// The offset from monster `monster` to where it thinks the hero is, if
    /// they are in line.
    /// C: mthrowu.c:m_lined_up()
    pub(crate) fn line_to_hero(&mut self, monster: MonsterId) -> Option<(i16, i16)> {
        // Hero concealment usually trumps monst awareness of being lined up.
        if self.hero.is_polymorphed()
            && self.rng.below(25) != 0
            && (self.hero.undetected
                || !matches!(
                    self.hero.appearance_type,
                    crate::monster::creation::APPEARANCE_NOTHING
                        | crate::monster::creation::APPEARANCE_MONSTER
                ))
        {
            return None;
        }
        let m = self.monsters.get(monster);
        let (target_x, target_y, x, y) = (
            m.believed_hero_position.x,
            m.believed_hero_position.y,
            m.position.x,
            m.position.y,
        );
        let ignore_boulders = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .throws_rocks()
            || self
                .monsters
                .monster_carries(&self.objects, monster, WAN_STRIKING)
                .is_some();
        self.line_to(
            target_x,
            target_y,
            x,
            y,
            if ignore_boulders { 1 } else { 2 },
        )
    }

    /// Whether monster `monster` wields a launcher and has what it shoots.
    /// C: mthrowu.c:m_has_launcher_and_ammo()
    pub(super) fn has_launcher_and_ammunition(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        m.weapon.is_some_and(|launcher| {
            self.objects.is_launcher(&self.catalog, launcher)
                && self.objects.object_chain(m.inventory).into_iter().any(|o| {
                    self.objects
                        .ammo_and_launcher(&self.catalog, o, Some(launcher))
                })
        })
    }

    /// Whether a whip could take a weapon out of the hero's hands.
    /// C: muse.c:find_misc()
    fn hero_could_lose_weapon(&mut self) -> bool {
        let (weapon, other) = (
            self.hero_extras.worn.weapon,
            self.hero_extras.worn.swap_weapon,
        );
        weapon.is_some_and(|w| self.can_let_go(w, ""))
            || (self.hero.two_weapon && other.is_some_and(|w| self.can_let_go(w, "")))
    }

    /// What monster `monster` could do with its things for its own good.
    /// C: muse.c:find_misc()
    pub(super) fn find_misc_item(
        &mut self,
        monster: MonsterId,
    ) -> Option<(MiscUse, Option<ObjectId>)> {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        if t.is_animal() || t.mindless() {
            return None;
        }
        let stuck = self.hero.stuck_to == Some(monster);
        if self.hero.swallowed && stuck {
            return None;
        }
        // We arbitrarily limit to times when a player is nearby for the same
        // reason as Junior Pac-Man doesn't have energizers eaten until you
        // can see them...
        if distance_squared(m.position, m.believed_hero_position) > 36 {
            return None;
        }
        let is_shifter = m.shapeshifter_species != NON_PM;
        let weak = t.difficulty < 6;
        if !stuck
            && t.speed != 0
            && !m.trapped
            && !is_shifter
            && weak
            && let Some(spot) = self.find_polymorph_trap(monster)
        {
            return Some((MiscUse::PolymorphTrap(spot), None));
        }
        if t.has_no_hands() {
            return None;
        }
        let may_hide = !m.invisible
            && !m.invisibility_blocked
            && (!m.peaceful || self.hero.has_property(SEE_INVIS))
            && (!t.has_attack_type(AT_GAZE) || m.cancelled);
        let may_hurry = m.speed != MFAST && !m.is_guard;
        let mut found: Option<(MiscUse, ObjectId)> = None;
        for id in self.objects.object_chain(m.inventory) {
            let o = self.objects.get(id);
            let (kind, charged, cursed) = (o.kind, o.special > 0, o.cursed);
            let is_open_container = is_container(kind)
                && kind != BAG_OF_TRICKS
                && !o.locked
                && !o.trapped
                && o.contents.is_some();
            // Monsters shouldn't recognize cursed items; this kludge is
            // necessary to prevent serious problems though...
            if kind == POT_GAIN_LEVEL
                && (!cursed || (!m.is_guard && !m.is_shopkeeper && !m.is_priest))
            {
                found = Some((MiscUse::GainLevel, id));
            }
            let using =
                |found: Option<(MiscUse, ObjectId)>, u: MiscUse| found.is_some_and(|f| f.0 == u);
            if using(found, MiscUse::Bullwhip) {
                continue;
            }
            if kind == BULLWHIP
                && !m.peaceful
                // The random test prevents whip-wielding monster from
                // attempting disarm every turn.
                && self.hero_extras.worn.weapon.is_some()
                && self.rng.below(5) == 0
                && m.weapon == Some(id)
                // Hero's location must be known and adjacent.
                && self.hero.is_at(m.believed_hero_position.x, m.believed_hero_position.y)
                && self.monsters.monster_next_to_hero(&self.hero, monster)
                // Don't bother if it can't work (this doesn't prevent cursed
                // weapons from being targeted).
                && !self.hero.swallowed
                && self.hero_could_lose_weapon()
            {
                found = Some((MiscUse::Bullwhip, id));
            }
            // Peaceful monsters won't make themselves invisible unless you can
            // see invisible; monsters with gaze attacks won't at all.
            let rest = [
                (
                    MiscUse::MakeInvisible,
                    WAN_MAKE_INVISIBLE,
                    charged && may_hide,
                ),
                (MiscUse::Invisibility, POT_INVISIBILITY, may_hide),
                (MiscUse::SpeedWand, WAN_SPEED_MONSTER, charged && may_hurry),
                (MiscUse::SpeedPotion, POT_SPEED, may_hurry),
                (
                    MiscUse::PolymorphWand,
                    WAN_POLYMORPH,
                    charged && !is_shifter && weak,
                ),
                (MiscUse::PolymorphPotion, POT_POLYMORPH, !is_shifter && weak),
            ];
            let mut best_so_far = false;
            for (use_, wanted, condition) in rest {
                if using(found, use_) {
                    best_so_far = true;
                    break;
                }
                if kind == wanted && condition {
                    found = Some((use_, id));
                }
            }
            if best_so_far || using(found, MiscUse::Bag) {
                continue;
            }
            // C tests for a container, then draws, then the rest.
            if is_container(kind)
                && kind != BAG_OF_TRICKS
                && self.rng.below(5) == 0
                && !self.objects.is_schroedingers_box(id)
                && found.is_none()
                && is_open_container
            {
                found = Some((MiscUse::Bag, id));
            }
        }
        found.map(|(use_, object)| (use_, Some(object)))
    }

    /// A polymorph trap that monster `monster` could step on.
    /// C: muse.c:find_misc()
    /// C: trap.c:wearing_iron_shoes()
    fn find_polymorph_trap(&self, monster: MonsterId) -> Option<Coord> {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let ignore_boulders = self.monsters.ignores_boulders(&self.catalog, monster);
        let diagonals = !cannot_go_diagonally(m.species);
        let iron_shoes = self
            .monsters
            .which_armor(&self.objects, monster, W_ARMF)
            .is_some_and(|b| self.objects.material(&self.catalog, b) == IRON);
        for xx in x - 1..=x + 1 {
            for yy in y - 1..=y + 1 {
                let spot = Coord { x: xx, y: yy };
                if is_on_map(xx, yy)
                    && !self.hero.is_at(xx, yy)
                    && (diagonals || xx == x || yy == y)
                    && ((xx, yy) == (x, y) || self.level.monster_at_position(xx, yy).is_none())
                    && let Some(trap) = self.level.trap_at(spot)
                    && (ignore_boulders
                        || !self.level.object_kind_at(&self.objects, BOULDER, xx, yy))
                    && !self.is_scary_square(xx, yy, monster)
                    && i32::from(self.level.traps[trap].kind) == POLY_TRAP
                    && !iron_shoes
                {
                    return Some(spot);
                }
            }
        }
        None
    }

    /// The form monster `monster` takes when it polymorphs itself: the dragon
    /// whose scales it wears, or any.
    /// C: muse.c:muse_newcham_mon()
    fn form_for_self_polymorph(&mut self, monster: MonsterId) -> Option<Species> {
        let dragon = self
            .monsters
            .which_armor(&self.objects, monster, W_ARM)
            .and_then(|armor| {
                crate::monster::shapechange::dragon_of_armor(self.objects.get(armor).kind)
            });
        dragon.or_else(|| self.random_species())
    }

    /// Monster `monster` goes to the polymorph trap at `at` on purpose.
    /// C: muse.c:use_misc()
    fn monster_enters_polymorph_trap(&mut self, monster: MonsterId, at: Coord) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let trap = self
            .level
            .trap_at(at)
            .expect("find_polymorph_trap() chose the spot for its trap");
        let trap_visible = self.display.vision.can_see_location(at.x, at.y);
        let seen = self.can_see_monster(monster);
        if self.display.vision.can_see_location(x, y) || trap_visible {
            self.see_trap(trap);
        }
        if seen || trap_visible {
            let jumps = self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .locomotion("jump");
            let jumps = crate::object::names::grammar::verb_tense(None, jumps);
            let (kind, trap_seen) = (self.level.traps[trap].kind, self.level.traps[trap].seen);
            let (name, what) = self.in_call_order(
                |g| g.monster_name_or_someone_upper(monster),
                |g| {
                    if trap_seen {
                        g.trap_name(kind, false)
                    } else {
                        "hidden trap".to_owned()
                    }
                },
            );
            self.print_monster_message(
                Some(monster),
                &format!("{name} deliberately {jumps} onto a {what}!"),
            );
        }
        self.level.take_monster_off_map(x, y);
        self.update_location(x, y);
        self.monsters
            .place_monster(&mut self.level, monster, at.x, at.y);
        self.maybe_unhide_at(at.x, at.y);
        if self.monsters.get(monster).worm_number != 0 {
            self.worm_moves(monster);
        }
        self.update_location(at.x, at.y);
        self.change_shape(monster, None, true, false);
    }

    /// Monster `monster` tries to disarm the hero with its bullwhip.
    /// C: muse.c:use_misc()
    fn monster_disarms_hero(&mut self, monster: MonsterId, seen: bool) {
        let whip = if seen { "The bullwhip" } else { "A whip" };
        let mut where_to = self.rng.below(4);
        let mut target = self.hero_extras.worn.weapon;
        let held_fast = target.is_none_or(|w| !self.can_let_go(w, ""));
        if held_fast
            || (self.hero.two_weapon
                && self
                    .hero_extras
                    .worn
                    .swap_weapon
                    .is_some_and(|w| self.can_let_go(w, ""))
                && self.rng.below(2) != 0)
        {
            target = self.hero_extras.worn.swap_weapon;
        }
        let Some(target) = target else { return }; // Shouldn't happen.
        let name = self.object_name(target);
        let weapon = self.catalog.the(&mut self.program, &name);
        let mut hand = self.hero.body_part(&self.catalog, HAND).to_owned();
        if self.objects.bimanual(&self.catalog, target) {
            hand = String::from_utf8_lossy(&crate::object::names::grammar::make_plural(
                hand.as_bytes(),
            ))
            .into_owned();
        }
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{name} flicks a bullwhip towards your {hand}!"),
            );
        }
        if self.objects.get(target).kind == HEAVY_IRON_BALL {
            self.print_message(&format!("{whip} fails to wrap around {weapon}."));
            return;
        }
        self.urgent_message(&format!("{whip} wraps around {weapon} you're wielding!"));
        if self.welded(target) {
            let o = self.objects.get(target);
            let they = if self.objects.is_plural(&self.catalog, target) {
                "They are"
            } else {
                "It is"
            };
            let end = if o.buc_known { '.' } else { '!' };
            self.print_message(&format!("{they} welded to your {hand}{end}"));
            where_to = 0;
        }
        if where_to == 0 {
            self.print_message_the("whip slips free.");
            return;
        }
        if where_to == 3
            && self.monsters.get(monster).hates_silver()
            && self.objects.material(&self.catalog, target) == SILVER
        {
            // This monster won't want to catch a silver weapon; drop it at
            // hero's feet instead.
            where_to = 2;
        }
        self.remove_worn_item(target);
        self.remove_from_inventory(target);
        let name = self.monster_name_upper(monster);
        match where_to {
            1 => {
                // Onto floor beneath the monster.
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} yanks {weapon} from your {hand}!"),
                );
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.place_object(target, x, y);
            }
            2 => {
                let hero = self.hero.position;
                let surface = self.surface(hero.x, hero.y);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} yanks {weapon} to the {surface}!"),
                );
                self.drop_free(target, false);
            }
            _ => {
                self.print_monster_message(Some(monster), &format!("{name} snatches {weapon}!"));
                self.monster_pick_up(monster, target);
            }
        }
    }

    /// Cursed `potion` of gain level takes `monster` a level up, if it can.
    /// C: muse.c:use_misc()
    fn monster_rises_through_ceiling(&mut self, monster: MonsterId, potion: ObjectId, seen: bool) {
        let hero_level = self.hero.level;
        let above = self
            .topology
            .get_level(hero_level, self.topology.depth(hero_level) - 1);
        let m = self.monsters.get(monster);
        if self.can_rise_up(m.position) && above != hero_level {
            if seen {
                let name = self.monster_name_upper(monster);
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                let ceiling = self.ceiling(Coord { x, y });
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} rises up, through the {ceiling}!"),
                );
                self.try_call(potion);
            }
            self.monster_uses_up(monster, potion);
            self.migrate_to_level(monster, above, MIGR_RANDOM);
            return;
        }
        if seen {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} looks uneasy."));
            self.try_call(potion);
        }
        self.monster_uses_up(monster, potion);
    }

    /// Noise wakes `monster`, and scares it if `scary`.
    /// C: music.c:awaken_scare()
    pub(crate) fn noise_wakes_monster(&mut self, monster: MonsterId, scary: bool) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get_mut(monster);
        m.sleeping = false;
        m.can_move = true;
        m.frozen_timeout = 0;
        // May scare some monsters; waiting monsters excluded.
        if !t.unique_corpse_statue() && m.strategy.intersects(STRAT_WAITMASK) {
            m.strategy &= !STRAT_WAITMASK;
        } else if scary
            && !t.mindless()
            && !self.monster_resists(monster, TOOL_CLASS, 0, false)
            // Some monsters are immune.
            && self.is_scary_square(0, 0, monster)
        {
            self.monster_flees(monster, 0, false, true);
        }
    }

    /// The bugle of monster `bugler`, or the hero's, wakes soldiers and scares
    /// others.
    /// C: music.c:awaken_soldiers()
    pub(crate) fn awaken_soldiers(&mut self, bugler: Creature) {
        let level = match bugler {
            Creature::Hero => self.hero.experience_level,
            Creature::Monster(m) => {
                i32::from(self.monsters.monster_type_of(&self.catalog, m).level)
            }
        };
        // How far off others are affected.
        let reach = level * 30;
        let (at_x, at_y) = self.monsters.creature_position(&self.hero, bugler);
        for id in self.monsters.monster_chain(self.level.monsters) {
            if !self.monsters.contains(id) || self.monsters.get(id).is_dead() {
                continue;
            }
            let t = self.monsters.monster_type_of(&self.catalog, id);
            if t.is_mercenary() && t.index != i32::from(PM_GUARD.0) {
                let m = self.monsters.get_mut(id);
                if m.tameness == 0 {
                    m.peaceful = false;
                }
                m.sleeping = false;
                m.frozen_timeout = 0;
                m.can_move = true;
                m.strategy &= !STRAT_WAITMASK;
                if self.can_see_monster(id) {
                    let name = self.monster_name_upper(id);
                    self.print_message(&format!("{name} is now ready for battle!"));
                } else if !self.hero.deaf() {
                    self.message_no_repeat("You hear the rattle of battle gear being readied.");
                }
                continue;
            }
            let m = self.monsters.get(id);
            let distance = nethack_data::support::util::distance_squared(
                Coord { x: at_x, y: at_y },
                m.position,
            );
            if distance < reach {
                self.noise_wakes_monster(id, distance < reach / 3);
            }
        }
    }

    /// Monster `monster` uses what [`Game::find_misc_item`] found; false if it
    /// still has its turn.
    /// C: muse.c:use_misc()
    pub(super) fn use_misc_item(
        &mut self,
        monster: MonsterId,
        (use_, object): (MiscUse, Option<ObjectId>),
    ) -> bool {
        match self.item_mishap(monster, object) {
            Mishap::None => {}
            Mishap::Destroyed => return false,
            Mishap::Died | Mishap::TookTurn => return true,
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let seen_place = self.display.vision.can_see_location(x, y);
        let seen = self.can_see_monster(monster);
        let object_seen = object.is_some() && seen;
        // C's text; the other uses take no item.
        let missing = match use_ {
            MiscUse::GainLevel => "potion of gain level",
            MiscUse::MakeInvisible | MiscUse::Invisibility => "potion of invisibility",
            MiscUse::SpeedWand => "wand of speed monster",
            MiscUse::SpeedPotion => "potion of speed",
            MiscUse::PolymorphWand => "wand of polymorph",
            MiscUse::PolymorphPotion => "potion of polymorph",
            MiscUse::Bag => "container",
            _ => "",
        };
        let item = || object.unwrap_or_else(|| game_panic(format_args!("use_misc: no {missing}")));
        match use_ {
            MiscUse::GainLevel => {
                self.report_quaffing(monster, item());
                if self.objects.get(item()).cursed {
                    self.monster_rises_through_ceiling(monster, item(), seen);
                    return true;
                }
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(
                        Some(monster),
                        &format!("{name} seems more experienced."),
                    );
                }
                if object_seen {
                    self.make_known(POT_GAIN_LEVEL);
                }
                self.monster_uses_up(monster, item());
                self.grow_up_monster(monster, None);
            }
            MiscUse::MakeInvisible | MiscUse::Invisibility => {
                self.monster_turns_invisible(monster, item(), seen, seen_place, object_seen);
            }
            MiscUse::SpeedWand => {
                self.monster_zaps_wand(monster, item(), true);
                self.monster_changes_speed(monster, 1, Some(item()), false);
            }
            MiscUse::SpeedPotion => {
                self.report_quaffing(monster, item());
                // Note the difference in effect from what happens when
                // speed potion is quaffed by the hero.
                self.monster_changes_speed(monster, 1, Some(item()), false);
                self.monster_uses_up(monster, item());
            }
            MiscUse::PolymorphWand => {
                self.monster_zaps_wand(monster, item(), true);
                let form = self.form_for_self_polymorph(monster);
                self.change_shape(monster, form, true, true);
                if object_seen {
                    self.make_known(WAN_POLYMORPH);
                }
            }
            MiscUse::PolymorphPotion => {
                self.report_quaffing(monster, item());
                self.monster_uses_up(monster, item());
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} suddenly mutates!"));
                }
                let form = self.form_for_self_polymorph(monster);
                self.change_shape(monster, form, true, false);
                if object_seen {
                    self.make_known(POT_POLYMORPH);
                }
            }
            MiscUse::PolymorphTrap(at) => self.monster_enters_polymorph_trap(monster, at),
            MiscUse::Bag => return self.monster_loots_container(monster, item(), seen),
            MiscUse::Bullwhip => self.monster_disarms_hero(monster, seen),
        }
        true
    }

    /// C: muse.c:use_misc(), for invisibility
    fn monster_turns_invisible(
        &mut self,
        monster: MonsterId,
        item: ObjectId,
        seen: bool,
        seen_place: bool,
        object_seen: bool,
    ) {
        let o = self.objects.get(item);
        let (kind, cursed) = (o.kind, o.cursed);
        if kind == WAN_MAKE_INVISIBLE {
            self.monster_zaps_wand(monster, item, true);
        } else {
            self.report_quaffing(monster, item);
        }
        // Format monster's name before altering its visibility.
        let name = self.monster_name(monster);
        self.make_monster_invisible(monster, cursed);
        let m = self.monsters.get(monster);
        let (x, y, invisible) = (m.position.x, m.position.y, m.invisible);
        if seen && invisible {
            // Was seen, now invisible.
            if self.can_spot_monster(monster) {
                let whose = crate::object::names::grammar::capitalized(
                    crate::object::names::grammar::possessive(&name),
                );
                let how = if self.hero.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.print_message(&format!("{whose} body takes on a {how} transparency."));
            } else {
                self.print_message(&format!("Suddenly you cannot see {name}."));
                if seen_place {
                    self.map_invisible(x, y);
                }
            }
            if object_seen {
                self.make_known(kind);
            }
        } else if seen {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} briefly seems to be transparent."));
        } else if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} suddenly appears!"));
        }
        if kind == POT_INVISIBILITY {
            if cursed {
                self.hero_senses_rouser(monster);
            }
            self.monster_uses_up(monster, item);
        }
    }

    /// Monster `monster` drank a cursed potion of invisibility, which makes the
    /// hero aware of it.
    /// C: muse.c:you_aggravate()
    fn hero_senses_rouser(&mut self, monster: MonsterId) {
        let whose = crate::object::names::grammar::possessive(&self.monster_name_never_it(monster));
        self.print_message(&format!(
            "For some reason, {whose} presence is known to you."
        ));
        self.clear_screen();
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.bring_into_view(x, y);
        self.show_monster_as_is(monster);
        self.display_self();
        let name = self.monster_name_never_it(monster);
        self.you_feel(&format!("aggravated at {name}."));
        let map = self.interface.windows.map;
        self.window.display_window(map, true);
        self.redraw_screen();
        if self.hero.unconscious(&self.context) {
            self.context.multi_turn = -1;
            self.context.loop_state.can_move_message =
                Some("Aggravated, you are jolted into full consciousness.".to_owned());
        }
        self.update_location(x, y);
        if !self.can_spot_monster(monster) {
            self.map_invisible(x, y);
        }
    }

    /// Monster `monster` takes things out of `container`; false if it gets
    /// nothing.
    /// C: muse.c:mloot_container()
    fn monster_loots_container(
        &mut self,
        monster: MonsterId,
        container: ObjectId,
        seen: bool,
    ) -> bool {
        let o = self.objects.get(container);
        if o.contents.is_none()
            || o.locked
            // Not safe to use a cursed bag of holding.
            || (is_magic_bag(o.kind) && o.cursed)
            || self.objects.is_schroedingers_box(container)
        {
            return false;
        }
        let count = match self.rng.below(10) {
            4..=6 => 2,
            7 | 8 => 3,
            9 => 4,
            _ => 1, // Case 0, 1, 2, 3.
        };
        let distance = self.monsters.monster_distance_to_hero(&self.hero, monster);
        let nearby = distance <= 7 * 7;
        // Chosen once, so that it stays the same for each item.
        let pronoun = if seen { self.monster_he(monster) } else { "" };
        let mut container_name = None;
        let mut took = false;
        for index in 0..count {
            let contents = self
                .objects
                .object_chain(self.objects.get(container).contents);
            if contents.is_empty() {
                break; // Might have removed all items.
            }
            let items = contents.len() as i32;
            // Nothing taken out.
            if self.rng.below(items + 1) == 0 {
                break;
            }
            let object = contents[self.rng.below(items) as usize];
            self.objects.get_mut(container).contents_known = false; // Hero's outdated.
            let from = match &container_name {
                Some(name) => String::clone(name),
                None => {
                    let name = if nearby {
                        self.object_name(container)
                    } else {
                        self.distant_name(container, Game::object_name)
                    };
                    container_name.insert(an(&name)).clone()
                }
            };
            // This was originally just 'can_carry(mon, xobj)'.
            self.extract_object(object);
            if self.monster_can_carry(monster, object) > 0 {
                if seen {
                    if distance > 2 {
                        // Not adjacent.
                        let name = self.monster_name_upper(monster);
                        self.message_no_repeat(&format!("{name} rummages through {from}."));
                    } else if index == 0 {
                        // Adjacent, first item.
                        let name = self.monster_name_upper(monster);
                        let what = self.full_object_name(object);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} removes {what} from {from}."),
                        );
                    } else {
                        // Adjacent, additional items.
                        let what = self.full_object_name(object);
                        let who = crate::object::names::grammar::capitalized(pronoun.to_owned());
                        self.print_message(&format!("{who} removes {what}."));
                    }
                }
                if self.objects.get(container).kind == ICE_BOX {
                    self.removed_from_icebox(object); // Resume rotting for corpse.
                }
                self.monster_pick_up(monster, object);
                took = true;
            } else {
                // Couldn't carry xobj separately so put back inside.
                let could_merge =
                    !std::mem::replace(&mut self.objects.get_mut(object).no_merge, true);
                let was_alone = self.objects.get(container).contents.is_none();
                let object = self.add_to_container(container, object);
                if could_merge {
                    self.objects.get_mut(object).no_merge = false;
                }
                let weight = self.objects.weight(&self.catalog, container) as u32;
                self.objects.get_mut(container).weight = weight;
                if was_alone {
                    break;
                }
            }
        }
        took
    }

    /// Whether monster `monster` would go for `object`, as something to use.
    /// C: muse.c:searches_for_item()
    pub(super) fn seeks_item(&self, monster: MonsterId, object: ObjectId) -> bool {
        let creature = Creature::Monster(monster);
        let m = self.monsters.get(monster);
        let t = &self.catalog.monster_types[m.species.index()];
        let o = self.objects.get(object);
        let kind = o.kind;
        // Don't let monsters interact with protected items on the floor.
        if o.location == crate::object::OBJ_FLOOR
            && o.position == (m.position)
            && self.is_scary_square(o.position.x, o.position.y, monster)
        {
            return false;
        }
        if t.is_animal() || t.mindless() || m.species == PM_GHOST {
            return false; // Don't loot bones piles.
        }
        let gazes = t.has_attack_type(AT_GAZE);
        match kind {
            WAN_MAKE_INVISIBLE | POT_INVISIBILITY => {
                return !m.invisible && !m.invisibility_blocked && !gazes;
            }
            WAN_SPEED_MONSTER | POT_SPEED => return m.speed != MFAST,
            _ => {}
        }
        let corpse_type = || &self.catalog.monster_types[o.corpse_species as usize];
        match o.class {
            WAND_CLASS => {
                o.special > 0
                    && match kind {
                        WAN_DIGGING => !t.is_floater(),
                        WAN_POLYMORPH => t.difficulty < 6,
                        WAN_STRIKING | WAN_UNDEAD_TURNING | WAN_TELEPORTATION
                        | WAN_CREATE_MONSTER => true,
                        _ => {
                            i32::from(self.catalog.object_types.types[kind.index()].direction)
                                == RAY
                        }
                    }
            }
            POTION_CLASS => {
                matches!(
                    kind,
                    POT_HEALING
                        | POT_EXTRA_HEALING
                        | POT_FULL_HEALING
                        | POT_POLYMORPH
                        | POT_GAIN_LEVEL
                        | POT_PARALYSIS
                        | POT_SLEEPING
                        | POT_ACID
                        | POT_CONFUSION
                ) || (kind == POT_BLINDNESS && !gazes)
            }
            SCROLL_CLASS => matches!(
                kind,
                SCR_TELEPORTATION | SCR_CREATE_MONSTER | SCR_EARTH | SCR_FIRE
            ),
            AMULET_CLASS => match kind {
                AMULET_OF_LIFE_SAVING => !(t.nonliving() || m.is_vampire_shapeshifter()),
                AMULET_OF_REFLECTION | AMULET_OF_GUARDING => true,
                _ => false,
            },
            TOOL_CLASS => match kind {
                PICK_AXE => t.needs_pick(),
                UNICORN_HORN => !o.cursed && !t.is_unicorn() && m.species != PM_KI_RIN,
                FROST_HORN | FIRE_HORN => o.special > 0 && self.can_blow(creature),
                _ if is_container(kind) && !(is_magic_bag(kind) && o.cursed) && !o.locked => true,
                EXPENSIVE_CAMERA => o.special > 0,
                _ => false,
            },
            FOOD_CLASS => match kind {
                CORPSE => {
                    (m.worn_mask.contains(W_ARMG) && corpse_type().touch_petrifies())
                        || (!self.resists_stoning(creature)
                            && self.cures_stoning(monster, object, false))
                }
                TIN => {
                    self.could_open_tin(monster)
                        && !self.resists_stoning(creature)
                        && self.cures_stoning(monster, object, true)
                }
                EGG if o.corpse_species >= i32::from(LOW_PM.0) => corpse_type().touch_petrifies(),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether monster `monster` reflects rays, and by what.
    /// C: muse.c:mon_reflects()
    /// C: artifact.c:arti_reflects()
    pub(crate) fn monster_reflection(
        &self,
        monster: MonsterId,
    ) -> Option<(&'static str, Option<ObjectTypeId>)> {
        let worn_kind = |mask| {
            self.monsters
                .which_armor(&self.objects, monster, mask)
                .map(|a| self.objects.get(a).kind)
        };
        let m = self.monsters.get(monster);
        if worn_kind(W_ARMS) == Some(SHIELD_OF_REFLECTION) {
            Some(("shield", Some(SHIELD_OF_REFLECTION)))
        } else if m.weapon.is_some_and(|w| {
            self.objects
                .has_special_ability(&self.catalog, w, SPFX_REFLECT)
        }) {
            // Due to wielded artifact weapon.
            Some(("weapon", None))
        } else if worn_kind(W_AMUL) == Some(AMULET_OF_REFLECTION) {
            Some(("amulet", Some(AMULET_OF_REFLECTION)))
        } else if matches!(
            worn_kind(W_ARM),
            Some(SILVER_DRAGON_SCALES | SILVER_DRAGON_SCALE_MAIL)
        ) {
            Some(("armor", None))
        } else if matches!(m.species, PM_SILVER_DRAGON | PM_CHROMATIC_DRAGON) {
            // Silver dragons only reflect when mature; babies do not.
            Some(("scales", None))
        } else {
            None
        }
    }

    /// Whether monster `monster` reflects rays.
    /// C: muse.c:mon_reflects()
    pub(crate) fn monster_reflects(&self, monster: MonsterId) -> bool {
        self.monster_reflection(monster).is_some()
    }

    /// Whether eating or drinking `object` keeps monster `monster` from
    /// turning to stone; tins count only if `can_open_tins`.
    /// C: muse.c:cures_stoning()
    fn cures_stoning(&self, monster: MonsterId, object: ObjectId, can_open_tins: bool) -> bool {
        let o = self.objects.get(object);
        match o.kind {
            POT_ACID => true,
            GLOB_OF_GREEN_SLIME => self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .slimeproof(),
            CORPSE | TIN if o.kind == CORPSE || can_open_tins => {
                // Corpse, or tin that mon can open; empty or special tins
                // don't.
                o.corpse_species != i32::from(NON_PM.0)
                    && (o.corpse_species == i32::from(PM_LIZARD.0)
                        || self.catalog.monster_types[o.corpse_species as usize].acidic())
            }
            _ => false,
        }
    }

    /// What monster `monster` carries that would keep it from turning to
    /// stone.
    /// C: muse.c:munstone()
    pub(crate) fn find_stoning_cure(&self, monster: MonsterId) -> Option<ObjectId> {
        let can_open_tins = self.could_open_tin(monster);
        self.objects
            .object_chain(self.monsters.get(monster).inventory)
            .into_iter()
            .find(|&o| self.cures_stoning(monster, o, can_open_tins))
    }

    /// Whether monster `monster` has something to open tins with.
    /// C: muse.c:mcould_eat_tin()
    fn could_open_tin(&self, monster: MonsterId) -> bool {
        // Monkeys who manage to steal tins can't open and eat them even if
        // they happen to also have the appropriate tool.
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_animal()
        {
            return false;
        }
        let m = self.monsters.get(monster);
        let welded = m
            .weapon
            .filter(|&w| self.objects.is_welded_to_monster(&self.catalog, w));
        // This is different from the player; tin opener or dagger doesn't have
        // to be wielded, and knife can be used instead of dagger.
        self.objects
            .object_chain(m.inventory)
            .into_iter()
            // If stuck with a cursed weapon, don't check rest of inventory.
            .filter(|&o| welded.is_none_or(|w| w == o))
            .any(|id| {
                let o = self.objects.get(id);
                o.kind == TIN_OPENER
                    || (o.class == WEAPON_CLASS
                        && matches!(
                            SkillKind(self.catalog.object_types.types[o.kind.index()].subtype),
                            P_DAGGER | P_KNIFE
                        ))
            })
    }

    /// Monster `monster` eats or drinks `object` as a cure, for `stoning` or
    /// for confusion.
    /// C: muse.c:mon_consume_unstone()
    pub(crate) fn monster_eats_cure(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        by_hero: bool,
        stoning: bool,
    ) {
        let creature = Creature::Monster(monster);
        let seen = self.can_see_monster(monster);
        let o = self.objects.get(object);
        let (kind, class, species) = (o.kind, o.class, o.corpse_species);
        let tinned = kind == TIN;
        let food = kind == CORPSE || tinned;
        let acid =
            kind == POT_ACID || (food && self.catalog.monster_types[species as usize].acidic());
        let lizard = food && species == i32::from(PM_LIZARD.0);
        let nutrition = if food {
            self.pet_nutrition(monster, object) // Also sets meating.
        } else {
            0
        };
        // Give a "<mon> is slowing down" message and also remove intrinsic
        // speed (comparable to similar effect on the hero).
        if stoning {
            self.monster_adjust_speed(monster, -3);
        }
        if seen {
            let quantity = std::mem::replace(&mut self.objects.get_mut(object).quantity, 1);
            let name = self.monster_name_upper(monster);
            let verb = if class == POTION_CLASS {
                "quaffs"
            } else if tinned {
                "opens and eats the contents of"
            } else {
                "eats"
            };
            let what = self.distant_name(object, Game::full_object_name);
            self.print_monster_message(Some(monster), &format!("{name} {verb} {what}."));
            self.objects.get_mut(object).quantity = quantity;
        } else if !self.hero.deaf() {
            self.you_hear(if class == POTION_CLASS {
                "drinking."
            } else {
                "chewing."
            });
        }
        self.monster_uses_up(monster, object);
        // Obj is now gone.
        if acid && !tinned && !self.resists_acid(creature) {
            let damage = self.rng.roll(15);
            self.monsters.get_mut(monster).hit_points -= damage;
            let name = self.monster_name_upper(monster);
            if seen {
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} has a very bad case of stomach acid."),
                );
            }
            if self.monsters.get(monster).is_dead() {
                self.print_monster_message(Some(monster), &format!("{name} dies!"));
                if by_hero {
                    // Hero gets credit (experience) and blame (possible loss
                    // of alignment and luck) for killing mon but does not
                    // break pacifism.
                    self.hero_kills_monster(
                        monster,
                        crate::monster::death::XKILL_NOMSG | crate::monster::death::XKILL_NOCONDUCT,
                    );
                } else {
                    self.kill_monster(monster);
                }
                return;
            }
        }
        if stoning && seen {
            if self.hero.hallucination() {
                let name = self.monster_name(monster);
                self.print_message(&format!(
                    "What a pity - {name} just ruined a future piece of art!"
                ));
            } else {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} seems limber!"));
            }
        }
        let m = self.monsters.get_mut(monster);
        if lizard && (m.confused || m.stunned) {
            m.confused = false;
            m.stunned = false;
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if seen && !t.is_bat() && t.index != i32::from(PM_STALKER.0) {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} seems steadier now."));
            }
        }
        let moves = self.clock.moves;
        if nutrition > 0
            && let Some(memory) = self.monsters.tame_pet_memory_mut(monster)
        {
            memory.hungry_time = memory.hungry_time.max(moves) + i64::from(nutrition);
            self.monsters.get_mut(monster).confused = false;
        }
        // Use up monster's next move.
        let m = self.monsters.get_mut(monster);
        m.movement -= crate::game_loop::NORMAL_SPEED as i16;
        m.last_move = moves;
    }

    /// Gives free object `object` to monster `monster`; true if it merged into a
    /// stack (and `object` is gone).
    /// C: steal.c:mpickobj()
    pub(crate) fn monster_pick_up(
        &mut self,
        monster: crate::game::MonsterId,
        object: crate::game::ObjectId,
    ) -> bool {
        // The throwing code shouldn't continue to track and place it.
        if self.context.loop_state.thrown_object == Some(object) {
            self.context.loop_state.thrown_object = None;
        }
        // An unpaid item can be on the floor; if a monster picks it up, take
        // it off the shop bill.
        let o = self.objects.get(object);
        if (o.unpaid || self.objects.count_unpaid(o.contents) != 0)
            && let Some(shopkeeper) = self.owner_of(object, o.position.x, o.position.y)
        {
            self.take_off_bill(object, shopkeeper);
        }
        // Don't want hidden light source inside the monster.
        let snuffs = self.objects.get(object).lit
            && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .has_attack_type(AT_ENGL);
        if snuffs && self.hero.is_engulfed_by(monster) && !self.hero.blind() {
            let name = self.the_object_with_verb(object, Some("go"));
            self.print_message(&format!("{name} out."));
        }
        // For a hero-owned object on a shop's floor, the monster is taking
        // possession, and if it's eventually dropped in a shop, the shopkeeper
        // will claim it.
        self.objects.get_mut(object).no_charge = false;
        // Some object handling is only done if the monster isn't a pet.
        if self.monster(monster).tameness == 0 {
            // If the monster is unseen, some info the hero knows about this
            // object becomes lost.
            if !self.can_see_monster(monster) && self.hero.stuck_to != Some(monster) {
                self.objects.unknow_object(&self.catalog, object);
            }
            let o = self.objects.get_mut(object);
            if o.how_lost == LOST_THROWN {
                o.how_lost = LOST_STOLEN;
            } else if o.how_lost == LOST_DROPPED {
                o.how_lost = 0;
            }
        }
        self.carry_object_effects(object);
        let merged = self.add_to_monster_inventory(monster, object);
        // This waits until the object is in the monster's inventory.
        if snuffs {
            let m = self.monster(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.snuff_light_source(Coord { x, y });
        }
        merged
    }

    /// A random defensive item for monster `monster`, or 0.
    /// C: muse.c:rnd_defensive_item()
    pub(super) fn random_defensive_item(
        &mut self,
        monster: crate::game::MonsterId,
    ) -> ObjectTypeId {
        let monster_type = self.monsters.monster_type_of(&self.catalog, monster);
        let difficulty =
            i32::from(self.catalog.monster_types[monster_type.index as usize].difficulty);
        if !monster_uses_items(&monster_type) {
            return ObjectTypeId(0);
        }
        let mut tries = 0;
        loop {
            let roll = self.rng.below(
                8 + i32::from(difficulty > 3)
                    + i32::from(difficulty > 6)
                    + i32::from(difficulty > 8),
            );
            match roll {
                6 | 9 => {
                    if self.no_teleport_level(monster) && {
                        tries += 1;
                        tries < 2
                    } {
                        continue;
                    }
                    if self.rng.below(3) == 0 {
                        return WAN_TELEPORTATION;
                    }
                    return SCR_TELEPORTATION;
                }
                0 | 1 => return SCR_TELEPORTATION,
                8 | 10 => {
                    if self.rng.below(3) == 0 {
                        return WAN_CREATE_MONSTER;
                    }
                    return SCR_CREATE_MONSTER;
                }
                2 => return SCR_CREATE_MONSTER,
                3 => return POT_HEALING,
                4 => return POT_EXTRA_HEALING,
                5 => {
                    return if monster_type.index != i32::from(PM_PESTILENCE.0) {
                        POT_FULL_HEALING
                    } else {
                        POT_SICKNESS
                    };
                }
                7 => {
                    if self.topology.in_sokoban(self.hero.level) && self.rng.below(4) != 0 {
                        continue;
                    }
                    let m = self.monster(monster);
                    if monster_type.is_floater() || m.is_shopkeeper || m.is_guard || m.is_priest {
                        return ObjectTypeId(0);
                    }
                    return WAN_DIGGING;
                }
                _ => return ObjectTypeId(0),
            }
        }
    }

    /// A random miscellaneous item for monster `monster`, or 0.
    /// C: muse.c:rnd_misc_item()
    pub(super) fn random_misc_item(&mut self, monster: crate::game::MonsterId) -> ObjectTypeId {
        let monster_type = self.monsters.monster_type_of(&self.catalog, monster);
        let difficulty =
            i32::from(self.catalog.monster_types[monster_type.index as usize].difficulty);
        if !monster_uses_items(&monster_type) {
            return ObjectTypeId(0);
        }
        if difficulty < 6 && self.rng.below(30) == 0 {
            return if self.rng.below(6) != 0 {
                POT_POLYMORPH
            } else {
                WAN_POLYMORPH
            };
        }
        let m = self.monster(monster);
        let vampshifter = matches!(
            m.shapeshifter_species,
            PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER
        );
        let (is_guard, peaceful) = (m.is_guard, m.peaceful);
        if self.rng.below(40) == 0 && !monster_type.nonliving() && !vampshifter {
            return AMULET_OF_LIFE_SAVING;
        }
        let see_invisible = self.hero.has_property(SEE_INVIS);
        match self.rng.below(3) {
            0 => {
                if is_guard {
                    return ObjectTypeId(0);
                }
                if self.rng.below(6) != 0 {
                    POT_SPEED
                } else {
                    WAN_SPEED_MONSTER
                }
            }
            1 => {
                if peaceful && !see_invisible {
                    return ObjectTypeId(0);
                }
                if self.rng.below(6) != 0 {
                    POT_INVISIBILITY
                } else {
                    WAN_MAKE_INVISIBLE
                }
            }
            2 => POT_GAIN_LEVEL,
            _ => ObjectTypeId(0),
        }
    }

    /// A random offensive item for monster `monster`, or 0.
    /// C: muse.c:rnd_offensive_item()
    pub(super) fn random_offensive_item(
        &mut self,
        monster: crate::game::MonsterId,
    ) -> ObjectTypeId {
        let monster_type = self.monsters.monster_type_of(&self.catalog, monster);
        let difficulty =
            i32::from(self.catalog.monster_types[monster_type.index as usize].difficulty);
        if !monster_uses_items(&monster_type) {
            return ObjectTypeId(0);
        }
        if difficulty > 7 && self.rng.below(35) == 0 {
            return WAN_DEATH;
        }
        match self
            .rng
            .below(9 - i32::from(difficulty < 4) + 4 * i32::from(difficulty > 6))
        {
            0 => {
                let helmet = self.monsters.which_armor(&self.objects, monster, W_ARMH);
                if self.objects.hard_helmet(&self.catalog, helmet)
                    || monster_type.amorphous()
                    || monster_type.passes_walls()
                    || monster_type.noncorporeal()
                    || monster_type.unsolid()
                {
                    SCR_EARTH
                } else {
                    WAN_STRIKING
                }
            }
            1 => WAN_STRIKING,
            2 => POT_ACID,
            3 => POT_CONFUSION,
            4 => POT_BLINDNESS,
            5 => POT_SLEEPING,
            6 => POT_PARALYSIS,
            7 | 8 => WAN_MAGIC_MISSILE,
            9 => WAN_SLEEP,
            10 => WAN_FIRE,
            11 => WAN_COLD,
            12 => WAN_LIGHTNING,
            _ => ObjectTypeId(0),
        }
    }

    /// Drops what monster `monster` carries that must not be lost: the Amulet,
    /// the invocation items, Rider corpses and the hero's quest artifact.
    /// C: steal.c:mdrop_special_objs()
    pub(crate) fn monster_drop_special_objects(&mut self, monster: MonsterId) {
        let inventory = self.monsters.get(monster).inventory;
        for object in self.objects.object_chain(inventory) {
            let quest_artifact = {
                let a = self.objects.get(object).artifact;
                a != 0 && ArtifactNumber(i16::from(a)) == self.hero_extras.role.quest_artifact
            };
            if self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
                || quest_artifact
            {
                if self.monsters.get(monster).position.x != 0 {
                    self.monster_drops(monster, object, false);
                } else {
                    // A migrating monster is not on the map.
                    self.extract_from_monster_inventory(monster, object, true);
                    self.relocate_object(object);
                }
            }
        }
    }
}

impl MonsterStore {
    /// Whether monsters like `monster` get past boulders.
    fn ignores_boulders(&self, catalog: &Catalog, monster: MonsterId) -> bool {
        let t = self.monster_type_of(catalog, monster);
        t.is_very_small() || t.throws_rocks() || t.passes_walls()
    }

    /// Whether monster `monster` has an attack from afar that the hero has not
    /// been seen to resist.
    /// C: mhitu.c:ranged_attk_available()
    /// C: mondata.c:get_atkdam_type()
    /// C: mhitu.c:mon_avoiding_this_attack()
    pub(super) fn ranged_attack_available(
        &self,
        catalog: &Catalog,
        rng: &mut GameRng,
        monster: MonsterId,
    ) -> bool {
        const RANDOM_BREATHS: [DamageType; 8] = [
            AD_MAGM, AD_FIRE, AD_COLD, AD_SLEE, AD_DISN, AD_ELEC, AD_DRST, AD_ACID,
        ];
        let attacks = self.monster_type_of(catalog, monster).attacks;
        let seen = self.get(monster).seen_resistances;
        attacks[..NATTK].iter().any(|attack| {
            if !matches!(attack.kind, AT_SPIT | AT_BREA | AT_MAGC | AT_GAZE) {
                return false;
            }
            let mut damage_type = attack.damage_type;
            if damage_type == AD_RBRE {
                damage_type = RANDOM_BREATHS[rng.below(8) as usize];
            }
            seen & crate::monster::monster_type::damage_type_seen_resistance(damage_type) == 0
        })
    }

    /// Whether a friend stands behind the hero's way out: the hero is in a
    /// doorway or corridor as seen from monster `monster`.
    /// C: muse.c:hero_behind_chokepoint()
    fn hero_behind_chokepoint(&self, level: &Level, monster: MonsterId) -> bool {
        let m = self.get(monster);
        let dx = sign_of(i32::from(m.position.x - m.believed_hero_position.x)) as i16;
        let dy = sign_of(i32::from(m.position.y - m.believed_hero_position.y)) as i16;
        let (x, y) = (
            m.believed_hero_position.x + dx,
            m.believed_hero_position.y + dy,
        );
        // To the left and right, a quarter turn from the direction.
        [(dy, -dx), (-dy, dx)].into_iter().all(|(step_x, step_y)| {
            !is_on_map(x + step_x, y + step_y) || !level.accessible(x + step_x, y + step_y)
        })
    }

    /// Whether hostile monster `monster` has another next to it.
    /// C: muse.c:mon_has_friends()
    fn has_hostile_neighbor(&self, level: &Level, monster: MonsterId) -> bool {
        let m = self.get(monster);
        if m.tameness != 0 || m.peaceful {
            return false;
        }
        (m.position.x - 1..=m.position.x + 1).any(|x| {
            (m.position.y - 1..=m.position.y + 1).any(|y| {
                is_on_map(x, y)
                    && level.monster_at_position(x, y).is_some_and(|other| {
                        let o = self.get(other);
                        other != monster && o.tameness == 0 && !o.peaceful
                    })
            })
        })
    }

    /// The best healing potion that monster `monster` carries.
    /// C: muse.c:m_use_healing()
    fn find_healing_potion(
        &self,
        objects: &ObjectStore,
        monster: MonsterId,
    ) -> Option<(Defense, Option<ObjectId>)> {
        [
            (POT_FULL_HEALING, Defense::FullHealing),
            (POT_EXTRA_HEALING, Defense::ExtraHealing),
            (POT_HEALING, Defense::Healing),
        ]
        .into_iter()
        .find_map(|(kind, use_)| {
            self.monster_carries(objects, monster, kind)
                .map(|o| (use_, Some(o)))
        })
    }
}

impl ObjectStore {
    /// Whether `object`'s appearance is `description`.
    /// C: o_init.c:objdescr_is()
    pub(crate) fn looks_like(
        &self,
        catalog: &Catalog,
        object: ObjectId,
        description: &str,
    ) -> bool {
        catalog
            .object_types
            .description(self.get(object).kind.index())
            == Some(description)
    }
}

impl MonsterStore {
    /// Monster `monster` can't move for `turns` turns.
    /// C: mhitm.c:paralyze_monst()
    pub(crate) fn paralyze_monster(&mut self, monster: MonsterId, turns: i32) {
        let m = self.get_mut(monster);
        m.can_move = false;
        m.frozen_timeout = turns.min(127) as _;
        m.timed_sleep = false;
        m.eating_timeout = 0; // Terminate any meal-in-progress.
        m.strategy &= !(STRAT_WAITFORU);
    }
}

impl Level {
    /// Whether (`x`, `y`) stops what is thrown or shot.
    /// C: mthrowu.c:blocking_terrain()
    pub(crate) fn blocks_missiles(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return true;
        }
        let terrain = self.terrain_at(x, y);
        terrain.is_obstructed()
            || self.closed_door(x, y)
            || self.is_water_wall(x, y)
            || terrain == Terrain::LavaWall
    }
}

/// Grid bugs don't move diagonally.
/// C macro: hack.h:NODIAG()
fn cannot_go_diagonally(species: Species) -> bool {
    species == PM_GRID_BUG
}

impl Hero {
    /// The level below the hero's.
    pub(crate) fn level_below(&self) -> crate::dungeon::LevelAddress {
        crate::dungeon::LevelAddress {
            dungeon: self.level.dungeon,
            level: self.level.level + 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_grid_bugs_avoid_diagonals() {
        assert!(cannot_go_diagonally(PM_GRID_BUG));
        assert!(!cannot_go_diagonally(PM_JACKAL));
    }
}

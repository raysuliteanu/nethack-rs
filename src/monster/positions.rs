// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mon.c, steed.c and track.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Kevin Hugo, 1998-1999.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Where a monster can step (`mon.c`'s `mfndpos()`), and what it may do to
//! get there.
//!
//! C: mon.c
//! C: steed.c

use crate::dungeon::level::{COLNO, D_BROKEN, D_CLOSED, D_LOCKED, Level, ROWNO, RoomKind, Terrain};
use crate::game::{Game, HeroExtras, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::traits::Creature;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

// In the context of typing C's bit-mask families without changing any value,
// facing fields that C fills with unnamed or foreign bits (I_SPECIAL, MIGR
// values, damaged saves), we decided for the `bitflags` 2 crate with
// `const _ = !0` in every type and `from_bits_retain` at every boundary, and
// neglected hand-written newtypes, to achieve set operations and `const`
// construction without a macro of our own, accepting a direct dependency
// (already in the lockfile) and a table generator that cannot print the types
// with `{:?}`.
bitflags::bitflags! {
    /// What a monster may do to reach a position, and what it would have to
    /// do: the flags for [`Game::find_monster_positions`] and the `info` of
    /// each position it returns.
    /// C: mfndpos() flag and info[]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(crate) struct StepPermissions: i64 {
        const _ = !0;
    }
}

/// Pretend that squares with monsters on them are empty.
/// C: IGNORE_MONSTERS
pub(super) const IGNORE_MONSTERS: StepPermissions = StepPermissions::from_bits_retain(0x0000_0800);
/// C: ALLOW_MDISP
pub(super) const ALLOW_MDISP: StepPermissions = StepPermissions::from_bits_retain(0x0000_1000);
pub(super) const ALLOW_TRAPS: StepPermissions = StepPermissions::from_bits_retain(0x0002_0000);
pub(super) const ALLOW_U: StepPermissions = StepPermissions::from_bits_retain(0x0004_0000);
pub(super) const ALLOW_M: StepPermissions = StepPermissions::from_bits_retain(0x0008_0000);
const ALLOW_TM: StepPermissions = StepPermissions::from_bits_retain(0x0010_0000);
const ALLOW_ALL: StepPermissions = ALLOW_U.union(ALLOW_M).union(ALLOW_TM).union(ALLOW_TRAPS);
pub(super) const NOTONL: StepPermissions = StepPermissions::from_bits_retain(0x0020_0000);
const OPENDOOR: StepPermissions = StepPermissions::from_bits_retain(0x0040_0000);
const UNLOCKDOOR: StepPermissions = StepPermissions::from_bits_retain(0x0080_0000);
const BUSTDOOR: StepPermissions = StepPermissions::from_bits_retain(0x0100_0000);
pub(super) const ALLOW_ROCK: StepPermissions = StepPermissions::from_bits_retain(0x0200_0000);
const ALLOW_WALL: StepPermissions = StepPermissions::from_bits_retain(0x0400_0000);
const ALLOW_DIG: StepPermissions = StepPermissions::from_bits_retain(0x0800_0000);
const ALLOW_BARS: StepPermissions = StepPermissions::from_bits_retain(0x1000_0000);
const ALLOW_SANCT: StepPermissions = StepPermissions::from_bits_retain(0x2000_0000);
const ALLOW_SSM: StepPermissions = StepPermissions::from_bits_retain(0x4000_0000);
const NOGARLIC: StepPermissions = StepPermissions::from_bits_retain(0x8000_0000);

/// A position a monster can step to, and what that takes (`ALLOW_*`).
/// C: struct mfndposdata, one entry of `poss` and `info`
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MonsterPosition {
    /// C: poss
    pub(crate) at: Coord,
    pub(crate) info: StepPermissions,
}

/// How poison gas affects a creature.
/// C: M_POISONGAS_BAD
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PoisonGasEffect {
    Bad,
    Minor,
    None,
}

impl Game {
    /// How poison gas affects creature `creature`.
    /// C: mon.c:m_poisongas_ok()
    pub(crate) fn poison_gas_effect(&self, creature: Creature) -> PoisonGasEffect {
        let t = self.creature_type(creature);
        let vampire = match creature {
            Creature::Hero => self.hero.is_shifted_vampire(&self.catalog),
            Creature::Monster(m) => self.monsters.get(m).is_vampire_shapeshifter(),
        };
        if t.nonliving() || vampire || t.breathless() || t.immune_poison_gas() {
            return PoisonGasEffect::None;
        }
        let (x, y) = self.monsters.creature_position(&self.hero, creature);
        let water_level = self.topology.is_named(self.hero.level, "water");
        if (t.symbol == S_EEL || water_level) && self.is_pool(x, y) {
            return PoisonGasEffect::None;
        }
        if t.attack_for_damage_type(AT_BREA, Some(AD_DRST)).is_some()
            || t.attack_for_damage_type(AT_BREA, Some(AD_RBRE)).is_some()
        {
            return PoisonGasEffect::None;
        }
        if creature.is_hero()
            && (self.hero.invulnerable || self.hero.breathless(&self.catalog) || self.underwater())
        {
            return PoisonGasEffect::None;
        }
        let resists = match creature {
            Creature::Hero => self.hero.has_property(POISON_RES),
            Creature::Monster(_) => self.resists_poison(creature),
        };
        if resists {
            PoisonGasEffect::Minor
        } else {
            PoisonGasEffect::Bad
        }
    }

    /// What monster `monster` is able and willing to do to reach a position
    /// (`ALLOW_*` and the like).
    /// C: mon.c:mon_allowflags()
    pub(super) fn monster_allow_flags(&mut self, monster: MonsterId) -> StepPermissions {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let can_open = !(t.has_no_hands() || t.is_very_small());
        let can_unlock = (can_open && self.monsters.monster_has_key(&self.objects, monster, true))
            || m.is_wizard
            || t.is_rider();
        let rogue_level = self.topology.is_named(self.hero.level, "rogue");
        let mut can_tunnel = t.tunnels() && !rogue_level;
        if can_tunnel
            && t.needs_pick()
            && (!m.peaceful || self.hero.conflict())
            && nethack_data::support::util::distance_squared(m.position, m.believed_hero_position)
                <= 8
        {
            // It needs its hands for a weapon.
            can_tunnel = false;
        }
        let mut flags = if m.tameness != 0 {
            ALLOW_M | ALLOW_TRAPS | ALLOW_SANCT | ALLOW_SSM
        } else if m.peaceful {
            ALLOW_SANCT | ALLOW_SSM
        } else {
            ALLOW_U
        };
        if self.hero.conflict() && !self.resists_conflict(monster) {
            flags |= ALLOW_U;
        }
        if m.is_shopkeeper {
            flags |= ALLOW_SSM;
        }
        if m.is_priest {
            flags |= ALLOW_SSM | ALLOW_SANCT;
        }
        if t.passes_walls() {
            flags |= ALLOW_ROCK | ALLOW_WALL;
        }
        if t.throws_rocks() || self.monsters.can_break_boulder(&self.catalog, monster) {
            flags |= ALLOW_ROCK;
        }
        if can_tunnel {
            flags |= ALLOW_DIG;
        }
        if t.is_giant() {
            flags |= BUSTDOOR;
        }
        if can_open {
            flags |= OPENDOOR;
        }
        if can_unlock {
            flags |= UNLOCKDOOR;
        }
        let hero_type = self.creature_type(Creature::Hero);
        if t.passes_bars()
            && (self.hero.stuck_to != Some(monster)
                || hero_type.unsolid()
                || hero_type.is_very_small())
        {
            flags |= ALLOW_BARS;
        }
        if t.is_minion() || t.is_rider() {
            flags |= ALLOW_SANCT;
        }
        // Unicorns may not be able to avoid this.
        if t.is_unicorn() && !self.no_teleport_level(monster) {
            flags |= NOTONL;
        }
        if t.is_human() || m.species == PM_MINOTAUR {
            flags |= ALLOW_SSM;
        }
        if (t.is_undead() && t.symbol != S_GHOST) || m.is_vampire_shapeshifter() {
            flags |= NOGARLIC;
        }
        flags
    }

    /// Whether the gas of a poison cloud shows at (`x`, `y`).
    fn poison_cloud_at(&self, x: i16, y: i16) -> bool {
        self.level.visible_region_at(x, y).is_some_and(|region| {
            self.level.regions[region].glyph
                == self.topology.map_symbol_glyph(&self.hero, S_poisoncloud)
        })
    }

    /// The positions next to monster `monster` that it can move to, given
    /// what `flags` allow, in C's order (by column, then row).
    /// C: mon.c:mfndpos()
    pub(super) fn find_monster_positions(
        &mut self,
        monster: MonsterId,
        flags: StepPermissions,
    ) -> Vec<MonsterPosition> {
        let mut flags = flags;
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let (x, y) = (m.position.x, m.position.y);
        let terrain_here = self.level.terrain_at(x, y);
        let flags_here = self.level.cell(Coord { x, y }).map_or(0, |c| c.door_flags);
        let rogue_level = self.topology.is_named(self.hero.level, "rogue");
        let no_diagonal = cannot_move_diagonally(m.species);
        let mut want_pool = t.symbol == S_EEL;
        let in_air = self.monster_in_air(&m);
        let water_level = self.topology.is_named(self.hero.level, "water");
        let pool_ok = (!water_level && in_air) || (t.is_swimmer() && !want_pool);
        // The floating eye is the only floater that avoids lava.
        let lava_ok = (in_air || t.likes_lava()) && m.species != PM_FLOATING_EYE;
        let mut through_door = flags.intersects(ALLOW_WALL | BUSTDOOR);
        let gas_ok = self.poison_gas_effect(Creature::Monster(monster)) == PoisonGasEffect::None;
        let in_gas = self.poison_cloud_at(x, y);
        let (mut rock_ok, mut tree_ok) = (false, false);
        if flags.contains(ALLOW_DIG) {
            let kind = |o: ObjectId| self.objects.get(o).kind;
            if !t.needs_pick() {
                (rock_ok, tree_ok) = (true, true);
            } else if let Some(w) = m
                .weapon
                .filter(|&w| self.objects.get(w).cursed && m.weapon_check == 0)
            {
                // It cannot change to another tool.
                rock_ok = matches!(kind(w), PICK_AXE | DWARVISH_MATTOCK);
                tree_ok = matches!(kind(w), AXE | BATTLE_AXE);
            } else {
                let shield = self
                    .monsters
                    .which_armor(&self.objects, monster, W_ARMS)
                    .is_some();
                let has = |object_type| {
                    self.monsters
                        .monster_carries(&self.objects, monster, object_type)
                        .is_some()
                };
                rock_ok = has(PICK_AXE) || (has(DWARVISH_MATTOCK) && !shield);
                tree_ok = has(AXE) || (has(BATTLE_AXE) && !shield);
            }
            if rock_ok || tree_ok {
                through_door = true;
            }
        }
        let flows_under_doors =
            (t.amorphous() || self.can_turn_to_fog(monster)) && !self.hero.is_engulfed_by(monster);
        let sees_hero = m.can_see && (!self.hero.invisible() || t.perceives());
        let mut positions = Vec::new();
        loop {
            // A eel that finds no water tries again without wanting any.
            if m.confused {
                flags |= ALLOW_ALL;
                flags &= !NOTONL;
            }
            if !m.can_see {
                flags |= ALLOW_SSM;
            }
            let max_x = (x + 1).min(COLNO as i16 - 1);
            let max_y = (y + 1).min(ROWNO as i16 - 1);
            for next_x in (x - 1).max(1)..=max_x {
                for next_y in (y - 1).max(0)..=max_y {
                    if (next_x, next_y) == (x, y) {
                        continue;
                    }
                    let terrain = self.level.terrain_at(next_x, next_y);
                    let cell_flags = self
                        .level
                        .cell(Coord {
                            x: next_x,
                            y: next_y,
                        })
                        .map_or(0, |c| c.door_flags);
                    let can_dig = if self.level.is_tree(terrain) {
                        tree_ok
                    } else {
                        rock_ok
                    };
                    if terrain.is_obstructed()
                        && !(flags.contains(ALLOW_WALL) && self.level.may_pass_wall(next_x, next_y))
                        && !(can_dig && self.level.may_dig(next_x, next_y))
                    {
                        continue;
                    }
                    // Intelligent peacefuls avoid digging into shops and
                    // temples from outside.
                    if terrain.is_obstructed()
                        && rock_ok
                        && !t.mindless()
                        && (m.peaceful || m.tameness != 0)
                        && self.level.in_shop_or_temple(next_x, next_y)
                        && !self.level.in_shop_or_temple(x, y)
                    {
                        continue;
                    }
                    if terrain == Terrain::Water && !t.is_swimmer() {
                        continue;
                    }
                    if terrain == Terrain::IronBars
                        && (!flags.contains(ALLOW_BARS)
                            || (cell_flags & crate::dungeon::level::W_NONDIGGABLE != 0
                                && (t.has_damage_type(AD_RUST) || t.has_damage_type(AD_CORR))))
                    {
                        continue;
                    }
                    if terrain == Terrain::Door
                        && !flows_under_doors
                        && ((cell_flags & D_CLOSED != 0 && !flags.contains(OPENDOOR))
                            || (cell_flags & D_LOCKED != 0 && !flags.contains(UNLOCKDOOR)))
                        && !through_door
                    {
                        continue;
                    }
                    // Avoid poison gas unless already in it.
                    if !gas_ok && !in_gas && self.poison_cloud_at(next_x, next_y) {
                        continue;
                    }
                    let diagonal = next_x != x && next_y != y;
                    if diagonal
                        && (no_diagonal
                            || (terrain_here == Terrain::Door && flags_here & !D_BROKEN != 0)
                            || (terrain == Terrain::Door && cell_flags & !D_BROKEN != 0)
                            || ((terrain_here == Terrain::Door || terrain == Terrain::Door)
                                && rogue_level)
                            // A long worm cannot squeeze between its own or
                            // another's segments.
                            || (self.level.monster_at_position(x, next_y).is_some()
                                && self.level.monster_at_position(next_x, y).is_some()
                                && self.level.worm_crosses(&self.monsters, x, y, next_x, next_y)
                                && self.level.monster_at_position(next_x, next_y).is_none()
                                && !self.hero.is_at(next_x, next_y)))
                    {
                        continue;
                    }
                    if (!lava_ok || !flags.contains(ALLOW_WALL)) && terrain == Terrain::LavaWall {
                        continue;
                    }
                    if !((pool_ok || self.is_pool(next_x, next_y) == want_pool)
                        && (lava_ok || !self.level.is_lava(next_x, next_y)))
                    {
                        continue;
                    }
                    if let Some(info) =
                        self.position_info(monster, &mut flags, next_x, next_y, sees_hero)
                    {
                        positions.push(MonsterPosition {
                            at: Coord {
                                x: next_x,
                                y: next_y,
                            },
                            info,
                        });
                    }
                }
            }
            if positions.is_empty() && want_pool && !self.is_pool(x, y) {
                want_pool = false;
                continue;
            }
            return positions;
        }
    }

    /// What it takes monster `monster` to step to (`next_x`, `next_y`), whose terrain
    /// it can enter, or `None` if `flags` do not allow it.
    /// C: mon.c:mfndpos()
    /// C: mon.c:monlineu()
    fn position_info(
        &mut self,
        monster: MonsterId,
        flags: &mut StepPermissions,
        next_x: i16,
        next_y: i16,
        sees_hero: bool,
    ) -> Option<StepPermissions> {
        let m = self.monsters.get(monster).clone();
        let (x, y) = (m.position.x, m.position.y);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let objects_here =
            self.level.objects_at[next_x as usize * ROWNO + next_y as usize].is_some();
        let mut info = StepPermissions::empty();
        // A displaced image stands where the monster thinks the hero is.
        let believed_here = m.believed_hero_position
            == (Coord {
                x: next_x,
                y: next_y,
            });
        let (scary_x, scary_y) = if self.hero.displaced() && sees_hero && believed_here {
            (hero_x, hero_y)
        } else {
            (next_x, next_y)
        };
        if self.is_scary_square(scary_x, scary_y, monster) {
            if !flags.contains(ALLOW_SSM) {
                return None;
            }
            info |= ALLOW_SSM;
        }
        if self.hero.is_at(next_x, next_y) || believed_here {
            if self.hero.is_at(next_x, next_y) {
                // If it's right next to the hero, it has noticed.
                let m = self.monsters.get_mut(monster);
                m.believed_hero_position = Coord {
                    x: hero_x,
                    y: hero_y,
                };
            }
            if !flags.contains(ALLOW_U) {
                return None;
            }
            info |= ALLOW_U;
        } else {
            if let Some(other) = self
                .level
                .monster_at_position(next_x, next_y)
                .filter(|_| !flags.contains(IGNORE_MONSTERS))
            {
                let with_aggression = *flags | self.monster_aggression(monster, other);
                if with_aggression.contains(ALLOW_M) {
                    info |= ALLOW_M;
                    if self.monsters.get(other).tameness != 0 {
                        if !with_aggression.contains(ALLOW_TM) {
                            return None;
                        }
                        info |= ALLOW_TM;
                    }
                } else {
                    *flags &= !ALLOW_MDISP;
                    let displaces = *flags | self.monster_displacement(monster, other);
                    if !displaces.contains(ALLOW_MDISP) {
                        return None;
                    }
                    info |= ALLOW_MDISP;
                }
            }
            // Note: ALLOW_SANCT only prevents movement, not attack, into a
            // temple.
            if self.level.has_temple
                && self.level.first_room_at(next_x, next_y, RoomKind::Temple) != 0
                && self.level.first_room_at(x, y, RoomKind::Temple) == 0
                && self.in_hero_sanctuary(next_x, next_y)
            {
                if !flags.contains(ALLOW_SANCT) {
                    return None;
                }
                info |= ALLOW_SANCT;
            }
        }
        if objects_here
            && self
                .level
                .object_kind_at(&self.objects, CLOVE_OF_GARLIC, next_x, next_y)
        {
            if flags.contains(NOGARLIC) {
                return None;
            }
            info |= NOGARLIC;
        }
        if objects_here
            && self
                .level
                .object_kind_at(&self.objects, BOULDER, next_x, next_y)
        {
            if !flags.contains(ALLOW_ROCK) {
                return None;
            }
            info |= ALLOW_ROCK;
        }
        let m = self.monsters.get(monster);
        if sees_hero
            && nethack_data::support::util::shares_line(
                next_x,
                next_y,
                m.believed_hero_position.x,
                m.believed_hero_position.y,
            )
        {
            if flags.contains(NOTONL) {
                return None;
            }
            info |= NOTONL;
        }
        // Check for diagonal tight squeeze.
        if next_x != x
            && next_y != y
            && self.bad_rock(m.species, x, next_y)
            && self.bad_rock(m.species, next_x, y)
            && self.monster_cant_squeeze_through(monster)
        {
            return None;
        }
        // The monster avoids a particular type of trap if it's familiar
        // with the trap type; pets get ALLOW_TRAPS and must be careful.
        if let Some(trap) = self.level.trap_at(Coord {
            x: next_x,
            y: next_y,
        }) {
            if self.level.is_fixed_teleport_trap(trap)
                && self.hero_extras.trail_crosses(Coord {
                    x: next_x,
                    y: next_y,
                })
            {
                info |= ALLOW_TRAPS;
            } else if !self.trap_is_harmless(monster, trap) {
                let kind = i32::from(self.level.traps[trap].kind);
                if !flags.contains(ALLOW_TRAPS) && m.monster_knows_traps(kind) {
                    return None;
                }
                info |= ALLOW_TRAPS;
            }
        }
        Some(info)
    }

    /// Whether one of `attacker` and `defender` fights the other on sight:
    /// zombies and what they can turn into zombies.
    /// C: mon.c:mm_2way_aggression()
    fn zombie_aggression(&self, attacker: MonsterId, defender: MonsterId) -> StepPermissions {
        let (a, d) = (self.monsters.get(attacker), self.monsters.get(defender));
        // Don't fight across the Wizard's Tower's walls.
        if self.hero.is_wizards_tower_level(&self.topology) {
            let hero = self.in_wizards_tower(self.hero.position);
            if self.in_wizards_tower(a.position) != hero
                || self.in_wizards_tower(d.position) != hero
            {
                return StepPermissions::empty();
            }
        }
        let (at, terrain) = (
            self.monsters.monster_type_of(&self.catalog, attacker),
            self.monsters.monster_type_of(&self.catalog, defender),
        );
        if self.makes_zombies(Creature::Monster(attacker))
            && crate::object::creation::zombie_form(&terrain) != i32::from(NON_PM.0)
        {
            // Don't let monsters created with the level fight each other.
            if a.made_by_level_generation && d.made_by_level_generation {
                return StepPermissions::empty();
            }
            if !self.topology.is_named(self.hero.level, "castle")
                && !at.unique_corpse_statue()
                && !terrain.unique_corpse_statue()
            {
                return ALLOW_M | ALLOW_TM;
            }
        }
        StepPermissions::empty()
    }

    /// `ALLOW_M` and `ALLOW_TM` if monster `attacker` attacks `defender` of
    /// its own accord.
    /// C: mon.c:mm_aggression()
    fn monster_aggression(&self, attacker: MonsterId, defender: MonsterId) -> StepPermissions {
        let (a, d) = (self.monsters.get(attacker), self.monsters.get(defender));
        // Don't allow pets to fight each other.
        if a.tameness != 0 && d.tameness != 0 {
            return StepPermissions::empty();
        }
        // Purple worms eat shriekers.
        if matches!(a.species, PM_PURPLE_WORM | PM_BABY_PURPLE_WORM) && d.species == PM_SHRIEKER {
            return ALLOW_M | ALLOW_TM;
        }
        self.zombie_aggression(attacker, defender) | self.zombie_aggression(defender, attacker)
    }

    /// `ALLOW_MDISP` if monster `attacker` can push `defender` aside.
    /// C: mon.c:mm_displacement()
    fn monster_displacement(&self, attacker: MonsterId, defender: MonsterId) -> StepPermissions {
        let (a, d) = (self.monsters.get(attacker), self.monsters.get(defender));
        let (at, terrain) = (
            self.monsters.monster_type_of(&self.catalog, attacker),
            self.monsters.monster_type_of(&self.catalog, defender),
        );
        let displaces = at.is_displacer()
            && (!terrain.is_displacer() || a.level > d.level)
            // No displacing a grid bug diagonally.
            && !(a.position.x != d.position.x && a.position.y != d.position.y && cannot_move_diagonally(d.species))
            // No displacing trapped monsters or multi-location longworms.
            && !d.trapped
            && (d.worm_number == 0 || self.monsters.count_worm_segments(&self.level, defender) == 0)
            // Riders can move anything; others, same size or smaller only.
            && (at.is_rider() || at.size >= terrain.size);
        if displaces {
            ALLOW_MDISP
        } else {
            StepPermissions::empty()
        }
    }

    /// Whether what creature `creature` kills may rise as a zombie.
    /// C: mon.c:zombie_maker()
    pub(crate) fn makes_zombies(&self, creature: Creature) -> bool {
        if creature
            .monster()
            .is_some_and(|m| self.monsters.get(m).cancelled)
        {
            return false;
        }
        let t = self.creature_type(creature);
        match t.symbol {
            // Z-class monsters that aren't actually zombies go here.
            S_ZOMBIE => !matches!(t.species_index_of(), PM_GHOUL | PM_SKELETON),
            // All liches will create zombies as well.
            S_LICH => true,
            _ => false,
        }
    }
}

/// C `NODIAG()`: a grid bug cannot move diagonally.
fn cannot_move_diagonally(species: Species) -> bool {
    species == PM_GRID_BUG
}

impl MonsterStore {
    /// Puts monster `monster` at (`x`, `y`) on the map.
    ///
    /// C reports a bad position or an occupied one with impossible().
    /// C: steed.c:place_monster()
    pub(crate) fn place_monster(
        &mut self,
        level: &mut Level,
        monster: crate::game::MonsterId,
        x: i16,
        y: i16,
    ) {
        let m = self.get_mut(monster);
        m.position.x = x;
        m.position.y = y;
        // Only the states that keep it off the map; the others stay.
        m.state &= !crate::monster::MON_OFF_MAP_BITS;
        level.monster_at[x as usize * crate::dungeon::level::ROWNO + y as usize] = Some(monster);
    }

    /// Whether monster `monster` is close enough to `at` to attack it.
    /// C: mon.c:monnear()
    pub(crate) fn is_near_monster(&self, monster: MonsterId, at: Coord) -> bool {
        let m = self.get(monster);
        let distance = nethack_data::support::util::distance_squared(m.position, at);
        if distance == 2 && cannot_move_diagonally(m.species) {
            return false;
        }
        distance < 3
    }
}

impl Level {
    fn in_shop_or_temple(&self, x: i16, y: i16) -> bool {
        self.first_room_at(x, y, RoomKind::Temple) != 0
            || self.first_room_at(x, y, RoomKind::Shop) != 0
    }
}

impl HeroExtras {
    /// Whether the hero's trail crosses `at`.
    /// C: track.c:hastrack()
    fn trail_crosses(&self, at: Coord) -> bool {
        self.track[..self.track_count as usize].contains(&at)
    }

    /// The spot on the hero's trail, newest first, next to `at`, unless
    /// the trail's newest spot near there is `at` itself.
    /// C: track.c:gettrack()
    pub(super) fn trail_near(&self, at: Coord) -> Option<Coord> {
        use crate::game_loop::UTSZ;
        let mut index = self.track_index as usize;
        for _ in 0..self.track_count {
            index = if index == 0 { UTSZ - 1 } else { index - 1 };
            let spot = self.track[index];
            let distance = nethack_data::support::util::chebyshev_distance(at, spot);
            if distance <= 1 {
                return (distance != 0).then_some(spot);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    /// C's monnear() in mon.c: within one square, but not diagonally for a
    /// monster that cannot move so.
    #[test]
    fn monsters_reach_adjacent_squares() {
        for (species, at, expected) in [
            (PM_JACKAL, Coord { x: 5, y: 5 }, true),
            (PM_JACKAL, Coord { x: 5, y: 6 }, true),
            (PM_JACKAL, Coord { x: 6, y: 6 }, true),
            (PM_JACKAL, Coord { x: 7, y: 5 }, false),
            (PM_JACKAL, Coord { x: 7, y: 6 }, false),
            (PM_GRID_BUG, Coord { x: 6, y: 6 }, false),
            (PM_GRID_BUG, Coord { x: 4, y: 5 }, true),
        ] {
            let mut monsters = MonsterStore::default();
            let id = monsters.insert(Monster {
                id: 1,
                species,
                position: Coord { x: 5, y: 5 },
                ..Monster::default()
            });
            assert_eq!(
                monsters.is_near_monster(id, at),
                expected,
                "{species:?} {at:?}"
            );
        }
    }
}

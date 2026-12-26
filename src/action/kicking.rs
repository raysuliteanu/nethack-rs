// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dokick.c, weapon.c and mon.c. The Git
// history records each change and its date.
//
// Copyright (c) Izchak Miller, Mike Stephenson, Steve Linhart, 1989.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Kicking: monsters, objects, doors, furniture and, painfully, anything else.
//!
//! C: dokick.c

use crate::combat::hero_throwing::Flight;
use crate::combat::monster_attacks_hero::RIGHT_SIDE;
use crate::combat::monster_attacks_monster::AttackOutcome;
use crate::command::CommandResult;
use crate::dungeon::level::{D_BROKEN, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED, Level};
use crate::dungeon::level::{LA_DOWN, Terrain};
use crate::end_of_game::Killer;
use crate::game::HeroExtras;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::body_parts::{FOOT, LEG};
use crate::monster::creation::{APPEARANCE_MONSTER, APPEARANCE_NOTHING};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::formatting::CXN_PFX_THE;
use crate::object::names::grammar::an_upper;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::ids::*;

/// In a tree's flags: its fruit has fallen, its bees have come out.
/// C: TREE_LOOTED
const TREE_LOOTED: u8 = 1;
/// C: TREE_SWARM
const TREE_SWARMED: u8 = 2;
/// In a sink's flags: the pudding has come out, the dish washer has come.
/// C: S_LPUDDING
const SINK_PUDDING_CAME: u8 = 1;
/// C: S_LDWASHER
const SINK_WASHER_CAME: u8 = 2;
/// In a door's flags: the watch has warned the hero, or it is trapped.
/// C: D_WARNED
const DOOR_WARNED: u8 = 16;
/// In a throne's flags: the hero has had what was in it.
/// C: T_LOOTED
const THRONE_LOOTED: u8 = 1;
/// C: G_GONE
const GONE: SpeciesStatus = SpeciesStatus::from_bits_retain(0x03);

/// C: kick_passes_thru
const KICK_PASSES_THROUGH: &str = "kick passes harmlessly through";

impl Game {
    /// Whether the hero kicks like a martial artist.
    /// C macro: dokick.c:martial()
    fn kicks_martially(&self) -> bool {
        matches!(self.hero_extras.role.species, PM_SAMURAI | PM_MONK)
            || self.creature_type(Creature::Hero).index == i32::from(PM_SASQUATCH.0)
            || self.hero_extras.wears_kicking_boots(&self.objects)
    }

    /// The hero's kick adds up strength, dexterity and constitution.
    fn kicking_attributes(&self) -> i32 {
        i32::from(self.condensed_strength())
            + i32::from(self.current_attribute(A_DEX))
            + i32::from(self.current_attribute(A_CON))
    }

    /// Why the hero cannot kick now, if they can't: true if they have been
    /// told. `None` if it is up to their steed, which they have kicked or not.
    /// C: dokick.c:dokick()
    fn cannot_kick(&mut self) -> Option<bool> {
        let t = self.creature_type(Creature::Hero);
        let hero = self.hero.position;
        if t.has_no_limbs() || t.slithy() {
            self.you("have no legs to kick with.");
        } else if t.is_very_small() {
            self.you("are too small to do any kicking.");
        } else if self.hero.steed.is_some() {
            return None;
        } else if self.hero.has_property(WOUNDED_LEGS) {
            self.legs_in_no_shape("kicking", false);
        } else if self.near_capacity() > 1 {
            self.your("load is too heavy to balance yourself for a kick.");
        } else if t.symbol == S_LIZARD {
            self.your("legs cannot kick effectively.");
        } else if self.hero.underwater && self.rng.below(2) == 0 {
            self.your("slow motion kick doesn't hit anything.");
        } else if self.hero.trap_turns != 0 {
            match self.hero.trap_type {
                crate::dungeon::trap::HOLD_PIT => {
                    if self.hero.has_property(PASSES_WALLS) {
                        return Some(false);
                    }
                    self.print_message("There's not enough room to kick down here.");
                }
                crate::dungeon::trap::HOLD_WEB | crate::dungeon::trap::HOLD_BEAR_TRAP => {
                    let leg = self.hero.body_part(&self.catalog, LEG);
                    self.you_cant(&format!("move your {leg}!"));
                }
                _ => {}
            }
        } else if self
            .level
            .object_kind_at(&self.objects, BOULDER, hero.x, hero.y)
            && !self.hero.has_property(PASSES_WALLS)
        {
            self.print_message("There's not enough room to kick in here.");
        } else {
            return Some(false);
        }
        Some(true)
    }

    /// The `^D` command.
    /// C: dokick.c:dokick()
    pub(crate) fn kick_command(&mut self) -> CommandResult {
        match self.cannot_kick() {
            None => {
                let steed = self
                    .hero
                    .steed
                    .expect("cannot_kick() says None only for a hero who rides");
                if self.ask_yes_no("Kick your steed?", "yn", b'y', true) != b'y' {
                    return CommandResult::OK;
                }
                let name = self.monster_name(steed);
                self.you(&format!("kick {name}."));
                self.kick_steed();
                return CommandResult::TIME;
            }
            Some(true) => {
                // Ignore direction typed before player notices kick failed.
                let messages = self.interface.windows.message;
                self.window.display_window(messages, true); // --More--
                return CommandResult::FAIL;
            }
            Some(false) => {}
        }
        if !self.get_direction(None) || (self.hero.dx == 0 && self.hero.dy == 0) {
            return CommandResult::CANCEL;
        }
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let hero = self.hero.position;
        let (x, y) = (hero.x + dx, hero.y + dy);
        self.context.loop_state.kicked_location = Coord { x, y };
        // KMH -- Kicking boots always succeed.
        let power = if self.hero_extras.wears_kicking_boots(&self.objects) {
            99
        } else {
            self.kicking_attributes() / 3
        };
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            match self.rng.below(3) {
                0 => {
                    let leg = self.hero.body_part(&self.catalog, LEG);
                    self.you_cant(&format!("move your {leg}!"));
                }
                1 if self
                    .monsters
                    .monster_type_of(&self.catalog, engulfer)
                    .digests() =>
                {
                    let name = self.monster_name_upper(engulfer);
                    self.print_message(&format!("{name} burps loudly."));
                }
                _ => self.your("feeble kick has no effect."),
            }
            return CommandResult::TIME;
        }
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT {
            // Must pass through walls.
            self.you("kick at the side of the pit.");
            return CommandResult::TIME;
        }
        let in_air = self.topology.is_air_plane(self.hero.level);
        if self.hero.levitation() {
            let (back_x, back_y) = (hero.x - dx, hero.y - dy);
            // Doors can be opened while levitating, so they must be reachable
            // for bracing purposes. Possible extension: allow bracing against
            // stuff on the side?
            if crate::dungeon::level::is_on_map(back_x, back_y) {
                let terrain = self.level.terrain_at(back_x, back_y);
                let pile = self.level.objects_at[crate::dungeon::level::cell_index(back_x, back_y)];
                if !terrain.is_obstructed()
                    && terrain != Terrain::Door
                    && (!in_air || pile.is_none())
                {
                    self.you("have nothing to brace yourself against.");
                    return CommandResult::OK;
                }
            }
        }
        let on_map = crate::dungeon::level::is_on_map(x, y);
        let monster = if on_map {
            self.level.monster_at_position(x, y)
        } else {
            None
        };
        let mut shown = 0;
        if let Some(monster) = monster {
            shown = self.glyph_at(x, y);
            if !self.may_kick_monster(monster, Coord { x, y }) {
                return if self.context.action.hero_moved {
                    CommandResult::TIME
                } else {
                    CommandResult::OK
                };
            }
        }
        self.wake_nearby_monsters(false);
        self.hero_wipe_engraving(2);
        if !on_map {
            self.kick_hurts(x, y, "");
            return CommandResult::TIME;
        }
        if let Some(monster) = monster {
            self.kick_monster_at(monster, x, y, shown);
            return CommandResult::TIME;
        }
        self.unmap_invisible(x, y);
        let (pool, terrain) = (self.is_pool(x, y), self.level.terrain_at(x, y));
        if (pool || terrain == Terrain::LavaWall) != self.hero.underwater {
            // Objects normally can't be removed from water by kicking.
            let liquid = self.hero.hallucination_liquid(
                &self.program,
                &mut self.rng,
                if pool { "water" } else { "lava" },
            );
            // Pretend the kick is fast enough for lava not to burn.
            self.you(&format!("splash some {liquid} around."));
            return CommandResult::TIME;
        }
        if let Some(object) = self.level.objects_at[crate::dungeon::level::cell_index(x, y)]
            && (!self.hero.levitation()
                || in_air
                || self.topology.is_water_plane(self.hero.level)
                || self.level.object_kind_at(&self.objects, BOULDER, x, y))
        {
            // Formatted object name matters only if the kick hurts.
            let name = self.killer_object_name(object);
            self.context.loop_state.kicked_object = Some(object);
            let kicked = self.kick_object(x, y);
            self.context.loop_state.kicked_object = None;
            if !kicked {
                self.kick_hurts(x, y, &name);
            } else if in_air {
                self.hurtle(-self.hero.dx, -self.hero.dy, 1, true); // Assume it's light.
            }
            return CommandResult::TIME;
        }
        if terrain == Terrain::Door {
            self.kick_door(x, y, power);
        } else {
            self.kick_terrain(x, y, terrain, power);
        }
        CommandResult::TIME
    }

    /// Whether the hero goes on to kick `monster` at `at`.
    /// C: dokick.c:maybe_kick_monster()
    fn may_kick_monster(&mut self, monster: MonsterId, at: Coord) -> bool {
        let forced = self.context.action.force_fight;
        self.context.projectile_position = at;
        if !self.monsters.get(monster).peaceful || !self.can_spot_monster(monster) {
            self.context.action.force_fight = true; // Attack even if invisible.
        }
        // Kicking might be halted by discovery of hidden monster, by player
        // declining to attack peaceful monster, or by passing out due to
        // encumbrance.
        let stopped = self.attack_is_stopped(monster, None) || self.overexertion();
        self.context.action.force_fight = forced;
        !stopped
    }

    /// The hero kicks `monster`, which was `shown` at (`x`, `y`).
    /// C: dokick.c:dokick()
    fn kick_monster_at(&mut self, monster: MonsterId, x: i16, y: i16, shown: i32) {
        // For recoil, in case it gets killed.
        let weight = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .corpse_weight as i32;
        self.kick_monster(monster, x, y);
        let glyph = self.glyph_at(x, y);
        let invisible = crate::display::glyph_is_invisible(glyph);
        let dead = !self.monsters.contains(monster) || self.monsters.get(monster).is_dead();
        if dead {
            // If monster is dead, hero will see that it is gone.
            if glyph != shown && invisible {
                self.show_glyph(x, y, shown);
            }
        } else {
            let m = self.monsters.get(monster);
            let engulfs = self.hero.swallowed && self.hero.stuck_to == Some(monster);
            if m.position == (Coord { x, y })
                && !self.can_spot_monster(monster)
                && !invisible
                && !engulfs
            {
                self.map_invisible(x, y);
            }
        }
        // Recoil if floating.
        if (self.topology.is_air_plane(self.hero.level) || self.hero.levitation())
            && self.context.action.hero_moved
        {
            let own = self.creature_type(Creature::Hero).corpse_weight as i32
                + self.weight_cap()
                + self.inventory_weight();
            // Divide by zero avoidance.
            let range = (3 * weight / own.max(1)).max(1);
            self.hurtle(-self.hero.dx, -self.hero.dy, range, true);
        }
    }

    /// `monster`'s passive attack answers a kick.
    fn monster_responds_to_kick(&mut self, monster: MonsterId, hit: bool, alive: bool) {
        let boots = self.hero_extras.worn.boots;
        self.monster_responds_to_hero(monster, boots, hit, alive, AT_KICK, false);
    }

    /// The hero kicks `monster` at (`x`, `y`), or misses.
    /// C: dokick.c:kick_monster()
    fn kick_monster(&mut self, monster: MonsterId, x: i16, y: i16) {
        // Anger target even if wild miss will occur.
        self.make_monster_angry(monster, true);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.hero.levitation() && self.rng.below(3) == 0 && t.is_very_small() && !t.is_flyer() {
            self.print_message("Floating in the air, you miss wildly!");
            self.exercise(A_DEX, false);
            self.monster_responds_to_kick(monster, false, true);
            return;
        }
        // Reveal hidden target even if kick ends up missing (note: being hidden
        // doesn't affect chance to hit so neither does this reveal).
        let m = self.monsters.get(monster);
        let kind = m.appearance_kind();
        if m.undetected || !matches!(kind, APPEARANCE_NOTHING | APPEARANCE_MONSTER) {
            if kind != APPEARANCE_NOTHING {
                self.reveal_mimic(monster);
            }
            self.monsters.get_mut(monster).undetected = false;
            if self.can_spot_monster(monster) {
                self.update_location(x, y);
            } else {
                self.map_invisible(x, y);
            }
            let what = if self.can_spot_monster(monster) {
                self.a_monster_name(monster)
            } else {
                "something hidden".to_owned()
            };
            self.there(&format!("is {what} here."));
        }
        // Kick attacks by kicking monsters are normal attacks, not special.
        // This is almost always worthless, since you can either take one turn
        // and do all your kicks, or else take one turn and attack the monster
        // normally, getting all your attacks _including_ all your kicks.
        if self.hero.is_polymorphed() && self.creature_type(Creature::Hero).has_attack_type(AT_KICK)
        {
            self.kick_with_form_attacks(monster);
            return;
        }
        let spare = -self.inventory_weight();
        let capacity = self.weight_cap();
        let martial = self.kicks_martially();
        let mut clumsy = false;
        let mut lands = false;
        if spare < capacity * 3 / 10 {
            let odds = if spare < capacity / 10 {
                2
            } else if spare < capacity / 5 {
                3
            } else {
                4
            };
            if self.rng.below(odds) == 0 {
                if !martial {
                    self.your("clumsy kick does no damage.");
                    self.monster_responds_to_kick(monster, false, true);
                    return;
                }
                lands = true;
            } else if spare < capacity / 10
                || self.rng.below(if spare < capacity / 5 { 2 } else { 3 }) == 0
            {
                clumsy = true;
            }
        }
        if !lands {
            if self.hero.fumbling() {
                clumsy = true;
            } else if let Some(suit) = self.hero_extras.worn.body_armor
                && self.catalog.object_types.types[self.objects.get(suit).kind.index()].big
                && i32::from(self.current_attribute(A_DEX)) < self.rng.roll(25)
            {
                clumsy = true;
            }
        }
        let name = self.monster_name(monster);
        self.you(&format!("kick {name}."));
        if self.monster_avoids_kick(monster, Coord { x, y }, clumsy, martial) {
            self.monster_responds_to_kick(monster, false, true);
            return;
        }
        self.kick_damages(monster, clumsy);
    }

    /// The polymorphed hero kicks `monster` as their form does.
    /// C: dokick.c:kick_monster()
    fn kick_with_form_attacks(&mut self, monster: MonsterId) {
        let (to_hit, penalty) = self.roll_to_hit(monster, AT_KICK, None, true);
        // We attack only with kicking attacks, ignoring any others.
        self.monsters
            .maybe_unparalyze_monster(&mut self.rng, monster);
        for attack in self.creature_type(Creature::Hero).attacks {
            if self.context.multi_turn < 0 {
                break; // If knocked out or such.
            }
            if attack.kind != AT_KICK {
                continue;
            }
            let roll = self.rng.roll(20);
            let special = self.boots_bonus(monster);
            if self.monsters.get(monster).species == PM_SHADE && special == 0 {
                // Doesn't matter whether it would have hit or missed, and shades
                // have no passive counterattack.
                let name = self.monster_name(monster);
                self.your(&format!("{KICK_PASSES_THROUGH} {name}."));
                break; // Skip any additional kicks.
            } else if to_hit > roll {
                let name = self.monster_name(monster);
                self.you(&format!("kick {name}."));
                let result = self.form_attack_hits(monster, &attack, special);
                let died = result.contains(AttackOutcome::DEFENDER_DIED);
                self.monster_responds_to_kick(monster, result != AttackOutcome::MISSED, !died);
                if died {
                    break;
                }
            } else {
                self.hero_misses(monster, &attack, to_hit + penalty > roll);
                self.monster_responds_to_kick(monster, false, true);
            }
        }
    }

    /// The bonus for blessed or silver boots against `monster`.
    /// C: weapon.c:special_dmgval(), for the hero's boots
    fn boots_bonus(&mut self, monster: MonsterId) -> i32 {
        let Some(boots) = self.hero_extras.worn.boots else {
            return 0;
        };
        let mut bonus = 0;
        if self.objects.get(boots).blessed && self.monsters.get(monster).hates_blessings() {
            bonus += self.rng.roll(4);
        }
        if self.objects.material(&self.catalog, boots) == SILVER
            && self.creature_hates_silver(Creature::Monster(monster))
        {
            bonus += self.rng.roll(20);
        }
        bonus
    }

    /// Whether `monster` blocks the hero's kick at `at`, or gets away.
    /// C: dokick.c:kick_monster()
    /// C: mon.c:maybe_mnexto()
    fn monster_avoids_kick(
        &mut self,
        monster: MonsterId,
        at: Coord,
        clumsy: bool,
        martial: bool,
    ) -> bool {
        let Coord { x, y } = at;
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.rng.below(if clumsy { 3 } else { 4 }) != 0 || (!clumsy && t.is_big()) {
            return false;
        }
        let m = self.monsters.get(monster);
        if !m.can_see
            || m.trapped
            || t.thick_skinned()
            || t.symbol == S_EEL
            || !t.has_eyes()
            || !m.can_move
            || m.stunned
            || m.confused
            || m.sleeping
            || t.speed < 12
        {
            return false;
        }
        let clumsily = if clumsy { "clumsy " } else { "" };
        if !t.has_no_hands() && self.rng.below(if martial { 5 } else { 3 }) == 0 {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} blocks your {clumsily}kick."));
            return true;
        }
        self.monster_evades(monster);
        let m = self.monsters.get(monster);
        if m.position == (Coord { x, y }) {
            return false;
        }
        self.unmap_invisible(x, y);
        let how = if t.can_teleport() && !self.no_teleport_level(monster) {
            "teleports"
        } else if t.is_floater() {
            "floats"
        } else if t.is_flyer() {
            "swoops"
        } else if t.has_no_limbs() || t.slithy() {
            "slides"
        } else {
            "jumps"
        };
        let name = self.monster_name_upper(monster);
        let easily = if clumsy { "easily" } else { "nimbly" };
        self.print_message(&format!(
            "{name} {how}, {easily} evading your {clumsily}kick."
        ));
        true
    }

    /// `monster` goes to another place next to the hero, if it finds one.
    /// C: mon.c:maybe_mnexto()
    fn monster_evades(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (species, from_x, from_y) = (m.species, m.position.x, m.position.y);
        for _ in 0..20 {
            let hero = self.hero.position;
            let Some(to) = self.nearby_position(hero, species) else {
                return;
            };
            if self.display.vision.could_see(to.x, to.y)
                // Don't move grid bugs diagonally.
                && (species != PM_GRID_BUG || to.x == from_x || to.y == from_y)
            {
                self.relocate_monster_to(monster, to);
                return;
            }
        }
    }

    /// The hero's kick hits `monster`.
    /// C: dokick.c:kickdmg()
    fn kick_damages(&mut self, monster: MonsterId, clumsy: bool) {
        let mut damage = self.kicking_attributes() / 15;
        if self.hero_extras.wears_kicking_boots(&self.objects) {
            damage += 5;
        }
        // Excessive weight affects dexterity, so it affects damage.
        if clumsy {
            damage /= 2;
        }
        // Kicking a dragon or an elephant will not harm it; attacking a shade is
        // normally useless.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let shade = t.index == i32::from(PM_SHADE.0);
        if t.thick_skinned() || shade {
            damage = 0;
        }
        let special = self.boots_bonus(monster);
        if shade && special == 0 {
            self.print_message_the(&format!("{KICK_PASSES_THROUGH}."));
            return;
        }
        if self.monsters.get(monster).appearance_kind() != APPEARANCE_NOTHING {
            self.reveal_mimic(monster);
        }
        self.check_dishonor(monster);
        // Squeeze some guilt feelings...
        if self.monsters.get(monster).tameness != 0 {
            self.abuse_pet(monster);
            if self.monsters.get(monster).tameness != 0 {
                let turns = if damage != 0 {
                    self.rng.roll(damage)
                } else {
                    1
                };
                self.monster_flees(monster, turns, false, false);
            } else {
                self.monsters.get_mut(monster).fleeing = false;
            }
        }
        let martial = self.kicks_martially();
        let mut trains = false;
        if damage > 0 {
            // Convert potential damage to actual damage.
            damage = self.rng.roll(damage);
            if martial {
                trains = damage > 1;
                let dexterity = i32::from(self.current_attribute(A_DEX));
                damage += self.rng.below(dexterity / 2 + 1);
            }
            // A good kick exercises your dexterity.
            self.exercise(A_DEX, true);
        }
        damage += special; // For blessed (or hypothetically, silver) boots.
        if let Some(boots) = self.hero_extras.worn.boots {
            damage += i32::from(self.objects.get(boots).special);
        }
        damage += i32::from(self.hero.damage_bonus); // Add ring(s) of increase damage.
        if damage > 0 {
            self.monsters.get_mut(monster).hit_points -= damage;
        }
        let mut killed_by_trap = false;
        if !self.monsters.get(monster).is_dead() && martial && !t.is_big() && self.rng.below(3) == 0
        {
            killed_by_trap = self.kick_knocks_back(monster);
        }
        let alive = self.monsters.contains(monster) && !self.monsters.get(monster).is_dead();
        self.monster_responds_to_kick(monster, true, alive);
        if self.monsters.contains(monster)
            && self.monsters.get(monster).is_dead()
            && !killed_by_trap
        {
            self.hero_kills_monster(monster, 0);
        }
        // May bring up a dialog, so put this after all messages.
        if trains {
            self.use_skill(P_BARE_HANDED_COMBAT, 1); // Exercise proficiency.
        }
    }

    /// `monster` reels from a kick, if there is room: true if a trap then kills
    /// it.
    /// C: dokick.c:kickdmg()
    fn kick_knocks_back(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster).clone();
        if !m.can_move || self.hero.stuck_to == Some(monster) || m.trapped {
            return false;
        }
        // See if the monster has a place to move into.
        let (x, y) = (
            m.position.x + self.hero.dx as i16,
            m.position.y + self.hero.dy as i16,
        );
        if !self.good_position(x, y, Some(&m), NO_MM_FLAGS) {
            return false;
        }
        let name = self.monster_name_upper(monster);
        self.print_message(&format!("{name} reels from the blow."));
        if !self
            .level
            .monster_crosses_regions(&self.monsters, monster, x, y)
        {
            return false;
        }
        self.level.take_monster_off_map(m.position.x, m.position.y);
        self.update_location(m.position.x, m.position.y);
        self.monsters.place_monster(&mut self.level, monster, x, y);
        self.update_location(x, y);
        self.set_believed_hero_position(monster);
        self.trigger_monster_trap(monster, 0) == crate::monster::movement::TrapResult::Killed
    }

    /// Monster `monster` is hit by the `gold` that the hero threw or kicked: true
    /// if it took it.
    /// C: dokick.c:ghitm()
    pub(crate) fn gold_hits_monster(&mut self, monster: MonsterId, gold: ObjectId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let (x, y, is_guard) = (m.position.x, m.position.y, m.is_guard);
        let was_asleep = m.sleeping;
        if !t.likes_gold() && !m.is_shopkeeper && !m.is_priest && !is_guard && !t.is_mercenary() {
            self.wake_up(monster, true);
        } else if !m.can_move {
            // Too light to do real damage.
            if self.can_see_monster(monster) {
                let what = self.object_name(gold);
                let hit = self.objects.object_tense(&self.catalog, gold, "hit");
                let whom = self.monster_name(monster);
                self.print_message_the(&format!("{what} harmlessly {hit} {whom}."));
                return false;
            }
        } else {
            let o = self.objects.get(gold);
            let value =
                o.quantity * i64::from(self.catalog.object_types.types[o.kind.index()].cost);
            self.monsters.get_mut(monster).sleeping = false;
            self.finish_monster_meal(monster);
            if !is_guard && self.rng.below(4) == 0 {
                self.make_monster_angry(monster, true); // Not always pleasing.
            }
            // Greedy monsters catch gold.
            if self.display.vision.can_see_location(x, y) {
                let who = self.monster_name_upper(monster);
                let awakens = if was_asleep { "awakens and " } else { "" };
                self.print_message(&format!("{who} {awakens}catches the gold."));
            }
            self.monster_pick_up(monster, gold);
            self.monster_thanks_for_gold(monster, value);
            return true;
        }
        let what = self.object_name(gold);
        self.report_missile(&what, monster, "miss", ".");
        false
    }

    /// What `monster` does or says upon getting gold worth `value`.
    /// C: dokick.c:ghitm()
    fn monster_thanks_for_gold(&mut self, monster: MonsterId, value: i64) {
        let m = self.monsters.get(monster);
        let peaceful = m.peaceful;
        if m.is_shopkeeper {
            let robbed = self.monsters.shop_of(monster).robbed;
            if robbed != 0 {
                let robbed = (robbed - value).max(0);
                let partially = if robbed != 0 { "partially " } else { "" };
                let his = self.monster_his(monster);
                self.print_message_the(&format!("amount {partially}covers {his} recent losses."));
                self.monsters.shop_of_mut(monster).robbed = robbed;
                if robbed == 0 {
                    self.pacify_shopkeeper(monster, false);
                }
            } else if peaceful {
                self.monsters.shop_of_mut(monster).credit += value;
                let credit = self.monsters.shop_of(monster).credit;
                let currency = self.hero.currency(&mut self.rng, credit);
                self.you(&format!("have {credit} {currency} in credit."));
            } else {
                self.verbalize("Thanks, scum!");
            }
        } else if m.is_priest {
            self.verbalize(if peaceful {
                "Thank you for your contribution."
            } else {
                "Thanks, scum!"
            });
        } else if m.is_guard {
            let words = if self.hero_extras.money_count(&self.objects) != 0 {
                "Drop the rest and follow me."
            } else if self.hero_extras.hidden_gold(&self.objects, true) != 0 {
                "You still have hidden gold.  Drop it now."
            } else if peaceful {
                "I'll take care of that; please move along."
            } else {
                "I'll take that; now get moving."
            };
            self.verbalize(words);
        } else if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_mercenary()
        {
            let price: i64 = match m.species {
                PM_SOLDIER => 100,
                PM_SERGEANT => 250,
                PM_LIEUTENANT => 500,
                PM_CAPTAIN => 750,
                _ => 0,
            };
            if price != 0 && self.rng.below(3) != 0 {
                let money = self.hero_extras.money_count(&self.objects);
                let more = self.hero.experience_level * self.rng.below(5);
                let charisma = i64::from(self.current_attribute(A_CHA));
                if value > price + (money + i64::from(more)) / charisma {
                    self.monsters.get_mut(monster).peaceful = true;
                }
            }
            if !self.monsters.get(monster).peaceful {
                self.verbalize(if price != 0 {
                    "That's not enough, coward!"
                } else {
                    // Unbribable (watchman).
                    "I don't take bribes from scum like you!"
                });
            } else if !peaceful {
                self.verbalize("That should do.  Now beat it!");
            } else {
                let who = if self.flags.female { "lady" } else { "buddy" };
                self.verbalize(&format!("Thanks for the tip, {who}."));
            }
        }
    }

    /// The hero kicks the topmost object at (`x`, `y`). False if it doesn't
    /// give, which hurts.
    /// C: dokick.c:kick_object()
    /// C: dokick.c:really_kick_object()
    fn kick_object(&mut self, x: i16, y: i16) -> bool {
        let object = self
            .context
            .loop_state
            .kicked_object
            .expect("kick_at() sets the kicked object before kick_object()");
        let (kind, class) = {
            let o = self.objects.get(object);
            (o.kind, o.class)
        };
        if kind == BOULDER
            || self.hero_extras.worn.ball == Some(object)
            || self.hero_extras.worn.chain == Some(object)
        {
            return false;
        }
        if let Some(trap) = self.level.trap_at(Coord { x, y }) {
            let t = &self.level.traps[trap];
            let trap_kind = i32::from(t.kind);
            let pit =
                crate::dungeon::trap::is_pit(trap_kind) && !self.hero.has_property(PASSES_WALLS);
            if pit || trap_kind == WEB {
                if !t.seen {
                    self.find_trap(trap);
                }
                let place = if self.hero.hallucination() {
                    "tizzy"
                } else if trap_kind == WEB {
                    "web"
                } else {
                    "pit"
                };
                self.you_cant(&format!("kick something that's in a {place}!"));
                return true;
            }
            if trap_kind == STATUE_TRAP {
                self.statue_trap_goes_off(trap, Coord { x, y }, false);
                return true;
            }
        }
        if self.hero.fumbling() && self.rng.below(3) == 0 {
            self.your("clumsy kick missed.");
            return true;
        }
        if self.hero_extras.worn.boots.is_none()
            && kind == CORPSE
            && self.catalog.monster_types[self.objects.get(object).corpse_species as usize]
                .touch_petrifies()
            && !self.resists_stoning(Creature::Hero)
        {
            let corpse = self
                .objects
                .corpse_name(&self.catalog, object, None, CXN_PFX_THE);
            let feet =
                crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, FOOT));
            self.you(&format!("kick {corpse} with your bare {feet}."));
            // If the hero turns into a golem, the kick continues.
            if !self.stone_makes_golem() {
                let cause = self.killer_object_name(object);
                self.petrify_hero(&format!("kicking {cause} barefoot"));
            }
        }
        let is_gold = class == COIN_CLASS;
        let martial = self.kicks_martially();
        let (range, slides) = self.kicking_range(object, x, y, is_gold, martial);
        let shopkeeper = self.owner_of(object, x, y);
        let costly = shopkeeper.filter(|&shopkeeper| {
            self.is_costly_spot(x, y)
                || (self.is_costly_adjacent(shopkeeper, x, y) && self.objects.get(object).unpaid)
        });
        let name = if is_gold {
            self.full_object_name(object)
        } else {
            self.singular(object, Game::full_object_name)
        };
        self.message_no_repeat(&format!("You kick {name}."));

        if self.level.terrain_at(x, y).is_obstructed() || self.level.closed_door(x, y) {
            return self.kick_embedded_object(object, x, y, costly, martial);
        }
        if let Some(done) = self.kick_container(object, x, y, range, martial) {
            return done;
        }
        // Fragile objects should not be kicked.
        let at = self.objects.get(object);
        let (object_x, object_y) = (at.position.x, at.position.y);
        if self.hero_breaks(object, object_x, object_y, false) {
            return true;
        }
        // Too heavy to move. Range is calculated as potential distance from
        // player, so range == 2 means the object may move up to one square from
        // its current position.
        if range < 2 {
            if !matches!(kind, LARGE_BOX | CHEST) {
                // Boxes can never be "thumped".
                self.print_message("Thump!");
            }
            return self.rng.below(3) == 0 || martial;
        }
        let mut object = object;
        if self.objects.get(object).quantity > 1 {
            if !is_gold {
                object = self.split_object(object, 1);
                self.context.loop_state.kicked_object = Some(object);
            } else if self.rng.below(20) != 0 {
                if !self.hero.deaf() {
                    self.print_message("Thwwpingg!");
                }
                let how = [
                    "scatter the coins",
                    "knock coins all over the place",
                    "send coins flying in all directions",
                ][self.rng.below(3) as usize];
                self.you(&format!("{how}!"));
                let force = self.rng.roll(3);
                self.scatter(x, y, force, Some(object), false);
                self.update_location(x, y);
                return true;
            } else if self.objects.get(object).quantity > 300 {
                self.print_message("Thump!");
                return self.rng.below(3) == 0 || martial;
            }
        }
        if slides && !self.hero.blind() {
            let what = self.full_object_name_capitalized(object);
            let slide = self.objects.object_tense(&self.catalog, object, "slide");
            let surface = self.surface(x, y);
            self.print_message(&format!("Whee!  {what} {slide} across the {surface}."));
        }
        self.extract_object(object);
        self.snuff_candle(object);
        self.update_location(x, y);
        let (monster, gone) = self.object_flies(object, range, Flight::Kicked);
        if gone {
            return true; // Object broken.
        }
        self.kicked_object_ends_up(object, Coord { x, y }, monster, costly);
        true
    }

    /// How far `object` at (`x`, `y`) goes when the hero kicks it, and whether
    /// it slides.
    /// C: dokick.c:really_kick_object()
    fn kicking_range(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        is_gold: bool,
        martial: bool,
    ) -> (i32, bool) {
        // Range < 2 means the object will not move; maybe dexterity should also
        // figure here. A stack other than of coins gets split.
        let quantity = self.objects.get(object).quantity;
        let weight = if quantity > 1 && !is_gold {
            self.objects.get_mut(object).quantity = 1;
            let weight = self.objects.weight(&self.catalog, object);
            self.objects.get_mut(object).quantity = quantity;
            weight
        } else {
            self.objects.get(object).weight as i32
        };
        let mut range = i32::from(self.condensed_strength()) / 2 - weight / 40;
        if martial {
            range += self.rng.roll(3);
        }
        let mut slides = false;
        let level = self.hero.level;
        if self.is_pool(x, y) {
            // You're in the water too; significantly reduce range.
            range = range / 3 + 1; // {1,2}=>1, {3,4,5}=>2, {6,7,8}=>3.
        } else if self.topology.is_air_plane(level) || self.topology.is_water_plane(level) {
            // You're in air, since it's no pool.
            range += self.rng.roll(3);
        } else {
            if self.level.is_ice(x, y) {
                range += self.rng.roll(3);
                slides = true;
            }
            if self.objects.get(object).greased {
                range += self.rng.roll(3);
                slides = true;
            }
        }
        // Mjollnir is magically too heavy to kick.
        if ArtifactNumber(i16::from(self.objects.get(object).artifact)) == ART_MJOLLNIR {
            range = 1;
        }
        // See if the object has a place to move into.
        let (next_x, next_y) = (x + self.hero.dx as i16, y + self.hero.dy as i16);
        if !crate::dungeon::level::is_on_map(next_x, next_y)
            || self.level.terrain_at(next_x, next_y).is_obstructed()
            || self.level.closed_door(next_x, next_y)
        {
            range = 1;
        }
        (range, slides)
    }

    /// The hero kicks `object`, stuck in rock or a door at (`x`, `y`), which
    /// may come loose. False if it doesn't and that hurts.
    /// C: dokick.c:really_kick_object()
    fn kick_embedded_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        costly: Option<MonsterId>,
        martial: bool,
    ) -> bool {
        let hero = self.hero.position;
        let stays = (!martial && self.rng.below(20) > i32::from(self.current_attribute(A_DEX)))
            || self.level.terrain_at(hero.x, hero.y).is_obstructed()
            || self.level.closed_door(hero.x, hero.y);
        let name = |g: &mut Self| {
            let name = g.distant_name(object, Game::object_name);
            g.catalog.the_upper(&mut g.program, &name)
        };
        if stays {
            if self.hero.blind() {
                self.print_message("It doesn't come loose.");
            } else {
                let what = name(self);
                let does = self.objects.object_tense(&self.catalog, object, "do");
                self.print_message(&format!("{what} {does}n't come loose."));
            }
            return self.rng.below(3) == 0 || martial;
        }
        if self.hero.blind() {
            self.print_message("It comes loose.");
        } else {
            let what = name(self);
            let come = self.objects.object_tense(&self.catalog, object, "come");
            self.print_message(&format!("{what} {come} loose."));
        }
        self.extract_object(object);
        self.update_location(x, y);
        if costly.is_some()
            && (!self.is_costly_spot(hero.x, hero.y)
                || !self.hero.rooms.contains(&self.level.shop_room_at(x, y)))
        {
            if self.objects.get(object).no_charge {
                // Don't leave it so when outside shop.
                self.objects.get_mut(object).no_charge = false;
            } else {
                self.add_to_bill(object, false, false, false);
            }
        }
        if !self.floor_effects_with(object, hero.x, hero.y, "fall") {
            self.place_object(object, hero.x, hero.y);
            self.impact_disturbs_zombies(object, true);
            self.stack_object(object);
            self.update_location(hero.x, hero.y);
        }
        true
    }

    /// The hero kicks `object`: a box gets a chance of breaking open. Whether
    /// the kick ends there, and well.
    /// C: dokick.c:really_kick_object()
    fn kick_container(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        range: i32,
        martial: bool,
    ) -> Option<bool> {
        let o = self.objects.get(object);
        if !matches!(o.kind, LARGE_BOX | CHEST) {
            return None;
        }
        let trapped = o.trapped;
        if range < 2 {
            self.print_message("THUD!");
        }
        self.container_impact_damage(object, x, y, true);
        if self.objects.get(object).locked {
            if self.rng.below(5) == 0 || (martial && self.rng.below(2) == 0) {
                self.you("break open the lock!");
                self.break_container_lock(object, false);
                if trapped {
                    self.chest_trap(object, LEG, false);
                }
                return Some(true);
            }
        } else if self.rng.below(3) == 0 || (martial && self.rng.below(2) == 0) {
            self.print_message_the("lid slams open, then falls shut.");
            self.objects.get_mut(object).lock_known = true;
            if trapped {
                self.chest_trap(object, LEG, false);
            }
            return Some(true);
        }
        (range < 2).then_some(true)
    }

    /// Kicked `object`, which was at `from` and belongs to shopkeeper `costly`
    /// if it costs something, has stopped flying, and may have reached
    /// `monster`.
    /// C: dokick.c:really_kick_object()
    fn kicked_object_ends_up(
        &mut self,
        object: ObjectId,
        from: Coord,
        monster: Option<MonsterId>,
        costly: Option<MonsterId>,
    ) {
        let is_gold = self.objects.get(object).class == COIN_CLASS;
        let Coord { x, y } = self.context.projectile_position;
        if let Some(monster) = monster {
            let m = self.monsters.get(monster);
            if m.is_shopkeeper && self.objects.get(object).location == crate::object::OBJ_MINVENT {
                return; // Alert shopkeeper caught it.
            }
            self.context.not_on_head = m.position != (Coord { x, y });
            // Caught, or hit and used up?
            if if is_gold {
                self.gold_hits_monster(monster, object)
            } else {
                self.missile_meets_monster(monster, object)
            } {
                return;
            }
        }
        // The object might have fallen down a hole; ownership by shop, if any,
        // was dealt with then.
        if self.objects.get(object).location == crate::object::OBJ_MIGRATING {
            return;
        }
        let mut costly = costly;
        if let Some(shopkeeper) = costly
            && (!self.is_costly_spot(x, y)
                || self.level.shop_room_at(from.x, from.y) != self.level.shop_room_at(x, y))
        {
            // Kicked from inside shop to somewhere outside shop.
            if is_gold {
                let amount = self.objects.get(object).quantity;
                self.owe_gold(from.x, from.y, amount, false);
            } else {
                let peaceful = self.monsters.get(shopkeeper).peaceful;
                self.steal_from_shop(object, from.x, from.y, peaceful, false);
            }
            costly = None; // Already billed.
        }
        if self.floor_effects_with(object, x, y, "fall") {
            return;
        }
        if let Some(shopkeeper) = costly {
            // Costly and landed outside shop handled above; must be inside shop.
            if self.objects.get(object).unpaid {
                self.take_off_bill(object, shopkeeper);
            }
            // If billed for contained gold during kick, get a refund now.
            if self.objects.get(object).contents.is_some() {
                let gold = self.objects.contained_gold(object, true);
                if gold > 0 {
                    self.donate_gold(gold, shopkeeper, false);
                }
            }
        }
        self.place_object(object, x, y);
        self.impact_disturbs_zombies(object, true);
        self.stack_object(object);
        self.update_location(x, y);
    }

    /// The hero kicks at (`x`, `y`), where nothing gives way.
    /// C: dokick.c:kick_dumb()
    fn kick_empty_space(&mut self, x: i16, y: i16) {
        self.exercise(A_DEX, false);
        if self.kicks_martially() || self.current_attribute(A_DEX) >= 16 || self.rng.below(3) != 0 {
            self.you("kick at empty space.");
            if self.hero.blind() {
                self.feel_location(x, y);
            }
        } else {
            self.print_message("Dumb move!  You strain a muscle.");
            self.exercise(A_STR, false);
            let turns = 5 + self.rng.roll(5);
            self.set_wounded_legs(RIGHT_SIDE, turns);
        }
        if (self.topology.is_air_plane(self.hero.level) || self.hero.levitation())
            && self.rng.below(2) != 0
        {
            self.hurtle(-self.hero.dx, -self.hero.dy, 1, true);
        }
    }

    /// The hero hurts themself by kicking (`x`, `y`), or the thing `name`.
    /// C: dokick.c:kick_ouch()
    fn kick_hurts(&mut self, x: i16, y: i16, name: &str) {
        self.print_message("Ouch!  That hurts!");
        self.exercise(A_DEX, false);
        self.exercise(A_STR, false);
        let mut at = crate::dungeon::level::is_on_map(x, y).then_some(Coord { x, y });
        if at.is_some() {
            if self.hero.blind() {
                self.feel_location(x, y); // We know we hit it.
            }
            if self.level.is_drawbridge_wall(x, y) {
                self.print_message_the("drawbridge is unaffected.");
                // Refer to the drawbridge.
                at = self.level.drawbridge_span(x, y);
            }
            let Coord { x, y } = at.expect("is_drawbridge_wall() found a span next to the wall");
            self.wake_monsters_near(x, y, 5 * 5);
        }
        if self.rng.below(3) == 0 {
            let turns = 5 + self.rng.roll(5);
            self.set_wounded_legs(RIGHT_SIDE, turns);
        }
        let sides = if self.current_attribute(A_CON) > 15 {
            3
        } else {
            5
        };
        let damage = self.rng.roll(sides);
        let what = if name.is_empty() {
            self.level.kicked_place_name(at)
        } else {
            name
        };
        let cause = format!("kicking {what}");
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, Killer::By(&cause));
        if self.topology.is_air_plane(self.hero.level) || self.hero.levitation() {
            let range = self.rng.range(2, 4); // Assume it's heavy.
            self.hurtle(-self.hero.dx, -self.hero.dy, range, true);
        }
    }

    /// The first watchman who sees the hero has them arrested.
    /// C: dokick.c:watchman_thief_arrest()
    fn watchman_arrests_thief(&mut self, monster: MonsterId) -> bool {
        if !self.is_watching_hero(monster) {
            return false;
        }
        self.monster_yells(monster, "Halt, thief!  You're under arrest!");
        self.anger_guards(false);
        true
    }

    /// The first watchman who sees the hero kick a door warns them, or has them
    /// arrested.
    /// C: dokick.c:watchman_door_damage()
    fn watchman_protects_door(&mut self, monster: MonsterId) -> bool {
        if !self.is_watching_hero(monster) {
            return false;
        }
        let Coord { x, y } = self.context.loop_state.kicked_location;
        if self.level.door_flags_at(x, y) & DOOR_WARNED != 0 {
            self.monster_yells(monster, "Halt, vandal!  You're under arrest!");
            self.anger_guards(false);
        } else {
            self.monster_yells(monster, "Hey, stop damaging that door!");
            self.level.set_door_flags(x, y, |flags| flags | DOOR_WARNED);
        }
        true
    }

    fn is_watching_hero(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        self.monsters
            .monster_type_of(&self.catalog, monster)
            .is_watch()
            && m.peaceful
            && self.display.vision.could_see(m.position.x, m.position.y)
    }

    /// The hero kicks the door at (`x`, `y`).
    /// C: dokick.c:kick_door()
    fn kick_door(&mut self, x: i16, y: i16, power: i32) {
        let flags = self.level.door_flags_at(x, y);
        if matches!(flags, D_ISOPEN | D_BROKEN | D_NODOOR) {
            self.kick_empty_space(x, y);
            return; // Uses a turn.
        }
        // Not enough leverage to kick open doors while levitating.
        if self.hero.levitation() {
            self.kick_hurts(x, y, "");
            return;
        }
        self.exercise(A_DEX, true);
        let buster = self.hero.is_polymorphed() && self.creature_type(Creature::Hero).is_giant();
        // Door is known to be closed or locked.
        let opens = buster || {
            let luck = self.luck();
            let roll = self.rng.luck_adjusted(35, luck);
            let dexterity = if self.kicks_martially() {
                i32::from(self.current_attribute(A_DEX))
            } else {
                0
            };
            roll < power + dexterity
        };
        let in_town = self.level.in_town(Coord { x, y });
        if !opens {
            if self.hero.blind() {
                self.feel_location(x, y); // We know we hit it.
            }
            self.exercise(A_STR, true);
            // Note: this used to be unconditional "WHAMM!!!" but that has a
            // fairly strong connotation of noise that a deaf hero shouldn't
            // hear; we've kept the extra 'm's because they can be a bit more
            // than a whisper.
            let sound = if self.hero.deaf() || self.rng.below(3) == 0 {
                "Thwack"
            } else {
                "Whammm"
            };
            self.print_message(&format!("{sound}!!"));
            if in_town {
                self.monster_sounds(Self::watchman_protects_door);
            }
            return;
        }
        let shop_door = self.level.shop_room_at(x, y) != 0;
        // Break the door.
        if flags & D_TRAPPED != 0 {
            if self.flags.verbose {
                self.you("kick the door.");
            }
            self.exercise(A_STR, false);
            self.level.set_door_flags(x, y, |_| D_NODOOR);
            self.body_part_trapped("door", true);
        } else if self.current_attribute(A_STR) > 18 && self.rng.below(5) == 0 && !shop_door {
            self.print_message("As you kick the door, it shatters to pieces!");
            self.exercise(A_STR, true);
            self.level.set_door_flags(x, y, |_| D_NODOOR);
        } else {
            self.print_message("As you kick the door, it crashes open!");
            self.exercise(A_STR, true);
            self.level.set_door_flags(x, y, |_| D_BROKEN);
        }
        self.feel_or_update_location(x, y); // We know we broke it.
        self.recalculate_block_point(x, y); // Vision.
        if shop_door {
            self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
            self.pay_for_damage("break", false);
        }
        if in_town {
            self.monster_sounds(Self::watchman_arrests_thief);
        }
    }

    /// The hero kicks `terrain` that is no door, at (`x`, `y`).
    /// C: dokick.c:kick_nondoor()
    fn kick_terrain(&mut self, x: i16, y: i16, terrain: Terrain, power: i32) {
        let levitates = self.hero.levitation();
        match terrain {
            Terrain::SecretDoor | Terrain::SecretCorridor => {
                if levitates || self.rng.below(30) >= power {
                    self.kick_hurts(x, y, "");
                } else if terrain == Terrain::SecretDoor {
                    self.kick_reveals_door(x, y);
                } else {
                    self.print_message("Crash!  You kick open a secret passage!");
                    self.exercise(A_DEX, true);
                    self.level.set_terrain_at(x, y, Terrain::Corridor);
                    self.feel_or_update_location(x, y); // We know it's gone.
                    self.display.unblock_point(x, y); // Vision.
                }
            }
            Terrain::Throne
            | Terrain::Altar
            | Terrain::Fountain
            | Terrain::Grave
            | Terrain::Sink
                if levitates =>
            {
                self.kick_empty_space(x, y);
            }
            Terrain::Throne => self.kick_throne(x, y),
            Terrain::Altar => {
                let what = if self.hero.blind() {
                    "something"
                } else {
                    "the altar"
                };
                self.you(&format!("kick {what}."));
                self.altar_wrath(x, y);
                if self.rng.below(3) == 0 {
                    self.kick_hurts(x, y, "");
                } else {
                    self.exercise(A_DEX, true);
                }
            }
            Terrain::Fountain => self.kick_fountain(x, y),
            Terrain::Grave => self.kick_grave(x, y),
            terrain if self.level.is_tree(terrain) => self.kick_tree(x, y),
            Terrain::Sink => self.kick_sink(x, y),
            Terrain::Stairs | Terrain::Ladder if self.level.door_flags_at(x, y) == LA_DOWN => {
                self.kick_empty_space(x, y);
            }
            Terrain::IronBars | Terrain::Stairs | Terrain::Ladder => self.kick_hurts(x, y, ""),
            _ if terrain <= Terrain::DrawbridgeWall => self.kick_hurts(x, y, ""),
            _ => self.kick_empty_space(x, y),
        }
    }

    /// The hero kicks open, or at least uncovers, a secret door.
    /// C: dokick.c:kick_nondoor()
    fn kick_reveals_door(&mut self, x: i16, y: i16) {
        self.secret_door_to_door(Coord { x, y });
        let flags = self.level.door_flags_at(x, y);
        // Don't "kick open" when it's locked unless it also happens to be
        // trapped.
        let what = if flags & (D_LOCKED | D_TRAPPED) == D_LOCKED {
            "Your kick uncovers"
        } else {
            "You kick open"
        };
        self.print_message(&format!("Crash!  {what} a secret door!"));
        self.exercise(A_DEX, true);
        if flags & D_TRAPPED != 0 {
            self.level.set_door_flags(x, y, |_| D_NODOOR);
            self.body_part_trapped("door", true);
        } else if flags != D_NODOOR && flags & D_LOCKED == 0 {
            self.level.set_door_flags(x, y, |_| D_ISOPEN);
        }
        self.feel_or_update_location(x, y); // We know it's gone.
        if matches!(self.level.door_flags_at(x, y), D_ISOPEN | D_NODOOR) {
            self.display.unblock_point(x, y); // Vision.
        }
    }

    /// C: dokick.c:kick_nondoor()
    fn kick_throne(&mut self, x: i16, y: i16) {
        let luck = self.luck();
        let looted = self.level.door_flags_at(x, y) != 0;
        if (luck < 0 || looted) && self.rng.below(3) == 0 {
            self.level.set_door_flags(x, y, |_| 0); // Don't leave loose ends.
            self.level.set_terrain_at(x, y, Terrain::Room);
            let gold = self.rng.roll(200);
            self.make_gold(gold.into(), x, y);
            if self.hero.blind() {
                self.print_message("CRASH!  You destroy it.");
            } else {
                self.print_message("CRASH!  You destroy the throne.");
                self.update_location(x, y);
            }
            self.exercise(A_DEX, true);
        } else if luck > 0 && self.rng.below(3) == 0 && !looted {
            let gold = self.rng.range(201, 300);
            self.make_gold(gold.into(), x, y);
            for _ in 0..(luck + 1).min(6) {
                let kind = self.catalog.random_type_in_range(
                    &mut self.rng,
                    DILITHIUM_CRYSTAL,
                    ObjectTypeId(LUCKSTONE.0 - 1),
                );
                self.make_object_at(kind, x, y, false, true);
            }
            if self.hero.blind() {
                self.you("kick something loose!");
            } else {
                self.you("kick loose some ornamental coins and gems!");
                self.update_location(x, y);
            }
            // Prevent endless milking.
            self.level.set_door_flags(x, y, |_| THRONE_LOOTED);
        } else if self.rng.below(4) == 0
            && self.hero.level.level
                < self.topology.dungeons[self.hero.level.dungeon as usize].level_count
        {
            self.floor_opens_under_hero();
        } else {
            self.kick_hurts(x, y, "");
        }
    }

    /// C: dokick.c:kick_nondoor()
    fn kick_fountain(&mut self, x: i16, y: i16) {
        let what = if self.hero.blind() {
            "something"
        } else {
            "the fountain"
        };
        self.you(&format!("kick {what}."));
        if self.rng.below(3) == 0 {
            self.kick_hurts(x, y, "");
            return;
        }
        // Make metal boots rust.
        if let Some(boots) = self.hero_extras.worn.boots
            && self.rng.below(3) != 0
            && self.water_damage_called(boots, Some("metal boots"), true)
                == crate::object::erosion::ErosionOutcome::Nothing
        {
            self.your("boots get wet.");
            // Could cause short-lived fumbling here.
        }
        self.exercise(A_DEX, true);
    }

    /// C: dokick.c:kick_nondoor()
    fn kick_grave(&mut self, x: i16, y: i16) {
        let at = Coord { x, y };
        let disturbed = self
            .level
            .cell(at)
            .expect("terrain_at() found a grave there, so it is on the map")
            .horizontal;
        if self.rng.below(4) != 0 {
            self.kick_hurts(x, y, ""); // Minor injury.
        } else if !disturbed && self.rng.below(2) == 0 {
            self.disturb_grave(Coord { x, y });
        } else {
            self.exercise(A_WIS, false);
            let alignment = self.hero.alignment;
            if matches!(self.hero_extras.role.species, PM_ARCHEOLOGIST | PM_SAMURAI)
                || (alignment.kind > 0 && alignment.record > -10)
            {
                self.adjust_alignment(-i32::from(alignment.kind).signum());
            }
            let cell = self
                .level
                .cell_mut(at)
                .expect("terrain_at() found a grave there, so it is on the map");
            cell.terrain = Terrain::Room;
            cell.door_flags = 0;
            cell.horizontal = false;
            self.make_object_at(ROCK, x, y, true, false);
            self.level.delete_engraving_at(x, y);
            if self.hero.blind() {
                // [Feel this happen if deaf?]
                self.print_message("Crack!  Something broke!");
            } else {
                self.print_message_the("headstone topples over and breaks!");
                self.update_location(x, y);
            }
        }
    }

    /// C: dokick.c:kick_nondoor()
    fn kick_tree(&mut self, x: i16, y: i16) {
        let gone = |g: &Self, species: Species| {
            g.catalog.monster_vitals[species.index()]
                .flags
                .intersects(GONE)
        };
        // Nothing, fruit or trouble? 75:23.5:1.5%
        if self.rng.below(3) != 0 {
            if self.rng.below(6) == 0
                && !gone(self, PM_KILLER_BEE)
                && self.level.door_flags_at(x, y) & TREE_SWARMED == 0
            {
                self.you_hear("a low buzzing."); // A warning.
            }
            self.kick_hurts(x, y, "");
            return;
        }
        if self.rng.below(15) != 0 && self.level.door_flags_at(x, y) & TREE_LOOTED == 0 {
            let fruit = self.make_tree_fruit(x, y);
            let luck = self.luck();
            let count = i64::from(8 - self.rng.luck_adjusted(7, luck));
            let kind = self.objects.get(fruit).kind;
            self.objects.get_mut(fruit).quantity = count;
            let weight = self.objects.weight(&self.catalog, fruit);
            self.objects.get_mut(fruit).weight = weight as u32;
            let name = self.object_name(fruit);
            if count == 1 {
                let name = an_upper(&name);
                self.print_message(&format!("{name} falls from the tree!"));
            } else {
                self.print_message(&format!("Some {name} fall from the tree!"));
            }
            let fallen = self.scatter(x, y, 2, Some(fruit), false);
            if fallen != count {
                // Scatter left some in the tree, but treefruit may not refer to
                // the correct object.
                let rest = self.make_object(kind, true, false);
                self.objects.get_mut(rest).quantity = count - fallen;
                let name = self.object_name(rest);
                self.print_message(&format!(
                    "{} {name} got caught in the branches.",
                    count - fallen
                ));
                self.free_object(rest);
            }
            self.exercise(A_DEX, true);
            self.exercise(A_WIS, true); // Discovered a new food source!
            self.update_location(x, y);
            self.level.set_door_flags(x, y, |flags| flags | TREE_LOOTED);
        } else if self.level.door_flags_at(x, y) & TREE_SWARMED == 0 {
            let luck = self.luck();
            let bees = self.rng.luck_adjusted(4, luck) + 2;
            let mut made = false;
            let mut at = Coord { x, y };
            for _ in 0..bees {
                if let Some(near) = self.nearby_position(at, PM_KILLER_BEE) {
                    at = near;
                    let flags = MM_ANGRY | MM_NOMSG;
                    made |= self.make_monster(Some(PM_KILLER_BEE), at, flags).is_some();
                }
            }
            if made {
                self.print_message("You've attracted the tree's former occupants!");
            } else {
                self.you("smell stale honey.");
            }
            self.level
                .set_door_flags(x, y, |flags| flags | TREE_SWARMED);
        } else {
            self.kick_hurts(x, y, "");
        }
    }

    /// C: dokick.c:kick_nondoor()
    fn kick_sink(&mut self, x: i16, y: i16) {
        let gone = |g: &Self, species: Species| {
            g.catalog.monster_vitals[species.index()]
                .flags
                .intersects(GONE)
        };
        let gender = self.hero_form_gender();
        if self.rng.below(5) != 0 {
            self.print_message(if self.hero.deaf() {
                "Klunk!"
            } else {
                "Klunk!  The pipes vibrate noisily."
            });
            self.exercise(A_DEX, true);
        } else if self.level.door_flags_at(x, y) & SINK_PUDDING_CAME == 0
            && self.rng.below(3) == 0
            && !gone(self, PM_BLACK_PUDDING)
        {
            if !self.hero.blind() {
                let black = self.hero.hallucination_color(&mut self.rng, Some("black"));
                self.print_message(&format!("A {black} ooze gushes up from the drain!"));
            } else if !self.hero.deaf() {
                self.you_hear("a gushing sound.");
            }
            self.make_monster(Some(PM_BLACK_PUDDING), Coord { x, y }, MM_NOMSG);
            self.exercise(A_DEX, true);
            self.update_location(x, y);
            self.level
                .set_door_flags(x, y, |flags| flags | SINK_PUDDING_CAME);
        } else if self.level.door_flags_at(x, y) & SINK_WASHER_CAME == 0
            && self.rng.below(3) == 0
            && !gone(self, PM_AMOROUS_DEMON)
        {
            // Can't resist...
            let who = if self.hero.blind() {
                "Something"
            } else {
                "The dish washer"
            };
            self.print_message(&format!("{who} returns!"));
            let male = gender == 1 || (gender == 2 && self.rng.below(2) != 0);
            let flags = MM_NOMSG | if male { MM_MALE } else { MM_FEMALE };
            if self
                .make_monster(Some(PM_AMOROUS_DEMON), Coord { x, y }, flags)
                .is_some()
            {
                self.update_location(x, y);
            }
            self.level
                .set_door_flags(x, y, |flags| flags | SINK_WASHER_CAME);
            self.exercise(A_DEX, true);
        } else if self.rng.below(3) == 0 {
            self.sink_backs_up(Coord { x, y });
        } else {
            self.kick_hurts(x, y, "");
        }
    }
}

impl HeroExtras {
    fn wears_kicking_boots(&self, objects: &ObjectStore) -> bool {
        self.worn
            .boots
            .is_some_and(|boots| objects.get(boots).kind == KICKING_BOOTS)
    }
}

impl Level {
    /// What kicking the place `at` is as a cause of death.
    /// C: dokick.c:kickstr()
    fn kicked_place_name(&self, at: Option<Coord>) -> &'static str {
        let Some(Coord { x, y }) = at else {
            return "nothing";
        };
        match self.terrain_at(x, y) {
            Terrain::Door => "a door",
            terrain if self.is_tree(terrain) => "a tree",
            terrain if terrain <= Terrain::DrawbridgeWall => "a wall",
            Terrain::SecretDoor | Terrain::SecretCorridor => "a rock",
            Terrain::Throne => "a throne",
            Terrain::Fountain => "a fountain",
            Terrain::Grave => "a headstone",
            Terrain::Sink => "a sink",
            Terrain::Altar => "an altar",
            Terrain::DrawbridgeUp | Terrain::DrawbridgeDown => "a drawbridge",
            Terrain::Stairs => "the stairs",
            Terrain::Ladder => "a ladder",
            Terrain::IronBars => "an iron bar",
            _ => "something weird",
        }
    }
}

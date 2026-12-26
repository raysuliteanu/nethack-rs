// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from teleport.c, spell.c and dungeon.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) M. Stephenson 1988
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The hero's teleports, within a level and between levels.
//!
//! C: teleport.c

use crate::action::stairs::{UTOTYPE_NONE, UTOTYPE_PORTAL};
use crate::dungeon::DungeonTopology;
use crate::dungeon::LevelAddress;
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{COLNO, ROWNO, RoomKind};
use crate::dungeon::trap::HOLD_BURIED_BALL;
use crate::game::{Game, HeroExtras, ObjectId};
use crate::hero::new_hero::{KEEN, NO_SPELL};
use crate::monster::trap_effects::{FORCETRAP, VIASITTING};
use nethack_data::support::coord::Coord;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// C: shudder_for_moment[]
const SHUDDER: &str = "shudder for a moment.";

/// How [`Game::teleport_hero_to`] moves the hero.
/// C: TELEDS_NO_FLAGS
pub(crate) const MOVE_QUIETLY: u32 = 0;
/// A ball and chain may be dragged along.
/// C: TELEDS_ALLOW_DRAG
pub(crate) const MOVE_ALLOW_DRAG: u32 = 1;
/// The hero teleports, and is told so.
/// C: TELEDS_TELEPORT
pub(crate) const MOVE_TELEPORT: u32 = 2;

/// Where a level teleport is to take the hero.
enum LevelChoice {
    Random,
    /// The level at this depth, 0 for nowhere.
    Depth(i32),
    /// Just this level, which wizard mode's menu offers.
    Picked(LevelAddress),
    /// Just this level, which a wizard named by its file.
    Named(LevelAddress),
}

impl Game {
    /// The hero goes to a random pet of theirs, if any.
    /// C: teleport.c:tele_to_rnd_pet()
    pub(crate) fn teleport_to_random_pet(&mut self) {
        let mut pet = None;
        let mut count = 0;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if !m.is_dead() && m.tameness != 0 && !m.is_off_map() {
                let at = (m.position.x, m.position.y);
                count += 1;
                if self.rng.below(count) == 0 {
                    pet = Some(at);
                }
            }
        }
        if let Some((x, y)) = pet
            && self.hero.distance_to(x, y) > 2
        {
            let x = x + self.rng.below(3) as i16 - 1;
            let y = y + self.rng.below(3) as i16 - 1;
            if crate::dungeon::level::is_on_map(x, y) && self.teleport_ok(Coord { x, y }, false) {
                self.teleport_hero_to(Coord { x, y }, MOVE_TELEPORT);
            }
        }
    }

    /// Whether the hero may teleport to `at`, onto a trap only if
    /// `trap_ok`.
    /// C: teleport.c:teleok()
    fn teleport_ok(&mut self, at: Coord, trap_ok: bool) -> bool {
        let Coord { x, y } = at;
        if !trap_ok && let Some(trap) = self.level.trap_at(Coord { x, y }) {
            let kind = i32::from(self.level.traps[trap].kind);
            let over_hole = (crate::dungeon::trap::is_pit(kind)
                || crate::dungeon::trap::is_hole(kind))
                && (self.hero.levitation() || self.flying());
            if kind != VIBRATING_SQUARE && !over_hole {
                return false;
            }
        }
        let hero = self.hero.position;
        self.hero_good_position(x, y, false)
            && self
                .level_extras
                .teleport_jump_allowed(hero.x, hero.y, x, y)
            && self.level.in_out_region(x, y)
    }

    /// Teleports the hero somewhere random on this level; false if there is
    /// nowhere to go.
    /// C: teleport.c:safe_teleds()
    pub(crate) fn teleport_hero_safely(&mut self, how: u32) -> bool {
        // Try random spots on the map.
        for _ in 0..40 {
            let x = self.rng.roll(COLNO as i32 - 1) as i16;
            let y = self.rng.below(ROWNO as i32) as i16;
            if self.teleport_ok(Coord { x, y }, false) {
                self.teleport_hero_to(Coord { x, y }, how);
                return true;
            }
        }
        // Then look at all of them, near ones first.
        let mut flags = CC_RING_PAIRS | CC_SKIP_MONS;
        if !self.hero.has_property(PASSES_WALLS) {
            flags |= CC_SKIP_INACCS;
        }
        let hero = self.hero.position;
        let mut backup = None;
        for at in self
            .level
            .collect_coordinates(&mut self.rng, hero.x, hero.y, 0, flags)
        {
            if self.teleport_ok(at, false) {
                self.teleport_hero_to(at, how);
                return true;
            }
            if backup.is_none() && self.level.trap_at(at).is_some() && self.teleport_ok(at, true) {
                backup = Some(at);
            }
        }
        if let Some(at) = backup {
            self.teleport_hero_to(at, how);
        }
        backup.is_some()
    }

    /// Teleports the hero into the vault, if there is one.
    /// C: teleport.c:vault_tele()
    fn teleport_hero_into_vault(&mut self) {
        if let Some(vault) = self.level.search_special(Some(RoomKind::Vault))
            && let Some(at) = self
                .level
                .random_room_free_spot_by_index(vault, &mut self.rng)
            && self.teleport_ok(at, false)
        {
            self.teleport_hero_to(at, MOVE_TELEPORT);
            return;
        }
        self.teleport_hero(None);
    }

    /// The hero teleports, by `scroll` if they read one.
    /// C: teleport.c:tele()
    /// C: teleport.c:scrolltele()
    pub(crate) fn teleport_hero(&mut self, scroll: Option<ObjectId>) {
        if self.no_teleport_level_for_hero() && !self.options.wizard_mode {
            self.print_message("A mysterious force prevents you from teleporting!");
            if let Some(scroll) = scroll {
                self.learn_scroll(scroll); // This is obviously a teleport scroll.
            }
            return;
        }
        // Don't show trap if "Sorry...".
        if !self.hero.eyes_blinded() {
            self.make_blinded(0, false);
        }
        if (self.hero.special_items.amulet || self.hero.is_wizards_tower_level(&self.topology))
            && self.rng.below(3) == 0
        {
            self.you_feel("disoriented for a moment.");
            // This doesn't reveal that the scroll is one of teleportation.
            if !self.options.wizard_mode || self.ask_yes_or_no("Override?") != b'y' {
                return;
            }
        }
        let blessed = scroll.is_some_and(|s| self.objects.get(s).blessed);
        let controls =
            (self.hero.has_property(TELEPORT_CONTROL) || blessed) && !self.hero.stunned();
        if controls || self.options.wizard_mode {
            if self.hero.unconscious(&self.context) {
                self.print_message("Being unconscious, you cannot control your teleport.");
            } else {
                let whom = match self.hero.steed {
                    Some(steed) => format!("you and {}", self.monster_name(steed)),
                    None => "you".to_owned(),
                };
                self.print_message(&format!("Where do {whom} want to be teleported?"));
                if let Some(scroll) = scroll {
                    self.learn_scroll(scroll);
                }
                let mut at = self.hero.position;
                let travel = self.options.instance_flags.travel_destination;
                if is_on_map(travel.x, travel.y) {
                    // The player showed some interest in traveling here;
                    // pre-suggest this coordinate.
                    at = travel;
                }
                if self.get_position(&mut at, true, Some("the desired position")) < 0 {
                    return; // Abort.
                }
                if self.teleport_ok(at, false) {
                    self.teleport_hero_to(at, MOVE_TELEPORT);
                    if self.hero.position == self.options.instance_flags.travel_destination {
                        self.options.instance_flags.travel_destination = Coord { x: 0, y: 0 };
                    }
                    return;
                }
                self.print_message("Sorry...");
            }
        }
        if let Some(scroll) = scroll {
            self.learn_scroll(scroll);
        }
        self.teleport_hero_safely(MOVE_TELEPORT);
    }

    /// The ^T command: teleports at will.
    /// C: teleport.c:dotelecmd()
    pub(crate) fn teleport_command(&mut self) -> crate::command::CommandResult {
        use crate::command::CommandResult;
        if !self.options.wizard_mode {
            return self.teleport_at_will(false); // Ignore the `m` prefix.
        }
        if !self.options.instance_flags.menu_requested {
            return self.teleport_at_will(true);
        }
        let Some(way) = self.ask_how_to_teleport() else {
            return CommandResult::OK;
        };
        if way == b'w' {
            return self.teleport_at_will(true);
        }
        let old_property = self.hero.properties[TELEPORT];
        let old_spells = self.hero_extras.spellbook.clone();
        let property = &mut self.hero.properties[TELEPORT];
        if way == b'n' {
            property.intrinsic |= I_SPECIAL; // Confer intrinsic teleportation.
        } else {
            (property.intrinsic, property.extrinsic) = (0, WornSlots::empty());
        }
        self.pretend_teleport_spell(way == b's');
        let result = self.teleport_at_will(false);
        let property = &mut self.hero.properties[TELEPORT];
        property.intrinsic = old_property.intrinsic;
        property.extrinsic = old_property.extrinsic;
        self.hero_extras.forget_teleport_pretence(&old_spells);
        result
    }

    /// Asks a wizard-mode player how to teleport: by the rules with the power
    /// ('n'), the spell ('s') or neither ('t'), or against them ('w').
    /// C: teleport.c:dotelecmd()
    fn ask_how_to_teleport(&mut self) -> Option<u8> {
        use crate::interface::window::WindowKind;
        use crate::interface::window_helpers::{
            MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SELECTED, PICK_ONE,
        };
        const WAYS: [(u8, &str); 4] = [
            (b'n', "normal ^T on demand; no spell, obey restrictions"),
            (b's', "via spellcast; no intrinsic teleport"),
            (b't', "try ^T without having it; no spell"),
            (b'w', "debug mode; ignore restrictions"),
        ];
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        for (letter, what) in WAYS {
            let flags = if letter == b'w' {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_choice(win, letter, what, flags);
        }
        self.window
            .end_menu(win, Some("Which way do you want to teleport?"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        let picks = picks?;
        // If there are two, take the one which wasn't preselected; if none, the
        // preselected one was chosen and so toggled off.
        let ways = picks.iter().map(|p| WAYS[p.line].0);
        Some(ways.clone().find(|&w| w != b'w').unwrap_or(b'w'))
    }

    /// Makes the hero know (`know`) or not know the spell of teleporting, for
    /// now.
    /// C: spell.c:tport_spell()
    fn pretend_teleport_spell(&mut self, know: bool) {
        let at = self
            .hero_extras
            .spellbook
            .iter()
            .position(|s| s.id == SPE_TELEPORT_AWAY || s.id == NO_SPELL);
        let Some(at) = at else {
            // The player's menu choice can't be honored.
            self.impossible("tport_spell: spellbook full");
            return;
        };
        let known = self.hero_extras.spellbook[at].id == SPE_TELEPORT_AWAY;
        if known && !know {
            self.hero_extras.spellbook[at].id = NO_SPELL;
        } else if !known && know {
            let level = self.catalog.object_types.types[SPE_TELEPORT_AWAY.index()].spell_level();
            let spell = &mut self.hero_extras.spellbook[at];
            spell.id = SPE_TELEPORT_AWAY;
            spell.level = level as _;
            spell.retention = KEEN;
        }
    }

    /// The hero teleports at will, whether or not they can if
    /// `break_the_rules`.
    /// C: teleport.c:dotele()
    pub(super) fn teleport_at_will(
        &mut self,
        break_the_rules: bool,
    ) -> crate::command::CommandResult {
        use crate::command::CommandResult;
        let hero = self.hero.position;
        let mut trap = self
            .level
            .trap_at(hero)
            .filter(|&t| self.level.traps[t].seen);
        let mut once = false;
        if let Some(t) = trap {
            match i32::from(self.level.traps[t].kind) {
                LEVEL_TELEP => {
                    if self.ask_yes_or_no("There is a level teleporter here. Trigger it?") == b'y' {
                        self.level_teleporter_moves_hero(t, FORCETRAP);
                        return CommandResult::TIME;
                    }
                    trap = None;
                }
                TELEP_TRAP => {
                    once = self.level.traps[t].once;
                    let mut jumps = true;
                    if once {
                        self.print_message("This is a vault teleport, usable once only.");
                        jumps = self.ask_yes_or_no("Jump in?") != b'n';
                    }
                    if jumps {
                        if once {
                            self.delete_trap(t);
                            self.update_location(hero.x, hero.y);
                        }
                        let jump = self.hero_locomotion("jump");
                        self.you(&format!("{jump} onto the teleportation trap."));
                    } else {
                        trap = None;
                    }
                }
                _ => trap = None,
            }
        }
        if trap.is_none()
            && !break_the_rules
            && let Some(result) = self.prepare_teleport_at_will()
        {
            return result;
        }
        if self.leashed_pet_is_away() {
            self.you(SHUDDER);
            return CommandResult::OK;
        }
        let fixed = trap
            .filter(|_| !once)
            .map(|t| self.level.traps[t].launch)
            .filter(|at| is_on_map(at.x, at.y));
        if trap.is_some() && once {
            self.teleport_hero_into_vault();
        } else if let Some(at) = fixed {
            self.teleport_hero_to(at, MOVE_TELEPORT);
        } else {
            self.options.instance_flags.travel_destination = Coord { x: 0, y: 0 };
            self.teleport_hero(None);
        }
        self.leashed_pet_is_away();
        if trap.is_none() {
            self.more_hungry(100);
        }
        CommandResult::TIME
    }

    /// The hero gathers what it takes to teleport at will, or to cast the
    /// spell: the command's result if it ends there.
    /// C: teleport.c:dotele()
    fn prepare_teleport_at_will(&mut self) -> Option<crate::command::CommandResult> {
        use crate::command::CommandResult;
        let mut casts = false;
        let able = self.hero.teleportation();
        let wizard = self.hero_extras.role.species == PM_WIZARD;
        let level = self.hero.experience_level;
        let natural = self
            .creature_type(crate::monster::traits::Creature::Hero)
            .can_teleport();
        if !able || (level < if wizard { 8 } else { 12 } && !natural) {
            // Try to use the spell.
            let spell = self.hero_extras.spell_index(SPE_TELEPORT_AWAY);
            let fresh = spell.is_some_and(|i| self.hero_extras.spellbook[i].retention > KEEN / 10);
            casts = fresh && !self.hero.confusion();
            if !casts {
                self.you(if able {
                    "are not able to teleport at will."
                } else if spell.is_some() {
                    "can't cast that spell."
                } else {
                    "don't know that spell."
                });
                return Some(CommandResult::OK);
            }
        }
        let spell_level = self.catalog.object_types.types[SPE_TELEPORT_AWAY.index()].spell_level();
        let energy = 5 * i32::from(spell_level);
        let trouble = if self.hero.nutrition <= 10 {
            Some("are too weak from hunger")
        } else if self.current_attribute(A_STR) < 4 {
            Some("lack the strength")
        } else if energy > self.hero.energy {
            Some("lack the energy")
        } else {
            None
        };
        if let Some(trouble) = trouble {
            let what = if casts {
                "for a teleport spell"
            } else {
                "to teleport"
            };
            self.you(&format!("{trouble} {what}."));
            return Some(CommandResult::OK);
        }
        if self.check_capacity(Some("Your concentration falters from carrying so much.")) {
            return Some(CommandResult::TIME); // This counts as a move.
        }
        if casts {
            // Energy cost is deducted in spelleffects().
            self.exercise(A_WIS, true);
            if self
                .spell_effects(SPE_TELEPORT_AWAY, true)
                .contains(CommandResult::TIME)
            {
                return Some(CommandResult::TIME);
            }
            return Some(CommandResult::OK);
        }
        // Bypassing spelleffects(); apply energy cost directly.
        self.hero.energy -= energy;
        self.display.state.update_status = true;
        None
    }

    /// The depth of the level that the player calls `name`, or 0 if the hero
    /// cannot go there.
    /// C: dungeon.c:lev_by_name()
    /// C: dungeon.c:find_mapseen_by_str()
    /// C: dungeon.c:find_level()
    fn level_by_name(&self, name: &str) -> i32 {
        let here = self.hero.level;
        let named = |name: &str| self.topology.named_levels.get(name).copied();
        let valley = named("valley").map(|l| l.dungeon);
        let medusa = named("medusa").map(|l| l.dungeon);
        let reachable = |to: LevelAddress| {
            let (from, to) = (Some(here.dungeon), Some(to.dungeon));
            from == to || (from == valley && to == medusa) || (from == medusa && to == valley)
        };
        let visited = |l: LevelAddress| {
            self.options.wizard_mode || self.dungeon_state.seen_levels.contains_key(&l)
        };
        // Look at the player's custom level annotations first.
        let annotated = self.dungeon_state.seen_levels.iter().find(|(_, seen)| {
            seen.annotation
                .as_ref()
                .is_some_and(|a| a.eq_ignore_ascii_case(name))
        });
        let mut name = name.to_owned();
        let known = match annotated {
            Some((&address, _)) => Some(address),
            None => {
                // Allow strings like "the oracle level" to find "oracle".
                if name
                    .get(..4)
                    .is_some_and(|s| s.eq_ignore_ascii_case("the "))
                {
                    name.drain(..4);
                }
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(" level") {
                    name.truncate(name.len() - 6);
                }
                if name.eq_ignore_ascii_case("gehennom") || name.eq_ignore_ascii_case("hell") {
                    name = if self.topology.in_v_tower(here) {
                        " to Vlad's tower"
                    } else {
                        "valley"
                    }
                    .to_owned();
                } else if name.eq_ignore_ascii_case("delphi") {
                    // Oracle says "welcome to Delphi" so recognize that name.
                    name = "oracle".to_owned();
                }
                self.topology
                    .special_levels
                    .iter()
                    .find(|l| l.definition.name.eq_ignore_ascii_case(&name))
                    .map(|l| l.address)
            }
        };
        if let Some(level) = known {
            return if reachable(level) && visited(level) {
                self.topology.depth(level)
            } else {
                0
            };
        }
        // Not a specific level; try branch names.
        let branch = |name: &str| {
            self.topology.connections.iter().find(|b| {
                let dungeon = &self.topology.dungeon(b.end2).definition.name;
                dungeon.eq_ignore_ascii_case(name)
                    || dungeon
                        .strip_prefix("The ")
                        .is_some_and(|d| d.eq_ignore_ascii_case(name))
            })
        };
        let found = branch(&name).or_else(|| {
            // "<branch> to Xyzzy"
            let at = name.to_ascii_lowercase().find(" to ")?;
            branch(&name[at + 4..])
        });
        let Some(found) = found.filter(|b| visited(b.end1) && visited(b.end2)) else {
            return 0;
        };
        let to = if found.end1.dungeon == here.dungeon {
            found.end1
        } else {
            found.end2
        };
        if reachable(to) {
            self.topology.depth(to)
        } else {
            0
        }
    }

    /// Asks the player for a level. `None` if they think better of it.
    /// C: teleport.c:level_tele()
    fn ask_for_level(&mut self) -> Option<LevelChoice> {
        let mut query = "To what level do you want to teleport?".to_owned();
        let mut tries = 0;
        let depth = loop {
            // With the `m` prefix, the menu comes first.
            let menu_first = std::mem::take(&mut self.options.instance_flags.menu_requested);
            if menu_first && self.options.wizard_mode {
                return self.pick_level_to_go_to().map(LevelChoice::Picked);
            }
            tries += 1;
            if tries == 2 {
                query.push_str(if self.options.wizard_mode {
                    " [type a number, name, or ? for a menu]"
                } else {
                    " [type a number or name]"
                });
            }
            let answer = self.ask_line(&query);
            if answer == "*" {
                return Some(LevelChoice::Random);
            }
            if self.hero.confusion() {
                let luck = self.luck();
                if self.rng.luck_adjusted(5, luck) != 0 {
                    self.print_message("Oops...");
                    return Some(LevelChoice::Random);
                }
            }
            if answer == "\x1b" {
                return None; // Cancelled.
            }
            if self.options.wizard_mode
                && let Some(to) = self
                    .topology
                    .special_level_by_file_name(&self.hero_extras, &answer)
            {
                return Some(LevelChoice::Named(to));
            }
            if self.options.wizard_mode && answer == "?" {
                return self.pick_level_to_go_to().map(LevelChoice::Picked);
            }
            let mut depth = self.level_by_name(&answer);
            if depth == 0 {
                depth = nethack_data::support::util::leading_integer(&answer);
            }
            let digits = answer.strip_prefix('-').unwrap_or(&answer);
            if depth != 0 || digits.starts_with(|c: char| c.is_ascii_digit()) || tries >= 10 {
                break depth;
            }
        };
        Some(if depth == 0 && tries >= 10 {
            LevelChoice::Random // No dungeon escape via this route.
        } else {
            LevelChoice::Depth(depth)
        })
    }

    /// A wizard-mode player picks a level from a menu. Whoever goes to the
    /// endgame without the Amulet gets one.
    /// C: teleport.c:level_tele()
    fn pick_level_to_go_to(&mut self) -> Option<LevelAddress> {
        let to = self.pick_level_from_menu()?;
        if self.topology.in_endgame(to)
            && !self.topology.in_endgame(self.hero.level)
            && !self.hero.special_items.amulet
        {
            let amulet = self.make_object(AMULET_OF_YENDOR, true, false);
            let amulet = self.add_to_inventory(amulet);
            self.print_inventory_item("Endgame prerequisite:", amulet, 0);
        }
        Some(to)
    }

    /// The hero teleports to another level, which they choose if they can.
    /// C: teleport.c:level_tele()
    pub(crate) fn level_teleport_hero(&mut self) {
        let here = self.hero.level;
        if !self.options.wizard_mode
            && (self.hero.special_items.amulet
                || self.topology.in_endgame(here)
                || self.topology.in_sokoban(here))
        {
            self.you_feel("very disoriented for a moment.");
            return;
        }
        let mut depth = None;
        let mut picked = None;
        if (self.hero.has_property(TELEPORT_CONTROL) && !self.hero.stunned())
            || self.options.wizard_mode
        {
            match self.ask_for_level() {
                None => return,
                Some(LevelChoice::Depth(0)) => return self.hero_goes_nowhere(),
                Some(LevelChoice::Picked(to)) => {
                    picked = Some(to);
                    depth = Some(self.topology.depth(to));
                }
                Some(LevelChoice::Named(to)) => {
                    // C takes the depth of the hero's level here.
                    picked = Some(to);
                    depth = Some(self.topology.depth(here));
                }
                Some(LevelChoice::Depth(chosen)) => {
                    if self.topology.is_named(here, "knox") && chosen > 0 {
                        self.you(SHUDDER);
                        return;
                    }
                    // In the quest, the player gives the level of that dungeon.
                    let start = self.topology.dungeon(here).depth_start.unwrap_or(0);
                    depth = Some(if self.topology.in_quest(here) && chosen > 0 {
                        chosen + start - 1
                    } else {
                        chosen
                    });
                }
                Some(LevelChoice::Random) => {}
            }
        }
        let mut depth = match depth {
            Some(depth) => depth,
            None => {
                // Involuntary level tele.
                let depth = self
                    .hero
                    .random_teleport_level(&self.topology, &mut self.rng);
                if depth == self.topology.depth(here) {
                    self.you(SHUDDER);
                    return;
                }
                depth
            }
        };
        if self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_BURIED_BALL {
            self.buried_ball_to_punishment();
        }
        if self.leashed_pet_is_away() && picked.is_none() {
            self.you(SHUDDER);
            return;
        }
        if self.topology.in_endgame(here) {
            // The hero must already be in wizard mode.
            let levels = i32::from(self.topology.dungeon(here).level_count);
            if depth >= 0 || depth <= -levels {
                self.you_cant("get there from here.");
                return;
            }
            let to = LevelAddress {
                dungeon: here.dungeon,
                level: (levels + depth) as i16,
            };
            self.hero
                .schedule_level_change(&mut self.context, to, UTOTYPE_NONE, None, None);
            return;
        }
        if depth < 0 && picked.is_none() {
            self.hero_rises_above_the_clouds(depth);
            return;
        }
        let start = self.topology.dungeon(here).depth_start.unwrap_or(0);
        let count = i32::from(self.topology.dungeon(here).level_count);
        let named = |g: &Self, name: &str| g.topology.named_levels.get(name).copied();
        let medusa = named(self, "medusa").map(|l| l.dungeon);
        let to = if let Some(to) = picked {
            to // No further validation needed.
        } else if Some(here.dungeon) == medusa && depth >= start + count {
            // Go straight to the Valley.
            LevelAddress {
                dungeon: named(self, "valley")
                    .expect("the dungeon has a Valley, which a save file must name")
                    .dungeon,
                level: 1,
            }
        } else {
            let branch = if self.topology.in_quest(here) {
                named(self, "x-strt")
            } else if self.topology.in_mines(here) {
                named(self, "minend")
            } else {
                named(self, "sanctum")
            }
            .expect("the dungeon has these levels, which a save file must name");
            let dungeon = self.topology.dungeon(branch);
            let deepest = dungeon.depth_start.unwrap_or(0) + i32::from(dungeon.level_count) - 1;
            // The way to the sanctum opens with the invocation.
            if !self.options.wizard_mode
                && self.topology.in_hell(here)
                && !self.hero.events.invoked
                && depth >= deepest
            {
                depth = deepest - 1;
                self.print_message("Sorry...");
            }
            // No teleporting out of quest dungeon.
            if self.topology.in_quest(here) {
                depth = depth.max(self.topology.depth(branch));
            }
            // The player wants depth, not dungeon level.
            let to = self.topology.get_level(here, depth);
            if to == here && depth != self.topology.depth(here) {
                let from = if depth > deepest { "anywhere" } else { "here" };
                self.you_cant(&format!("get there from {from}."));
                return;
            }
            to
        };
        let arrival = self
            .flags
            .verbose
            .then_some("You materialize on a different level!");
        self.hero
            .schedule_level_change(&mut self.context, to, UTOTYPE_NONE, None, arrival);
    }

    /// The hero chose a level above the dungeon, and leaves it unless they die.
    /// C: teleport.c:level_tele()
    fn hero_rises_above_the_clouds(&mut self, depth: i32) {
        if self.hero.previous_shops[0] != 0 {
            // Take unpaid inventory items off of shop bills.
            self.level_generation.making_level = true; // Suppress map update.
            let shops = self.hero.previous_shops;
            self.hero_left_shop(&shops, true);
            // You're now effectively out of the shop.
            self.hero.previous_shops[0] = 0;
            self.hero.shops[0] = 0;
            self.level_generation.making_level = false;
        }
        let mut killer = None;
        if depth <= -10 {
            self.you("arrive in heaven.");
            self.verbalize("Thou art early, but we'll admit thee.");
            killer = Some("went to heaven prematurely".to_owned());
        } else if depth == -9 {
            self.you_feel("deliriously happy.");
            self.print_message("(In fact, you're on Cloud 9!)");
            let messages = self.interface.windows.message;
            self.window.display_window(messages, false);
        } else {
            self.you("are now high above the clouds...");
        }
        let how = if killer.is_some() {
            "" // Arrival in heaven is pending.
        } else if self.hero.levitation() {
            "float gently down to earth"
        } else if self.flying() {
            "fly down to the ground"
        } else {
            self.print_message("Unfortunately, you don't know how to fly.");
            self.you("plummet a few thousand feet to your death.");
            let his = if self.flags.female { "her" } else { "his" };
            killer = Some(format!(
                "teleported out of the dungeon and fell to {his} death"
            ));
            ""
        };
        let how = if let Some(killer) = killer {
            // Set specific death location; this also suppresses bones.
            let here = self.hero.level;
            self.hero.level = LevelAddress {
                dungeon: 0,
                level: if depth <= -10 { -10 } else { 0 },
            };
            self.hero_dies(
                crate::end_of_game::Death::Died,
                crate::end_of_game::Killer::Plain(&killer),
            );
            // The hero has been life-saved, but now has left the dungeon...
            self.hero.level = here; // So escape code works.
            "find yourself back on the surface"
        } else {
            how
        };
        self.you(&format!("{how}."));
        let surface = LevelAddress {
            dungeon: 0,
            level: 0, // Escape the dungeon.
        };
        let arrival = self
            .flags
            .verbose
            .then_some("You materialize on a different level!");
        self.hero
            .schedule_level_change(&mut self.context, surface, UTOTYPE_NONE, None, arrival);
    }

    /// The hero chose level 0.
    /// C: teleport.c:level_tele()
    fn hero_goes_nowhere(&mut self) {
        if self.ask_yes_no("Go to Nowhere.  Are you sure?", "ynq", b'q', true) != b'y' {
            return;
        }
        let silent = self
            .creature_type(crate::monster::traits::Creature::Hero)
            .is_silent();
        let how = if silent { "writhe" } else { "scream" };
        self.you(&format!("{how} in agony as your body begins to warp..."));
        let messages = self.interface.windows.message;
        self.window.display_window(messages, false);
        self.you("cease to exist.");
        if self.hero_extras.inventory.is_some() {
            let hero = self.hero.position;
            let surface = self.surface(hero.x, hero.y);
            self.your(&format!("possessions land on the {surface} with a thud."));
        }
        self.hero_dies(
            crate::end_of_game::Death::Died,
            crate::end_of_game::Killer::Plain("committed suicide"),
        );
        self.print_message("An energized cloud of dust begins to coalesce.");
        let gather = if self.hero_extras.inventory.is_some() {
            ", and you gather up all your possessions"
        } else {
            ""
        };
        self.your(&format!("body rematerializes{gather}."));
    }

    /// The hero enters magic portal `trap`.
    /// C: teleport.c:domagicportal()
    pub(super) fn portal_moves_hero(&mut self, trap: usize) {
        use crate::hero::attributes::TIMEOUT;
        if self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_BURIED_BALL {
            self.buried_ball_to_punishment();
        }
        if self.leashed_pet_is_away() {
            self.you(SHUDDER);
            return;
        }
        // If landed from another portal, do nothing.
        if self.hero.level != self.hero.previous_level {
            return;
        }
        self.you("activated a magic portal!");
        if self.topology.in_endgame(self.hero.level) && !self.hero.special_items.amulet {
            self.you_feel("dizzy for a moment, but nothing happens...");
            return;
        }
        let to = self.level.traps[trap].destination;
        if to.level == -1 || to.dungeon == -1 {
            // A portal that a wizard wished for leads nowhere.
            self.you("feel nostalgic for the Great Smoky Mountains.");
            return;
        }
        let tutorial = self.topology.special_dungeons.tutorial;
        if self.hero.level.dungeon == tutorial && to.dungeon != tutorial {
            // Back to regular play, by the stairs.
            let text = Some("Resuming regular play.");
            self.hero.schedule_level_change(
                &mut self.context,
                to,
                crate::action::stairs::UTOTYPE_ATSTAIRS,
                text,
                None,
            );
            return;
        }
        let dizzy = if self.hero.stunned() {
            "You feel dizzier."
        } else {
            "You feel slightly dizzy."
        };
        let already = self.hero.properties[STUNNED].intrinsic & TIMEOUT;
        self.make_stunned(already + 3, false);
        self.hero
            .schedule_level_change(&mut self.context, to, UTOTYPE_PORTAL, Some(dizzy), None);
    }

    /// Teleportation trap `trap` goes off under the hero.
    /// C: teleport.c:tele_trap()
    pub(super) fn teleport_trap_moves_hero(&mut self, trap: usize) {
        // Landing on another trap doesn't set that off.
        if self.context.loop_state.in_teleport_trap {
            return;
        }
        self.context.loop_state.in_teleport_trap = true;
        self.teleport_trap_goes_off(trap);
        self.context.loop_state.in_teleport_trap = false;
    }

    /// C: teleport.c:tele_trap()
    fn teleport_trap_goes_off(&mut self, trap: usize) {
        let hero = self.hero.position;
        let protected = self.hero.has_property(ANTIMAGIC);
        if protected
            || self.topology.in_endgame(self.hero.level)
            || self.no_teleport_level_for_hero()
        {
            if protected {
                self.shield_effect(hero.x, hero.y);
            }
            self.you_feel("a wrenching sensation.");
            return;
        }
        if self.leashed_pet_is_away() {
            self.you(SHUDDER);
            return;
        }
        let t = &self.level.traps[trap];
        let to = t.launch; // Where a fixed teleport trap leads.
        if t.once {
            self.delete_trap(trap);
            self.update_location(hero.x, hero.y); // Get rid of trap symbol.
            self.teleport_hero_into_vault();
        } else if is_on_map(to.x, to.y) {
            self.record_hero_track();
            if let Some(monster) = self.level.monster_at_position(to.x, to.y) {
                let species = self.monsters.get(monster).species;
                let Some(at) = self.nearby_position(to, species) else {
                    self.you(SHUDDER);
                    return;
                };
                self.relocate_monster_to(monster, at);
            }
            self.teleport_hero_to(to, MOVE_TELEPORT);
        } else {
            self.teleport_hero(None);
        }
    }

    /// Level teleporter `trap` goes off under the hero.
    /// C: teleport.c:level_tele_trap()
    pub(super) fn level_teleporter_moves_hero(&mut self, trap: usize, flags: u32) {
        use crate::hero::attributes::TIMEOUT;
        let intentional = flags & (VIASITTING | FORCETRAP) != 0;
        let how = if intentional {
            "trigger".to_owned()
        } else {
            format!("{} onto", self.hero_locomotion("step"))
        };
        self.you(&format!("{how} a level teleport trap!"));
        let hero = self.hero.position;
        let protected = self.hero.has_property(ANTIMAGIC) && !intentional;
        if protected {
            self.shield_effect(hero.x, hero.y);
        }
        if protected || self.topology.in_endgame(self.hero.level) {
            self.you_feel("a wrenching sensation.");
            return;
        }
        self.delete_trap(trap);
        self.update_location(hero.x, hero.y); // Get rid of trap symbol.
        self.level_teleport_hero();
        let controls = self.hero.has_property(TELEPORT_CONTROL);
        if self.hero.hallucination() || controls {
            let how = if self.hero.hallucination() {
                "oriented"
            } else {
                "centered"
            };
            self.you(&format!("briefly feel {how}."));
        } else {
            let more = if self.hero.confusion() {
                "even more "
            } else {
                ""
            };
            self.you_feel(&format!("{more}disoriented."));
        }
        // Do this after processing the level teleportation attempt because
        // being confused can affect the outcome ("Oops" result).
        if !controls {
            let already = self.hero.properties[CONFUSION].intrinsic & TIMEOUT;
            self.make_confused(already + 3, false);
        }
    }

    /// Whether the hero cannot teleport on this level.
    /// C: teleport.c:noteleport_level(), for the hero
    pub(crate) fn no_teleport_level_for_hero(&self) -> bool {
        self.no_teleport_level_for(&self.creature_type(crate::monster::traits::Creature::Hero))
    }

    /// Moves the hero to `new_position`, as `how` (`MOVE_*`) says.
    /// C: teleport.c:teleds()
    pub(crate) fn teleport_hero_to(&mut self, new_position: Coord, how: u32) {
        let Coord { x: new_x, y: new_y } = new_position;
        use crate::hero::teleport::{MOVE_ALLOW_DRAG, MOVE_TELEPORT};
        let rooms = self.hero.rooms;
        let vault_guard = if self.level.vault_occupied(&rooms) != 0 {
            self.find_vault_guard()
        } else {
            None
        };
        if self.hero.trap_type == crate::dungeon::trap::HOLD_BURIED_BALL {
            self.buried_ball_to_punishment(); // Unearth it.
        }
        // If they have to move the ball, then drag it if distance is 1 and
        // dragging is allowed; otherwise they are teleporting, so it leaves
        // the map and follows.
        let mut ball_active = self
            .hero_extras
            .worn
            .ball
            .is_some_and(|ball| self.objects.get(ball).location != crate::object::OBJ_FREE);
        let here = self.hero.position;
        let step =
            nethack_data::support::util::chebyshev_distance(here, Coord { x: new_x, y: new_y });
        let mut may_drag = how & MOVE_ALLOW_DRAG != 0
            && ball_active
            && self.near_capacity() <= crate::hero::movement::SLT_ENCUMBER
            && step <= 1;
        let mut ball_in_range = false;
        if let Some(ball) = self.hero_extras.worn.ball.filter(|_| ball_active) {
            let o = self.objects.get(ball);
            let (x, y) = (o.position.x, o.position.y);
            if !self.objects.carried(ball)
                && nethack_data::support::util::chebyshev_distance(
                    Coord { x: new_x, y: new_y },
                    Coord { x, y },
                ) <= 2
            {
                ball_in_range = true; // Don't have to move the ball.
            } else if !may_drag {
                self.lift_ball_and_chain(); // Have to move the ball.
            }
        }
        self.free_hero_from_trap(false);
        let was_swallowed = self.hero.swallowed;
        self.hero.set_stuck_to(&mut self.display, None);
        let (x0, y0) = (self.hero.position.x, self.hero.position.y);
        self.hero.previous_position.x = x0;
        self.hero.previous_position.y = y0;
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let is_mimic = you.symbol == nethack_data::tables::ids::S_MIMIC;
        if !self.hero_hide_under() && is_mimic {
            // Mimics stop being unnoticed.
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
        }
        if was_swallowed {
            if self.hero_extras.worn.ball.is_some() {
                // Ball&chain are off map while swallowed.
                ball_active = true;
                ball_in_range = false;
                may_drag = false;
            }
            self.redraw_screen();
        }
        if ball_active && (ball_in_range || may_drag) {
            if let Some(drag) = self.drag_ball(Coord { x: new_x, y: new_y }, may_drag) {
                self.settle_ball_and_chain(drag);
            } else {
                // Dragging fails if hero is encumbered beyond 'burdened'. The
                // ball might've been cleared via drag_ball -> spoteffects ->
                // dotrap -> magic trap unless dragging is disallowed.
                ball_active =
                    self.hero_extras.worn.ball.is_some_and(|ball| {
                        self.objects.get(ball).location != crate::object::OBJ_FREE
                    });
                if ball_active {
                    self.lift_ball_and_chain(); // To match placing it below.
                }
            }
        }
        // Must set the position after drag_ball(), which may need to know the
        // old position if allow_drag is true.
        self.hero_on_new_position(new_x, new_y);
        // While the hero is changing levels, that also changed these.
        let (x0, y0) = (self.hero.previous_position.x, self.hero.previous_position.y);
        self.fill_pit(x0, y0);
        if ball_active && self.hero_extras.chain_is_free(&self.objects) {
            self.place_ball_and_chain(); // Put it back if it was taken off map.
        }
        self.level.update_hero_regions(&self.hero);
        self.update_location(x0, y0);
        self.see_monsters();
        self.display.vision.full_recalc = true;
        self.set_multi_turn(0);
        self.options.accessibility.notices_blocked += 1;
        self.recalculate_vision(0);
        if how & MOVE_TELEPORT != 0 && self.flags.verbose {
            let what = if (new_x, new_y) == (x0, y0) {
                "the same"
            } else {
                "a different"
            };
            self.you(&format!("materialize in {what} location!"));
        }
        if self.level.terrain_at(new_x, new_y) != self.level.terrain_at(x0, y0) {
            self.switch_terrain();
        }
        // The guard's alarm should come before a room's entry message.
        if let Some(guard) = vault_guard
            && self
                .level
                .in_rooms(new_x, new_y, Some(crate::dungeon::level::RoomKind::Vault))
                .is_empty()
        {
            let rooms = std::mem::take(&mut self.hero.rooms);
            self.hero_left_vault(guard);
            self.hero.rooms = rooms;
        }
        self.spot_effects(true);
        self.invocation_message();
        self.options.accessibility.notices_blocked -= 1;
        self.notice_all_monsters(true);
    }
}

impl DungeonTopology {
    /// The special level whose file is called `name`, or else the level
    /// `name` of the hero's role's quest ("strt" for "Arc-strt").
    /// C: dungeon.c:find_level_substr()
    fn special_level_by_file_name(
        &self,
        hero_extras: &HeroExtras,
        name: &str,
    ) -> Option<LevelAddress> {
        let find = |name: &str| {
            self.special_levels
                .iter()
                .find(|l| l.definition.name.eq_ignore_ascii_case(name))
                .map(|l| l.address)
        };
        find(name).or_else(|| {
            let role = hero_extras.role.file_code?;
            find(&format!("{role}-{name}"))
        })
    }
}

impl HeroExtras {
    /// Undoes `pretend_teleport_spell()`, given the spells before it.
    /// C: spell.c:tport_spell()
    fn forget_teleport_pretence(&mut self, old_spells: &[crate::hero::new_hero::KnownSpell]) {
        for (spell, old) in self.spellbook.iter_mut().zip(old_spells) {
            if spell.id != old.id {
                *spell = *old;
            }
        }
    }
}

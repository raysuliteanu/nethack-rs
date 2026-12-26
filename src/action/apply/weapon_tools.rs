// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from apply.c and uhitm.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Whips, grappling hooks and polearms.
//! C: apply.c
//! C: uhitm.c

use super::{CANT_REACH, CANT_SEE_SPOT, NOT_ENOUGH_ROOM, WHERE_TO_HIT, display_positions};
use crate::command::CommandResult;
use crate::command::look::{glyph_is_statue, glyph_object};
use crate::display::{glyph_is_invisible, glyph_is_map_symbol, glyph_map_symbol};
use crate::dungeon::level::Terrain;
use crate::game::{Game, MonsterId, ObjectId};
use crate::interface::window::WindowKind;
use crate::interface::window_helpers::{MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_ONE};
use crate::monster::body_parts::{FOOT, HAND};
use crate::monster::traits::Creature;
use crate::object::names::grammar::an;
use crate::object::names::grammar::plural;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::integer_sqrt;
use nethack_data::tables::ids::*;

/// C macro: apply.c:glyph_is_poleable()
fn glyph_is_polearm_target(glyph: i32) -> bool {
    crate::display::glyph_is_monster(glyph) || glyph_is_invisible(glyph) || glyph_is_statue(glyph)
}

/// C: apply.c:get_valid_polearm_position()
fn is_valid_polearm_position(game: &Game, x: i16, y: i16) -> bool {
    if !crate::dungeon::level::is_on_map(x, y) {
        return false;
    }
    let (min, max) = game.context.loop_state.polearm_range;
    (min..=max).contains(&game.hero.distance_to(x, y))
        && (game.display.vision.can_see_location(x, y)
            || (game.display.vision.could_see(x, y)
                && glyph_is_polearm_target(game.glyph_at(x, y))))
}

/// C: apply.c:display_polearm_positions()
fn display_polearm_positions(game: &mut Game, on_off: bool) {
    display_positions(game, on_off, 3, is_valid_polearm_position, true);
}

/// C: apply.c:can_grapple_location()
fn can_grapple_location(game: &Game, x: i16, y: i16) -> bool {
    crate::dungeon::level::is_on_map(x, y)
        && game.display.vision.can_see_location(x, y)
        && game.hero.distance_to(x, y) <= game.grapple_range()
}

/// C: apply.c:display_grapple_positions()
fn display_grapple_positions(game: &mut Game, on_off: bool) {
    display_positions(game, on_off, 3, can_grapple_location, false);
}

impl Game {
    /// C: apply.c:use_whip()
    pub(crate) fn use_whip(&mut self, object: ObjectId) -> CommandResult {
        if Some(object) != self.hero_extras.worn.weapon {
            return self.wield_to_apply(object, "lash");
        }
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        if self.hero.swallowed {
            self.print_message("There is not enough room to flick your bullwhip.");
            return CommandResult::TIME;
        }
        self.hero.confused_direction(&mut self.rng, false);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (dx, dy, dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        let (target_x, target_y) = (hero_x + dx as i16, hero_y + dy as i16);
        if !crate::dungeon::level::is_on_map(target_x, target_y) {
            self.you("miss.");
            return CommandResult::OK;
        }
        let target = self.level.monster_at_position(target_x, target_y);
        let dexterity = i32::from(self.current_attribute(A_DEX));
        let mut proficient = i32::from(self.hero_extras.role.species == PM_ARCHEOLOGIST);
        if dexterity < 6 {
            proficient -= 1;
        } else if dexterity >= 14 {
            proficient += dexterity - 14;
        }
        if self.hero.fumbling() {
            proficient -= 1;
        }
        let proficient = proficient.clamp(0, 3);
        let liquid = matches!(
            self.level.terrain_at(target_x, target_y),
            Terrain::Water | Terrain::LavaWall
        );
        let here_wet = self.is_pool(hero_x, hero_y) || self.level.is_lava(hero_x, hero_y);
        if self.underwater() {
            self.print_message("There is too much resistance to flick your bullwhip.");
        } else if dz < 0 {
            let ceiling = self.ceiling(Coord {
                x: hero_x,
                y: hero_y,
            });
            self.you(&format!("flick a bug off of the {ceiling}."));
        } else if (dz > 0 || (dx == 0 && dy == 0))
            && (dz != 0 || !liquid)
            && let Some(steed) = self.hero.steed
            && self.rng.below(proficient + 2) == 0
        {
            // Sometimes you hit your steed by mistake.
            let name = self.monster_name(steed);
            self.you(&format!("whip {name}!"));
            self.kick_steed();
        } else if (dz == 0 && liquid) || ((dz > 0 || (dx == 0 && dy == 0)) && here_wet) {
            self.you("cause a small splash.");
            if self.level.terrain_at(target_x, target_y) == Terrain::LavaWall && dz == 0 {
                self.fire_damage(object, false, target_x, target_y);
            } else if self.level.is_lava(hero_x, hero_y) {
                self.fire_damage(object, false, hero_x, hero_y);
            }
        } else if dz > 0 || (dx == 0 && dy == 0) {
            if self.hero.levitation() || self.flying() || self.hero.steed.is_some() {
                let top = self.level.objects_at[crate::dungeon::level::cell_index(hero_x, hero_y)];
                if let Some(top) = top {
                    let o = self.objects.get(top);
                    let horse = [PM_PONY, PM_HORSE, PM_WARHORSE].map(|s| i32::from(s.0));
                    if o.kind == CORPSE && horse.contains(&o.corpse_species) {
                        self.print_message("Why beat a dead horse?");
                        return CommandResult::TIME;
                    }
                    if proficient != 0 {
                        let name = an(&self.singular(top, Game::object_name));
                        let floor = self.surface(hero_x, hero_y);
                        self.you(&format!("wrap your bullwhip around {name} on the {floor}."));
                        let luck = self.luck();
                        if self.rng.luck_adjusted(6, luck) != 0
                            || self.pickup_object(top, 1, true) < 1
                        {
                            self.print_message("The bullwhip slips free.");
                        }
                        return CommandResult::TIME;
                    }
                }
            }
            let damage = self.rng.roll(2)
                + self.strength_damage_bonus()
                + i32::from(self.objects.get(object).special);
            let foot = self.hero.body_part(&self.catalog, FOOT);
            self.you(&format!("hit your {foot} with your bullwhip."));
            let damage = self.hero.maybe_half_physical_damage(damage.max(1));
            let (him, his) = if self.flags.female {
                ("her", "her")
            } else {
                ("him", "his")
            };
            let story = format!("killed {him}self with {his} bullwhip");
            self.lose_hit_points(damage, crate::end_of_game::Killer::Plain(&story));
        } else if (self.hero.fumbling() || self.hero.glib()) && self.rng.below(5) == 0 {
            let hand = self.hero.body_part(&self.catalog, HAND);
            self.print_message_the(&format!("bullwhip slips out of your {hand}."));
            self.drop_carried(object);
        } else if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT
        {
            return self.whip_out_of_pit(
                target,
                Coord {
                    x: target_x,
                    y: target_y,
                },
                proficient,
            );
        } else if let Some(monster) = target {
            return self.whip_monster(
                monster,
                Coord {
                    x: target_x,
                    y: target_y,
                },
                proficient,
            );
        } else {
            let hero_level = self.hero.level;
            if self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water")
            {
                self.you("snap your whip through thin air.");
            } else {
                self.print_message("Snap!");
            }
        }
        CommandResult::TIME
    }

    /// The hero, in a pit, tries to pull themself out by what is at `at`, or
    /// whips the `target` there.
    /// C: apply.c:use_whip()
    fn whip_out_of_pit(
        &mut self,
        target: Option<MonsterId>,
        at: Coord,
        proficient: i32,
    ) -> CommandResult {
        let mut anchor = if self
            .level
            .object_kind_at(&self.objects, BOULDER, at.x, at.y)
        {
            Some("a boulder".to_owned())
        } else if self.level.terrain_at(at.x, at.y).is_furniture() {
            Some("something".to_owned())
        } else {
            None
        };
        if let Some(monster) = target {
            // If a big monster is known to be present, target it in preference
            // to boulder or furniture; if any small or medium monster is
            // present, or an unseen big one, use the boulder or furniture if
            // available, otherwise attack.
            if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_big()
                && self.can_spot_monster(monster)
            {
                anchor = Some(self.monster_name(monster));
            }
            if anchor.is_none() {
                return self.whip_monster(monster, at, proficient);
            }
        }
        let Some(anchor) = anchor else {
            self.print_message("Snap!");
            return CommandResult::TIME;
        };
        self.you(&format!("wrap your bullwhip around {anchor}."));
        if proficient != 0 && self.rng.below(proficient + 2) != 0 {
            let spot = if target.is_some() {
                self.nearby_position(at, self.hero.current_species)
            } else {
                Some(at)
            };
            if let Some(spot) = spot {
                self.you("yank yourself out of the pit!");
                self.free_hero_from_trap(true);
                self.teleport_hero_to(spot, crate::hero::teleport::MOVE_ALLOW_DRAG);
                self.display.vision.full_recalc = true;
            }
        } else {
            self.print_message("The bullwhip slips free.");
        }
        if let Some(monster) = target {
            self.wake_up(monster, true);
        }
        CommandResult::TIME
    }

    /// The hero whips `monster`, met at `at`: disarms it, or else attacks it.
    /// C: apply.c:use_whip()
    fn whip_monster(&mut self, monster: MonsterId, at: Coord, proficient: i32) -> CommandResult {
        // If monster is unseen, can't attempt to disarm it.
        let mut weapon = None;
        if self.can_spot_monster(monster) {
            weapon = self.monsters.get(monster).weapon;
        } else {
            // Bring non-mimic hider out of hiding, which might expose it.
            self.monsters.get_mut(monster).undetected = false;
            let spotted = self.can_spot_monster(monster);
            if spotted
                || !glyph_is_invisible(
                    self.level.memory[crate::dungeon::level::cell_index(at.x, at.y)].glyph,
                )
            {
                let who = if spotted {
                    self.a_monster_name_upper(monster)
                } else {
                    "A monster".to_owned()
                };
                let how = if self.hero.blind() {
                    "hadn't noticed"
                } else {
                    "couldn't see"
                };
                self.print_message(&format!("{who} is there that you {how}."));
                if spotted {
                    self.update_location(at.x, at.y);
                } else {
                    self.map_invisible(at.x, at.y);
                }
            }
        }
        if let Some(weapon) = weapon {
            self.whip_disarms_monster(monster, weapon, proficient);
        } else {
            // It isn't wielding a weapon; attack it.
            let mut snaps = true;
            if self.monsters.get(monster).appearance_kind() != 0
                && !self.hero.has_property(PROT_FROM_SHAPE_CHANGERS)
                && !self.senses_monster(monster)
            {
                self.stumble_onto_mimic(monster);
                snaps = false;
            } else {
                let name = self.monster_name(monster);
                self.you(&format!("flick your bullwhip towards {name}."));
            }
            if proficient != 0 && self.force_attack(monster) {
                return CommandResult::TIME;
            }
            if snaps {
                self.print_message("Snap!");
            }
        }
        // Regardless of the monster's weapon or hero's proficiency.
        self.wake_up(monster, true);
        CommandResult::TIME
    }

    /// The hero attacks `monster` without being asked whether to.
    /// C: uhitm.c:force_attack()
    fn force_attack(&mut self, monster: MonsterId) -> bool {
        let saved = self.context.action.force_fight;
        // Always for hostiles and peacefuls, not for pets.
        if self.monsters.get(monster).tameness == 0 {
            self.context.action.force_fight = true;
        }
        let attacked = self.hero_attacks(monster);
        self.context.action.force_fight = saved;
        attacked
    }

    /// The hero's bullwhip is around `weapon` that `monster` wields.
    /// C: apply.c:use_whip()
    fn whip_disarms_monster(&mut self, monster: MonsterId, weapon: ObjectId, proficient: i32) {
        let name = self.object_name_with_corpse(weapon);
        let mut pulls = proficient != 0 && (!self.hero.fumbling() || self.rng.below(10) == 0);
        let mut hand = String::new();
        if pulls {
            hand = self
                .monsters
                .monster_body_part(&self.catalog, monster, HAND)
                .to_owned();
            if self.objects.bimanual(&self.catalog, weapon) {
                hand = plural(&hand);
            }
        }
        let whose = self.your_object_name(weapon);
        self.you(&format!("wrap your bullwhip around {whose}."));
        if pulls && self.objects.is_welded_to_monster(&self.catalog, weapon) {
            let o = self.objects.get(weapon);
            let (one, known) = (o.quantity == 1, o.buc_known);
            let it = if one { "It is" } else { "They are" };
            let his = self.monster_his(monster);
            let end = if known { '.' } else { '!' };
            self.print_message(&format!("{it} welded to {his} {hand}{end}"));
            self.set_buc_known(weapon, true);
            pulls = false; // Can't pull it free.
        }
        if !pulls {
            self.print_message("The bullwhip slips free.");
            return;
        }
        self.extract_object(weapon);
        self.monster_may_unwield(monster, false);
        self.set_not_wielded(monster, Some(weapon));
        let hero = self.hero.position;
        match self.rng.below(proficient + 1) {
            2 => {
                // To floor near you.
                let whose = self.your_object_name(weapon);
                let floor = self.surface(hero.x, hero.y);
                self.you(&format!("yank {whose} to the {floor}!"));
                self.place_object(weapon, hero.x, hero.y);
                self.stack_object(weapon);
            }
            3 => {
                // Right into your inventory.
                let whose = self.your_object_name(weapon);
                self.you(&format!("snatch {whose}!"));
                if self.objects.is_petrifying_corpse(&self.catalog, weapon)
                    && self.hero_extras.worn.gloves.is_none()
                    && !self.resists_stoning(Creature::Hero)
                    && !self.stone_makes_golem()
                {
                    let what = if self.objects.get(weapon).quantity == 1 {
                        an(&name)
                    } else {
                        name
                    };
                    self.print_message(&format!("Snatching {what} is a fatal mistake."));
                    // It must be somewhere for the bones.
                    self.place_object(weapon, hero.x, hero.y);
                    self.petrify_hero(&what);
                    // Life-saved; free the corpse again.
                    self.extract_object(weapon);
                }
                let what = self.full_object_name(weapon);
                self.hold_another_object(weapon, Some(&format!("You drop {what}!")), None);
            }
            _ => {
                // To floor beneath it.
                let what = self.catalog.the(&mut self.program, &name);
                let from = crate::object::names::grammar::possessive(&self.monster_name(monster));
                self.you(&format!("yank {what} from {from} {hand}!"));
                self.object_no_longer_held(weapon);
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.place_object(weapon, x, y);
                self.stack_object(weapon);
            }
        }
    }

    /// Wields `object` so that the hero can `verb` with it, and applies it
    /// again.
    pub(in crate::action) fn wield_to_apply(
        &mut self,
        object: ObjectId,
        verb: &str,
    ) -> CommandResult {
        if !self.wield_tool(object, verb) {
            return CommandResult::OK;
        }
        let letter = self.objects.get(object).inventory_letter as u8;
        self.context.queue_extended_command("apply");
        self.context.queue_key(letter);
        CommandResult::TIME
    }

    /// C: apply.c:grapple_range()
    fn grapple_range(&self) -> i32 {
        let skill = self.wielded_weapon_skill_type();
        if skill == P_NONE || self.hero.skill_level(skill) <= P_BASIC {
            4
        } else if self.hero.skill_level(skill) == P_SKILLED {
            5
        } else {
            8
        }
    }

    /// C: apply.c:use_grapple()
    pub(super) fn use_grapple(&mut self, object: ObjectId) -> CommandResult {
        if self.hero.swallowed {
            self.print_message(NOT_ENOUGH_ROOM);
            return CommandResult::OK;
        }
        if Some(object) != self.hero_extras.worn.weapon {
            return self.wield_to_apply(object, "cast");
        }
        self.print_message(WHERE_TO_HIT);
        let mut spot = self.hero.position;
        self.set_position_highlight(Some(display_grapple_positions), Some(can_grapple_location));
        if self.get_position(&mut spot, true, Some("the spot to hit")) < 0 {
            return CommandResult::CANCEL;
        }
        let skill = self.wielded_weapon_skill_type();
        if self.hero.distance_to(spot.x, spot.y) > self.grapple_range() {
            self.print_message("Too far!");
            return CommandResult::OK;
        } else if !self.display.vision.can_see_location(spot.x, spot.y) {
            self.you(CANT_SEE_SPOT);
            return CommandResult::OK;
        } else if !self.display.vision.could_see(spot.x, spot.y) {
            self.you(CANT_REACH);
            return CommandResult::OK;
        }
        let surface = self.surface(spot.x, spot.y);
        let mut to_hit = self.rng.below(5);
        if skill != P_NONE && self.hero.skill_level(skill) >= P_SKILLED {
            let win = self.window.create_window(WindowKind::Menu);
            self.window.start_menu(win, MENU_BEHAVE_STANDARD);
            for text in [
                &format!("an object on the {surface}"),
                "a monster",
                &format!("the {surface}"),
            ] {
                self.add_choice(win, 0, text, MENU_ITEMFLAGS_NONE);
            }
            self.window.end_menu(win, Some("Aim for what?"));
            to_hit = self.rng.below(4);
            let picks = self.select_menu(win, PICK_ONE);
            if let Some(pick) = picks.as_ref().and_then(|p| p.first()) {
                let odds = if self.hero.skill_level(skill) > P_SKILLED {
                    20
                } else {
                    2
                };
                if self.rng.below(odds) != 0 {
                    to_hit = pick.line as i32 + 1;
                }
            }
            self.destroy_window(win);
        }
        if to_hit == 2 || self.rng.below(2) == 0 {
            let n = self.rng.roll(2);
            self.hero_wipe_engraving(n);
        }
        match to_hit {
            1 => {
                let top = self.level.objects_at[crate::dungeon::level::cell_index(spot.x, spot.y)];
                if let Some(top) = top {
                    self.you(&format!("snag an object from the {surface}!"));
                    self.pickup_object(top, 1, false);
                    self.update_location(spot.x, spot.y);
                    return CommandResult::TIME;
                }
            }
            2 | 3 => {
                if to_hit == 2 {
                    let Some(monster) = self.level.monster_at_position(spot.x, spot.y) else {
                        self.print_message("Nothing happens.");
                        return CommandResult::TIME;
                    };
                    if self.grapple_monster(monster, object, spot) {
                        return CommandResult::TIME;
                    }
                }
                let air = matches!(
                    self.level.terrain_at(spot.x, spot.y),
                    Terrain::Air | Terrain::Cloud
                );
                if air || self.is_pool(spot.x, spot.y) {
                    self.print_message_the(&format!("hook slices through the {surface}."));
                } else {
                    self.you(&format!("are yanked toward the {surface}!"));
                    let at = self.hero.position;
                    let (dx, dy) = ((spot.x - at.x).signum(), (spot.y - at.y).signum());
                    self.hurtle(dx.into(), dy.into(), 1, false);
                    self.spot_effects(true);
                }
                return CommandResult::TIME;
            }
            4 if self.hero.skill_level(skill) <= P_BASIC => {
                self.you("hook yourself!");
                let damage = self.rng.range(10, 10);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By("a grappling hook"));
                return CommandResult::TIME;
            }
            _ => {}
        }
        self.print_message("Nothing happens.");
        CommandResult::TIME
    }

    /// The grappling hook `hook` is thrown at `monster`, met at `at`; false if
    /// the hero is pulled towards it instead.
    /// C: apply.c:use_grapple()
    fn grapple_monster(&mut self, monster: MonsterId, hook: ObjectId, at: Coord) -> bool {
        self.context.projectile_position = at;
        let m = self.monsters.get(monster);
        self.context.not_on_head = m.position != (Coord { x: at.x, y: at.y });
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let pulled_to = if t.is_very_small() && self.rng.below(4) == 0 {
            let hero = self.hero.position;
            self.nearby_position(hero, NON_PM)
        } else {
            None
        };
        if pulled_to.is_none() && (t.is_big() || t.is_strong()) && self.rng.below(4) == 0 {
            return false;
        }
        let confirm = std::mem::replace(&mut self.flags.confirm, false);
        self.attack_is_stopped(monster, Some(hook));
        self.flags.confirm = confirm;
        if let Some(to) = pulled_to {
            self.check_dishonor(monster); // Despite fact there's no damage.
            let name = self.monster_name(monster);
            self.you(&format!("pull in {name}!"));
            self.monsters.get_mut(monster).undetected = false;
            self.relocate_monster_to(monster, to);
        } else {
            self.missile_meets_monster(monster, hook);
        }
        true
    }

    /// C: apply.c:calc_pole_range()
    fn polearm_range(&mut self) {
        // The same reach as a grappling hook's.
        self.context.loop_state.polearm_range = (4, self.grapple_range());
    }

    /// The monster last hit with a polearm, if it can be hit again.
    fn last_polearm_victim(&self) -> Option<MonsterId> {
        let (min_range, max_range) = self.context.loop_state.polearm_range;
        self.context.action.polearm.hit_monster.filter(|&m| {
            self.monsters.contains(m)
                && !self.monsters.get(m).is_dead()
                && self.senses_monster(m)
                && {
                    let m = self.monsters.get(m);
                    (min_range..=max_range)
                        .contains(&self.hero.distance_to(m.position.x, m.position.y))
                }
        })
    }

    /// Whether there is someone to hit with the wielded polearm.
    /// C: apply.c:could_pole_mon()
    pub(crate) fn could_hit_with_polearm(&mut self) -> bool {
        self.polearm_range();
        self.find_polearm_target().is_some() || self.last_polearm_victim().is_some()
    }

    /// The only spot with something to hit with a polearm, if there is
    /// just one.
    /// C: apply.c:find_poleable_mon()
    fn find_polearm_target(&self) -> Option<Coord> {
        let impaired = self.hero.confusion() || self.hero.stunned() || self.hero.hallucination();
        let at = self.hero.position;
        let reach = integer_sqrt(self.context.loop_state.polearm_range.1) as i16;
        let mut found = None;
        for x in at.x - reach..=at.x + reach {
            for y in at.y - reach..=at.y + reach {
                if !is_valid_polearm_position(self, x, y) {
                    continue;
                }
                let glyph = self.glyph_at(x, y);
                if !impaired
                    && crate::display::glyph_is_monster(glyph)
                    && self.level.monster_at_position(x, y).is_some_and(|m| {
                        let m = self.monsters.get(m);
                        m.tameness != 0 || (m.peaceful && self.flags.confirm)
                    })
                {
                    continue;
                }
                if glyph_is_polearm_target(glyph) && (!glyph_is_statue(glyph) || impaired) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(Coord { x, y });
                }
            }
        }
        found
    }

    /// The hero hits from afar with polearm `object`: someone they pick, or
    /// `at_once` whom they can.
    /// C: apply.c:use_pole()
    /// C: apply.c:snickersnee_used_dist_attk()
    pub(crate) fn use_pole(&mut self, object: ObjectId, at_once: bool) -> CommandResult {
        if self.hero.swallowed {
            self.print_message(NOT_ENOUGH_ROOM);
            return CommandResult::OK;
        }
        if Some(object) != self.hero_extras.worn.weapon {
            return self.wield_to_apply(object, "swing");
        }
        self.polearm_range();
        let (min_range, max_range) = self.context.loop_state.polearm_range;
        if !at_once {
            self.print_message(WHERE_TO_HIT);
        }
        // Failing that, the last one hit.
        let last = self.last_polearm_victim();
        let mut spot = self.find_polearm_target().unwrap_or_else(|| {
            last.map_or(self.hero.position, |m| {
                let m = self.monsters.get(m);
                m.position
            })
        });
        if !at_once {
            self.set_position_highlight(
                Some(display_polearm_positions),
                Some(is_valid_polearm_position),
            );
            if self.get_position(&mut spot, true, Some("the spot to hit")) < 0 {
                return CommandResult::CANCEL;
            }
        }
        let Coord { x, y } = spot;
        let glyph = self.glyph_at(x, y);
        if self.hero.distance_to(x, y) > max_range {
            self.print_message("Too far!");
            return CommandResult::FAIL;
        } else if self.hero.distance_to(x, y) < min_range {
            self.print_message(if at_once && self.hero.is_at(x, y) {
                "Don't know what to hit."
            } else {
                "Too close!"
            });
            return CommandResult::FAIL;
        } else if !self.display.vision.can_see_location(x, y) && !glyph_is_polearm_target(glyph) {
            self.you(CANT_SEE_SPOT);
            return CommandResult::FAIL;
        } else if !self.display.vision.could_see(x, y) {
            self.you(CANT_REACH);
            return CommandResult::FAIL;
        }
        self.context.action.polearm.hit_monster = None;
        self.context.projectile_position = spot;
        let mut free_hit = false;
        if let Some(monster) = self.level.monster_at_position(x, y) {
            if self.attack_is_stopped(monster, self.hero_extras.worn.weapon) {
                return if self.context.action.hero_moved {
                    CommandResult::TIME
                } else {
                    CommandResult::OK
                };
            }
            if self.overexertion() {
                return CommandResult::TIME; // Burn nutrition; maybe pass out.
            }
            self.context.action.polearm.hit_monster = Some(monster);
            let snickersnee = self
                .hero_extras
                .wields_artifact(&self.objects, ART_SNICKERSNEE);
            if snickersnee && self.context.action.snickersnee_turn == self.clock.moves {
                self.print_message_the("blade doesn't reach there!");
                return CommandResult::FAIL;
            }
            let m = self.monsters.get(monster);
            self.context.not_on_head = m.position != (Coord { x, y });
            // Snickersnee allows one free hit from a distance per turn.
            if snickersnee {
                free_hit = true;
                self.context.action.snickersnee_turn = self.clock.moves;
                if !self.hero.deaf() {
                    self.print_message("Shkinng!");
                }
            }
            self.missile_meets_monster(monster, object);
        } else if glyph_is_statue(glyph) && self.level.object_kind_at(&self.objects, STATUE, x, y) {
            let trap = self
                .level
                .trap_at(spot)
                .filter(|&t| i32::from(self.level.traps[t].kind) == STATUE_TRAP);
            if trap.is_none_or(|t| self.statue_trap_goes_off(t, spot, false).is_none()) {
                self.print_message("Thump!  Your blow bounces harmlessly off the statue.");
                self.wake_monsters_near(x, y, 25);
            }
        } else {
            self.unmap_invisible(x, y);
            let terrain = self.level.terrain_at(x, y);
            if glyph_object(glyph) == BOULDER
                && self.level.object_kind_at(&self.objects, BOULDER, x, y)
            {
                self.print_message("Thump!  Your blow bounces harmlessly off the boulder.");
                self.wake_monsters_near(x, y, 25);
            } else if !self.level.accessible(x, y) || terrain.is_furniture() {
                let what = if matches!(terrain, Terrain::Stone | Terrain::SecretCorridor) {
                    "stone".to_owned()
                } else if glyph_is_map_symbol(glyph) {
                    let symbol = &nethack_data::tables::DEFSYMS[glyph_map_symbol(glyph) as usize];
                    self.catalog
                        .the(&mut self.program, symbol.explanation.unwrap_or(""))
                } else {
                    "an unknown obstacle".to_owned()
                };
                self.you(&format!("uselessly attack {what}."));
            } else {
                self.you("miss; there is no one there to hit.");
            }
        }
        self.hero_wipe_engraving(2);
        if free_hit {
            CommandResult::OK
        } else {
            CommandResult::TIME
        }
    }
}

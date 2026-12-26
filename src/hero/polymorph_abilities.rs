// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from polyself.c and cmd.c. The Git history
// records each change and its date.
//
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The special abilities of a hero in another form: the `#monster` command.
//!
//! C: polyself.c

use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::dungeon::trap::{HOLD_BURIED_BALL, HOLD_PIT};
use crate::end_of_game::{Death, Killer};
use crate::game::Game;
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_NOTHING, APPEARANCE_OBJECT};
use crate::monster::traits::Creature;
use crate::object::names::grammar::an;
use crate::object::names::grammar::possessive;
use nethack_data::support::coord::Coord;
use nethack_data::tables::DamageType;
use nethack_data::tables::ids::*;

/// What a web in a shop costs the hero.
/// C: SHOP_WEB_COST
const SHOP_WEB_COST: i64 = 30;

impl Game {
    /// The `#monster` command: the hero uses a special ability of their form.
    /// C: cmd.c:domonability()
    pub(crate) fn monster_ability_command(&mut self) -> CommandResult {
        let you = self.creature_type(Creature::Hero);
        let mut might_hide = you.is_hider() || you.hides_under();
        let mut might_spin = you.webmaker();
        if might_hide && might_spin {
            match self.ask_yes_no("Hide [h] or spin a web [s]?", "hsq", b'q', true) {
                b'h' => might_spin = false,
                b's' => might_hide = false,
                _ => return CommandResult::OK,
            }
        }
        if you.can_breathe() {
            return self.breathe_as_monster();
        } else if you.has_attack_type(AT_SPIT) {
            return self.spit_as_monster();
        } else if you.symbol == S_NYMPH {
            return self.remove_chain_as_nymph();
        } else if you.has_attack_type(AT_GAZE) {
            return self.gaze_as_monster();
        } else if you.is_were() {
            return self.summon_as_were();
        } else if might_hide {
            return self.hide_as_monster();
        } else if might_spin {
            return self.spin_web();
        } else if you.is_mind_flayer() {
            return self.blast_minds();
        } else if self.hero.current_species == PM_GREMLIN {
            self.multiply_as_gremlin();
        } else if you.is_unicorn() {
            self.use_unicorn_horn(None);
            return CommandResult::TIME;
        } else if you.sound == MS_SHRIEK {
            self.you("shriek.");
            if self.hero.buried {
                self.print_message("Unfortunately sound does not carry well through rock.");
            } else {
                self.aggravate();
            }
        } else if you.is_vampire() || self.hero.is_shifted_vampire(&self.catalog) {
            return self.change_shape_as_vampire();
        } else if let Some(steed) = self.hero.steed.filter(|&steed| {
            self.monsters
                .monster_type_of(&self.catalog, steed)
                .can_breathe()
        }) {
            self.pet_attacks_from_afar(steed, true);
            return CommandResult::TIME;
        } else if self.hero.is_polymorphed() {
            self.print_message("Any special ability you may have is purely reflexive.");
        } else {
            self.you("don't have a special ability in your normal form!");
        }
        CommandResult::OK
    }

    fn multiply_as_gremlin(&mut self) {
        let Coord { x, y } = self.hero.position;
        if self.level.terrain_at(x, y) == Terrain::Fountain {
            if self.split_monster(Creature::Hero, None).is_some() {
                self.dry_up_fountain(x, y, true);
            }
        } else if self.is_pool(x, y) {
            self.split_monster(Creature::Hero, None);
        } else {
            self.there("is no fountain here.");
        }
    }

    /// C: polyself.c:dobreathe()
    fn breathe_as_monster(&mut self) -> CommandResult {
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.you_cant("breathe.  Sorry.");
            return CommandResult::OK;
        }
        if self.hero.energy < 15 {
            self.you("don't have enough energy to breathe!");
            return CommandResult::OK;
        }
        self.hero.energy -= 15;
        self.display.state.update_status = true;
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        let you = self.creature_type(Creature::Hero);
        let breath = *you
            .attack_for_damage_type(AT_BREA, None)
            .expect("the form breathes; C reports otherwise with impossible()");
        if self.hero.dx == 0 && self.hero.dy == 0 && self.hero.dz == 0 {
            self.hero_breathes_on_self(&breath);
        } else {
            let ray = crate::combat::rays::ray_of_damage(breath.damage_type);
            self.hero_buzz(20 + ray, breath.dice_count.into());
        }
        CommandResult::TIME
    }

    /// C: polyself.c:dospit()
    fn spit_as_monster(&mut self) -> CommandResult {
        if !self.get_direction(None) {
            return CommandResult::CANCEL;
        }
        let you = self.creature_type(Creature::Hero);
        let spit = you
            .attack_for_damage_type(AT_SPIT, None)
            .expect("the form spits; C reports otherwise with impossible()");
        let blinds = matches!(spit.damage_type, AD_BLND | AD_DRST);
        let kind = if blinds { BLINDING_VENOM } else { ACID_VENOM };
        let venom = self.make_object(kind, true, false);
        self.objects.get_mut(venom).special = 1; // To indicate it's yours.
        self.throw_new_object(venom);
        CommandResult::TIME
    }

    /// C: polyself.c:doremove()
    fn remove_chain_as_nymph(&mut self) -> CommandResult {
        if self.hero_extras.worn.ball.is_some() {
            self.unpunish();
            return CommandResult::TIME;
        }
        if self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_BURIED_BALL {
            let surface = self.surface(self.hero.position.x, self.hero.position.y);
            self.print_message_the(&format!(
                "ball and chain are buried firmly in the {surface}."
            ));
        } else {
            self.you("are not chained to anything!");
        }
        CommandResult::OK
    }

    /// C: polyself.c:dospinweb()
    fn spin_web(&mut self) -> CommandResult {
        let here = self.hero.position;
        let Coord { x, y } = here;
        let terrain = self.level.terrain_at(x, y);
        // Disallow webs on water, lava, air & cloud.
        let unsuitable = self.is_pool(x, y)
            || self.level.is_lava(x, y)
            || matches!(terrain, Terrain::Air | Terrain::Cloud);
        if self.hero.levitation() || unsuitable {
            let what = if unsuitable { "solid" } else { "the" };
            self.you(&format!("must be on {what} ground to spin a web."));
            return CommandResult::OK;
        }
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            self.spin_web_inside(engulfer);
            return CommandResult::OK;
        }
        if self.hero.trap_turns != 0 {
            self.you("cannot spin webs while stuck in a trap.");
            return CommandResult::OK;
        }
        self.exercise(A_DEX, true);
        if let Some(trap) = self.level.trap_at(here) {
            return self.spin_web_over(trap);
        }
        if matches!(terrain, Terrain::Stairs | Terrain::Ladder) {
            // Cop out: don't let them hide the stairs.
            let what = if terrain == Terrain::Stairs {
                "stairs"
            } else {
                "ladder"
            };
            self.your(&format!("web fails to impede access to the {what}."));
            return CommandResult::TIME;
        }
        if let Some(web) = self.make_trap(here, WEB) {
            self.you("spin a web.");
            self.level.traps[web].made_by_hero = true;
            self.feel_trap(web);
            if self.level.shop_room_at(x, y) != 0 {
                self.add_damage(x, y, SHOP_WEB_COST);
            }
        }
        CommandResult::TIME
    }

    /// The hero releases web fluid inside `engulfer`.
    /// C: polyself.c:dospinweb()
    fn spin_web_inside(&mut self, engulfer: crate::game::MonsterId) {
        let name = self.monster_name(engulfer);
        self.you(&format!("release web fluid inside {name}."));
        let t = self.monsters.monster_type_of(&self.catalog, engulfer);
        if t.is_animal() {
            self.expel_hero(engulfer, true);
        } else if t.is_whirly() {
            let how = t
                .attack_for_damage_type(AT_ENGL, None)
                .map(|a| a.damage_type);
            let how = match how {
                Some(AD_FIRE) => "ignites and ",
                Some(AD_ELEC) => "fries and ",
                Some(AD_COLD) => "freezes, shatters and ",
                _ => "",
            };
            self.print_message_the(&format!("web {how}is swept away!"));
        } else {
            // A nasty jelly-like creature.
            let name = self.monster_name(engulfer);
            self.print_message_the(&format!("web dissolves into {name}."));
        }
    }

    /// The hero spins a web over `trap`.
    /// C: polyself.c:dospinweb()
    fn spin_web_over(&mut self, trap: usize) -> CommandResult {
        let Coord { x, y } = self.hero.position;
        let kind = i32::from(self.level.traps[trap].kind);
        match kind {
            PIT | SPIKED_PIT => {
                self.you("spin a web, covering up the pit.");
                self.delete_trap(trap);
                self.bury_objects(x, y);
            }
            SQKY_BOARD => {
                self.print_message_the("squeaky board is muffled.");
                self.delete_trap(trap);
            }
            TELEP_TRAP | LEVEL_TELEP | MAGIC_PORTAL | VIBRATING_SQUARE => {
                self.your("webbing vanishes!");
                return CommandResult::OK;
            }
            WEB => {
                self.you("make the web thicker.");
                return CommandResult::TIME;
            }
            HOLE | TRAPDOOR => {
                let what = if kind == TRAPDOOR {
                    "trap door"
                } else {
                    "hole"
                };
                self.you(&format!("web over the {what}."));
                self.delete_trap(trap);
            }
            ROLLING_BOULDER_TRAP => {
                self.you("spin a web, jamming the trigger.");
                self.delete_trap(trap);
            }
            _ => {
                self.you("have triggered a trap!");
                self.trigger_trap(trap, 0);
                return CommandResult::TIME;
            }
        }
        self.update_location(x, y);
        CommandResult::TIME
    }

    /// C: polyself.c:dosummon()
    fn summon_as_were(&mut self) -> CommandResult {
        if self.hero.energy < 10 {
            self.you("lack the energy to send forth a call for help!");
            return CommandResult::OK;
        }
        self.hero.energy -= 10;
        self.display.state.update_status = true;
        self.you("call upon your brethren for help!");
        self.exercise(A_WIS, true);
        if self.summon_for_were(self.hero.current_species, true).0 == 0 {
            self.print_message("But none arrive.");
        }
        CommandResult::TIME
    }

    /// C: polyself.c:dogaze()
    fn gaze_as_monster(&mut self) -> CommandResult {
        let you = self.creature_type(Creature::Hero);
        let damage_type = you
            .attack_for_damage_type(AT_GAZE, None)
            .map_or(DamageType(0), |a| a.damage_type);
        if damage_type != AD_CONF && damage_type != AD_FIRE {
            self.impossible(&format!("gaze attack {}?", damage_type.0));
            return CommandResult::OK;
        }
        if self.hero.blind() {
            self.you_cant("see anything to gaze at.");
            return CommandResult::OK;
        } else if self.hero.hallucination() {
            self.you_cant("gaze at anything you can see.");
            return CommandResult::OK;
        }
        if self.hero.energy < 15 {
            self.you("lack the energy to use your special gaze!");
            return CommandResult::OK;
        }
        self.hero.energy -= 15;
        self.display.state.update_status = true;

        let mut looked = 0;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if m.is_dead() || !self.can_see_monster(monster) || !self.display.vision.could_see(x, y)
            {
                continue;
            }
            looked += 1;
            let m = self.monsters.get(monster);
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if self.hero.invisible() && !t.perceives() {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} seems not to notice your gaze."));
            } else if m.invisible && !self.hero.see_invisible() {
                let name = self.monster_name_upper(monster);
                self.you_cant(&format!("see where to gaze at {name}."));
            } else if matches!(
                m.appearance_kind(),
                APPEARANCE_FURNITURE | APPEARANCE_OBJECT
            ) {
                looked -= 1;
            } else if self.flags.safe_pet && m.tameness != 0 && !self.hero.confusion() {
                let name = self.monster_name_your(monster);
                self.you(&format!("avoid gazing at {name}."));
            } else {
                if self.flags.confirm && m.peaceful && !self.hero.confusion() {
                    let how = if damage_type == AD_CONF {
                        "confuse"
                    } else {
                        "attack"
                    };
                    let name = self.monster_name(monster);
                    if self.ask_yes_or_no(&format!("Really {how} {name}?")) != b'y' {
                        continue;
                    }
                }
                self.make_monster_angry(monster, true);
                let m = self.monsters.get(monster);
                if m.is_helpless() || m.stunned || !m.can_see || !t.has_eyes() {
                    looked -= 1;
                    continue;
                }
                if !self.gaze_at(monster, damage_type) {
                    return CommandResult::TIME;
                }
            }
        }
        if looked == 0 {
            self.you("gaze at no place in particular.");
        }
        CommandResult::TIME
    }

    /// The hero's gaze does its `damage_type` to `monster`, which may gaze
    /// back: whether the hero can go on.
    /// C: polyself.c:dogaze()
    fn gaze_at(&mut self, monster: crate::game::MonsterId, damage_type: DamageType) -> bool {
        let name = self.monster_name(monster);
        if damage_type == AD_CONF {
            if self.monsters.get(monster).confused {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} is getting more and more confused."));
            } else {
                self.your(&format!("gaze confuses {name}!"));
            }
            self.monsters.get_mut(monster).confused = true;
        } else {
            let full = self.rng.dice(2, 6);
            let mut damage = full;
            let level = self.hero.experience_level;
            self.you(&format!("attack {name} with a fiery gaze!"));
            if self.resists_fire(Creature::Monster(monster)) {
                self.print_message_the(&format!("fire doesn't burn {name}!"));
                damage = 0;
            }
            if level > self.rng.below(20) {
                damage += self.destroy_carried_items(Creature::Monster(monster), AD_FIRE, full);
                let inventory = self.monsters.get(monster).inventory;
                self.ignite_items(inventory);
            }
            self.monsters.get_mut(monster).hit_points -= damage;
            if self.monsters.get(monster).is_dead() {
                self.hero_killed(monster);
            }
        }
        // For consistency with passive() in uhitm.c, this only affects you if
        // the monster is still alive.
        let m = self.monsters.get(monster);
        let (dead, species, cancelled, level) =
            (m.is_dead(), m.species, m.cancelled, i32::from(m.level));
        if dead || cancelled {
            return true;
        }
        if species == PM_FLOATING_EYE {
            let whose = possessive(&self.monster_name(monster));
            if self.hero.has_property(FREE_ACTION) {
                self.you(&format!("stiffen momentarily under {whose} gaze."));
            } else {
                self.you(&format!("are frozen by {whose} gaze!"));
                let sides = self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .attacks[0]
                    .dice_sides;
                let turns = if self.hero.experience_level > 6 || self.rng.below(4) != 0 {
                    -self.rng.dice(level + 1, sides.into())
                } else {
                    -200
                };
                self.set_multi_turn(turns);
                self.context.loop_state.multi_reason =
                    Some("frozen by a monster's gaze".to_owned());
                self.context.loop_state.can_move_message = None;
                return false;
            }
        }
        // Technically this one shouldn't affect you at all because the Medusa
        // gaze is an active monster attack that only works on the monster's
        // turn, but for it to *not* have an effect would be too weird.
        if species == PM_MEDUSA {
            let name = self.monster_name_called(monster);
            self.print_message(&format!(
                "Gazing at the awake {name} is not a very good idea."
            ));
            // As if gazing at a sleeping anything is fruitful...
            self.urgent_message("You turn to stone...");
            self.hero_dies(
                Death::Petrified,
                Killer::By("deliberately meeting Medusa's gaze"),
            );
        }
        true
    }

    /// The hero comes out of hiding, or stops posing as something.
    fn stop_hiding(&mut self) {
        self.hero.undetected = false;
        self.hero.appearance_type = APPEARANCE_NOTHING;
        self.update_location(self.hero.position.x, self.hero.position.y);
    }

    /// C: polyself.c:dohide()
    fn hide_as_monster(&mut self) -> CommandResult {
        let you = self.creature_type(Creature::Hero);
        let Coord { x, y } = self.hero.position;
        let is_mimic = you.symbol == S_MIMIC;
        let on_ceiling = you.is_clinger() || self.flying();
        let hidden =
            self.hero.undetected || (is_mimic && self.hero.appearance_type != APPEARANCE_NOTHING);
        // Can't hide while being held (or holding) or while trapped (except
        // for floor hiders [trapper or mimic] in pits).
        if self.hero.stuck_to.is_some()
            || (self.hero.trap_turns != 0 && (self.hero.trap_type != HOLD_PIT || on_ceiling))
        {
            let how = match self
                .hero
                .stuck_to
                .map(|m| self.monsters.monster_type_of(&self.catalog, m))
            {
                None => "trapped",
                Some(t) if self.hero.swallowed => {
                    if t.digests() {
                        "swallowed"
                    } else {
                        "engulfed"
                    }
                }
                Some(_) if !you.sticks() => "being held",
                Some(t) if t.humanoid() => "holding someone",
                Some(_) => "holding that creature",
            };
            self.you_cant(&format!("hide while you're {how}."));
            if hidden {
                self.stop_hiding();
            }
            return CommandResult::OK;
        }
        // The hero who fails to hide comes out, but C does not redraw them.
        if you.symbol == S_EEL && !self.is_pool(x, y) {
            if self.level.terrain_at(x, y) == Terrain::Fountain {
                self.print_message_the("fountain is not deep enough to hide in.");
            } else {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.there(&format!("is no {water} to hide in here."));
            }
            self.hero.undetected = false;
            return CommandResult::OK;
        }
        if you.hides_under()
            && let Some(result) = self.cannot_hide_under_pile()
        {
            self.hero.undetected = false;
            return result;
        }
        // Planes of Air and Water.
        if on_ceiling && !self.topology.has_ceiling(self.hero.level) {
            self.there("is nowhere to hide above you.");
            self.hero.undetected = false;
            return CommandResult::OK;
        }
        if you.is_hider()
            && !self.flying()
            && (self.topology.is_air_plane(self.hero.level)
                || self.topology.is_water_plane(self.hero.level))
        {
            self.there("is nowhere to hide beneath you.");
            self.hero.undetected = false;
            return CommandResult::OK;
        }
        if hidden {
            let how = self.hiding_description();
            self.you(&format!("are already {how}."));
            return CommandResult::OK;
        }
        if is_mimic {
            // Should bring up a dialog "what would you like to imitate?".
            self.hero.appearance_type = APPEARANCE_OBJECT;
            self.hero.appearance = STRANGE_OBJECT.0 as _;
        } else {
            self.hero.undetected = true;
        }
        self.update_location(x, y);
        let how = self.hiding_description();
        self.you(&format!("are now {how}."));
        CommandResult::TIME
    }

    /// The result of trying to hide under what is here, if that can't be done.
    /// C: polyself.c:dohide()
    fn cannot_hide_under_pile(&mut self) -> Option<CommandResult> {
        let Coord { x, y } = self.hero.position;
        let top = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let Some(top) = top else {
            self.there("is nothing to hide under here.");
            return Some(CommandResult::OK);
        };
        let pile = self.objects.next_here_chain(Some(top));
        let mut count = 0;
        for object in pile {
            let o = self.objects.get(object);
            if o.kind != CORPSE
                || !self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()
            {
                return None;
            }
            count += o.quantity;
        }
        // The entire pile consists of 'trice corpses.
        if self.resists_stoning(Creature::Hero) {
            return None;
        }
        let mut name = self.object_name_with_corpse(top);
        if count == 1 {
            name = an(&name); // No plural ending.
        } else {
            name.push('s');
        }
        self.print_message(&format!("Hiding under {name} is a fatal mistake..."));
        self.petrify_hero(&format!("hiding under {name}"));
        // Only reach here if life-saved.
        Some(CommandResult::TIME)
    }

    /// C: polyself.c:dopoly()
    fn change_shape_as_vampire(&mut self) -> CommandResult {
        let before = self.hero.current_species;
        self.polymorph_hero(crate::hero::polymorph::PolymorphOptions {
            monster: true,
            ..Default::default()
        });
        if self.hero.current_species != before {
            let you = self.creature_type(Creature::Hero);
            let name = crate::monster::names::species_name(&you, self.flags.female);
            self.you(&format!("transform into {}.", an(name)));
            self.update_location(self.hero.position.x, self.hero.position.y);
        }
        CommandResult::TIME
    }

    /// C: polyself.c:domindblast()
    fn blast_minds(&mut self) -> CommandResult {
        if self.hero.energy < 10 {
            self.you("concentrate but lack the energy to maintain doing so.");
            return CommandResult::OK;
        }
        self.hero.energy -= 10;
        self.display.state.update_status = true;
        self.you("concentrate.");
        self.print_message("A wave of psychic energy pours out.");
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            if m.is_dead()
                || self.hero.distance_to(m.position.x, m.position.y) > BOLT_LIM * BOLT_LIM
                || m.peaceful
                || t.mindless()
            {
                continue;
            }
            let telepathic = t.telepathic() && !m.can_see;
            if telepathic || (t.telepathic() && self.rng.below(2) != 0) || self.rng.below(10) == 0 {
                let damage = self.rng.roll(15);
                // Wake it up, and make it angry if it will die.
                let deadly = damage > self.monsters.get(monster).hit_points;
                self.wake_up(monster, deadly);
                let whose = possessive(&self.monster_name(monster));
                let what = if telepathic {
                    "telepathy"
                } else if t.telepathic() {
                    "latent telepathy"
                } else {
                    "mind"
                };
                self.you(&format!("lock in on {whose} {what}."));
                self.monsters.get_mut(monster).hit_points -= damage;
                if self.monsters.get(monster).is_dead() {
                    self.hero_killed(monster);
                }
            }
        }
        CommandResult::TIME
    }
}

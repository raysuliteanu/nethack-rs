// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c and artifact.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Finding traps on the floor, in boxes and on doors, and disarming them.
//!
//! C: trap.c

use crate::command::CommandResult;
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::{D_BROKEN, D_ISOPEN, D_NODOOR, D_TRAPPED, Terrain};
use crate::dungeon::trap::is_pit;
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{Game, MonsterId, ObjectId};
use crate::hero::movement::{HVY_ENCUMBER, TEST_MOVE};
use crate::monster::body_parts::{ARM, FINGER, HAND};
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::monster::death::DismountReason;
use crate::monster::traits::Creature;
use crate::monster::trap_effects::{FAILEDUNTRAP, NOWEBMSG};
use crate::object::ObjectStore;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::an;
use crate::object::names::grammar::plural;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// C: MAXULEV
const MAX_EXPERIENCE_LEVEL: i32 = 30;
/// More than this does not fit through a tight squeeze.
/// C: WT_TOOMUCH_DIAGONAL
const MAX_WEIGHT_DIAGONALLY: i32 = 600;

/// What came of trying to disarm a trap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Attempt {
    /// The hero could not try, which takes no time.
    Impossible,
    Failed,
    Succeeded,
}

impl Attempt {
    fn takes_time(self) -> bool {
        self != Attempt::Impossible
    }
}

impl Game {
    /// The `#untrap` command.
    /// C: trap.c:dountrap()
    pub(crate) fn untrap_command(&mut self) -> CommandResult {
        if self.could_untrap(true, false) && self.untrap(false) {
            CommandResult::TIME
        } else {
            CommandResult::OK
        }
    }

    /// Whether the hero is in a state to disarm traps; `verbose` says why
    /// not.
    /// C: trap.c:could_untrap()
    pub(super) fn could_untrap(&mut self, verbose: bool, check_floor: bool) -> bool {
        let t = self.creature_type(Creature::Hero);
        let why = if self.near_capacity() >= HVY_ENCUMBER {
            "You're too strained to do that.".to_owned()
        } else if (t.has_no_hands() && !t.webmaker()) || t.speed == 0 {
            "And just how do you expect to do that?".to_owned()
        } else if let Some(holder) = self.hero.stuck_to.filter(|_| t.sticks()) {
            let name = self.monster_name(holder);
            format!("You'll have to let go of {name} first.")
        } else if self.hero.stuck_to.is_some()
            || self
                .hero_extras
                .worn
                .weapon
                .is_some_and(|w| self.welded(w) && self.objects.bimanual(&self.catalog, w))
        {
            let hands = plural(self.hero.body_part(&self.catalog, HAND));
            format!("Your {hands} seem to be too busy for that.")
        } else if check_floor && !self.can_reach_floor(false) {
            let hero = self.hero.position;
            format!("You can't reach the {}.", self.surface(hero.x, hero.y))
        } else {
            return true;
        };
        if verbose {
            self.print_message(&why);
        }
        false
    }

    /// The hero's blade that cuts webs, if any: the one wielded, or the second
    /// of two weapons.
    fn web_cutting_blade(&self) -> Option<ObjectId> {
        self.hero_extras
            .worn
            .weapon
            .filter(|&w| self.objects.is_blade(&self.catalog, w))
            .or_else(|| {
                self.hero_extras
                    .worn
                    .swap_weapon
                    .filter(|&w| self.hero.two_weapon && self.objects.is_blade(&self.catalog, w))
            })
    }

    /// The chance of failure is not negligible: 0 if the hero disarms `trap`.
    /// C: trap.c:untrap_prob()
    fn fails_to_untrap(&mut self, trap: usize) -> bool {
        let t = &self.level.traps[trap];
        let (kind, at, own) = (i32::from(t.kind), t.position, t.made_by_hero);
        let mut chance = 3;
        // Non-spiders are less adept at dealing with webs.
        if kind == WEB {
            let blade = self.web_cutting_blade();
            if let Some(blade) =
                blade.filter(|_| self.level.monster_at_position(at.x, at.y).is_none())
            {
                if self.hero_extras.wields_artifact(&self.objects, ART_STING)
                    || self.objects.attacks_with_fire(&self.catalog, blade)
                {
                    chance = 1;
                }
            } else if !self.creature_type(Creature::Hero).webmaker() {
                chance = 7;
            }
        }
        if self.hero.has_property(CONFUSION) || self.hero.hallucination() {
            chance += 1;
        }
        if self.hero.blind() {
            chance += 1;
        }
        if self.hero.stunned() {
            chance += 2;
        }
        if self.hero.fumbling() {
            chance *= 2;
        }
        // Your own traps are better known than others.
        if own {
            chance -= 1;
        }
        let ranger = self.hero_extras.role.species == PM_RANGER;
        if ranger && kind == BEAR_TRAP && chance <= 3 {
            return false; // Always succeeds.
        }
        if self.hero_extras.role.species == PM_ROGUE {
            if self.rng.below(2 * MAX_EXPERIENCE_LEVEL) < self.hero.experience_level {
                chance -= 1;
            }
            if self.hero.special_items.quest_artifact && chance > 1 {
                chance -= 1;
            }
        } else if ranger && chance > 1 {
            chance -= 1;
        }
        self.rng.below(chance.max(1)) != 0
    }

    /// The hero fails to disarm `trap` and moves into it, if they can.
    /// C: trap.c:move_into_trap()
    fn move_into_trap(&mut self, trap: usize) {
        let t = &self.level.traps[trap];
        let (kind, Coord { x, y }) = (i32::from(t.kind), t.position);
        let hero = self.hero.position;
        let (dx, dy) = ((x - hero.x).signum(), (y - hero.y).signum());
        let punished = self.hero_extras.worn.ball.is_some();
        let mut drag = None;
        let mut moves = self.test_move(hero.x, hero.y, dx, dy, TEST_MOVE);
        if moves && punished {
            drag = self.drag_ball(Coord { x, y }, true);
            moves = drag.is_some();
        }
        if !moves {
            let how = if crate::hero::trap_effects::enters_into(kind) {
                "into"
            } else {
                "onto"
            };
            self.print_message(&format!("Fortunately, you don't move {how} it."));
            return;
        }
        // Move hero and update map.
        self.hero.previous_position = Coord {
            x: hero.x,
            y: hero.y,
        };
        self.hero_on_new_position(x, y);
        self.hero.moved = true;
        self.update_location(hero.x, hero.y);
        self.recalculate_vision(1);
        self.pull_on_leashes(hero);
        if let Some(drag) = drag {
            self.settle_ball_and_chain(drag);
        }
        self.level.traps[trap].seen = false; // For the look at what is here.
        // Trigger the trap.
        self.options.instance_flags.failing_untrap += 1;
        self.spot_effects(true);
        self.options.instance_flags.failing_untrap -= 1;
        if let Some(trap) = self.level.trap_at(self.hero.position) {
            self.level.traps[trap].seen = true;
        }
        self.exercise(A_WIS, false);
    }

    /// The hero tries to disarm `trap`, sure to fail if `fails`.
    /// C: trap.c:try_disarm()
    fn try_to_disarm(&mut self, trap: usize, fails: bool) -> Attempt {
        let t = &self.level.traps[trap];
        let (kind, at, own) = (i32::from(t.kind), t.position, t.made_by_hero);
        let monster = self.level.monster_at_position(at.x, at.y);
        let under_hero = self.hero.dx == 0 && self.hero.dy == 0;
        let holds = matches!(kind, BEAR_TRAP | WEB);
        // Test for monster first, monsters are displayed instead of trap.
        if let Some(monster) = monster.filter(|&m| !self.monsters.get(m).trapped || !holds) {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} is in the way."));
            return Attempt::Impossible;
        }
        // We might be forced to move onto the trap's location.
        if self
            .level
            .object_kind_at(&self.objects, BOULDER, at.x, at.y)
            && !self.hero.passes_walls()
            && !under_hero
        {
            self.there("is a boulder in your way.");
            return Attempt::Impossible;
        }
        // Duplicate tight-space checks from test_move().
        let hero = self.hero.position;
        let form = self.hero.current_species;
        let unreachable = |g: &mut Self| {
            let what = g.trap_name(kind as u8, false);
            g.you(&format!("are unable to reach the {what}!"));
            Attempt::Impossible
        };
        if self.hero.dx != 0
            && self.hero.dy != 0
            && self.bad_rock(form, hero.x, at.y)
            && self.bad_rock(form, at.x, hero.y)
            && ((self.hero_extras.inventory.is_some()
                && self.inventory_weight() + self.weight_cap() > MAX_WEIGHT_DIAGONALLY)
                || self.creature_type(Creature::Hero).is_big())
        {
            // Don't allow untrap if they can't get through to it.
            return unreachable(self);
        }
        // Untrappable traps are located on the ground.
        if !self.can_reach_floor(under_hero) {
            if self.hero.steed.is_some() && self.hero.skill_level(P_RIDING) < P_BASIC {
                self.rider_cant_reach();
                return Attempt::Impossible;
            }
            return unreachable(self);
        }
        // Will our hero succeed?
        if !fails && !self.fails_to_untrap(trap) {
            return Attempt::Succeeded;
        }
        let luck = self.luck();
        if self.rng.luck_adjusted(5, luck) == 0 {
            let whose = match (own, under_hero) {
                (true, _) => "Your",
                (false, true) => "This",
                (false, false) => "That",
            };
            let what = self.trap_name(kind as u8, false);
            let how = if kind == WEB { "remove" } else { "disarm" };
            self.print_message(&format!("{whose} {what} is difficult to {how}."));
            return Attempt::Failed;
        }
        self.print_message("Whoops...");
        if let Some(monster) = monster {
            // Must be a trap that holds monsters.
            if kind == BEAR_TRAP {
                if self.monsters.get(monster).tameness != 0 {
                    self.abuse_pet(monster);
                }
                let damage = self.rng.roll(4);
                let m = self.monsters.get_mut(monster);
                m.hit_points -= damage;
                if m.is_dead() {
                    self.hero_killed(monster);
                }
            } else if kind == WEB {
                self.web_spreads_to_hero();
                if self.monsters.get(monster).trapped {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} remains entangled."));
                }
            }
        } else if under_hero {
            self.trigger_trap(trap, FAILEDUNTRAP);
        } else {
            self.move_into_trap(trap);
        }
        Attempt::Failed
    }

    /// The web that the hero fails to take from a monster may catch them too.
    /// C: trap.c:try_disarm()
    fn web_spreads_to_hero(&mut self) {
        let hero = self.hero.position;
        let here = self.level.trap_at(hero);
        // Don't always try to spread the web.
        if self.creature_type(Creature::Hero).webmaker() || self.rng.below(3) != 0 {
            return;
        }
        let web = match here {
            Some(trap) => Some(trap).filter(|&t| i32::from(self.level.traps[t].kind) == WEB),
            // Make a new web to trap hero in.
            None => self.make_trap(hero, WEB),
        };
        if let Some(web) = web {
            self.print_message_the("web sticks to you.  You're caught too!");
            self.trigger_trap(web, NOWEBMSG);
            if self.hero.steed.is_some() && self.hero.trap_turns != 0 {
                // You, not steed, are trapped.
                self.dismount(DismountReason::Fell);
            }
        }
    }

    /// C: trap.c:disarm_holdingtrap()
    fn disarm_holding_trap(&mut self, trap: usize) -> Attempt {
        let whose = the_or_your(self.level.traps[trap].made_by_hero);
        let attempt = self.try_to_disarm(trap, false);
        if attempt != Attempt::Succeeded {
            return attempt;
        }
        // Ok, disarm it.
        let t = &self.level.traps[trap];
        let (bear_trap, at) = (i32::from(t.kind) == BEAR_TRAP, t.position);
        if let Some(monster) = self.level.monster_at_position(at.x, at.y) {
            self.monsters.get_mut(monster).trapped = false;
            let name = self.monster_name(monster);
            let what = if bear_trap { "bear trap" } else { "web" };
            self.you(&format!("extract {name} from {whose} {what}."));
            self.reward_untrapping(trap, monster);
        } else if bear_trap {
            self.you(&format!("disarm {whose} bear trap."));
            self.trap_becomes_object(trap, BEARTRAP, 1, false);
        } else {
            let blade = self.web_cutting_blade();
            let sting = self.hero_extras.wields_artifact(&self.objects, ART_STING);
            if let Some(blade) = blade
                && self.objects.get(blade).artifact != 0
                && (sting || self.objects.attacks_with_fire(&self.catalog, blade))
            {
                let wielded = self.hero_extras.worn.weapon.unwrap_or(blade);
                let name = self.bare_artifact_name(wielded);
                let how = if sting { "cuts" } else { "burns" };
                self.print_message(&format!("{name} {how} through {whose} web!"));
            } else if blade.is_some() {
                self.you(&format!("cut through {whose} web."));
            } else {
                self.you(&format!("succeed in removing {whose} web."));
            }
            self.delete_trap(trap);
        }
        self.update_untrapped_location();
        Attempt::Failed
    }

    fn update_untrapped_location(&mut self) {
        let Coord { x, y } = self.hero.position;
        self.update_location(x + self.hero.dx as i16, y + self.hero.dy as i16);
    }

    /// The hero takes `trap`, made of up to `count` objects of type `kind`.
    /// C: trap.c:disarm_landmine()
    /// C: trap.c:disarm_shooting_trap()
    fn disarm_into_objects(&mut self, trap: usize, kind: ObjectTypeId) -> Attempt {
        let attempt = self.try_to_disarm(trap, false);
        if attempt != Attempt::Succeeded {
            return attempt;
        }
        let whose = the_or_your(self.level.traps[trap].made_by_hero);
        let count = if kind == LAND_MINE {
            self.you(&format!("disarm {whose} land mine."));
            1
        } else {
            self.you(&format!("disarm {whose} trap."));
            let luck = self.luck();
            50 - self.rng.luck_adjusted(50, luck)
        };
        self.trap_becomes_object(trap, kind, count, false);
        Attempt::Failed
    }

    /// C: trap.c:disarm_squeaky_board()
    fn disarm_squeaky_board(&mut self, trap: usize) -> Attempt {
        let Some(Chosen::Object(tool)) =
            self.get_object("untrap with", Game::stops_squeaks, false, true)
        else {
            return Attempt::Impossible;
        };
        let o = self.objects.get(tool);
        let grease = o.kind == CAN_OF_GREASE;
        let bad = o.cursed || ((o.kind != POT_OIL || o.lit) && (!grease || o.special == 0));
        let attempt = self.try_to_disarm(trap, bad);
        if attempt != Attempt::Succeeded {
            return attempt;
        }
        // Successfully used oil or grease to fix squeaky board.
        if grease {
            self.consume_object_charge(tool);
        } else {
            self.use_up(tool);
            self.make_known(POT_OIL);
        }
        self.you("repair the squeaky board.");
        self.delete_trap(trap);
        self.update_untrapped_location();
        self.more_experienced(1, 5);
        self.check_new_experience_level();
        Attempt::Failed
    }

    /// Whether `object` may stop a board from squeaking.
    /// C: trap.c:unsqueak_ok()
    fn stops_squeaks(&self, object: Option<ObjectId>) -> ObjectSuitability {
        let Some(object) = object else {
            return ObjectSuitability::Exclude;
        };
        let o = self.objects.get(object);
        let oil_known = self.catalog.object_types.types[POT_OIL.index()].name_known;
        if o.kind == CAN_OF_GREASE || (o.kind == POT_OIL && o.description_known && oil_known) {
            ObjectSuitability::Suggest
        } else if o.class == POTION_CLASS {
            ObjectSuitability::Downplay
        } else {
            ObjectSuitability::Exclude
        }
    }

    /// Whether the hero can lift `monster`, of weight `weight`, out of `trap`;
    /// `loaded` if that counts what it carries.
    /// C: trap.c:try_lift()
    fn can_lift_out(&mut self, monster: MonsterId, trap: usize, weight: i32, loaded: bool) -> bool {
        if self.calculate_capacity(weight) < HVY_ENCUMBER {
            return true;
        }
        let name = self.monster_name_upper(monster);
        let how = if loaded {
            "carrying too much"
        } else {
            "too heavy"
        };
        self.print_message(&format!("{name} is {how} for you to lift."));
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        if !self.level.traps[trap].made_by_hero
            && !m.peaceful
            && m.can_move
            && !t.mindless()
            && t.symbol != S_HUMAN
        {
            let luck = self.luck();
            if self.rng.luck_adjusted(10, luck) < 3 {
                self.monsters.get_mut(monster).peaceful = true;
                self.set_malign(monster); // Reset alignment.
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} thinks it was nice of you to try."));
            }
        }
        false
    }

    /// The hero helps `monster` out of pit `trap`: whether it took time.
    /// C: trap.c:help_monster_out()
    fn help_monster_out(&mut self, monster: MonsterId, trap: usize) -> bool {
        if !self.monsters.get(monster).trapped {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} isn't trapped."));
            return false;
        }
        // Do you have the necessary capacity to lift anything?
        if self.check_capacity(None) {
            return true;
        }
        // Will our hero succeed?
        let fails = self.fails_to_untrap(trap);
        if fails && !self.monsters.get(monster).is_helpless() {
            let arms = plural(self.hero.body_part(&self.catalog, ARM));
            let name = self.monster_name(monster);
            self.you(&format!(
                "try to reach out your {arms}, but {name} backs away skeptically."
            ));
            return true;
        }
        // Is it a cockatrice?...
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .touch_petrifies()
            && self.hero_extras.worn.gloves.is_none()
            && !self.resists_stoning(Creature::Hero)
        {
            let species = self.monsters.monster_species_name(&self.catalog, monster);
            let hands = plural(self.hero.body_part(&self.catalog, HAND));
            self.you(&format!(
                "grab the trapped {species} using your bare {hands}."
            ));
            if self.stone_makes_golem() {
                self.show_messages();
            } else {
                let cause = format!("trying to help {} out of a pit", an(species));
                self.petrify_hero(&cause);
                return true;
            }
        }
        // Need to do cockatrice check first if sleeping or paralyzed.
        if fails {
            let name = self.monster_name(monster);
            self.you(&format!("try to grab {name}, but cannot get a firm grasp."));
            self.grabbed_monster_wakes(monster);
            return true;
        }
        let arms = plural(self.hero.body_part(&self.catalog, ARM));
        let name = self.monster_name(monster);
        self.you(&format!("reach out your {arms} and grab {name}."));
        if !self.grabbed_monster_wakes(monster) {
            let frozen = i32::from(self.monsters.get(monster).frozen_timeout);
            if frozen != 0 && self.rng.below(frozen) == 0 {
                // After such manhandling, perhaps the effect wears off.
                let m = self.monsters.get_mut(monster);
                m.can_move = true;
                m.frozen_timeout = 0;
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} stirs."));
            }
        }
        // Is the monster too heavy?
        let mut weight = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .corpse_weight as i32;
        if !self.can_lift_out(monster, trap, weight, false) {
            return true;
        }
        // Is the monster with inventory too heavy?
        let inventory = self.monsters.get(monster).inventory;
        if inventory.is_some() {
            for object in self.objects.object_chain(inventory) {
                weight += self.objects.get(object).weight as i32;
            }
            if !self.can_lift_out(monster, trap, weight, true) {
                return true;
            }
        }
        let name = self.monster_name(monster);
        self.you(&format!("pull {name} out of the pit."));
        self.monsters.get_mut(monster).trapped = false;
        self.reward_untrapping(trap, monster);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.fill_pit(x, y);
        true
    }

    /// `monster`, whom the hero grabs, wakes if it was asleep: whether it was.
    /// C: trap.c:help_monster_out()
    fn grabbed_monster_wakes(&mut self, monster: MonsterId) -> bool {
        if !self.monsters.get(monster).sleeping {
            return false;
        }
        self.monsters.get_mut(monster).sleeping = false;
        let name = self.monster_name_upper(monster);
        self.print_message(&format!("{name} awakens."));
        true
    }

    /// The hero disarms the trap in `container`, surely if `sure`.
    /// C: trap.c:disarm_box()
    fn disarm_box(&mut self, container: ObjectId, sure: bool, confused: bool) {
        if !self.objects.get(container).trapped {
            let name = self.object_name(container);
            self.print_message(&format!("That {name} was not trapped."));
            self.objects.get_mut(container).trap_known = true; // Known not trapped.
            return;
        }
        let mut skill = i32::from(self.current_attribute(A_DEX)) + self.hero.experience_level;
        if self.hero_extras.role.species == PM_ROGUE {
            skill *= 2;
        }
        if self
            .hero
            .bungles_disarming(&self.topology, &mut self.rng, sure, confused, skill)
        {
            self.chest_trap(container, FINGER, true); // It might be gone now.
        } else {
            self.you("disarm it!");
            let o = self.objects.get_mut(container);
            o.trapped = false;
            o.trap_known = true;
            self.more_experienced(8, 0);
            self.check_new_experience_level();
        }
        self.exercise(A_DEX, true);
    }

    /// The hero looks for a trap in `container`.
    /// C: trap.c:untrap_box()
    pub(super) fn untrap_box(&mut self, container: ObjectId, sure: bool, confused: bool) {
        let o = self.objects.get(container);
        let (trapped, known, described) = (o.trapped, o.trap_known, o.description_known);
        let name = self.object_name(container);
        let name = self.catalog.the(&mut self.program, &name);
        if known && !trapped {
            self.you(&format!("know {name} is not trapped."));
            return;
        }
        let odds = MAX_EXPERIENCE_LEVEL + 1 - self.hero.experience_level;
        let found = (trapped && (sure || (!confused && self.rng.below(odds) < 10)))
            || (known && trapped)
            || (!sure && confused && self.rng.below(3) == 0);
        if !found {
            self.you(&format!("find no traps on {name}."));
            return;
        }
        if known && described {
            self.print_message(&format!("There's a trap on {name}."));
        } else {
            self.you(&format!("find a trap on {name}!"));
        }
        self.objects.get_mut(container).trap_known = true;
        self.observe_object(container);
        if !confused {
            self.exercise(A_WIS, true);
        }
        if self.ask_yes_no_quit("Disarm it?") == b'y' {
            self.disarm_box(container, sure, confused);
        }
    }

    /// The hero looks for and disarms a trap in the direction they choose:
    /// whether it took time. `sure` is not to fail.
    /// C: trap.c:untrap()
    pub(crate) fn untrap(&mut self, sure: bool) -> bool {
        let sure = sure || self.hero_extras.has_magic_key(&self.objects);
        let confused = self.hero.has_property(CONFUSION) || self.hero.hallucination();
        if !self.get_direction(None) {
            return false;
        }
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        let at = Coord { x, y };
        if !crate::dungeon::level::is_on_map(x, y) {
            self.print_message_the("perils lurking there are beyond your grasp.");
            return false;
        }
        let trap = self.level.trap_at(at).filter(|&t| self.level.traps[t].seen);
        let here = self.hero.is_at(x, y);
        // Are there one or more containers here?
        let index = crate::dungeon::level::cell_index(x, y);
        let boxes = if here {
            let pile = self.objects.next_here_chain(self.level.objects_at[index]);
            pile.into_iter()
                .filter(|&o| {
                    let o = self.objects.get(o);
                    matches!(o.kind, LARGE_BOX | CHEST) && !(o.trap_known && !o.trapped)
                })
                .take(2)
                .count()
        } else {
            0
        };
        let mut trap_skipped = false;
        if !self.can_reach_floor(false) {
            self.report_unreachable_traps(trap, boxes, here);
            trap_skipped = trap.is_some();
        } else {
            if let Some(trap) = trap {
                match self.deal_with_floor_trap(trap, at, here, boxes) {
                    Some(took_time) => return took_time,
                    None => trap_skipped = true,
                }
            }
            if boxes != 0 {
                let mut next = self.level.objects_at[index];
                while let Some(object) = next {
                    let o = self.objects.get(object);
                    next = o.next_here;
                    if !matches!(o.kind, LARGE_BOX | CHEST) || (o.trap_known && !o.trapped) {
                        continue;
                    }
                    let known = o.trap_known && o.trapped && o.description_known;
                    let query = if known {
                        let name = self
                            .fit_name(
                                object,
                                "Disarm this ".len() + 1,
                                Game::object_name,
                                Game::a_simple_object_name,
                            )
                            .unwrap_or_else(|| "a box".to_owned());
                        // Upstream bug UB-070 (docs/upstream-bugs.md):
                        // bug-compatible with C, which leaves out the "?".
                        format!("Disarm this {name}")
                    } else {
                        self.query_about(
                            object,
                            "There is ",
                            " here.  Check it for traps?",
                            "a box",
                        )
                    };
                    match self.ask_yes_no_quit(&query) {
                        b'q' => return false,
                        b'y' => {
                            if known {
                                self.disarm_box(object, sure, confused);
                            } else {
                                self.untrap_box(object, sure, confused);
                            }
                            return true; // Even for 'no' at "Disarm it?" prompt.
                        }
                        _ => {} // Continue to next box.
                    }
                }
                self.there("are no other chests or boxes here.");
            }
            if self.stumbles_on_door_mimic(x, y) {
                return true;
            }
        }
        if self.level.terrain_at(x, y) != Terrain::Door {
            if !trap_skipped {
                self.you("know of no traps there.");
            }
            return false;
        }
        self.untrap_door(at, sure, confused)
    }

    /// Tells that the hero cannot reach `trap` and `boxes` containers.
    /// C: trap.c:untrap()
    fn report_unreachable_traps(&mut self, trap: Option<usize>, boxes: usize, here: bool) {
        let mut what = String::new();
        if let Some(trap) = trap {
            let kind = self.level.traps[trap].kind;
            what = an(&self.trap_name(kind, false));
            if boxes != 0 {
                what.push_str(" and ");
            }
        }
        match boxes {
            0 => {}
            1 => what.push_str("a container"),
            _ => what.push_str("containers"),
        }
        if what.is_empty() {
            return;
        }
        let several = (trap.is_some() && boxes > 0) || boxes > 1;
        let (verb, them) = if several {
            ("are", "them")
        } else {
            ("is", "it")
        };
        let place = if here { "here" } else { "there" };
        let mounted = if self.hero.steed.is_some() {
            " while mounted"
        } else {
            ""
        };
        self.there(&format!(
            "{verb} {what} {place} but you can't reach {them}{mounted}."
        ));
    }

    /// The hero deals with `trap` on the floor at `at`, where `boxes`
    /// containers are: whether it took time, or `None` if they leave it.
    /// C: trap.c:untrap()
    fn deal_with_floor_trap(
        &mut self,
        trap: usize,
        at: Coord,
        here: bool,
        boxes: usize,
    ) -> Option<bool> {
        let kind = i32::from(self.level.traps[trap].kind);
        let name = self.trap_name(kind as u8, false);
        let the_trap = self.catalog.the(&mut self.program, &name);
        if boxes != 0 {
            if is_pit(kind) {
                let how = if self.hero.trap_turns != 0 {
                    " that you're stuck in"
                } else {
                    " while standing on the edge of it"
                };
                self.you_cant(&format!("do much about {the_trap}{how}."));
                return None;
            }
            let containers = if boxes == 1 {
                "is a container"
            } else {
                "are containers"
            };
            let verb = if kind == WEB { "Remove" } else { "Disarm" };
            let query = format!(
                "There {containers} and {} here.  {verb} {the_trap}?",
                an(&name)
            );
            match self.ask_yes_no_quit(&query) {
                b'q' => return Some(false),
                b'n' => return None,
                _ => {}
            }
        }
        if self.hero.trap_turns != 0 {
            let inside = if here { " in it" } else { "" };
            self.you(&format!(
                "cannot deal with {the_trap} while trapped{inside}!"
            ));
            return Some(true);
        }
        let monster = self.level.monster_at_position(at.x, at.y);
        if let Some(monster) = monster
            && matches!(
                self.monsters.get(monster).appearance_kind(),
                APPEARANCE_FURNITURE | APPEARANCE_OBJECT
            )
        {
            self.stumble_onto_mimic(monster);
            return Some(true);
        }
        let attempt = match kind {
            BEAR_TRAP | WEB => self.disarm_holding_trap(trap),
            LANDMINE => self.disarm_into_objects(trap, LAND_MINE),
            SQKY_BOARD => self.disarm_squeaky_board(trap),
            DART_TRAP => self.disarm_into_objects(trap, DART),
            ARROW_TRAP => self.disarm_into_objects(trap, ARROW),
            PIT | SPIKED_PIT => {
                if here {
                    self.you("are already on the edge of the pit.");
                } else if let Some(monster) = monster {
                    return Some(self.help_monster_out(monster, trap));
                } else {
                    self.print_message("Try filling the pit instead.");
                }
                Attempt::Impossible
            }
            _ => {
                let which = if here { "this" } else { "that" };
                self.you(&format!("cannot disable {which} trap."));
                Attempt::Impossible
            }
        };
        Some(attempt.takes_time())
    }

    /// The hero looks for a trap on the door at `at`: whether it took time.
    /// C: trap.c:untrap()
    pub(super) fn untrap_door(&mut self, at: Coord, sure: bool, confused: bool) -> bool {
        let Coord { x, y } = at;
        let flags = self.level.door_flags_at(x, y);
        match flags {
            D_NODOOR => {
                let how = if self.hero.blind() { "feel" } else { "see" };
                self.you(&format!("{how} no door there."));
                return false;
            }
            D_ISOPEN => {
                self.print_message("This door is safely open.");
                return false;
            }
            D_BROKEN => {
                self.print_message("This door is broken.");
                return false;
            }
            _ => {}
        }
        let trapped = flags & D_TRAPPED != 0;
        let level = self.hero.experience_level;
        let odds = MAX_EXPERIENCE_LEVEL - level + 11;
        let found = (trapped && (sure || (!confused && self.rng.below(odds) < 10)))
            || (!sure && confused && self.rng.below(3) == 0);
        if !found {
            self.you("find no traps on the door.");
            return true;
        }
        self.you("find a trap on the door!");
        self.exercise(A_WIS, true);
        if self.ask_yes_no_quit("Disarm it?") != b'y' {
            return true;
        }
        if !trapped {
            self.print_message("This door was not trapped.");
            return true;
        }
        let rogue = self.hero_extras.role.species == PM_ROGUE;
        let skill = 15 + if rogue { level * 3 } else { level };
        self.exercise(A_DEX, true);
        if self
            .hero
            .bungles_disarming(&self.topology, &mut self.rng, sure, confused, skill)
        {
            self.you("set it off!");
            self.body_part_trapped("door", true);
            self.level.set_door_flags(x, y, |_| D_NODOOR);
            self.display.unblock_point(x, y);
            self.update_location(x, y);
            // (Probably ought to charge for this damage...)
            if self.level.shop_room_at(x, y) != 0 {
                self.add_damage(x, y, 0);
            }
        } else {
            self.you("disarm it!");
            self.level.set_door_flags(x, y, |flags| flags & !D_TRAPPED);
            self.more_experienced(8, 0);
            self.check_new_experience_level();
        }
        true
    }
}

impl Hero {
    /// Whether the hero, who may be `confused`, bungles disarming the trap on a
    /// box or door with a skill of `skill`.
    /// C: trap.c:disarm_box()
    fn bungles_disarming(
        &self,
        topology: &DungeonTopology,
        rng: &mut GameRng,
        sure: bool,
        confused: bool,
        skill: i32,
    ) -> bool {
        !sure
            && (confused
                || self.fumbling()
                || rng.roll(75 + self.level_difficulty(topology) / 2) > skill)
    }
}

impl HeroExtras {
    /// Whether the hero carries the Master Key of Thievery in a state that
    /// disarms traps.
    /// C: artifact.c:has_magic_key(), for the hero
    pub(super) fn has_magic_key(&self, objects: &ObjectStore) -> bool {
        objects.object_chain(self.inventory).into_iter().any(|o| {
            let o = objects.get(o);
            ArtifactNumber(i16::from(o.artifact)) == ART_MASTER_KEY_OF_THIEVERY
                && if self.role.species == PM_ROGUE {
                    !o.cursed
                } else {
                    o.blessed
                }
        })
    }
}

impl ObjectStore {
    /// Whether `weapon` is an artifact that attacks with fire.
    /// C: artifact.c:attacks(), for AD_FIRE
    fn attacks_with_fire(&self, catalog: &Catalog, weapon: ObjectId) -> bool {
        self.artifact_of(catalog, weapon)
            .is_some_and(|a| a.attack.damage_type == AD_FIRE)
    }
}

/// C: the_your
fn the_or_your(made_by_hero: bool) -> &'static str {
    if made_by_hero { "your" } else { "the" }
}

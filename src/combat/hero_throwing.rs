// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dothrow.c, zap.c and mthrowu.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Pasi Kallinen, 2016.
// NetHack may be freely redistributed.  See license for details.

//! What the hero throws, fires and kicks, on its way and when it lands.
//!
//! C: dothrow.c

use crate::action::drop::Breaker;
use crate::action::potion::thrown::PotionSource;
use crate::combat::hero_attack::BlowKind;
use crate::combat::monster_missiles::Volley;
use crate::command::{CommandResult, XDIR, YDIR};
use crate::display::{BACKTRACK, DISP_CHANGE, DISP_END, DISP_FLASH, DISP_TETHER};
use crate::dungeon::level::Terrain;
use crate::end_of_game::{Death, Killer};
use crate::game::Catalog;
use crate::game::HeroExtras;
use crate::game::{Context, Game, MonsterId, ObjectId};
use crate::monster::body_parts::{ARM, FACE, FOOT, HAND, HEAD};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::formatting::CXN_PFX_THE;
use crate::object::names::grammar::an;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// The hero's condensed strength with the Gauntlets of Power, enough to throw
/// Mjollnir.
/// C macro: attrib.h:STR19()
const STRENGTH_25: i8 = 125;
/// C: BOLT_LIM
const BOLT_RANGE: i32 = 8;

/// How something of the hero's flies.
/// C: THROWN_WEAPON, THROWN_TETHERED_WEAPON, KICKED_WEAPON
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Flight {
    Thrown,
    /// Thrown, on a tether.
    Tethered,
    Kicked,
}

/// How the hero throws something.
/// C: enum toss_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Toss {
    /// Not ammunition.
    /// C: hand_tossed_obj
    HandTossedObject,
    /// Ammunition without its launcher.
    /// C: hand_tossed_ammo
    HandTossedAmmo,
    /// Ammunition shot from the wielded launcher.
    /// C: launcher_fired_ammo
    LauncherFiredAmmo,
}

/// Where a thrown object came from, to go back to.
#[derive(Clone, Copy, Debug)]
struct ThrownFrom {
    /// How it was worn.
    worn_mask: WornSlots,
    /// Whether the hero wielded two weapons.
    two_weapon: bool,
    /// What followed it in the inventory.
    before: Option<ObjectId>,
}

/// Which objects the hero may throw.
/// C: dothrow.c:throw_ok()
fn throw_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    let wielded = game.hero_extras.worn.weapon == Some(object);
    // Not a candidate if known to be stuck.
    if o.buc_known && wielded && game.objects.will_weld(&game.catalog, object) {
        return ObjectSuitability::Downplay;
    }
    let slinging = game.is_slinging();
    let returns = game
        .objects
        .comes_back(&game.hero_extras, object, o.worn_mask)
        && game.can_throw_hammer(object);
    let suggested = if returns {
        true
    } else if o.quantity == 1
        && (wielded || (game.hero_extras.worn.swap_weapon == Some(object) && game.hero.two_weapon))
    {
        false
    } else {
        match o.class {
            COIN_CLASS => true,
            // Possible extension: exclude weapons that make no sense to throw,
            // such as whips, bows, slings, rubber hoses.
            WEAPON_CLASS if !slinging => true,
            GEM_CLASS if slinging => true,
            _ => o.kind == BOULDER && game.creature_type(Creature::Hero).throws_rocks(),
        }
    };
    if suggested {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Downplay
    }
}

impl Game {
    /// Whether the hero wields a sling.
    /// C macro: obj.h:uslinging()
    fn is_slinging(&self) -> bool {
        self.hero_extras
            .worn
            .weapon
            .is_some_and(|w| self.objects.object_skill(&self.catalog, w) == P_SLING.0)
    }

    /// Whether the hero is strong enough to throw `object`, if it is Mjollnir.
    fn can_throw_hammer(&self, object: ObjectId) -> bool {
        ArtifactNumber(i16::from(self.objects.get(object).artifact)) != ART_MJOLLNIR
            || self.current_attribute(A_STR) >= STRENGTH_25
    }

    /// Whether the hero can throw things now, saying why not; also gives the
    /// most things to throw at once, 0 for no limit.
    /// C: dothrow.c:ok_to_throw()
    fn may_throw(&mut self) -> Option<i32> {
        // Kludge to work around parse()'s pre-decrement of `multi'.
        let limit = self.context.command_count.max(0);
        self.context.multi_turn = 0; // Reset; it's been used up.
        let t = self.creature_type(Creature::Hero);
        if t.cant_pick_up() {
            self.you("are physically incapable of throwing or shooting anything.");
            return None;
        }
        if t.has_no_hands() {
            self.you_cant("throw or shoot without hands."); // Not body_part(HAND).
            return None;
        }
        (!self.check_capacity(None)).then_some(limit)
    }

    /// The `t` command.
    /// C: dothrow.c:dothrow()
    pub(crate) fn throw_command(&mut self) -> CommandResult {
        // Since some characters shoot multiple missiles at one time, allow user
        // to specify a count prefix for 'f' or 't' to limit number of items
        // thrown (to avoid possibly hitting something behind target after
        // killing it, or perhaps to conserve ammo).
        let Some(limit) = self.may_throw() else {
            return CommandResult::OK;
        };
        match self.get_object("throw", throw_ok, true, true) {
            Some(Chosen::Object(object)) => self.throw_volley(object, limit),
            _ => CommandResult::CANCEL,
        }
    }

    /// Fills the quiver with the best thing to throw that is not in use.
    /// C: dothrow.c:autoquiver()
    fn fill_quiver(&mut self) {
        if self.hero_extras.worn.quiver.is_some() {
            return;
        }
        let (mut ammo, mut missile, mut other, mut other_ammo) = (None, None, None, None);
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get(object);
            let t = &self.catalog.object_types.types[o.kind.index()];
            let worthless = o.kind == ROCK
                || (o.kind == FLINT && t.name_known)
                || (o.class == GEM_CLASS && t.material == GLASS && t.name_known);
            let fits =
                self.objects
                    .ammo_and_launcher(&self.catalog, object, self.hero_extras.worn.weapon);
            let fits_other = self.objects.ammo_and_launcher(
                &self.catalog,
                object,
                self.hero_extras.worn.swap_weapon,
            );
            if !o.worn_mask.is_empty() || o.artifact != 0 || !o.description_known {
                // Skip it.
            } else if worthless {
                // Seen rocks or known flint or known glass.
                if self.is_slinging() {
                    ammo = Some(object);
                } else if fits_other {
                    other_ammo = Some(object);
                } else if other.is_none() {
                    other = Some(object);
                }
            } else if o.class == GEM_CLASS {
                // Skip non-rock gems; they're ammo but player has to select
                // them explicitly.
            } else if self.objects.is_ammo(&self.catalog, object) {
                if fits {
                    // Ammo matched with launcher (bow+arrow, crossbow+bolt).
                    ammo = Some(object);
                } else if fits_other {
                    other_ammo = Some(object);
                } else {
                    // Mismatched ammo (no better than an ordinary weapon).
                    other = Some(object);
                }
            } else if self.objects.is_missile(&self.catalog, object) {
                // Missile (dart, shuriken, etc.).
                missile = Some(object);
            } else if o.class == WEAPON_CLASS
                && self.objects.is_throwing_weapon(&self.catalog, object)
            {
                // Ordinary weapon.
                if t.subtype == P_DAGGER.0 && missile.is_none() {
                    missile = Some(object);
                } else if o.kind != AKLYS {
                    other = Some(object);
                }
            }
        }
        if let Some(best) = ammo.or(missile).or(other_ammo).or(other) {
            self.set_quiver(Some(best));
        }
    }

    /// The launcher in the inventory for `ammo`, if one is not known to be
    /// cursed; rather one that is known to be so.
    /// C: dothrow.c:find_launcher()
    fn find_launcher(&self, ammo: ObjectId) -> Option<ObjectId> {
        let mut found = None;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get(object);
            if (o.cursed && o.buc_known)
                || !self
                    .objects
                    .ammo_and_launcher(&self.catalog, ammo, Some(object))
            {
                continue;
            }
            if o.buc_known {
                return Some(object);
            }
            found = found.or(Some(object));
        }
        found
    }

    /// The `f` command.
    /// C: dothrow.c:dofire()
    pub(crate) fn fire_command(&mut self) -> CommandResult {
        let Some(limit) = self.may_throw() else {
            return CommandResult::OK;
        };
        let mut result = CommandResult::OK;
        let mut skips_assistance = false;
        let wielded = self.hero_extras.worn.weapon;
        let mut object = self.hero_extras.worn.quiver;
        // Wielding an aklys (or Mjollnir that will return), with nothing in the
        // quiver but ammunition: throw what is wielded.
        let returning = wielded.filter(|&w| {
            self.objects
                .comes_back(&self.hero_extras, w, self.objects.get(w).worn_mask)
                && self.can_throw_hammer(w)
        });
        if returning.is_some() && object.is_none_or(|o| self.objects.is_ammo(&self.catalog, o)) {
            object = returning;
            skips_assistance = true;
        } else if object.is_none() {
            if self.flags.autoquiver {
                self.fill_quiver();
                object = self.hero_extras.worn.quiver;
                if let Some(quiver) = object {
                    // Give feedback if quiver has now been filled.
                    self.objects.get_mut(quiver).worn_mask &= !W_QUIVER; // Less verbose.
                    self.print_inventory_item("You ready:", quiver, 0);
                    self.objects.get_mut(quiver).worn_mask |= W_QUIVER;
                } else {
                    self.you("have nothing appropriate for your quiver.");
                }
            } else if let Some(pole) =
                wielded.filter(|&w| self.objects.is_polearm(&self.catalog, w))
            {
                return self.use_pole(pole, true);
            } else if let Some(whip) = wielded.filter(|&w| self.objects.get(w).kind == BULLWHIP) {
                return self.use_whip(whip);
            } else if self.options.instance_flags.fireassist
                && self.hero_extras.worn.swap_weapon.is_some_and(|w| {
                    let o = self.objects.get(w);
                    self.objects.is_polearm(&self.catalog, w) && !(o.cursed && o.buc_known)
                })
            {
                // We have a known not-cursed polearm as alternate weapon. Swap
                // and retry.
                self.context.queue_extended_command("swap");
                self.context.queue_extended_command("fire");
                return CommandResult::OK; // Haven't taken any time yet.
            } else {
                self.you("have no ammunition readied.");
            }
        }
        // If autoquiver is disabled or has failed, prompt for missile.
        if object.is_none() {
            // In case we're using ^A to repeat prior 'f' command, don't use
            // direction of previous throw as getobj()'s choice here.
            self.context.loop_state.repeating_command = false;
            // This gives its own feedback about populating the quiver slot.
            result = self.quiver_core("fire");
            if result != CommandResult::OK && result != CommandResult::TIME {
                return result;
            }
            object = self.hero_extras.worn.quiver;
        }
        if let Some(quiver) = self
            .hero_extras
            .worn
            .quiver
            .filter(|&q| self.objects.is_ammo(&self.catalog, q))
            && self.options.instance_flags.fireassist
            && !skips_assistance
        {
            let wielded = self.hero_extras.worn.weapon;
            if let Some(pole) = wielded.filter(|&w| self.objects.is_polearm(&self.catalog, w))
                && self.could_hit_with_polearm()
            {
                return self.use_pole(pole, true);
            }
            // Try to find a launcher.
            if self
                .objects
                .ammo_and_launcher(&self.catalog, quiver, wielded)
            {
                object = Some(quiver);
            } else if self.objects.ammo_and_launcher(
                &self.catalog,
                quiver,
                self.hero_extras.worn.swap_weapon,
            ) {
                // Swap weapons and retry fire.
                self.context.queue_extended_command("swap");
                self.context.queue_extended_command("fire");
                return result;
            } else if let Some(launcher) = self.find_launcher(quiver) {
                // Wield launcher, retry fire.
                if wielded.is_some() && !self.flags.pushweapon {
                    self.context.queue_extended_command("swap");
                }
                let letter = self.objects.get(launcher).inventory_letter as u8;
                self.context.queue_extended_command("wield");
                self.context.queue_key(letter);
                self.context.queue_extended_command("fire");
                return result;
            }
        }
        let thrown = match object {
            Some(object) => self.throw_volley(object, limit),
            None => CommandResult::CANCEL,
        };
        // Fire can take time by filling quiver (if that causes something which
        // was wielded to be unwielded) even if the throw itself gets cancelled.
        if result == CommandResult::TIME {
            result
        } else {
            thrown
        }
    }

    /// Throws `object`, or some of the stack, at most `limit` unless that is 0.
    /// C: dothrow.c:throw_obj()
    fn throw_volley(&mut self, object: ObjectId, limit: i32) -> CommandResult {
        let split = self.context.action.object_split.clone();
        let result = if self.get_direction(None) {
            match self.start_throwing(object, limit) {
                Ok(()) => return CommandResult::TIME,
                Err(result) => result,
            }
        } else {
            CommandResult::CANCEL // No direction specified, so cancel the throw.
        };
        // Put a split-off part back.
        let id = self.objects.get(object).id;
        if self.hero_extras.worn.quiver != Some(object)
            && (id == split.parent_id || id == split.child_id)
        {
            self.context.action.object_split = split;
            self.unsplit_object(object);
        }
        result
    }

    /// Throws `object` in the hero's direction, unless it must not be, when the
    /// command ends with a result and the stack stays whole.
    /// C: dothrow.c:throw_obj()
    fn start_throwing(&mut self, object: ObjectId, limit: i32) -> Result<(), CommandResult> {
        // Throwing gold is usually for getting rid of it when a leprechaun
        // approaches, or for bribing an oncoming angry monster. So throw the
        // whole object. If gold is in quiver, throw one coin at a time.
        let o = self.objects.get(object);
        let (kind, class) = (o.kind, o.class);
        if class == COIN_CLASS && self.hero_extras.worn.quiver != Some(object) {
            return self.throw_gold(object);
        }
        if !self.can_let_go(object, "throw") {
            return Err(CommandResult::OK);
        }
        let hammer = ArtifactNumber(i16::from(self.objects.get(object).artifact)) == ART_MJOLLNIR;
        if hammer && self.hero_extras.worn.weapon != Some(object) {
            let name = self.object_name(object);
            let name = self.catalog.the_upper(&mut self.program, &name);
            self.print_message(&format!("{name} must be wielded before it can be thrown."));
            return Err(CommandResult::OK);
        }
        if !self.can_throw_hammer(object)
            || (kind == BOULDER && !self.creature_type(Creature::Hero).throws_rocks())
        {
            self.print_message("It's too heavy.");
            return Err(CommandResult::TIME);
        }
        if (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
            self.you("cannot throw an object at yourself.");
            return Err(CommandResult::OK);
        }
        self.hero_wipe_engraving(2);
        if self.hero_extras.worn.gloves.is_none()
            && kind == CORPSE
            && self.catalog.monster_types[self.objects.get(object).corpse_species as usize]
                .touch_petrifies()
            && !self.resists_stoning(Creature::Hero)
        {
            let corpse = self
                .objects
                .corpse_name(&self.catalog, object, None, CXN_PFX_THE);
            let hands =
                crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, HAND));
            self.you(&format!("throw {corpse} with your bare {hands}."));
            // Throwing a stack of them is no different from throwing one.
            let cause = self.killer_object_name(object);
            self.petrify_hero(&format!("throwing {cause} bare-handed"));
        }
        if self.welded(object) {
            self.weld_message(object);
            return Err(CommandResult::TIME);
        }
        if kind == TOWEL && self.objects.get(object).special > 0 {
            self.dry_a_towel(object, -1, false);
        }
        let count = self.volley_count(object, limit);
        let shot =
            self.objects
                .ammo_and_launcher(&self.catalog, object, self.hero_extras.worn.weapon);
        // Give a message if shooting more than one, or if player attempted to
        // specify a count.
        if count > 1 || limit > 0 {
            // "You shoot N arrows." or "You throw N daggers."
            let verb = if shot { "shoot" } else { "throw" };
            let what = if count == 1 {
                self.singular(object, Game::object_name)
            } else {
                self.object_name(object)
            };
            self.you(&format!("{verb} {count} {what}."));
        }
        let worn_mask = self.objects.get(object).worn_mask;
        self.context.fight_state.volley = Volley {
            count,
            index: 1,
            kind: Some(kind),
            shot,
        };
        // Something might end the volley early, by clearing it.
        while self.context.fight_state.volley.index <= self.context.fight_state.volley.count {
            let two_weapon = self.hero.two_weapon;
            // Split this object off from its slot if necessary.
            let (missile, before) = if self.objects.get(object).quantity > 1 {
                (self.split_object(object, 1), None)
            } else {
                if !self.objects.get(object).worn_mask.is_empty() {
                    self.remove_worn_item_or_chain(object, false);
                }
                (object, self.objects.get(object).next)
            };
            self.remove_from_inventory(missile);
            let from = ThrownFrom {
                worn_mask,
                two_weapon,
                before,
            };
            self.throw_object(missile, from);
            self.encumbrance_message();
            self.context.fight_state.volley.index += 1;
        }
        self.context.fight_state.volley = Volley::default();
        Ok(())
    }

    /// How many of `object` the hero throws at once.
    /// C: dothrow.c:throw_obj()
    fn volley_count(&mut self, object: ObjectId, limit: i32) -> i32 {
        let (kind, class, quantity) = {
            let o = self.objects.get(object);
            (o.kind, o.class, o.quantity)
        };
        let launcher = self.hero_extras.worn.weapon;
        let launcher_kind = launcher.map(|w| self.objects.get(w).kind);
        let shoots = self
            .objects
            .ammo_and_launcher(&self.catalog, object, launcher);
        // Ammo requires corresponding launcher be wielded; otherwise any
        // stackable (non-ammo) weapon.
        let stackable = if self.objects.is_ammo(&self.catalog, object) {
            shoots
        } else {
            class == WEAPON_CLASS
        };
        // No point checking if there's only 1.
        if quantity <= 1 || !stackable || self.hero.confusion() || self.hero.stunned() {
            return 1;
        }
        let skill = self.objects.object_skill(&self.catalog, object);
        // Some roles don't get a volley bonus until becoming expert.
        let role = self.hero_extras.role.species;
        let weak = matches!(role, PM_WIZARD | PM_CLERIC)
            || (role == PM_HEALER && skill != P_KNIFE.0)
            || (role == PM_TOURIST && skill != -P_DART.0)
            // Poor dexterity also inhibits multishot.
            || self.hero.fumbling()
            || self.current_attribute(A_DEX) <= 6;
        // Bonus if the player is proficient in this weapon...
        let mut count = 1;
        let weapon_type = self.objects.weapon_type(&self.catalog, Some(object));
        match self.hero.skill_level(weapon_type) {
            P_EXPERT => count += if weak { 1 } else { 2 },
            P_SKILLED if !weak => count += 1,
            _ => {}
        }
        // ...or is using a special weapon for their role...
        count += self
            .objects
            .volley_bonus(&self.catalog, role, object, launcher_kind);
        // ...or using their race's special bow; no bonus for spears.
        if !weak {
            let racial = match self.hero_extras.race.species {
                PM_ELF => kind == ELVEN_ARROW && launcher_kind == Some(ELVEN_BOW),
                PM_ORC => kind == ORCISH_ARROW && launcher_kind == Some(ORCISH_BOW),
                // Arbitrary; there isn't any gnome-specific gear.
                PM_GNOME => skill == -P_CROSSBOW.0,
                _ => false,
            };
            count += i32::from(racial);
            // Those who have the quest artifact launcher.
            if shoots
                && launcher.is_some_and(|w| self.objects.is_quest_artifact(&self.hero_extras, w))
            {
                count += 1;
            }
        }
        // Crossbows are slow to load and probably shouldn't allow multiple
        // shots at all, so that's what we do; for gnomes, the limit on strength
        // is lower.
        let strength_needed = if self.hero_extras.race.species == PM_GNOME {
            16
        } else {
            18
        };
        if count > 1
            && skill == -P_CROSSBOW.0
            && shoots
            && self.condensed_strength() < strength_needed
        {
            count = self.rng.roll(count);
        }
        count = self.rng.roll(count);
        count = count.min(i32::try_from(quantity).unwrap_or(i32::MAX));
        if limit > 0 { count.min(limit) } else { count }
    }

    /// The monster that has swallowed the hero gets `object`.
    /// C: dothrow.c:swallowit()
    fn engulfer_gets(&mut self, object: ObjectId) {
        if self.hero_extras.worn.ball == Some(object) {
            self.context.flight_is_over(true);
        } else {
            let engulfer = self
                .hero
                .stuck_to
                .expect("a swallowed hero is held by the engulfer");
            self.monster_pick_up(engulfer, object); // Clears the thrown object.
            self.context.flight_is_over(false);
        }
    }

    /// Shows `object` flying back to the hero.
    /// C: dothrow.c:sho_obj_return_to_u()
    fn show_object_returning(&mut self, object: ObjectId) {
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let hero = self.hero.position;
        // Might already be our location (bounced off a wall).
        if (dx, dy) == (0, 0) || self.context.projectile_position == hero {
            return;
        }
        let glyph = self.object_to_glyph(object);
        self.temporary_glyph_at(DISP_FLASH, glyph as i16);
        let mut at = self.context.projectile_position;
        loop {
            (at.x, at.y) = (at.x - dx, at.y - dy);
            if !crate::dungeon::level::is_on_map(at.x, at.y) || at == hero {
                break;
            }
            self.temporary_glyph_at(at.x, at.y);
            self.window.delay_output();
        }
        self.temporary_glyph_at(DISP_END, 0);
    }

    /// Thrown `object` comes back to where in the inventory it was.
    /// C: dothrow.c:return_throw_to_inv()
    fn take_thrown_back(&mut self, object: ObjectId, from: ThrownFrom) -> ObjectId {
        let mut object = object;
        let split = &self.context.action.object_split;
        let id = self.objects.get(object).id;
        let mut merged = false;
        // If obj is from a stack split, we can put it back by undoing split so
        // there's no chance of merging with some other compatible stack.
        if id == split.parent_id || id == split.child_id {
            let first = self.hero_extras.inventory;
            let o = self.objects.get_mut(object);
            o.next = first;
            o.location = crate::object::OBJ_INVENT;
            self.hero_extras.inventory = Some(object);
            match self.unsplit_object(object) {
                Some(whole) => {
                    object = whole;
                    merged = true;
                }
                None => {
                    self.hero_extras.inventory = self.objects.get(object).next;
                    let o = self.objects.get_mut(object);
                    o.next = None;
                    o.location = crate::object::OBJ_FREE;
                }
            }
        }
        // If not from a split or the split couldn't be undone.
        if !merged {
            self.objects.get_mut(object).no_merge = true;
            object = self.add_to_inventory_before(object, from.before);
            self.objects.get_mut(object).no_merge = false;
            // In case it was put into the quiver.
            let worn = self.objects.get(object).worn_mask;
            if worn.contains(W_QUIVER) && (worn | from.worn_mask).intersects(W_WEP | W_SWAPWEP) {
                self.set_quiver(None);
            }
            if from.worn_mask.contains(W_WEP) && self.hero_extras.worn.weapon.is_none() {
                self.set_weapon(Some(object));
            } else if from.worn_mask.contains(W_SWAPWEP)
                && self.hero_extras.worn.swap_weapon.is_none()
            {
                self.set_swap_weapon(Some(object));
            } else if from.worn_mask.contains(W_QUIVER) && self.hero_extras.worn.quiver.is_none() {
                self.set_quiver(Some(object));
            }
            // In case throw ended dual wielding.
            if from.two_weapon && !self.hero.two_weapon {
                self.set_two_weapon(true);
            }
        }
        self.encumbrance_message();
        object
    }

    /// Throws `object`, which the hero never carried, in their direction.
    /// C: dothrow.c:throwit()
    pub(crate) fn throw_new_object(&mut self, object: ObjectId) {
        let from = ThrownFrom {
            worn_mask: WornSlots::empty(),
            two_weapon: false,
            before: None,
        };
        self.throw_object(object, from);
    }

    /// Throws free `object` in the hero's direction.
    /// C: dothrow.c:throwit()
    fn throw_object(&mut self, object: ObjectId, from: ThrownFrom) {
        let returning = self.objects.returning_weapon(object);
        let tether = returning.filter(|r| r.tethered && from.worn_mask.contains(W_WEP));
        let toss = self.toss_kind(object);
        let mut impaired = self.hero.confusion()
            || self.hero.stunned()
            || self.hero.blind()
            || self.hero.hallucination()
            || self.hero.fumbling();
        self.context.not_on_head = false; // Reset potentially stale value.
        let (cursed, greased, kind, class) = {
            let o = self.objects.get(object);
            (o.cursed, o.greased, o.kind, o.class)
        };
        if (cursed || greased) && (self.hero.dx != 0 || self.hero.dy != 0) && self.rng.below(7) == 0
        {
            let mut slips = true;
            if toss == Toss::LauncherFiredAmmo {
                let misfires = self.the_object_with_verb(object, Some("misfire"));
                self.print_message(&format!("{misfires}!"));
            } else if greased || self.objects.is_throwing_weapon(&self.catalog, object) {
                // Only slip if it's greased or meant to be thrown.
                let what = self.the_object_with_verb(object, Some("slip"));
                self.print_message(&format!("{what} as you throw it!"));
            } else {
                slips = false;
            }
            if slips {
                self.hero.dx = self.rng.below(3) - 1;
                self.hero.dy = self.rng.below(3) - 1;
                if self.hero.dx == 0 && self.hero.dy == 0 {
                    self.hero.dz = 1;
                }
                impaired = true;
            }
        }
        self.drop_for_lack_of_stamina(object);

        self.context.loop_state.thrown_object = Some(object);
        self.objects.get_mut(object).how_lost = nethack_data::tables::ids::LOST_THROWN;
        self.context.loop_state.returning_missile = self
            .objects
            .comes_back(&self.hero_extras, object, from.worn_mask)
            .then_some(object);
        // Note: not applicable to the hero's direction of 0, 0, 0.
        let (dx, dy, dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        let hero = self.hero.position;
        let monster = if self.hero.swallowed {
            if self.hero_extras.worn.ball == Some(object) {
                for part in [self.hero_extras.worn.ball, self.hero_extras.worn.chain]
                    .into_iter()
                    .flatten()
                {
                    let o = self.objects.get_mut(part);
                    o.position = Coord {
                        x: hero.x,
                        y: hero.y,
                    };
                }
            }
            let engulfer = self
                .hero
                .stuck_to
                .expect("a swallowed hero is held by the engulfer");
            let m = self.monsters.get(engulfer);
            self.context.projectile_position = m.position;
            if tether.is_some() {
                let glyph = self.object_to_glyph(object);
                self.temporary_glyph_at(DISP_TETHER, glyph as i16);
            }
            Some(engulfer)
        } else if dz != 0 {
            self.throw_up_or_down(object, from, impaired);
            self.context.flight_is_over(true);
            return;
        } else if kind == BOOMERANG && !self.underwater() {
            if self.topology.is_air_plane(self.hero.level) || self.hero.levitation() {
                self.hurtle(-dx, -dy, 1, true);
            }
            let reached = self.boomerang_flies(object, dx, dy);
            self.context.loop_state.returning_missile = None; // Has returned or isn't going to.
            match reached {
                Some(Creature::Hero) => {
                    // The thing was caught.
                    self.exercise(A_DEX, true);
                    self.take_thrown_back(object, from);
                    self.context.flight_is_over(true);
                    return;
                }
                Some(Creature::Monster(monster)) => Some(monster),
                None => None,
            }
        } else {
            if toss == Toss::HandTossedAmmo && class != GEM_CLASS {
                let weapon_type = self.objects.weapon_type(&self.catalog, Some(object));
                let needed = an(self.hero_extras.skill_name(weapon_type));
                let what = self.objects.weapon_description(&self.catalog, object);
                let hand = self.hero.body_part(&self.catalog, HAND);
                self.print_message(&format!(
                    "You aren't wielding {needed}, so you throw your {what} by {hand}."
                ));
            }
            let (range, recoil) = self.throwing_ranges(object, toss, tether.map(|t| t.range));
            let flight = if tether.is_some() {
                Flight::Tethered
            } else {
                Flight::Thrown
            };
            let (monster, gone) = self.object_flies(object, range, flight);
            if gone {
                self.context.loop_state.thrown_object = None;
            }
            // Have to do this after the flight so the hero's position is right.
            if self.topology.is_air_plane(self.hero.level) || self.hero.levitation() {
                self.hurtle(-self.hero.dx, -self.hero.dy, recoil, true);
            }
            if gone {
                // Broke on iron bars.
                if tether.is_some() {
                    self.tether_comes_off();
                    self.temporary_glyph_at(DISP_END, 0);
                }
                self.context.flight_is_over(false);
                return;
            }
            monster
        };
        if self.thrown_object_reaches(object, monster) {
            self.context.flight_is_over(true); // Alert shopkeeper caught it.
            return;
        }
        if self.context.loop_state.thrown_object.is_none() {
            // Missile has already been handled.
            if tether.is_some() {
                self.tether_comes_off();
                self.temporary_glyph_at(DISP_END, 0);
            }
            self.context.flight_is_over(false);
        } else if self.hero.swallowed && self.context.loop_state.returning_missile.is_none() {
            self.engulfer_gets(object);
        } else if self.context.loop_state.returning_missile.is_none()
            || !self.hammer_or_aklys_returns(object, from, tether.is_some(), impaired)
        {
            self.thrown_object_lands(object, class, monster);
        }
    }

    /// The hero, badly hurt and loaded, may drop heavy `object` instead.
    /// C: dothrow.c:throwit()
    fn drop_for_lack_of_stamina(&mut self, object: ObjectId) {
        let weight = self.objects.get(object).weight as i32;
        let (hit_points, max) = if self.hero.is_polymorphed() {
            (
                self.hero.polymorph_hit_points,
                self.hero.polymorph_max_hit_points,
            )
        } else {
            (self.hero.hit_points, self.hero.max_hit_points)
        };
        let few = if self.hero.is_polymorphed() { 5 } else { 10 };
        if (self.hero.dx != 0 || self.hero.dy != 0 || self.hero.dz < 1)
            && self.calculate_capacity(weight) > 1
            && hit_points < few
            && hit_points != max
            && weight > hit_points * 2
            && !self.topology.is_air_plane(self.hero.level)
        {
            let name = self.the_object_name(object);
            self.you(&format!(
                "have so little stamina, {name} drops from your grasp."
            ));
            self.exercise(A_CON, false);
            (self.hero.dx, self.hero.dy, self.hero.dz) = (0, 0, 1);
        }
    }

    /// Throws `object` straight up or down.
    /// C: dothrow.c:throwit()
    fn throw_up_or_down(&mut self, object: ObjectId, from: ThrownFrom, impaired: bool) {
        let hero = self.hero.position;
        if self.hero.dz < 0 {
            // Mjollnir, or aklys.
            if self.context.loop_state.returning_missile.is_some() && !impaired {
                let hits = self.the_object_with_verb(object, Some("hit"));
                let ceiling = self.ceiling(hero);
                self.print_message(&format!("{hits} the {ceiling} and returns to your hand!"));
                self.take_thrown_back(object, from);
            } else {
                let hits_roof = self.rng.below(5) != 0 && !self.underwater();
                self.toss_up(object, hits_roof);
            }
        } else if let Some(steed) = self.hero.steed
            && self.objects.get(object).class == POTION_CLASS
            && self.rng.below(6) != 0
        {
            // Alternative to prayer or wand of opening/spell of knock for
            // dealing with cursed saddle: throw holy water > down.
            self.potion_hits(Creature::Monster(steed), object, PotionSource::Hero);
        } else {
            self.hit_floor(object, true);
        }
    }

    /// How the hero throws `object`, with what they wield.
    /// C: dothrow.c:throwit()
    pub fn toss_kind(&self, object: ObjectId) -> Toss {
        if !self.objects.is_ammo(&self.catalog, object) {
            Toss::HandTossedObject
        } else if self.objects.ammo_and_launcher(
            &self.catalog,
            object,
            self.hero_extras.worn.weapon,
        ) {
            Toss::LauncherFiredAmmo
        } else {
            Toss::HandTossedAmmo
        }
    }

    /// How far `object`, thrown as `toss`, flies, and how far the hero
    /// recoils if they do; `tether` is the length of the cord of a tethered
    /// weapon.
    /// C: dothrow.c:calc_othrow_ranges()
    pub fn throwing_ranges(&self, object: ObjectId, toss: Toss, tether: Option<i32>) -> (i32, i32) {
        let (kind, class, weight) = {
            let o = self.objects.get(object);
            (o.kind, o.class, o.weight as i32)
        };
        let is_ball = self.hero_extras.worn.ball == Some(object);
        let crossbow = toss == Toss::LauncherFiredAmmo
            && self
                .objects
                .weapon_type(&self.catalog, self.hero_extras.worn.weapon)
                == P_CROSSBOW;
        // Crossbow range is independent of strength.
        let strength = if crossbow {
            18
        } else {
            i32::from(self.condensed_strength())
        };
        let mut throw_units = strength / 2;
        if toss == Toss::LauncherFiredAmmo {
            if crossbow {
                throw_units = BOLT_RANGE;
            } else {
                throw_units += 1;
            }
        } else if toss == Toss::HandTossedAmmo && class != GEM_CLASS {
            throw_units /= 2;
        }
        // Balls are easy to throw or at least roll; this also makes the
        // maximum range of a ball more than 1, so that the effects of
        // throwing an attached ball are possible.
        let mut range = throw_units - weight / if kind == HEAVY_IRON_BALL { 100 } else { 40 };
        if is_ball {
            if self.hero.stuck_to.is_some() {
                range = 1;
            } else if range >= 5 {
                range = 5;
            }
        }
        if toss == Toss::LauncherFiredAmmo {
            range = throw_units;
        }
        range = range.max(1);
        let recoils = self.topology.is_air_plane(self.hero.level) || self.hero.levitation();
        if recoils {
            // Action, reaction...
            let recoil = (throw_units - range).max(1);
            range = (range - recoil).max(1);
        }
        if kind == BOULDER {
            throw_units = 20;
            range = 20; // You must be giant.
            if recoils {
                range /= 2;
            }
        } else if ArtifactNumber(i16::from(self.objects.get(object).artifact)) == ART_MJOLLNIR {
            range = (range + 1) / 2; // It's heavy.
        } else if let Some(tether) = tether {
            // Primary weapon is aklys: its range is limited by the length of
            // the attached cord.
            range = range.min(nethack_data::support::util::integer_sqrt(tether));
        } else if is_ball
            && self.hero.trap_turns != 0
            && self.hero.trap_type == crate::dungeon::trap::HOLD_IN_FLOOR
        {
            range = 1;
        }
        let recoil = throw_units - range;
        if self.underwater() {
            range = 1;
        }
        (range.max(1), recoil.max(1))
    }

    /// The tether of the hero's thrown weapon has come off their arm.
    /// C: dothrow.c:throwit()
    fn tether_comes_off(&mut self) {
        let arm = self.hero.body_part(&self.catalog, ARM);
        self.print_message(&format!("The tether comes off your {arm}."));
    }

    /// The hero's `object`, which comes back when thrown, does so or fails to;
    /// false if it lands where it is.
    /// C: dothrow.c:throwit()
    fn hammer_or_aklys_returns(
        &mut self,
        object: ObjectId,
        from: ThrownFrom,
        tethered: bool,
        impaired: bool,
    ) -> bool {
        if self.rng.below(100) == 0 {
            if tethered {
                self.tether_comes_off();
                self.temporary_glyph_at(DISP_END, 0);
                // When this location is stepped onto, it is picked up.
            } else {
                let fails = self.the_object_with_verb(object, Some("fail"));
                self.print_message(&format!("{fails} to return!"));
            }
            if self.hero.swallowed {
                self.engulfer_gets(object);
                return true;
            }
            return false;
        }
        if tethered {
            self.temporary_glyph_at(DISP_END, BACKTRACK);
        } else {
            self.show_object_returning(object); // Display its flight.
        }
        if !impaired && self.rng.below(100) != 0 {
            let returns = self.the_object_with_verb(object, Some("return"));
            self.print_message(&format!("{returns} to your hand!"));
            let object = self.add_to_inventory_before(object, from.before);
            self.encumbrance_message();
            // In case it was put into the quiver.
            if self.objects.get(object).worn_mask.contains(W_QUIVER) {
                self.set_quiver(None);
            }
            self.set_weapon(Some(object));
            self.set_two_weapon(from.two_weapon);
            let at = self.context.projectile_position;
            if self.display.vision.can_see_location(at.x, at.y) {
                self.update_location(at.x, at.y);
            }
            self.context.flight_is_over(true);
            return true;
        }
        let blind = self.hero.blind();
        let mut damage = self.rng.below(2);
        let mut object = object;
        if tethered {
            // It's tethered, so it usually returns to the inventory despite
            // impairment.
            object = self.add_to_inventory_before(object, from.before);
            self.encumbrance_message();
            // In case it was put into the quiver.
            if self.objects.get(object).worn_mask.contains(W_QUIVER) {
                self.set_quiver(None);
            }
            let at = self.context.projectile_position;
            if self.display.vision.can_see_location(at.x, at.y) {
                self.update_location(at.x, at.y);
            }
        }
        let mut tether_released = false;
        if damage == 0 && tethered {
            let name = self.simple_object_names(object);
            let arm = self.hero.body_part(&self.catalog, ARM);
            self.print_message(&format!(
                "Your tethered {name} snaps back but the tether slips from your {arm}."
            ));
            tether_released = true;
        } else if damage == 0 {
            let (subject, verb) = if blind {
                ("Something".to_owned(), "lands")
            } else {
                (
                    self.the_object_with_verb(object, Some("return")),
                    "back to you, landing",
                )
            };
            let place = if self.hero.levitation() {
                "beneath"
            } else {
                "at"
            };
            let feet =
                crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, FOOT));
            self.print_message(&format!("{subject} {verb} {place} your {feet}."));
        } else {
            damage += self.rng.roll(3);
            if tethered {
                let name = self.simple_object_names(object);
                let arm = self.hero.body_part(&self.catalog, ARM);
                self.your(&format!("tethered {name} returns and hits your {arm}!"));
            } else {
                let verb = if blind { "hit" } else { "fly" };
                let what = self.the_object_with_verb(object, Some(verb));
                let how = if blind {
                    ""
                } else {
                    " back toward you, hitting"
                };
                let arm = self.hero.body_part(&self.catalog, ARM);
                self.print_message(&format!("{what}{how} your {arm}!"));
            }
            if self.objects.get(object).artifact != 0 {
                self.artifact_hits(None, Creature::Hero, object, &mut damage, 0);
            }
            let damage = self.hero.maybe_half_physical_damage(damage);
            let killer = self.killer_object_name(object);
            self.lose_hit_points(damage, Killer::By(&killer));
        }
        if !tethered {
            if self.hero.swallowed {
                self.engulfer_gets(object);
                return true;
            }
            let hero = self.hero.position;
            if !self.ship_object(object, hero.x, hero.y, false) {
                self.drop_free(object, false);
            }
        } else if !tether_released {
            let name = self.simple_object_names(object);
            let whose =
                String::from_utf8_lossy(&nethack_data::support::util::s_suffix(name.as_bytes()))
                    .into_owned();
            let arm = self.hero.body_part(&self.catalog, ARM);
            self.print_message_the(&format!("{whose} tether comes off your {arm}."));
        }
        self.context.flight_is_over(true);
        true
    }

    /// Thrown `object` lands where it has flown, and may have hit `monster`.
    /// C: dothrow.c:throwit()
    fn thrown_object_lands(&mut self, object: ObjectId, class: i8, monster: Option<MonsterId>) {
        let Coord { x, y } = self.context.projectile_position;
        let soft = |g: &Self| {
            matches!(g.level.terrain_at(x, y), Terrain::Air | Terrain::Cloud) || g.is_pool(x, y)
        };
        if (!soft(self)
            && self
                .objects
                .break_test(&self.catalog, &mut self.rng, object))
            || class == VENOM_CLASS
        {
            let glyph = self.object_to_glyph(object);
            self.temporary_glyph_at(DISP_FLASH, glyph as i16);
            self.temporary_glyph_at(x, y);
            self.window.delay_output();
            self.temporary_glyph_at(DISP_END, 0);
            let in_view = self.display.vision.can_see_location(x, y);
            self.break_message(object, in_view);
            if self.break_object(object, x, y, Breaker::HeroHolding) {
                self.context.flight_is_over(true);
                return;
            }
        }
        // Some sound effects when item lands in water or lava.
        if !self.hero.deaf()
            && !self.underwater()
            && (self.is_pool(x, y)
                || (self.level.is_lava(x, y) && !self.objects.is_flammable(&self.catalog, object)))
        {
            let heavy =
                self.objects.weight(&self.catalog, object) > crate::action::drop::SPLASH_WEIGHT;
            self.print_message(if heavy { "Splash!" } else { "Plop!" });
        }
        if self.floor_effects_with(object, x, y, "fall") {
            self.context.flight_is_over(true);
            return;
        }
        self.object_no_longer_held(object);
        if let Some(shopkeeper) = monster
            && self.monsters.get(shopkeeper).is_shopkeeper
            && self.objects.is_pick(&self.catalog, object)
        {
            if self.display.vision.can_see_location(x, y) {
                let who = self.monster_name_upper(shopkeeper);
                let what = self.the_object_name(object);
                self.print_message(&format!("{who} snatches up {what}."));
            }
            if self.hero.shops[0] != 0 || self.objects.get(object).unpaid {
                self.check_shop_object(object, x, y, false);
            }
            self.monster_pick_up(shopkeeper, object); // May merge and free it.
            self.context.flight_is_over(true);
            return;
        }
        self.snuff_candle(object);
        if monster.is_none() && self.ship_object(object, x, y, false) {
            self.context.flight_is_over(true);
            return;
        }
        self.context.loop_state.thrown_object = None;
        self.place_object(object, x, y);
        // Container contents might break; do so before turning ownership of the
        // object over to a shopkeeper.
        if !soft(self) {
            // The place where the throw started, not where it ended.
            let hero = self.hero.position;
            self.container_impact_damage(object, hero.x, hero.y, false);
            self.impact_disturbs_zombies(object, true);
        }
        // Charge for items thrown out of shop; shk takes possession of items
        // thrown into one.
        let is_ball = self.hero_extras.worn.ball == Some(object);
        if (self.hero.shops[0] != 0 || self.objects.get(object).unpaid) && !is_ball {
            self.check_shop_object(object, x, y, false);
        }
        let object = self.stack_object(object);
        if is_ball {
            self.drop_ball(x, y);
        }
        if self.display.vision.can_see_location(x, y) {
            self.update_location(x, y);
        }
        if self.objects.contains(object) && self.objects.get(object).lit {
            self.display.vision.full_recalc = true;
        }
        self.context.flight_is_over(false);
    }

    /// Thrown `object` reaches `monster`, if there is one; true if a shopkeeper
    /// has caught it.
    /// C: dothrow.c:throwit_mon_hit()
    fn thrown_object_reaches(&mut self, object: ObjectId, monster: Option<MonsterId>) -> bool {
        let Some(monster) = monster else {
            return false;
        };
        let caught = self.objects.get(object).location == crate::object::OBJ_MINVENT;
        if self.monsters.get(monster).is_shopkeeper && caught {
            return true;
        }
        self.snuff_candle(object);
        let at = self.context.projectile_position;
        let m = self.monsters.get(monster);
        self.context.not_on_head = m.position != (Coord { x: at.x, y: at.y });
        let gone = self.missile_meets_monster(monster, object);
        // Perhaps the hero, throwing from outside, has hit a shopkeeper.
        if let Some(monster) = self.level.monster_at_position(at.x, at.y)
            && self.monsters.get(monster).is_shopkeeper
        {
            let m = self.monsters.get(monster);
            let hero = self.hero.position;
            let shop = self.hero.shops[0];
            let rooms = self.level.in_rooms(
                m.position.x,
                m.position.y,
                Some(crate::dungeon::level::RoomKind::Shop),
            );
            if !self.level.inside_shop(hero) || !rooms.contains(&shop) {
                self.shopkeeper_pursues(monster);
            }
        }
        if gone {
            self.context.loop_state.thrown_object = None;
        }
        false
    }

    /// Throws coins: at a monster, which may take them, or on the floor.
    /// C: dothrow.c:throw_gold()
    fn throw_gold(&mut self, gold: ObjectId) -> Result<(), CommandResult> {
        let (dx, dy, dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        if (dx, dy, dz) == (0, 0, 0) {
            self.you("cannot throw gold at yourself.");
            return Err(CommandResult::CANCEL);
        }
        self.remove_from_inventory(gold);
        let hero = self.hero.position;
        if self.hero.swallowed {
            let engulfer = self
                .hero
                .stuck_to
                .expect("a swallowed hero is held by the engulfer");
            let mut name = self.monster_name(engulfer);
            if self
                .monsters
                .monster_type_of(&self.catalog, engulfer)
                .digests()
            {
                name = format!(
                    "{} entrails",
                    crate::object::names::grammar::possessive(&name)
                );
            }
            self.print_message_the(&format!("gold disappears into {name}."));
            self.add_to_monster_inventory(engulfer, gold);
            return Ok(());
        }
        if dz != 0 {
            let level = self.hero.level;
            if dz < 0
                && !self.topology.is_air_plane(level)
                && !self.underwater()
                && !self.topology.is_water_plane(level)
            {
                let ceiling = self.ceiling(hero);
                let head = self.hero.body_part(&self.catalog, HEAD);
                self.print_message_the(&format!(
                    "gold hits the {ceiling}, then falls back on top of your {head}."
                ));
                // Some self damage?
                if let Some(helmet) = self.hero_extras.worn.helmet {
                    let helmet = an(&self.armor_simple_name(helmet));
                    self.print_message(&format!("Fortunately, you are wearing {helmet}!"));
                }
            }
            self.context.projectile_position = hero;
        } else {
            // Consistent with range for normal objects.
            let weight = self.objects.get(gold).weight as i32;
            let range = i32::from(self.condensed_strength()) / 2 - weight / 40;
            // See if the gold has a place to move into.
            let (x, y) = (hero.x + dx as i16, hero.y + dy as i16);
            if !crate::dungeon::level::is_on_map(x, y)
                || self.level.terrain_at(x, y).is_obstructed()
                || self.level.closed_door(x, y)
            {
                self.context.projectile_position = hero;
            } else {
                let (monster, gone) = self.object_flies(gold, range, Flight::Thrown);
                if gone {
                    return Ok(());
                }
                if let Some(monster) = monster {
                    if self.gold_hits_monster(monster, gold) {
                        return Ok(()); // It was caught.
                    }
                } else {
                    let at = self.context.projectile_position;
                    if self.ship_object(gold, at.x, at.y, false) {
                        return Ok(());
                    }
                }
            }
        }
        let Coord { x, y } = self.context.projectile_position;
        if self.floor_effects_with(gold, x, y, "fall") {
            return Ok(());
        }
        if dz > 0 {
            let surface = self.surface(x, y);
            self.print_message_the(&format!("gold hits the {surface}."));
        }
        self.place_object(gold, x, y);
        if self.hero.shops[0] != 0 {
            self.sell_object(gold, x, y);
        }
        self.stack_object(gold);
        self.update_location(x, y);
        Ok(())
    }
}

impl ObjectStore {
    /// Whether `object`, thrown when worn as `worn_mask` says, comes back.
    /// C macro: dothrow.c:AutoReturn()
    fn comes_back(&self, hero_extras: &HeroExtras, object: ObjectId, worn_mask: WornSlots) -> bool {
        let o = self.get(object);
        let hammer = ArtifactNumber(i16::from(o.artifact)) == ART_MJOLLNIR
            && hero_extras.role.species == PM_VALKYRIE;
        o.kind == BOOMERANG || (worn_mask.contains(W_WEP) && (o.kind == AKLYS || hammer))
    }
}

impl Context {
    /// The flight of the missile is over.
    /// C: dothrow.c:throwit_return()
    fn flight_is_over(&mut self, clear_thrown_object: bool) {
        self.loop_state.returning_missile = None;
        if clear_thrown_object {
            self.loop_state.thrown_object = None;
        }
    }
}

// Flight.
impl Game {
    /// `object`, thrown or kicked by the hero, flies up to `range` squares in
    /// their direction. Gives the monster that it reaches, or who catches it,
    /// and whether it is gone.
    /// C: zap.c:bhit()
    pub(crate) fn object_flies(
        &mut self,
        object: ObjectId,
        range: i32,
        flight: Flight,
    ) -> (Option<MonsterId>, bool) {
        let end = self.object_flies_on(object, range, flight);
        // Note: for a tethered object, the caller ends its display.
        self.transient_light_cleanup();
        end
    }

    /// C: zap.c:bhit()
    fn object_flies_on(
        &mut self,
        object: ObjectId,
        mut range: i32,
        flight: Flight,
    ) -> (Option<MonsterId>, bool) {
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let hero = self.hero.position;
        let returning = self.context.loop_state.returning_missile == Some(object);
        let (kind, class) = {
            let o = self.objects.get(object);
            (o.kind, o.class)
        };
        let (kicked, tethered) = (flight == Flight::Kicked, flight == Flight::Tethered);
        let mut at = hero;
        if kicked {
            // Object starts one square in front of player.
            at = Coord {
                x: hero.x + dx,
                y: hero.y + dy,
            };
            range -= 1;
        }
        self.context.projectile_position = at;
        // A rock may skip over water.
        let mut skip = (0, 0);
        let mut may_skip = false;
        if kind == ROCK && !kicked && !tethered {
            skip = skipping_range(&mut self.rng, range);
            may_skip = self.rng.below(3) == 0;
        }
        let (mut skipping, mut skips) = (false, 0);
        let glyph = self.object_to_glyph(object);
        let style = if tethered { DISP_TETHER } else { DISP_FLASH };
        self.temporary_glyph_at(style, glyph as i16);
        let mut point_blank = true;
        let mut gone = false;
        while range > 0 {
            range -= 1;
            let previous = at;
            at = Coord {
                x: at.x + dx,
                y: at.y + dy,
            };
            let Coord { x, y } = at;
            if !crate::dungeon::level::is_on_map(x, y) {
                at = previous;
                break;
            }
            self.context.projectile_position = at;
            if self.objects.is_pick(&self.catalog, object)
                && self.level.inside_shop(Coord { x, y })
                && let Some(shopkeeper) = self.shopkeeper_catches(object, Coord { x, y })
            {
                self.temporary_glyph_at(DISP_END, 0);
                return (Some(shopkeeper), false);
            }
            let terrain = self.level.terrain_at(x, y);
            // Water aka "wall of water" stops items.
            if matches!(terrain, Terrain::Water | Terrain::LavaWall) {
                break;
            }
            if self.objects.get(object).lit && !self.hero.blind() {
                self.show_lit_object_flying(object, x, y);
            }
            // Iron bars will block anything big enough and break some things.
            if terrain == Terrain::IronBars {
                let always = !point_blank && self.rng.below(5) == 0;
                self.context.projectile_position = previous;
                if self.objects.hits_bars(&self.catalog, object, always) {
                    gone = self.hero_object_strikes_bars(object, previous, at);
                    at = previous;
                    break;
                }
                self.context.projectile_position = at;
            }
            let mut monster = self.level.monster_at_position(x, y);
            // If there is a web here, it might catch the object, but not if
            // there is also a monster here (which might be a spider).
            if monster.is_none()
                && let Some(web) = self
                    .level
                    .trap_at(at)
                    .filter(|&t| i32::from(self.level.traps[t].kind) == WEB)
                && self.rng.below(3) == 0
            {
                if self.display.vision.can_see_location(x, y) {
                    let what = self.your_object_name_capitalized(object);
                    self.print_message(&format!("{what} gets stuck in a web!"));
                    self.level.traps[web].seen = true;
                    self.update_location(x, y);
                }
                if returning {
                    self.context.loop_state.returning_missile = None;
                }
                break;
            }
            // 'range' is how far it still goes after this spot.
            if skip.0 != 0 && range == skip.0 && may_skip {
                if self.is_pool(x, y) && monster.is_none() {
                    skipping = true;
                    if self.hero.blind() {
                        let what = self.your_object_name(object);
                        self.you_hear(&format!("{what} skip."));
                    } else {
                        let what = self.your_object_name_capitalized(object);
                        let skip = self.objects.object_tense(&self.catalog, object, "skip");
                        let again = if skips != 0 { " again" } else { "" };
                        self.print_message(&format!("{what} {skip}{again}."));
                    }
                    skips += 1;
                } else if skip.0 > skip.1 + 1 {
                    skip.0 -= 1;
                }
            }
            if skipping {
                if range <= skip.1 {
                    skipping = false;
                    // Another bounce?
                    if range > 3 {
                        skip = skipping_range(&mut self.rng, range);
                    }
                } else if let Some(swimmer) = monster.filter(|&m| {
                    let t = self.monsters.monster_type_of(&self.catalog, m);
                    t.symbol == S_EEL || t.is_swimmer() || t.amphibious()
                }) {
                    if !self.hero.blind() && self.can_spot_monster(swimmer) {
                        let what = self.your_object_name_capitalized(object);
                        let pass = self.objects.object_tense(&self.catalog, object, "pass");
                        let whom = self.monster_name(swimmer);
                        self.print_message(&format!("{what} {pass} over {whom}."));
                    }
                    monster = None;
                }
            }
            // Missile hits shades only if it can, and passes over things that
            // look like objects to the hero.
            let shown = self.glyph_at(x, y);
            if let Some(target) = monster {
                let passes = self.misses_shade(
                    Creature::Hero,
                    Creature::Monster(target),
                    Some(object),
                    true,
                    true,
                ) || (self.monsters.get(target).appearance_kind()
                    == crate::monster::creation::APPEARANCE_OBJECT
                    && !crate::display::glyph_is_monster(shown)
                    && !crate::interface::pick_position::glyph_is_warning(shown)
                    && !crate::display::glyph_is_invisible(shown));
                if passes {
                    monster = None;
                }
            }
            if let Some(monster) = monster {
                let m = self.monsters.get(monster);
                self.context.not_on_head = m.position != (Coord { x, y });
                if !tethered {
                    self.temporary_glyph_at(DISP_END, 0);
                }
                if self.display.vision.can_see_location(x, y) && !self.can_spot_monster(monster) {
                    self.map_invisible(x, y);
                }
                return (Some(monster), false);
            }
            if kicked {
                let on_pile = class == COIN_CLASS
                    && self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_some();
                if on_pile || {
                    let costly = self.is_costly_spot(x, y);
                    self.ship_object(object, x, y, costly)
                } {
                    self.temporary_glyph_at(DISP_END, 0);
                    return (None, false);
                }
            }
            if terrain.is_obstructed() || self.level.closed_door(x, y) {
                at = previous;
                break;
            }
            // 'I' present but no monster: erase; do this before showing the
            // object.
            let remembered = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
            if crate::display::glyph_is_invisible(remembered)
                && self.display.vision.can_see_location(x, y)
            {
                self.unmap_object(x, y);
                self.update_location(x, y);
            }
            self.temporary_glyph_at(x, y);
            self.window.delay_output();
            // Kicked objects fall in pools.
            if kicked && (self.is_pool(x, y) || self.level.is_lava(x, y)) {
                break;
            }
            if terrain == Terrain::Sink {
                break; // Physical objects fall onto sink.
            }
            // Limit range of ball so hero won't make an invalid move.
            if !kicked
                && range > 0
                && kind == HEAVY_IRON_BALL
                && self.ball_stops(object, previous, at)
            {
                range = 0;
            }
            // It has moved away from its starting spot.
            point_blank = false; // Affects passing through iron bars.
        }
        self.context.projectile_position = at;
        if !tethered || (returning && self.context.loop_state.returning_missile != Some(object)) {
            self.temporary_glyph_at(DISP_END, 0);
        }
        (None, gone)
    }

    /// Whether the thrown iron `ball` is stopped when it comes from `previous`
    /// to `at`.
    /// C: zap.c:bhit()
    fn ball_stops(&mut self, ball: ObjectId, previous: Coord, at: Coord) -> bool {
        let seen = self.display.vision.can_see_location(at.x, at.y);
        let name = |g: &mut Self| {
            let name = g.distant_name(ball, Game::object_name);
            g.catalog.the_upper(&mut g.program, &name)
        };
        if let Some(boulder) =
            self.level
                .first_object_of_kind_at(&self.objects, BOULDER, at.x, at.y)
        {
            if seen {
                let what = name(self);
                let boulder = an(&self.object_name(boulder));
                self.print_message(&format!("{what} hits {boulder}."));
            }
            return true;
        }
        if self.hero_extras.worn.ball != Some(ball) {
            return false;
        }
        let (dx, dy) = (at.x - previous.x, at.y - previous.y);
        if !self.test_move(
            previous.x,
            previous.y,
            dx,
            dy,
            crate::hero::movement::TEST_MOVE,
        ) {
            // NB: it didn't hit anything directly.
            if seen {
                let what = name(self);
                self.print_message(&format!("{what} jerks to an abrupt halt.")); // Lame.
            }
            return true;
        }
        // Hero falls into the trap, so ball stops.
        self.sokoban_rules()
            && self.level.trap_at(at).is_some_and(|t| {
                let kind = i32::from(self.level.traps[t].kind);
                crate::dungeon::trap::is_pit(kind) || crate::dungeon::trap::is_hole(kind)
            })
    }

    /// The hero's `object`, which is at `from`, hits the iron bars at `bars`.
    /// True if it is gone.
    /// C: mthrowu.c:hit_bars(), for what the hero throws or kicks
    fn hero_object_strikes_bars(&mut self, object: ObjectId, from: Coord, bars: Coord) -> bool {
        let is_acid = self.objects.get(object).kind == POT_ACID;
        if self.hero_breaks(object, from.x, from.y, false) {
            if is_acid {
                self.acid_hits_bars(bars.x, bars.y);
            }
            return true;
        }
        self.hero_batters_bars(object, bars, 60);
        false
    }

    /// The hero may break `object` at (`x`, `y`), from their inventory if
    /// `from_inventory`: whether it is gone.
    /// C: dothrow.c:hero_breaks()
    pub(crate) fn hero_breaks(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        from_inventory: bool,
    ) -> bool {
        if !self
            .objects
            .break_test(&self.catalog, &mut self.rng, object)
        {
            return false;
        }
        let in_view =
            !self.hero.blind() && (from_inventory || self.display.vision.can_see_location(x, y));
        self.break_message(object, in_view);
        let breaker = if from_inventory {
            Breaker::HeroHolding
        } else {
            Breaker::Hero
        };
        self.break_object(object, x, y, breaker)
    }

    /// The boomerang `object` flies in a circle: whom it reaches, if not the
    /// floor.
    /// C: zap.c:boomhit()
    fn boomerang_flies(&mut self, object: ObjectId, dx: i32, dy: i32) -> Option<Creature> {
        const RIGHT_HANDED: u8 = 0;
        let counterclockwise = self.hero.handedness == RIGHT_HANDED;
        let symbols = [S_boomleft, S_boomright];
        let mut shown = usize::from(!counterclockwise);
        let mut hits = (i32::from(self.objects.get(object).special) + 1).max(1);
        let mut direction = crate::command::direction_from_delta(dx, dy)
            .expect("throwing at oneself is refused, and a boomerang flies only sideways");
        let mut at = self.hero.position;
        self.context.projectile_position = at;
        let glyph = self.topology.map_symbol_glyph(&self.hero, symbols[shown]);
        self.temporary_glyph_at(DISP_FLASH, glyph as i16);
        for count in 0..10 {
            shown = 1 - shown;
            let glyph = self.topology.map_symbol_glyph(&self.hero, symbols[shown]);
            self.temporary_glyph_at(DISP_CHANGE, glyph as i16);
            let previous = at;
            at = Coord {
                x: at.x + i16::from(XDIR[direction]),
                y: at.y + i16::from(YDIR[direction]),
            };
            self.context.projectile_position = at;
            let Coord { x, y } = at;
            if !crate::dungeon::level::is_on_map(x, y) {
                self.context.projectile_position = previous;
                break;
            }
            if let Some(monster) = self.level.monster_at_position(x, y) {
                self.monster_responds(monster);
                let spent = hits < 0;
                hits -= 1;
                if spent {
                    self.temporary_glyph_at(DISP_END, 0);
                    return Some(Creature::Monster(monster));
                } else if self.thrown_object_reaches(object, Some(monster))
                    || self.context.loop_state.thrown_object.is_none()
                {
                    break;
                }
            }
            if self.level.terrain_at(x, y).is_obstructed() || self.level.closed_door(x, y) {
                self.context.projectile_position = previous;
                break;
            }
            if self.hero.is_at(x, y) {
                // On the last step.
                if self.hero.fumbling()
                    || self.rng.below(20) >= i32::from(self.current_attribute(A_DEX))
                {
                    // We hit ourselves.
                    let damage = self.weapon_damage(object, Creature::Hero);
                    let level = 10 + i32::from(self.objects.get(object).special);
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.missile_hits_hero(level, damage, Some(object), Some("boomerang"));
                    self.end_volley(true);
                    break;
                }
                // We catch it.
                self.temporary_glyph_at(DISP_END, 0);
                self.you("skillfully catch the boomerang.");
                return Some(Creature::Hero);
            }
            self.temporary_glyph_at(x, y);
            self.window.delay_output();
            if self.level.terrain_at(x, y) == Terrain::Sink {
                if !self.hero.deaf() {
                    self.print_message("Klonk!");
                }
                self.wake_monsters_near(x, y, 20);
                break; // Boomerang falls on sink.
            }
            // Boomerang turns every step but the first and the sixth.
            if count % 5 != 0 {
                direction = (direction + if counterclockwise { 7 } else { 1 }) % 8;
            }
        }
        self.temporary_glyph_at(DISP_END, 0); // Do not leave last symbol.
        None
    }

    /// The hero throws no more of the volley than now; says so if `verbose`.
    /// C: dothrow.c:endmultishot()
    pub(crate) fn end_volley(&mut self, verbose: bool) {
        let volley = self.context.fight_state.volley;
        if volley.index >= volley.count {
            return;
        }
        if verbose && !self.context.action.monster_moving {
            let (doing, what) = if volley.shot {
                ("firing", "shot")
            } else {
                ("throwing", "toss")
            };
            let n = volley.index;
            let suffix = crate::combat::monster_missiles::ordinal_suffix(n);
            self.you(&format!("stop {doing} after the {n}{suffix} {what}."));
        }
        self.context.fight_state.volley.count = volley.index; // Make current shot be the last.
    }

    /// `object` goes up, and comes down on the hero's head. False if it is
    /// gone.
    /// C: dothrow.c:toss_up()
    fn toss_up(&mut self, object: ObjectId, hits_roof: bool) -> bool {
        let hero = self.hero.position;
        let (kind, class, corpse_species) = {
            let o = self.objects.get(object);
            (o.kind, o.class, o.corpse_species)
        };
        let petrifies = matches!(kind, EGG | CORPSE)
            && corpse_species >= 0
            && self.catalog.monster_types[corpse_species as usize].touch_petrifies();
        let ceiling = self.ceiling(hero);
        let action = if !self.topology.has_ceiling(self.hero.level) {
            "flies up into" // Into "the sky" or "the water above".
        } else if hits_roof {
            if self
                .objects
                .break_test(&self.catalog, &mut self.rng, object)
            {
                let what = self.full_object_name_capitalized(object);
                self.print_message(&format!("{what} hits the {ceiling}."));
                let in_view = !self.hero.blind();
                self.break_message(object, in_view);
                if self.break_object(object, hero.x, hero.y, Breaker::HeroHolding) {
                    return false;
                }
                // It survived the impact: just drop it.
                self.hit_floor(object, false);
                self.context.loop_state.thrown_object = None;
                return true;
            }
            "hits"
        } else {
            "almost hits"
        };
        let what = self.full_object_name_capitalized(object);
        let head = self.hero.body_part(&self.catalog, HEAD);
        self.print_message(&format!(
            "{what} {action} the {ceiling}, then falls back on top of your {head}."
        ));
        // Object now hits you.
        if class == POTION_CLASS {
            self.potion_hits(Creature::Hero, object, PotionSource::Hero);
        } else if self
            .objects
            .break_test(&self.catalog, &mut self.rng, object)
        {
            return self.fragile_object_hits_head(object, kind, petrifies);
        } else if self.objects.is_harmless_missile(&self.catalog, object) {
            self.print_message("It doesn't hurt.");
            self.hit_floor(object, false);
            self.context.loop_state.thrown_object = None;
        } else {
            return self.hard_object_hits_head(object, kind, petrifies);
        }
        true
    }

    /// Fragile `object` breaks on the hero's head. False if it is gone.
    /// C: dothrow.c:toss_up()
    fn fragile_object_hits_head(
        &mut self,
        object: ObjectId,
        kind: ObjectTypeId,
        petrifies: bool,
    ) -> bool {
        // Need to check for blindness result prior to destroying object.
        let blinding = if matches!(kind, CREAM_PIE | BLINDING_VENOM)
            // The kind of attack is ok here even if it was spitting.
            && self.can_blind(
                Some(Creature::Hero),
                Creature::Hero,
                AT_WEAP,
                Some(object),
            ) {
            self.rng.roll(25)
        } else {
            0
        };
        let in_view = !self.hero.blind();
        self.break_message(object, in_view);
        let hero = self.hero.position;
        let gone = self.break_object(object, hero.x, hero.y, Breaker::HeroHolding);
        if kind == EGG && petrifies && self.head_would_petrify() {
            if let Some(helmet) = self.hero_extras.worn.helmet {
                let helmet = self.armor_simple_name(helmet);
                self.your(&format!("{helmet} fails to protect you."));
            }
            return self.head_petrified(object, gone);
        }
        if matches!(kind, EGG | CREAM_PIE | BLINDING_VENOM) {
            let face = self.hero.body_part(&self.catalog, FACE);
            self.print_message(&format!("You've got it all over your {face}!"));
            if blinding != 0 {
                if kind == BLINDING_VENOM && !self.hero.blind() {
                    self.print_message("It blinds you!");
                }
                self.hero.creamed += blinding as u32;
                let already =
                    self.hero.properties[BLINDED].intrinsic & crate::hero::attributes::TIMEOUT;
                self.make_blinded(already + i64::from(blinding), false);
                if !self.hero.blind() {
                    self.your("vision quickly clears.");
                }
            }
        }
        if gone {
            return false;
        }
        // It still exists, so drop it.
        self.hit_floor(object, false);
        self.context.loop_state.thrown_object = None;
        true
    }

    /// Whether the touch of a cockatrice turns the hero to stone, and not into
    /// a golem, which happens now.
    /// C: dothrow.c:toss_up()
    fn head_would_petrify(&mut self) -> bool {
        !self.resists_stoning(Creature::Hero) && !self.stone_makes_golem()
    }

    /// `object` falling on the hero's head turns them to stone. False if it is
    /// `gone`.
    /// C: dothrow.c:toss_up()
    fn head_petrified(&mut self, object: ObjectId, gone: bool) -> bool {
        self.you("turn to stone.");
        if !gone {
            self.drop_free(object, false); // Bypass most of hit_floor().
        }
        self.context.loop_state.thrown_object = None; // Now either gone or on floor.
        // What goes up...
        self.hero_dies(Death::Petrified, Killer::By("elementary physics"));
        !gone
    }

    /// `object`, neither potion nor other breaking object, falls on the hero's
    /// head.
    /// C: dothrow.c:toss_up()
    fn hard_object_hits_head(
        &mut self,
        object: ObjectId,
        kind: ObjectTypeId,
        petrifies: bool,
    ) -> bool {
        let silver = self.catalog.object_types.types[kind.index()].material == SILVER;
        let seared = silver && self.hero_hates_silver();
        let helmet = self.hero_extras.worn.helmet;
        let less_damage = self.objects.hard_helmet(&self.catalog, helmet) && !seared;
        let t = self.creature_type(Creature::Hero);
        let mut harmless = self.objects.is_stone_missile(&self.catalog, object) && t.passes_rocks();
        let mut artifact_told = false;
        let mut damage = self.weapon_damage(object, Creature::Hero);
        if self.objects.get(object).artifact != 0 && !harmless {
            // Need a fake die roll here; 2 to 19 avoids 1 and 20.
            let roll = self.rng.range(18, 2);
            artifact_told = self.artifact_hits(None, Creature::Hero, object, &mut damage, roll);
        }
        if damage == 0 {
            // Probably wasn't a weapon; base damage on weight.
            let weight = self.objects.get(object).weight as i32;
            damage = (weight + 99) / 100;
            damage = if damage <= 1 {
                1
            } else {
                self.rng.roll(damage).min(6)
            };
            if t.index == i32::from(PM_SHADE.0) && !silver {
                damage = 0;
            }
            if self.objects.get(object).blessed && self.hates_blessings(Creature::Hero) {
                damage += self.rng.roll(4);
            }
            if seared {
                damage += self.rng.roll(20);
            }
        }
        if damage > 1 && less_damage {
            damage = 1;
        }
        if damage > 0 {
            damage += i32::from(self.hero.damage_bonus);
        }
        // Beware negative rings of increase damage.
        let damage = self.hero.maybe_half_physical_damage(damage.max(0));

        if let Some(helmet) = helmet {
            // Note: 'harmless' and 'petrifies' are mutually exclusive.
            let hit_points = if self.hero.is_polymorphed() {
                self.hero.polymorph_hit_points
            } else {
                self.hero.hit_points
            };
            if (less_damage && damage < hit_points) || harmless {
                if !artifact_told {
                    if harmless {
                        let helmet = an(&self.armor_simple_name(helmet)); // Helm or hat.
                        self.print_message(&format!("Unfortunately, you are wearing {helmet}."));
                    } else {
                        self.print_message("Fortunately, you are wearing a hard helmet.");
                    }
                }
            } else if !petrifies && self.flags.verbose {
                // Helmet definitely protects you when it blocks petrification.
                let helmet = self.armor_simple_name(helmet);
                self.your(&format!("{helmet} does not protect you."));
            }
            // Stone missile against hero in xorn form would have been harmless,
            // but hitting a worn helmet negates that.
            harmless = false;
        } else if petrifies && self.head_would_petrify() {
            return self.head_petrified(object, false);
        }
        if seared {
            self.print_message_the("silver sears you!");
        }
        if harmless {
            let what = self.the_simple_object_name(object);
            let what = self.catalog.the_upper(&mut self.program, &what);
            let hit = crate::object::names::grammar::verb_tense(Some(&what), "hit");
            self.print_message(&format!("{what} {hit} you but doesn't hurt."));
        }
        self.hit_floor(object, true);
        self.context.loop_state.thrown_object = None;
        if !harmless {
            self.lose_hit_points(damage, Killer::An("falling object"));
        }
        true
    }
}

/// Where a rock with `range` to go starts and ends a skip over water.
/// C: zap.c:skiprange()
fn skipping_range(rng: &mut GameRng, range: i32) -> (i32, i32) {
    let quarter = range / 4;
    let start = range - if quarter > 0 { rng.roll(quarter) } else { 0 };
    let end = start - (start / 4) * rng.roll(3);
    (start, if end >= start { start - 1 } else { end })
}

// Hits.
impl Game {
    /// The hero's `object`, thrown, kicked or wielded as a polearm, reaches
    /// `monster`. True if it is gone, so that it need not be placed.
    /// C: dothrow.c:thitmonst()
    pub(crate) fn missile_meets_monster(&mut self, monster: MonsterId, object: ObjectId) -> bool {
        let kind = if self.hero_extras.worn.weapon == Some(object) {
            BlowKind::Applied
        } else if self.context.loop_state.kicked_object == Some(object) {
            BlowKind::Kicked
        } else {
            BlowKind::Thrown
        };
        let engulfs = self.hero.swallowed && self.hero.stuck_to == Some(monster);
        let bonus = self.missile_to_hit(monster, object) + if engulfs { 1000 } else { 0 };
        let (object_kind, class) = {
            let o = self.objects.get(object);
            (o.kind, o.class)
        };
        let t = self.monsters.monster_type_of(&self.catalog, monster);

        // Gems are for unicorns, to be thrown and not shot.
        if class == GEM_CLASS
            && t.is_unicorn()
            && self.catalog.object_types.types[object_kind.index()].material != MINERAL
            && !self.is_slinging()
        {
            if self.monsters.get(monster).is_helpless() {
                self.hero_misses_from_afar(monster, object, false);
                return false;
            }
            let tame = self.monsters.get(monster).tameness != 0;
            let who = self.monster_name_upper(monster);
            let what = self.the_object_name(object);
            if tame {
                self.print_message(&format!("{who} catches and drops {what}."));
                return false;
            }
            self.print_message(&format!("{who} catches {what}."));
            return self.unicorn_accepts_gem(monster, object);
        }

        // Don't make the quest leader angry by throwing the quest artifact.
        if kind != BlowKind::Applied && self.is_thing_for_leader(object, monster) {
            return self.quest_leader_catches(monster, object);
        }

        let roll = self.rng.roll(20);
        self.check_dishonor(monster);
        let is_weapon = matches!(class, WEAPON_CLASS | GEM_CLASS)
            || self.objects.is_weapon_tool(&self.catalog, object);
        if is_weapon {
            return self.weapon_flies_at_monster(monster, object, kind, bonus, roll);
        }
        let deft = |g: &mut Self| engulfs || i32::from(g.current_attribute(A_DEX)) > g.rng.roll(25);
        if object_kind == HEAVY_IRON_BALL {
            self.exercise(A_STR, true);
            if bonus >= roll {
                self.exercise(A_DEX, true);
                // It is put down with the chain when the hero gets out.
                if !self.hero_hits_monster(monster, Some(object), kind, roll)
                    && engulfs
                    && !self.hero.swallowed
                    && self.hero_extras.worn.ball == Some(object)
                {
                    return true;
                }
            } else {
                self.hero_misses_from_afar(monster, object, true);
            }
        } else if object_kind == BOULDER {
            self.exercise(A_STR, true);
            if bonus >= roll {
                self.exercise(A_DEX, true);
                self.hero_hits_monster(monster, Some(object), kind, roll);
            } else {
                self.hero_misses_from_afar(monster, object, true);
            }
        } else if matches!(object_kind, EGG | CREAM_PIE | BLINDING_VENOM | ACID_VENOM) && deft(self)
        {
            self.hero_hits_monster(monster, Some(object), kind, roll);
            return true; // That used it up.
        } else if class == POTION_CLASS && deft(self) {
            self.potion_hits(Creature::Monster(monster), object, PotionSource::Hero);
            return true;
        } else if self.befriends(monster, object)
            || (self.monsters.get(monster).tameness != 0
                && self.pet_food_quality(monster, object) <= crate::monster::movement::ACCFOOD)
        {
            if self.tame_monster(monster, Some(object), true) {
                return true; // Object is gone.
            }
            self.hero_misses_from_afar(monster, object, false);
            let m = self.monsters.get_mut(monster);
            m.sleeping = false;
            m.strategy &= !STRAT_WAITMASK;
        } else if engulfs {
            return self.object_vanishes_into_engulfer(monster, object);
        } else {
            self.hero_misses_from_afar(monster, object, true);
        }
        false
    }

    /// How well the hero aims `object` at `monster` from afar.
    ///
    /// Differences from melee weapons: dexterity still gives a bonus, but
    /// strength does not; polymorphed players lacking attacks may still throw;
    /// there's a base -1 to hit; no bonuses for fleeing or stunned targets (they
    /// don't dodge melee blows as readily, but dodging arrows is hard anyway);
    /// not affected by traps, etc.; certain items which don't in themselves do
    /// damage ignore it; distance and monster size affect chance to hit.
    /// C: dothrow.c:thitmonst()
    fn missile_to_hit(&mut self, monster: MonsterId, object: ObjectId) -> i32 {
        let level = if self.hero.is_polymorphed() {
            i32::from(self.creature_type(Creature::Hero).level)
        } else {
            self.hero.experience_level
        };
        let mut bonus = -1
            + self.luck()
            + self.monster_armor_class(monster)
            + i32::from(self.hero.to_hit_bonus)
            + level;
        bonus += match i32::from(self.current_attribute(A_DEX)) {
            ..4 => -3,
            4 | 5 => -2,
            6 | 7 => -1,
            8..14 => 0,
            dexterity => dexterity - 14,
        };
        // Modify to-hit depending on how refined/unrefined the target's
        // distance is: polearms get a distance penalty even when wielded; it's
        // hard to hit at a distance.
        let m = self.monsters.get(monster);
        let (at, x, y) = (self.hero.position, m.position.x, m.position.y);
        let distance = nethack_data::support::util::chebyshev_distance(at, Coord { x, y });
        bonus += (3 - distance).max(-4);
        // Gloves are a hindrance to proper use of bows.
        if let (Some(gloves), Some(weapon)) =
            (self.hero_extras.worn.gloves, self.hero_extras.worn.weapon)
            && self.objects.object_skill(&self.catalog, weapon) == P_BOW.0
        {
            bonus -= match self.objects.get(gloves).kind {
                GAUNTLETS_OF_POWER => 2, // Metal.
                GAUNTLETS_OF_FUMBLING => 3,
                _ => 0,
            };
        }
        bonus += self.missile_adjustment(monster, object, true);
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .is_orc()
            && self.hero_counts_as(PM_ELF, nethack_data::tables::MonsterType::is_elf)
        {
            bonus += 1;
        }
        bonus
    }

    /// Weapon, weapon tool or gem `object` hits or misses `monster`. True if it
    /// is gone.
    /// C: dothrow.c:thitmonst()
    fn weapon_flies_at_monster(
        &mut self,
        monster: MonsterId,
        object: ObjectId,
        kind: BlowKind,
        mut bonus: i32,
        roll: i32,
    ) -> bool {
        let is_ammo = self.objects.is_ammo(&self.catalog, object);
        if kind == BlowKind::Kicked {
            // Throwing adjustments and weapon skill bonus don't apply.
            bonus -= if is_ammo { 5 } else { 3 };
        } else if is_ammo {
            match self.hero_extras.worn.weapon.filter(|&w| {
                self.objects
                    .ammo_and_launcher(&self.catalog, object, Some(w))
            }) {
                None => bonus -= 4,
                Some(launcher) => {
                    let o = self.objects.get(launcher);
                    let (launcher_kind, artifact) = (o.kind, o.artifact);
                    bonus += i32::from(o.special) - self.objects.greatest_erosion(launcher);
                    bonus += self.skill_to_hit_bonus(Some(launcher));
                    if artifact != 0 {
                        bonus += self.artifact_to_hit_bonus(launcher, Creature::Monster(monster));
                    }
                    // Elves and Samurai are good with bows, and even better with
                    // their own.
                    let elf = self.hero_extras.race.species == PM_ELF;
                    let samurai = self.hero_extras.role.species == PM_SAMURAI;
                    let own_form = !self.hero.is_polymorphed()
                        || self
                            .creature_type(Creature::Hero)
                            .your_race(self.hero_extras.race.self_mask);
                    if (elf || samurai)
                        && own_form
                        && self.objects.object_skill(&self.catalog, launcher) == P_BOW.0
                    {
                        bonus += 1;
                        if (elf && launcher_kind == ELVEN_BOW) || (samurai && launcher_kind == YUMI)
                        {
                            bonus += 1;
                        }
                    }
                }
            }
        } else {
            // Thrown non-ammo or applied polearm/grapnel.
            if self.objects.get(object).kind == BOOMERANG {
                bonus += 4; // Arbitrary.
            } else if self.objects.is_throwing_weapon(&self.catalog, object) {
                bonus += 2; // Meant to be thrown.
            } else if self.context.loop_state.thrown_object == Some(object) {
                bonus -= 2; // Not meant to be thrown.
            }
            // We know we're dealing with a weapon or weptool handled by weapon
            // skills once ammo objects have been excluded.
            bonus += self.skill_to_hit_bonus(Some(object));
        }
        if bonus < roll {
            self.hero_misses_from_afar(monster, object, true);
            if kind == BlowKind::Applied {
                self.wake_up(monster, true);
            }
            return false;
        }
        let was_thrown = self.context.loop_state.thrown_object.is_some();
        let chops = self.objects.is_axe(&self.catalog, object);
        if kind == BlowKind::Applied {
            // Ranged hit with wielded polearm.
            self.hero.conduct.weapon_hits += 1;
        }
        if self.hero_hits_monster(monster, Some(object), kind, roll)
            && self.monsters.get(monster).worm_number != 0
        {
            let at = self.context.projectile_position;
            self.cut_worm(monster, at, chops);
        }
        self.exercise(A_DEX, true);
        // If the hit swallowed the object up, or it was the last of a glob...
        if (was_thrown && self.context.loop_state.thrown_object.is_none())
            || !self.objects.contains(object)
        {
            return true;
        }
        // Projectiles other than magic stones sometimes disappear when thrown.
        if self.missile_breaks(object) {
            if self.hero.shops[0] != 0 || self.objects.get(object).unpaid {
                let at = self.context.projectile_position;
                self.check_shop_object(object, at.x, at.y, true);
            }
            self.delete_object(object, None);
            return true;
        }
        self.defender_affects_object(Creature::Monster(monster), object, None);
        false
    }

    /// `object` vanishes into `monster`, which has swallowed the hero. True if
    /// it is gone.
    /// C: dothrow.c:thitmonst()
    fn object_vanishes_into_engulfer(&mut self, monster: MonsterId, object: ObjectId) -> bool {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        self.wake_up(monster, true);
        let o = self.objects.get(object);
        if o.kind == CORPSE
            && self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()
            && t.is_animal()
        {
            self.petrify_monster(monster, true);
            // Don't leave a cockatrice corpse available in a statue.
            if !self.hero.swallowed {
                self.destroy_object(object);
                return true;
            }
        }
        let trail = if t.digests() {
            " entrails"
        } else if t.is_whirly() {
            " currents"
        } else {
            ""
        };
        let mut name = self.monster_name(monster);
        if !trail.is_empty() {
            name = crate::object::names::grammar::possessive(&name);
        }
        let vanishes = self.the_object_with_verb(object, Some("vanish"));
        self.print_message(&format!("{vanishes} into {name}{trail}."));
        false
    }

    /// `object` misses `monster`, and may wake it.
    /// C: dothrow.c:tmiss()
    fn hero_misses_from_afar(&mut self, monster: MonsterId, object: ObjectId, wakes: bool) {
        let what = self.missile_name(object);
        // If the target can't be seen or doesn't look like a valid target,
        // avoid "the arrow misses it" or worse, "the arrow misses the mimic".
        let disguised = !matches!(
            self.monsters.get(monster).appearance_kind(),
            crate::monster::creation::APPEARANCE_NOTHING
                | crate::monster::creation::APPEARANCE_MONSTER
        );
        if !self.can_see_monster(monster) || disguised {
            let what = self.catalog.the_upper(&mut self.program, &what);
            let miss = self.objects.object_tense(&self.catalog, object, "miss");
            self.print_message(&format!("{what} {miss}."));
        } else {
            self.report_missile(&what, monster, "miss", ".");
        }
        if wakes && self.rng.below(3) == 0 {
            self.wake_up(monster, true);
        }
    }

    /// Whether `object` is food that makes `monster` a friend.
    /// C macro: mondata.h:befriend_with_obj()
    fn befriends(&self, monster: MonsterId, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if matches!(self.monsters.get(monster).species, PM_MONKEY | PM_APE) {
            return o.kind == BANANA;
        }
        t.is_domestic()
            && o.class == FOOD_CLASS
            && (t.symbol != S_UNICORN
                || self.catalog.object_types.types[o.kind.index()].material == VEGGY
                || (o.kind == CORPSE && o.corpse_species == i32::from(PM_LICHEN.0)))
    }

    /// Whether `monster` is the quest leader and `object` something they are
    /// waiting for.
    /// C macro: dothrow.c:special_obj_hits_leader()
    fn is_thing_for_leader(&self, object: ObjectId, monster: MonsterId) -> bool {
        let o = self.objects.get(object);
        (self.objects.is_quest_artifact(&self.hero_extras, object)
            || self.catalog.object_types.types[o.kind.index()].unique
            || (o.kind == FAKE_AMULET_OF_YENDOR && !o.known))
            && self.monsters.get(monster).id == self.hero_extras.quest_status.leader_id
    }

    /// The quest leader, `monster`, catches special `object`. True if it need
    /// not be placed.
    /// C: dothrow.c:thitmonst()
    fn quest_leader_catches(&mut self, monster: MonsterId, object: ObjectId) -> bool {
        let m = self.monsters.get_mut(monster);
        m.sleeping = false;
        m.strategy &= !STRAT_WAITMASK;
        if !m.can_move {
            return false;
        }
        let peaceful = m.peaceful;
        let who = self.monster_name_or_someone_upper(monster);
        let what = self.the_object_name(object);
        self.print_message(&format!("{who} catches {what}."));
        let kind = self.objects.get(object).kind;
        let unique = self.catalog.object_types.types[kind.index()].unique;
        let finished = self.hero.events.invoked && unique && kind != AMULET_OF_YENDOR;
        // Give an object back, except after the invocation, when the hero
        // doesn't need the items any more, or if they have made the leader
        // angry.
        if finished || !peaceful {
            if peaceful && !self.hero.deaf() {
                // Just in case, identify the object so its name will appear in
                // the message.
                self.fully_identify_object(object);
                let name = self.object_name(object);
                let whose = crate::object::names::grammar::possessive(
                    &self.catalog.the_upper(&mut self.program, &name),
                );
                self.verbalize(&format!("{whose} part in this is finished."));
                let god = self
                    .hero_extras
                    .alignment_god_name(self.hero.base_alignments[1]);
                self.verbalize(&format!(
                    "We will guard it in case it is ever needed again, {god} forbid."
                ));
            }
            // Not very likely...
            if self.hero.shops[0] != 0 || self.objects.get(object).unpaid {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.check_shop_object(object, x, y, false);
            }
            self.monster_pick_up(monster, object);
        } else {
            let hero = self.hero.position;
            let near = self.monsters.is_near_monster(monster, hero);
            self.finish_quest(Some(object)); // Acknowledge quest completion.
            let who = self.monster_name_or_someone_upper(monster);
            let how = if near { "hands" } else { "tosses" };
            let what = self.the_object_name(object);
            self.print_message(&format!("{who} {how} {what} back to you."));
            if !near {
                self.show_object_returning(object);
            }
            self.add_to_inventory(object); // Back into your inventory.
            self.encumbrance_message();
        }
        true // Caller doesn't need to place it.
    }

    /// Unicorn `monster` takes the gem `object`, or doesn't care for it: true
    /// if it is gone.
    /// C: dothrow.c:gem_accept()
    fn unicorn_accepts_gem(&mut self, monster: MonsterId, object: ObjectId) -> bool {
        let mut text = self.monster_name_upper(monster);
        let same_side = i32::from(
            self.monsters
                .monster_type_of(&self.catalog, monster)
                .alignment,
        )
        .signum()
            == i32::from(self.hero.alignment.kind).signum();
        let o = self.objects.get(object);
        let t = &self.catalog.object_types.types[o.kind.index()];
        let is_gem = t.material == GEMSTONE;
        // Object properly identified, or the hero is making guesses, or value
        // completely unknown.
        let identified = o.description_known && t.name_known;
        let guessed = o.given_name().is_some()
            || self.catalog.object_types.called_names[o.kind.index()].is_some();
        let m = self.monsters.get_mut(monster);
        m.peaceful = true;
        m.deserves_retaliation = false;
        let taken = is_gem || !(identified || guessed);
        if !is_gem {
            // Making guesses about junk costs nothing.
            text += if taken {
                " graciously"
            } else {
                " is not interested in your junk."
            };
        } else if same_side {
            text += " gratefully";
            self.hero.change_luck(match (identified, guessed) {
                (true, _) => 5,
                (_, true) => 2,
                _ => 1,
            });
        } else {
            text += " hesitatingly";
            let luck = if identified {
                self.rng.below(7) - 3
            } else {
                self.rng.below(3) - 1
            };
            self.hero.change_luck(luck as i8);
        }
        if taken {
            text += " accepts your gift.";
            if self.hero.shops[0] != 0 || self.objects.get(object).unpaid {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.check_shop_object(object, x, y, true);
            }
            self.monster_pick_up(monster, object); // May merge and free it.
        }
        if !self.hero.blind() {
            self.print_message(&text);
        }
        if !self.teleport_restricted(monster) {
            self.relocate_monster_with(monster, crate::dungeon::teleport::RLOC_MSG);
        }
        taken
    }
}

impl ObjectStore {
    /// Whether `object` is a weapon meant to be thrown.
    /// C: dothrow.c:throwing_weapon()
    pub(crate) fn is_throwing_weapon(&self, catalog: &Catalog, object: ObjectId) -> bool {
        const PIERCE: u8 = 1;
        let o = self.get(object);
        let t = &catalog.object_types.types[o.kind.index()];
        self.is_missile(catalog, object)
            || (o.class == WEAPON_CLASS && t.subtype == P_SPEAR.0)
            // Daggers and knife (excludes scalpel).
            || (self.is_blade(catalog, object) && !self.is_sword(catalog, object) && t.direction & PIERCE != 0)
            || matches!(o.kind, WAR_HAMMER | AKLYS)
    }
}

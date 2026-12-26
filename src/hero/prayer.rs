// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pray.c, do_wear.c and rnd.c. The Git
// history records each change and its date.
//
// Copyright (c) Benson I. Margulies, Mike Stephenson, Steve Linhart, 1989.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) 2004 by Robert Patrick Rankin
// NetHack may be freely redistributed.  See license for details.

//! Praying, sacrificing at altars, turning the undead, and what angry and
//! pleased gods do.
//!
//! C: pray.c

use crate::command::CommandResult;
use crate::display::{AM_SANCTUM, AM_SHRINE};
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{Level, Terrain, cell_index};
use crate::dungeon::trap::{HOLD_BURIED_BALL, HOLD_LAVA};
use crate::end_of_game::{Death, Killer};
use crate::game::Catalog;
use crate::game::{
    A_CHAOTIC, A_LAWFUL, A_NEUTRAL, A_NONE, Game, Hero, HeroExtras, MonsterId, ObjectId,
};
use crate::hero::attributes::TIMEOUT;
use crate::hero::movement::{EXT_ENCUMBER, HVY_ENCUMBER};
use crate::hero::role::alignment_text;
use crate::hero::spell::SpellKnowledge;
use crate::interface::message::PLNMSG_OBJ_GLOWS;
use crate::monster::body_parts::{EYE, FOOT, STOMACH};
use crate::monster::death::{XKILL_NOCONDUCT, XKILL_NOCORPSE, XKILL_NOMSG};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::formatting::CXN_ARTICLE;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{an, an_upper, capitalized, verb_tense};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// How good an alignment record is.
/// C: PIOUS, DEVOUT, FERVENT, STRIDENT
const PIOUS: i32 = 20;
const DEVOUT: i32 = 14;
const STRIDENT: i32 = 4;

/// The most that a corpse is worth as a sacrifice, but for the Wizard's.
/// C: MAXVALUE
const MOST_VALUE: i32 = 24;

/// C: ACH_TUNE
pub(crate) const ACHIEVEMENT_TUNE: i8 = 31;

const INTRINSIC: i64 = 0x0700_0000;

/// C: LEFT_HANDED
const LEFT_HANDED: u8 = 1;

/// What troubles the hero, in the order that their god fixes it: the major
/// troubles, then the minor ones.
/// C: TROUBLE_STONED and friends
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd)]
pub(crate) enum Trouble {
    Stoned,
    Slimed,
    Strangled,
    Lava,
    Sick,
    Starving,
    /// Poison gas.
    Region,
    LowHitPoints,
    Lycanthropy,
    /// Too weak to carry their things.
    Collapsing,
    StuckInWall,
    CursedLevitation,
    UnusableHands,
    CursedBlindfold,
    Punished,
    Fumbling,
    CursedItems,
    /// A cursed saddle.
    Saddle,
    Blind,
    /// Attributes lost.
    Poisoned,
    WoundedLegs,
    Hungry,
    Stunned,
    Confused,
    Hallucinating,
}

impl Trouble {
    fn is_major(self) -> bool {
        self < Trouble::Punished
    }
}

/// How a prayer goes.
/// C: gp.p_type
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum PrayerKind {
    /// To Moloch.
    /// C: -2
    ToMoloch,
    /// By an undead, to a god who hates them.
    /// C: -1
    ByUndead,
    /// Too soon after the last one.
    /// C: 0
    #[default]
    TooSoon,
    /// The hero has been too naughty.
    /// C: 1
    Naughty,
    /// At another god's altar.
    /// C: 2
    AtForeignAltar,
    /// C: 3
    Good,
}

/// The prayer the hero is saying.
/// C: gp.p_aligntyp, gp.p_trouble, gp.p_type
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Prayer {
    pub(crate) alignment: i8,
    pub(crate) trouble: Option<Trouble>,
    pub(crate) kind: PrayerKind,
}

impl Game {
    /// The god of the altar where the hero is.
    /// C: pray.c:a_gname()
    /// C: pray.c:a_gname_at()
    fn altar_god_name(&self) -> &'static str {
        let hero = self.hero.position;
        self.hero_extras
            .alignment_god_name(self.level.altar_alignment_at(hero))
    }

    /// What an angry god calls the hero.
    fn hero_is_mortal_or_creature(&self) -> &'static str {
        if self.creature_type(Creature::Hero).symbol == S_HUMAN {
            "mortal"
        } else {
            "creature"
        }
    }

    /// Whether the hero is walled in.
    /// C: pray.c:stuck_in_wall()
    pub(crate) fn hero_is_stuck_in_wall(&self) -> bool {
        if self.hero.passes_walls() {
            return false;
        }
        let hero = self.hero.position;
        let throws_rocks = self.creature_type(Creature::Hero).throws_rocks();
        (-1..=1).all(|dx| {
            (-1..=1).all(|dy| {
                if dx == 0 && dy == 0 {
                    return true;
                }
                let (x, y) = (hero.x + dx, hero.y + dy);
                if !is_on_map(x, y) {
                    return true;
                }
                let terrain = self.level.terrain_at(x, y);
                (terrain.is_obstructed()
                    && !matches!(terrain, Terrain::SecretDoor | Terrain::SecretCorridor))
                    || (!throws_rocks && self.boulder_blocks(dx, dy))
            })
        })
    }

    /// Whether a boulder by the hero, towards (`dx`, `dy`), cannot be pushed
    /// out of the way.
    /// C: pray.c:blocked_boulder()
    fn boulder_blocks(&self, dx: i16, dy: i16) -> bool {
        let hero = self.hero.position;
        let pile = self.level.objects_at[cell_index(hero.x + dx, hero.y + dy)];
        let count: i64 = self
            .objects
            .next_here_chain(pile)
            .into_iter()
            .map(|object| self.objects.get(object))
            .filter(|o| o.kind == BOULDER)
            .map(|o| o.quantity)
            .sum();
        // Next spot beyond boulder(s).
        let (x, y) = (hero.x + 2 * dx, hero.y + 2 * dy);
        match count {
            0 => return false, // No boulders--not blocked.
            1 => {}            // Possibly blocked depending on if it's pushable.
            // This is only approximate since multiple boulders might sink.
            2 if self.is_pool_or_lava(x, y) => {} // Still need Sokoban check below.
            _ => return true,
        }
        // Can't push boulder diagonally in Sokoban.
        (dx != 0 && dy != 0 && self.sokoban_rules())
            || !is_on_map(x, y)
            || self.level.terrain_at(x, y).is_obstructed()
            || self.level.object_kind_at(&self.objects, BOULDER, x, y)
    }

    /// What keeps the hero from taking off `ring`, if it is of `kind`.
    /// C: do_wear.c:stuck_ring()
    /// C: do_wear.c:unchanger()
    fn what_holds_ring(&mut self, ring: Option<ObjectId>, kind: ObjectTypeId) -> Option<ObjectId> {
        let ring = ring.filter(|&ring| self.objects.get(ring).kind == kind)?;
        let w = self.hero_extras.worn;
        // Limbless poly'd hero can't remove rings when amulet is cursed.
        if self.creature_type(Creature::Hero).has_no_limbs()
            && self.objects.is_cursed_kind(w.amulet, AMULET_OF_UNCHANGING)
        {
            return w.amulet;
        }
        // Weapon welded to the hand with the ring.
        let primary = if self.hero.handedness == LEFT_HANDED {
            w.left_ring
        } else {
            w.right_ring
        };
        if let Some(weapon) = w.weapon.filter(|&weapon| self.welded(weapon))
            && (Some(ring) == primary || self.objects.bimanual(&self.catalog, weapon))
        {
            return Some(weapon);
        }
        let is_cursed = |object: ObjectId| self.objects.get(object).cursed;
        if let Some(gloves) = w.gloves.filter(|&gloves| is_cursed(gloves)) {
            return Some(gloves);
        }
        if is_cursed(ring) {
            return Some(ring);
        }
        // Normally outermost layer is processed first, but slippery gloves
        // wears off quickly so uncurse ring itself before handling those.
        w.gloves.filter(|_| self.hero.glib())
    }

    /// The hero's worst trouble, if any.
    /// C: pray.c:in_trouble()
    fn worst_trouble(&mut self) -> Option<Trouble> {
        let properties = self.hero.properties;
        let intrinsic = |p: u8| properties[p].intrinsic;
        let t = self.creature_type(Creature::Hero);
        let w = self.hero_extras.worn;
        let trap = (self.hero.trap_turns != 0).then_some(self.hero.trap_type);
        let held_by = |kind: crate::dungeon::trap::HeroHold| trap == Some(kind);
        // Major troubles.
        if intrinsic(STONED) != 0 {
            return Some(Trouble::Stoned);
        }
        if intrinsic(SLIMED) != 0 {
            return Some(Trouble::Slimed);
        }
        if intrinsic(STRANGLED) != 0 {
            return Some(Trouble::Strangled);
        }
        if held_by(HOLD_LAVA) {
            return Some(Trouble::Lava);
        }
        if intrinsic(SICK) != 0 {
            return Some(Trouble::Sick);
        }
        if self.hero.hunger_state >= WEAK {
            return Some(Trouble::Starving);
        }
        if self.region_danger() {
            return Some(Trouble::Region);
        }
        if (!self.hero.is_polymorphed() || self.hero.unchanging())
            && self.hero.hit_points_are_critical(false)
        {
            return Some(Trouble::LowHitPoints);
        }
        if self.hero.lycanthropy >= Species(0) {
            return Some(Trouble::Lycanthropy);
        }
        let strength_lost = i32::from(self.hero.attribute_max.values[A_STR])
            - i32::from(self.hero.attributes.values[A_STR]);
        if self.near_capacity() >= EXT_ENCUMBER && strength_lost > 3 {
            return Some(Trouble::Collapsing);
        }
        if self.hero_is_stuck_in_wall() {
            return Some(Trouble::StuckInWall);
        }
        if self.objects.is_cursed_kind(w.boots, LEVITATION_BOOTS)
            || self.what_holds_ring(w.left_ring, RIN_LEVITATION).is_some()
            || self.what_holds_ring(w.right_ring, RIN_LEVITATION).is_some()
        {
            return Some(Trouble::CursedLevitation);
        }
        if t.has_no_hands() || !self.freehand() {
            // For bag/box access [cf use_container()]... make sure hero has
            // polymorphed into a handless form, or has a welded weapon.
            if w.weapon.is_some_and(|weapon| self.welded(weapon))
                || (self.hero.is_polymorphed()
                    && t.has_no_hands()
                    && (!self.hero.unchanging()
                        || self.objects.is_cursed_kind(w.amulet, AMULET_OF_UNCHANGING)))
            {
                return Some(Trouble::UnusableHands);
            }
        }
        if w.blindfold.is_some_and(|blindfold| {
            let o = self.objects.get(blindfold);
            o.kind != LENSES && o.cursed
        }) {
            return Some(Trouble::CursedBlindfold);
        }
        // Minor troubles.
        if w.ball.is_some() || held_by(HOLD_BURIED_BALL) {
            return Some(Trouble::Punished);
        }
        if self.objects.is_cursed_kind(w.gloves, GAUNTLETS_OF_FUMBLING)
            || self.objects.is_cursed_kind(w.boots, FUMBLE_BOOTS)
        {
            return Some(Trouble::Fumbling);
        }
        if self.worst_cursed_item().is_some() {
            return Some(Trouble::CursedItems);
        }
        // Can't voluntarily dismount from a cursed saddle.
        if let Some(steed) = self.hero.steed
            && self.objects.is_cursed_kind(
                self.monsters.which_armor(&self.objects, steed, W_SADDLE),
                SADDLE,
            )
        {
            return Some(Trouble::Saddle);
        }
        let blinded = intrinsic(BLINDED);
        if blinded & TIMEOUT > 1
            && blinded & !TIMEOUT == 0
            && !self.hero.stuck_to.is_some_and(|engulfer| {
                self.hero.swallowed
                    && self
                        .monsters
                        .monster_type_of(&self.catalog, engulfer)
                        .attack_for_damage_type(AT_ENGL, Some(AD_BLND))
                        .is_some()
            })
        {
            return Some(Trouble::Blind);
        }
        // Deafness isn't it's own trouble; healing magic cures deafness when it
        // cures blindness, so do the same with trouble repair.
        if intrinsic(DEAF) & TIMEOUT > 1 {
            return Some(Trouble::Blind);
        }
        if (0..A_MAX).any(|i| self.hero.attributes.values[i] < self.hero.attribute_max.values[i]) {
            return Some(Trouble::Poisoned);
        }
        if self.hero.has_property(WOUNDED_LEGS) && self.hero.steed.is_none() {
            return Some(Trouble::WoundedLegs);
        }
        if self.hero.hunger_state >= HUNGRY {
            return Some(Trouble::Hungry);
        }
        [
            (STUNNED, Trouble::Stunned),
            (CONFUSION, Trouble::Confused),
            (HALLUC, Trouble::Hallucinating),
        ]
        .into_iter()
        .find(|&(property, _)| intrinsic(property) & TIMEOUT != 0)
        .map(|(_, trouble)| trouble)
    }

    /// The cursed item that the hero most needs to be rid of.
    /// C: pray.c:worst_cursed_item()
    fn worst_cursed_item(&mut self) -> Option<ObjectId> {
        let inventory = self.objects.object_chain(self.hero_extras.inventory);
        // If strained or worse, check for loadstone first.
        if self.near_capacity() >= HVY_ENCUMBER
            && let Some(&stone) = inventory
                .iter()
                .find(|&&o| self.objects.is_cursed_kind(Some(o), LOADSTONE))
        {
            return Some(stone);
        }
        let w = self.hero_extras.worn;
        // Weapon takes precedence if it's interfering with taking off a ring or
        // putting on a shield.
        if let Some(weapon) = w.weapon.filter(|&weapon| self.welded(weapon))
            && (w.right_ring.is_some() || self.objects.bimanual(&self.catalog, weapon))
        {
            return Some(weapon);
        }
        // Gloves come next, due to rings, then shield due to two handed weapons
        // and spells, then cloak due to body armor. Not a helm of opposite
        // alignment: if it weren't cursed, hero would still want to keep it on
        // (or so their new god thinks).
        let helmet = w
            .helmet
            .filter(|&helmet| self.objects.get(helmet).kind != HELM_OF_OPPOSITE_ALIGNMENT);
        let worn = [
            w.gloves,
            w.shield,
            w.cloak,
            w.body_armor,
            helmet,
            w.boots,
            w.shirt,
            w.amulet,
            w.left_ring,
            w.right_ring,
            w.blindfold, // Must be non-blinding lenses.
        ];
        let is_cursed = |g: &Self, object: ObjectId| g.objects.get(object).cursed;
        if let Some(object) = worn.into_iter().flatten().find(|&o| is_cursed(self, o)) {
            return Some(object);
        }
        // If weapon wasn't handled above, do it now.
        if let Some(weapon) = w.weapon.filter(|&weapon| self.welded(weapon)) {
            return Some(weapon);
        }
        // Active secondary weapon even though it isn't welded.
        if let Some(weapon) = w.swap_weapon.filter(|&o| is_cursed(self, o))
            && self.hero.two_weapon
        {
            return Some(weapon);
        }
        // All worn items ought to be handled by now.
        inventory.into_iter().find(|&object| {
            let o = self.objects.get(object);
            o.cursed && (o.kind == LOADSTONE || self.objects.confers_luck(&self.catalog, object))
        })
    }

    /// The hero's god uncurses `object`, which glows as `what` says if given.
    /// C: pray.c:fix_curse_trouble()
    fn fix_curse(&mut self, object: Option<ObjectId>, what: Option<&str>) {
        let Some(object) = object else {
            self.impossible("fix_curse_trouble: nothing to uncurse.");
            return;
        };
        if Some(object) == self.hero_extras.worn.gloves && self.hero.glib() {
            self.make_glib(0);
            let gloves = self.armor_simple_name(object);
            self.your(&format!("{gloves} are no longer slippery."));
            if !self.objects.get(object).cursed {
                return;
            }
        }
        if self.hero.sees_own_object_glow(&self.hero_extras, object) {
            let (what, color) = self.in_call_order(
                |g| match what {
                    Some(what) => what.to_owned(),
                    None => g.your_object_with_verb_capitalized(object, Some("softly glow")),
                },
                |g| g.hero.hallucination_color(&mut g.rng, Some("amber")),
            );
            self.print_message(&format!("{what} {color}."));
            self.options.instance_flags.last_msg = PLNMSG_OBJ_GLOWS;
            let known = !self.hero.hallucination();
            self.objects.get_mut(object).buc_known = known;
        }
        self.uncurse(object);
        self.update_inventory();
    }

    /// What keeps a ring of `kind` on the hero's finger.
    pub(crate) fn what_holds_either_ring(&mut self, kind: ObjectTypeId) -> Option<ObjectId> {
        self.what_holds_ring(self.hero_extras.worn.left_ring, kind)
            .or_else(|| self.what_holds_ring(self.hero_extras.worn.right_ring, kind))
    }

    /// The hero's god fixes `trouble`.
    /// C: pray.c:fix_worst_trouble()
    fn fix_trouble(&mut self, trouble: Trouble) {
        match trouble {
            Trouble::Stoned => self.make_stoned(0, Some("You feel more limber."), None),
            Trouble::Slimed => self.make_slimed(0, Some("The slime disappears.")),
            Trouble::Strangled => {
                if let Some(amulet) = self
                    .hero_extras
                    .worn
                    .amulet
                    .filter(|&a| self.objects.get(a).kind == AMULET_OF_STRANGULATION)
                {
                    self.your("amulet vanishes!");
                    self.use_up(amulet);
                }
                self.you("can breathe again.");
                self.hero.properties[STRANGLED].intrinsic = 0;
                self.display.state.update_status = true;
            }
            Trouble::Lava => {
                // Teleport should always succeed, but if not, just untrap them.
                if !self.teleport_hero_safely(0) {
                    self.free_hero_from_trap(true);
                }
                self.rescued_from_terrain(Death::Dissolved);
            }
            Trouble::Starving | Trouble::Hungry => {
                let stomach = self.hero.body_part(&self.catalog, STOMACH);
                self.your(&format!("{stomach} feels content."));
                self.init_hero_hunger();
                self.display.state.update_status = true;
            }
            Trouble::Sick => {
                self.you_feel("better.");
                self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
            }
            Trouble::Region => self.escape_region(),
            Trouble::LowHitPoints => self.god_heals_hero(),
            Trouble::Collapsing => {
                // Override Fixed_abil; uncurse that if feasible.
                let most = self.hero.attribute_max.values[A_STR];
                let lost = i32::from(most) - i32::from(self.hero.attributes.values[A_STR]);
                let much = if lost > 6 { "much " } else { "" };
                self.you_feel(&format!("{much}stronger."));
                self.hero.attributes.values[A_STR] = most;
                self.display.state.update_status = true;
                if self.hero.has_property(FIXED_ABIL) {
                    let held = self.what_holds_either_ring(RIN_SUSTAIN_ABILITY);
                    if held.is_some() {
                        self.fix_curse(held, self.hero_extras.ring_glow(held));
                    }
                }
            }
            Trouble::StuckInWall => {
                // No control, but works on no-teleport levels.
                if self.teleport_hero_safely(0) {
                    self.your("surroundings change.");
                } else {
                    // Safe_teleds() couldn't find a safe place; perhaps the
                    // level is completely full.
                    let turns = self.rng.dice(4, 4) + 4; // 8..20.
                    self.hero
                        .set_intrinsic_timeout(PASSES_WALLS, i64::from(turns));
                    // How else could you move between packed rocks or among
                    // lattice forming "solid" rock?
                    self.you_feel("much slimmer.");
                }
            }
            Trouble::CursedLevitation => {
                let held = if self
                    .objects
                    .is_cursed_kind(self.hero_extras.worn.boots, LEVITATION_BOOTS)
                {
                    self.hero_extras.worn.boots
                } else {
                    self.what_holds_either_ring(RIN_LEVITATION)
                };
                self.fix_curse(held, self.hero_extras.ring_glow(held));
            }
            Trouble::UnusableHands => self.god_frees_hands(),
            Trouble::CursedBlindfold => self.fix_curse(self.hero_extras.worn.blindfold, None),
            Trouble::Lycanthropy => self.hero_turns_back(true),
            Trouble::Punished => {
                self.your("chain disappears.");
                if self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_BURIED_BALL {
                    self.buried_ball_to_freedom();
                } else {
                    self.unpunish();
                }
            }
            Trouble::Fumbling => {
                let object = if self
                    .objects
                    .is_cursed_kind(self.hero_extras.worn.gloves, GAUNTLETS_OF_FUMBLING)
                {
                    self.hero_extras.worn.gloves
                } else {
                    self.hero_extras.worn.boots
                };
                self.fix_curse(object, None);
            }
            Trouble::CursedItems => {
                let object = self.worst_cursed_item();
                self.fix_curse(object, self.hero_extras.ring_glow(object));
            }
            Trouble::Poisoned => {
                // Override Fixed_abil; ignore items which confer that.
                if self.hero.hallucination() {
                    self.print_message("There's a tiger in your tank.");
                } else {
                    self.you_feel("in good health again.");
                }
                for i in 0..A_MAX {
                    let most = self.hero.attribute_max.values[i];
                    if self.hero.attributes.values[i] < most {
                        self.hero.attributes.values[i] = most;
                        self.display.state.update_status = true;
                    }
                }
                self.encumbrance_message();
            }
            Trouble::Blind => self.god_restores_senses(),
            Trouble::WoundedLegs => self.heal_legs(0),
            Trouble::Stunned => self.make_stunned(0, true),
            Trouble::Confused => self.make_confused(0, true),
            Trouble::Hallucinating => {
                self.print_message("Looks like you are back in Kansas.");
                self.make_hallucinated(0, false, WornSlots::empty());
            }
            Trouble::Saddle => {
                let saddle = self
                    .hero
                    .steed
                    .and_then(|steed| self.monsters.which_armor(&self.objects, steed, W_SADDLE));
                if let Some(saddle) = saddle {
                    if !self.hero.blind() {
                        self.object_glows(saddle, "amber", "");
                        self.set_buc_known(saddle, true);
                    }
                    self.uncurse(saddle);
                }
            }
        }
    }

    /// "Your `object` softly glows `color``after`."
    fn object_glows(&mut self, object: ObjectId, color: &'static str, after: &str) {
        let (what, color) = self.in_call_order(
            |g| g.your_object_with_verb_capitalized(object, Some("softly glow")),
            |g| g.hero.hallucination_color(&mut g.rng, Some(color)),
        );
        self.print_message(&format!("{what} {color}{after}."));
    }

    /// C: pray.c:fix_worst_trouble()
    fn god_heals_hero(&mut self) {
        // "fix all troubles" will keep trying if hero has 5 or less hit points,
        // so make sure they're always boosted to be more than that.
        self.you_feel("much better.");
        if self.hero.is_polymorphed() {
            let most = self.hero.polymorph_max_hit_points + self.rng.roll(5);
            self.hero.set_max_hit_points(&mut self.display, most.max(6));
            self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
        }
        let mut most = self.hero.max_hit_points;
        if most < self.hero.experience_level * 5 + 11 {
            most += self.rng.roll(5);
        }
        self.hero
            .set_own_max_hit_points(&mut self.display, most.max(6));
        self.hero.hit_points = self.hero.max_hit_points;
        self.display.state.update_status = true;
    }

    /// C: pray.c:fix_worst_trouble()
    fn god_frees_hands(&mut self) {
        if let Some(weapon) = self
            .hero_extras
            .worn
            .weapon
            .filter(|&weapon| self.welded(weapon))
        {
            self.fix_curse(Some(weapon), None);
            return;
        }
        if self.hero.is_polymorphed() && self.creature_type(Creature::Hero).has_no_hands() {
            if !self.hero.unchanging() {
                self.your("shape becomes uncertain.");
                self.return_to_own_form(); // "You return to {normal} form."
            } else if self
                .objects
                .is_cursed_kind(self.hero_extras.worn.amulet, AMULET_OF_UNCHANGING)
            {
                self.fix_curse(self.hero_extras.worn.amulet, None);
                return;
            }
        }
        if self.creature_type(Creature::Hero).has_no_hands() || !self.freehand() {
            self.impossible("fix_worst_trouble: couldn't cure hands.");
        }
    }

    /// Cures deafness as well as blindness.
    /// C: pray.c:fix_worst_trouble()
    fn god_restores_senses(&mut self) {
        let mut message = String::new();
        let deaf = self.hero.properties[DEAF].intrinsic & TIMEOUT != 0;
        if self.hero.eyes_blinded() {
            let eye = self.hero.body_part(&self.catalog, EYE);
            let eyes = if self.creature_type(Creature::Hero).eye_count() == 1 {
                eye.to_owned()
            } else {
                plural(eye)
            };
            let feel = verb_tense(Some(&eyes), "feel");
            message = format!("Your {eyes} {feel} better");
            self.hero.creamed = 0;
            self.make_blinded(0, false);
        }
        if deaf {
            self.make_deaf(0, false);
            if !self.hero.deaf() {
                message += if message.is_empty() {
                    "You can hear again"
                } else {
                    " and you can hear again"
                };
            }
        }
        if !message.is_empty() {
            self.print_message(&format!("{message}."));
        }
    }

    /// The voice of the god of `alignment` is heard, and says `words` if
    /// given.
    /// C: pray.c:godvoice()
    fn god_speaks(&mut self, alignment: i8, words: Option<&str>) {
        const VOICES: [&str; 4] = ["booms out", "thunders", "rings out", "booms"];
        let god = self.hero_extras.alignment_god_name(alignment);
        let how = VOICES[self.rng.below(VOICES.len() as i32) as usize];
        let words = words.map_or(String::new(), |words| format!("\"{words}\""));
        self.print_message_the(&format!("voice of {god} {how}: {words}"));
    }

    /// C: pray.c:gods_angry()
    fn god_is_angered(&mut self, alignment: i8) {
        self.god_speaks(alignment, Some("Thou hast angered me."));
    }

    /// The hero has offended the god of `alignment`.
    /// C: pray.c:gods_upset()
    fn upset_god(&mut self, alignment: i8) {
        if alignment == self.hero.alignment.kind {
            self.hero.god_anger += 1;
        } else if self.hero.god_anger != 0 {
            self.hero.god_anger -= 1;
        }
        self.god_punishes(alignment);
    }

    /// The god of `alignment` punishes the hero.
    /// C: pray.c:angrygods()
    fn god_punishes(&mut self, alignment: i8) {
        let god = if self.hero.is_in_gehennom(&self.topology) {
            A_NONE
        } else {
            alignment
        };
        self.hero.divine_protection = 0; // Lose divine protection.
        // Age appropriate comments.
        let luck = self.luck();
        let own = god == self.hero.alignment.kind;
        let record = self.hero.alignment.record;
        let anger = if own {
            3 * self.hero.god_anger
                + if luck > 0 || record >= STRIDENT {
                    -luck / 3
                } else {
                    -luck
                }
        } else {
            record / 2 + if luck > 0 { -luck / 3 } else { -luck }
        };
        // Possibly low if bad align & good luck; be reasonable.
        let anger = anger.clamp(1, 15);
        match self.rng.below(anger) {
            0 | 1 => {
                let name = self.hero_extras.alignment_god_name(god);
                let how = if self.hero.hallucination() {
                    "bummed"
                } else {
                    "displeased"
                };
                self.you_feel(&format!("that {name} is {how}."));
            }
            2 | 3 => {
                self.god_speaks(god, None);
                let thou = if self.hero.god_is_angry() && own {
                    "hast strayed from the path"
                } else {
                    "art arrogant"
                };
                let who = self.hero_is_mortal_or_creature();
                self.print_message(&format!("\"Thou {thou}, {who}.\""));
                self.verbalize("Thou must relearn thy lessons!");
                self.adjust_attribute(A_WIS, -1, 0);
                self.lose_experience_level(None);
            }
            6 if self.hero_extras.worn.ball.is_none() => {
                self.god_is_angered(god);
                self.punish(None);
            }
            4..=6 => {
                self.god_is_angered(god);
                if !self.hero.blind() && !self.hero.has_property(ANTIMAGIC) {
                    let color =
                        an_upper(self.hero.hallucination_color(&mut self.rng, Some("black")));
                    self.print_message(&format!("{color} glow surrounds you."));
                }
                if self.rng.below(2) != 0 || self.lose_random_intrinsic() == 0 {
                    self.random_curse();
                }
            }
            7 | 8 => {
                self.god_speaks(god, None);
                let hero = self.hero.position;
                let scorns = self.hero.is_at_altar(&self.level)
                    && self.level.altar_alignment_at(hero) != god;
                let how = if scorns { "scorn" } else { "call upon" };
                self.verbalize(&format!("Thou durst {how} me?"));
                let who = self.hero_is_mortal_or_creature();
                self.print_message(&format!("\"Then die, {who}!\""));
                self.god_summons_minion(god, false);
            }
            _ => {
                self.god_is_angered(god);
                self.god_strikes_hero(god);
            }
        }
        // Even though this might not be in response to prayer, set pray timer.
        let timeout = self.hero.random_around(&mut self.rng, 300);
        self.hero.prayer_timeout = self.hero.prayer_timeout.max(timeout);
    }

    /// The hero dies of the wrath of `god`.
    /// C: pray.c:fry_by_god()
    fn god_fries_hero(&mut self, god: i8, disintegrates: bool) {
        self.you(if disintegrates {
            "disintegrate into a pile of dust!"
        } else {
            "fry to a crisp!"
        });
        let name = self.hero_extras.alignment_god_name(god);
        self.hero_dies(Death::Died, Killer::By(&format!("the wrath of {name}")));
    }

    /// `god` strikes at the hero with lightning and disintegration.
    /// C: pray.c:god_zaps_you()
    fn god_strikes_hero(&mut self, god: i8) {
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        if let Some(engulfer) = engulfer {
            self.print_message("Suddenly a bolt of lightning comes down at you from the heavens!");
            let name = self.monster_name(engulfer);
            self.print_message(&format!("It strikes {name}!"));
            let name = self.monster_name_upper(engulfer);
            if self.resists_shock(Creature::Monster(engulfer)) {
                self.print_message(&format!("{name} seems unaffected."));
            } else {
                self.print_message(&format!("{name} fries to a crisp!"));
                // Yup, you get experience. It takes guts to successfully pull
                // off this trick on your god, anyway. Other credit/blame
                // applies (luck or alignment adjustments), but not direct kill
                // count (pacifist conduct).
                self.hero_kills_monster(engulfer, XKILL_NOMSG | XKILL_NOCONDUCT);
            }
        } else {
            self.print_message("Suddenly, a bolt of lightning strikes you!");
            let hero = self.hero.position;
            if self.hero.has_property(REFLECTING) {
                self.shield_effect(hero.x, hero.y);
                if self.hero.blind() {
                    self.print_message("For some reason you're unaffected.");
                } else {
                    self.hero_reflects("It reflects from your", ".");
                }
                self.monsters_notice_resistance(M_SEEN_REFL);
            } else if self.hero.has_property(SHOCK_RES) {
                self.shield_effect(hero.x, hero.y);
                self.print_message("It seems not to affect you.");
                self.monsters_notice_resistance(M_SEEN_ELEC);
                self.monsters_forget_resistance(M_SEEN_REFL);
            } else {
                self.god_fries_hero(god, false);
                self.monsters_forget_resistance(M_SEEN_REFL | M_SEEN_ELEC);
            }
        }
        let name = self.hero_extras.alignment_god_name(god);
        self.print_message(&format!("{name} is not deterred..."));
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        if let Some(engulfer) = engulfer {
            let name = self.monster_name(engulfer);
            self.print_message(&format!(
                "A wide-angle disintegration beam aimed at you hits {name}!"
            ));
            let name = self.monster_name_upper(engulfer);
            if self.resists_disintegration(Creature::Monster(engulfer)) {
                self.print_message(&format!("{name} seems unaffected."));
            } else {
                self.print_message(&format!("{name} disintegrates into a pile of dust!"));
                self.hero_kills_monster(engulfer, XKILL_NOMSG | XKILL_NOCORPSE | XKILL_NOCONDUCT);
            }
            return;
        }
        self.print_message("A wide-angle disintegration beam hits you!");
        // Disintegrate shield and body armor before disintegrating the
        // impudent mortal, like black dragon breath -3.
        let protects = |g: &Self, mask: WornSlots| {
            (g.hero.properties[REFLECTING].extrinsic | g.hero.properties[DISINT_RES].extrinsic)
                .intersects(mask)
        };
        if self.hero_extras.worn.shield.is_some() && !protects(self, W_ARMS) {
            self.disintegrate_arm(self.hero_extras.worn.shield);
        }
        if self.hero_extras.worn.cloak.is_some() && !protects(self, W_ARMC) {
            self.disintegrate_arm(self.hero_extras.worn.cloak);
        }
        if self.hero_extras.worn.body_armor.is_some()
            && !protects(self, W_ARM)
            && self.hero_extras.worn.cloak.is_none()
        {
            self.disintegrate_arm(self.hero_extras.worn.body_armor);
        }
        if self.hero_extras.worn.shirt.is_some()
            && self.hero_extras.worn.body_armor.is_none()
            && self.hero_extras.worn.cloak.is_none()
        {
            self.disintegrate_arm(self.hero_extras.worn.shirt);
        }
        if self.hero.has_property(DISINT_RES) {
            self.you("bask in its black glow for a minute...");
            self.god_speaks(god, Some("I believe it not!"));
            self.monsters_notice_resistance(M_SEEN_DISINT);
        } else {
            self.god_fries_hero(god, true);
            self.monsters_forget_resistance(M_SEEN_DISINT);
        }
        let level = self.hero.level;
        if self.topology.is_named(level, "astral") || self.topology.is_named(level, "sanctum") {
            // One more try for high altars.
            self.verbalize("Thou cannot escape my wrath, mortal!");
            for _ in 0..3 {
                self.god_summons_minion(god, false);
            }
            let him = if self.flags.female { "her" } else { "him" };
            self.verbalize(&format!("Destroy {him}, my servants!"));
        }
    }

    /// `what` from the hero's god appears.
    /// C: pray.c:at_your_feet()
    fn appears_at_feet(&mut self, what: &str) {
        let blind = self.hero.blind();
        let what = if blind { "Something" } else { what };
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            // Barrier between you and the floor.
            let drops = verb_tense(Some(what), "drop");
            let whose = possessive(&self.monster_name(engulfer));
            let stomach = self
                .monsters
                .monster_body_part(&self.catalog, engulfer, STOMACH);
            self.print_message(&format!("{what} {drops} into {whose} {stomach}."));
        } else {
            let how = verb_tense(Some(what), if blind { "land" } else { "appear" });
            let place = if self.hero.levitation() {
                "beneath"
            } else {
                "at"
            };
            let feet = plural(self.hero.body_part(&self.catalog, FOOT));
            self.print_message(&format!("{what} {how} {place} your {feet}!"));
        }
    }

    /// The hero's god makes `artifact`, of `kind`, out of `object` or anew.
    fn god_makes_artifact(&mut self, object: ObjectId, artifact: ArtifactNumber) -> ObjectId {
        let name = crate::object::artifact::artifact_name(
            &self.catalog.artifacts.list,
            i32::from(artifact.0),
        );
        self.name_object(object, name, ONAME_GIFT | ONAME_KNOW_ARTI)
    }

    /// The hero's god crowns them.
    /// C: pray.c:gcrownu()
    fn god_crowns_hero(&mut self) {
        for property in [
            SEE_INVIS, FIRE_RES, COLD_RES, SHOCK_RES, SLEEP_RES, POISON_RES,
        ] {
            self.hero.properties[property].intrinsic |= FROMOUTSIDE;
        }
        let alignment = self.hero.alignment.kind;
        self.god_speaks(alignment, None);
        let weapon = self.hero_extras.worn.weapon;
        let artifact_in_hand = weapon.is_some_and(|weapon| self.objects.get(weapon).artifact != 0);
        // Wizards and Monks get a spellbook.
        let book = if self.hero_extras.role.species == PM_WIZARD
            && !self
                .hero_extras
                .wields_artifact(&self.objects, ART_VORPAL_BLADE)
            && !self
                .hero_extras
                .wields_artifact(&self.objects, ART_STORMBRINGER)
            && self
                .hero_extras
                .carrying(&self.objects, SPE_FINGER_OF_DEATH)
                .is_none()
        {
            Some(SPE_FINGER_OF_DEATH)
        } else if self.hero_extras.role.species == PM_MONK
            && !artifact_in_hand
            && self
                .hero_extras
                .carrying(&self.objects, SPE_RESTORE_ABILITY)
                .is_none()
        {
            // Monks rarely wield a weapon.
            Some(SPE_RESTORE_ABILITY)
        } else {
            None
        };
        let mut object = weapon.filter(|_| self.objects.is_weapon(&self.catalog, weapon));
        // The sword of the hero's god.
        let sword = match alignment {
            A_LAWFUL => ART_EXCALIBUR,
            A_NEUTRAL => ART_VORPAL_BLADE,
            _ => ART_STORMBRINGER,
        };
        let sword_kind = if alignment == A_CHAOTIC {
            RUNESWORD
        } else {
            LONG_SWORD
        };
        let sword_name = crate::object::artifact::artifact_name(
            &self.catalog.artifacts.list,
            i32::from(sword.0),
        );
        let in_hand =
            alignment != A_LAWFUL && self.hero_extras.wields_artifact(&self.objects, sword);
        let exists = alignment != A_LAWFUL && self.catalog.exist_artifact(sword_kind, sword_name);
        use crate::command::chronicle::{
            ChronicleEvents, LOG_ARTIFACT, LOG_DIVINE_GIFT, LOG_SPOILER,
        };
        const ARTIFACT_GIFT: ChronicleEvents = LOG_DIVINE_GIFT.union(LOG_ARTIFACT);
        let god = self.hero.god_name(&self.hero_extras);
        match alignment {
            A_LAWFUL => {
                self.hero.events.hand_of_elbereth = 1;
                self.verbalize("I crown thee...  The Hand of Elbereth!");
                let text = format!("was crowned \"The Hand of Elbereth\" by {god}");
                self.live_log(LOG_DIVINE_GIFT, &text);
            }
            A_NEUTRAL => {
                self.hero.events.hand_of_elbereth = 2;
                self.verbalize("Thou shalt be my Envoy of Balance!");
                let whose = crate::object::names::grammar::possessive(god);
                self.live_log(LOG_DIVINE_GIFT, &format!("became {whose} Envoy of Balance"));
            }
            _ => {
                self.hero.events.hand_of_elbereth = 3;
                let what = if (exists && !in_hand) || book.is_some() {
                    "take lives"
                } else {
                    "steal souls"
                };
                self.verbalize(&format!("Thou art chosen to {what} for My Glory!"));
                let text = format!("was chosen to {what} for the Glory of {god}");
                self.live_log(LOG_DIVINE_GIFT, &text);
            }
        }
        if let Some(kind) = book {
            let gift = self.make_object(kind, true, false);
            let title = self.actual_object_name(gift);
            self.bless(gift);
            self.objects.get_mut(gift).buc_known = true;
            self.observe_object(gift);
            let name = capitalized(self.a_simple_object_name(gift));
            self.appears_at_feet(&name);
            self.drop_free(gift, false);
            self.hero.gifts += 1;
            // Not an artifact, but treated like one for this; the hero may not
            // have identified the book yet.
            let text = format!("was bestowed with {title}");
            self.live_log(ARTIFACT_GIFT | LOG_SPOILER, &text);
            object = Some(gift);
            // When getting a new book for known spell, enhance currently
            // wielded weapon rather than the book.
            if self.hero_extras.spell_knowledge(kind) != SpellKnowledge::Unknown
                && self.objects.is_weapon(&self.catalog, weapon)
            {
                object = weapon; // To be blessed, &c.
            }
        }
        // Drawn even if no sword is told of.
        let black = (alignment == A_CHAOTIC)
            .then(|| self.hero.hallucination_color(&mut self.rng, Some("black")));
        if book.is_some() {
            // Already got bonus above.
        } else if alignment == A_LAWFUL {
            let blade = object.filter(|&object| {
                let o = self.objects.get(object);
                o.kind == LONG_SWORD && o.artifact == 0
            });
            if let Some(blade) = blade {
                let before = self.simple_object_names(blade);
                if !self.hero.blind() {
                    self.your("sword shines brightly for a moment.");
                }
                let blade = self.god_makes_artifact(blade, sword);
                object = Some(blade);
                if ArtifactNumber(i16::from(self.objects.get(blade).artifact)) == sword {
                    self.hero.gifts += 1;
                    let his = self.flags.hero_his();
                    let text = format!("had {his} wielded {before} transformed into {sword_name}");
                    self.live_log(ARTIFACT_GIFT, &text);
                }
            }
        } else if let Some(blade) = object.filter(|_| in_hand) {
            if let Some(black) = black {
                self.your(&format!("{black} sword hums ominously!"));
            } else {
                let name = self.object_name(blade);
                self.your(&format!("{name} goes snicker-snack!"));
            }
            self.observe_object(blade);
        } else if !exists {
            let blade = self.make_object(sword_kind, false, false);
            let blade = self.god_makes_artifact(blade, sword);
            self.objects.get_mut(blade).special = 1;
            let name = black.map_or("A sword".to_owned(), |black| {
                an_upper(&format!("{black} sword"))
            });
            self.appears_at_feet(&name);
            self.drop_free(blade, false);
            self.hero.gifts += 1;
            self.live_log(ARTIFACT_GIFT, &format!("was bestowed with {sword_name}"));
            object = Some(blade);
        }
        // Acquire the sword's skill regardless of weapon or gift.
        self.hero
            .unrestrict_weapon_skill(if alignment == A_CHAOTIC {
                P_BROAD_SWORD
            } else {
                P_LONG_SWORD
            });
        if object.is_some_and(|object| {
            ArtifactNumber(i16::from(self.objects.get(object).artifact)) == sword
        }) {
            self.discover_artifact(sword);
        }
        // Enhance weapon regardless of alignment or artifact status.
        if let Some(object) =
            object.filter(|&object| self.objects.is_weapon(&self.catalog, Some(object)))
        {
            self.bless(object);
            let o = self.objects.get_mut(object);
            o.erosion = 0;
            o.corrosion = 0;
            o.erosion_proof = true;
            o.buc_known = true;
            o.erosion_proof_known = true;
            o.special = o.special.max(1);
            // Acquire skill in this weapon.
            let skill = self.objects.weapon_type(&self.catalog, Some(object));
            self.hero.unrestrict_weapon_skill(skill);
        } else if book.is_none() {
            // Opportunity knocked, but there was nobody home...
            self.you_feel("unworthy.");
        }
        self.update_inventory();
        // Lastly, confer an extra skill slot/credit beyond the up-to-29 you can
        // get from gaining levels.
        self.add_weapon_skill(1);
    }

    /// The hero's god teaches them a spell or gives them a spellbook.
    /// C: pray.c:give_spell()
    fn god_gives_spell(&mut self) {
        // Not yet known spells and forgotten spells are given preference over
        // usable ones; also, try to grant spell that hero could gain skill in
        // (even though being restricted doesn't prevent learning and casting
        // spells).
        let book = self.make_random_object(crate::object::creation::SPBOOK_NO_NOVEL, true);
        for _ in 0..self.hero.experience_level {
            let kind = self.objects.get(book).kind;
            let wanted = if kind == SPE_BLANK_PAPER {
                // Blank paper is acceptable if not discovered yet or if hero
                // has a magic marker to write something on it.
                !self.catalog.object_types.types[kind.index()].name_known
                    || self
                        .hero_extras
                        .carrying(&self.objects, MAGIC_MARKER)
                        .is_some()
            } else {
                let skill = self.catalog.spell_skill_type(kind);
                matches!(
                    self.hero_extras.spell_knowledge(kind),
                    SpellKnowledge::Unknown | SpellKnowledge::Forgotten
                ) && self.hero.weapon_skills[skill.index()].skill != i16::from(P_ISRESTRICTED)
            };
            if wanted {
                break;
            }
            let first = ObjectTypeId(self.catalog.object_types.bases[SPBOOK_CLASS as usize] as i16);
            let kind = self
                .catalog
                .random_type_in_range(&mut self.rng, first, SPE_BLANK_PAPER);
            self.objects.get_mut(book).kind = kind;
        }
        // 25% chance of learning the spell directly instead of receiving the
        // book for it, unless it's already well known.
        let kind = self.objects.get(book).kind;
        let knowledge = self.hero_extras.spell_knowledge(kind);
        if kind != SPE_BLANK_PAPER && self.rng.below(4) == 0 && knowledge != SpellKnowledge::Fresh {
            if let Some(letter) = self.learn_spell_at_once(kind) {
                let name = self.catalog.object_types.types[kind.index()]
                    .name
                    .unwrap_or_default();
                let letter = char::from(letter);
                if knowledge == SpellKnowledge::Unknown {
                    self.print_message(&format!(
                        "Divine knowledge of {name} fills your mind!  Spell '{letter}'."
                    ));
                } else {
                    let how = if knowledge == SpellKnowledge::Forgotten {
                        "restored"
                    } else {
                        "refreshed"
                    };
                    self.your(&format!("knowledge of spell '{letter}' - {name} is {how}."));
                }
            }
            self.delete_object(book, None); // Discard the book.
        } else {
            self.observe_object(book);
            // Discovering blank paper will make it less likely to be given
            // again; small chance to arbitrarily discover some other book type
            // without having to read it first.
            if kind == SPE_BLANK_PAPER || self.rng.below(100) == 0 {
                self.make_known(kind);
            }
            self.bless(book);
            let name = capitalized(self.a_simple_object_name(book));
            self.appears_at_feet(&name);
            let hero = self.hero.position;
            self.place_object(book, hero.x, hero.y);
            self.update_location(hero.x, hero.y);
        }
    }

    /// The god of `alignment` answers a good prayer.
    /// C: pray.c:pleased()
    fn god_is_pleased(&mut self, alignment: i8) {
        // Don't use p_trouble, worst trouble may get fixed while praying.
        let mut trouble = self.worst_trouble();
        let hallucinating = self.hero.hallucination();
        let record = self.hero.alignment.record;
        let name = self.hero_extras.alignment_god_name(alignment);
        let (sober, tripping) = match record {
            DEVOUT.. => ("well-pleased", "pleased as punch"),
            STRIDENT.. => ("pleased", "ticklish"),
            _ => ("satisfied", "full"),
        };
        let how = if hallucinating { tripping } else { sober };
        self.you_feel(&format!("that {name} is {how}."));
        let at_altar = self.hero.is_at_altar(&self.level);
        let major = |trouble: Option<Trouble>| trouble.filter(|trouble| trouble.is_major());
        // Not your deity.
        if at_altar && self.context.loop_state.prayer.alignment != self.hero.alignment.kind {
            self.adjust_alignment(-1);
            return;
        }
        if record < 2 && major(trouble).is_none() {
            self.adjust_alignment(1);
        }
        // Depending on your luck & align level, the god you prayed to will:
        // - fix your worst problem if it's major;
        // - fix all your major problems;
        // - fix your worst problem if it's minor;
        // - fix all of your problems;
        // - do you a gratuitous favor.
        // ...with each stage's chance going up with your luck.
        let mut favor = false;
        if trouble.is_none() && self.hero.alignment.record >= DEVOUT {
            // If hero was in trouble, but got better, no special favor.
            favor = self.context.loop_state.prayer.trouble.is_none();
        } else {
            let luck = self.luck().max(-1);
            let bonus = if at_altar {
                3 + i32::from(self.hero.is_at_shrine(&self.level))
            } else {
                2
            };
            let mut action = self.rng.range(luck + bonus, 1);
            if !at_altar {
                action = action.min(3);
            }
            if self.hero.alignment.record < STRIDENT {
                let helps = self.hero.alignment.record > 0 || {
                    let luck = self.luck();
                    self.rng.luck_adjusted(2, luck) == 0
                };
                action = i32::from(helps);
            }
            match action {
                4.. => {
                    favor = action >= 5;
                    // Arbitrary number of tries.
                    while let Some(worst) = trouble {
                        self.fix_trouble(worst);
                        trouble = self.worst_trouble();
                    }
                }
                2 | 3 => {
                    if action == 3
                        && let Some(worst) = trouble
                    {
                        self.fix_trouble(worst);
                    }
                    // Up to 9 troubles fixed.
                    for _ in 1..10 {
                        let Some(worst) = major(self.worst_trouble()) else {
                            break;
                        };
                        self.fix_trouble(worst);
                    }
                }
                1 => {
                    if let Some(worst) = major(trouble) {
                        self.fix_trouble(worst);
                    }
                }
                _ => {} // Your god blows you off, too bad.
            }
        }
        if favor {
            self.god_does_favor(alignment);
        }
        self.hero.prayer_timeout = self.hero.random_around(&mut self.rng, 350);
        let kick =
            i32::from(self.hero.events.demigod) + i32::from(self.hero.events.hand_of_elbereth != 0);
        if kick != 0 {
            self.hero.prayer_timeout += kick * self.hero.random_around(&mut self.rng, 1000);
        }
        // This is for players (using the fuzzer, say) who last very long.
        if self.clock.moves > 100_000 {
            let more = (self.clock.moves - 100_000) / 100;
            let most = i64::from(32767 - self.hero.prayer_timeout);
            self.hero.prayer_timeout += more.min(most) as i32;
        }
    }

    /// The god of `alignment` does the hero a favor.
    /// C: pray.c:pleased()
    fn god_does_favor(&mut self, alignment: i8) {
        match self.rng.below((self.luck() + 6) >> 1) {
            0 => {}
            1 => self.god_repairs_weapon(),
            3 if !self.hero.events.opened_drawbridge
                && !self.hero.events.gehennom_entered
                && self.hero.events.heard_tune < 2 =>
            {
                if self.hero.events.heard_tune < 1 {
                    self.god_speaks(alignment, None);
                    let who = if self.creature_type(Creature::Hero).is_human() {
                        "mortal"
                    } else {
                        "creature"
                    };
                    self.verbalize(&format!("Hark, {who}!"));
                    self.verbalize("To enter the castle, thou must play the right tune!");
                    self.hero.events.heard_tune += 1;
                } else {
                    self.you_hear("a divine music...");
                    let tune = self.topology.castle_tune.clone();
                    self.print_message(&format!("It sounds like:  \"{tune}\"."));
                    self.hero.events.heard_tune += 1;
                    self.record_achievement(ACHIEVEMENT_TUNE);
                }
            }
            2 | 3 => self.golden_glow(),
            4 => {
                // Up to 9 troubles fixed.
                if self.hero.blind() {
                    let god = self.hero.god_name(&self.hero_extras);
                    self.you_feel(&format!("the power of {god}."));
                } else {
                    let color = an(self
                        .hero
                        .hallucination_color(&mut self.rng, Some("light blue")));
                    self.you(&format!("are surrounded by {color} aura."));
                }
                let mut any = false;
                for object in self.objects.object_chain(self.hero_extras.inventory) {
                    let o = self.objects.get(object);
                    let keeps = Some(object) == self.hero_extras.worn.helmet
                        && o.kind == HELM_OF_OPPOSITE_ALIGNMENT;
                    if !o.cursed || keeps {
                        continue;
                    }
                    if !self.hero.blind() {
                        self.object_glows(object, "amber", "");
                        self.options.instance_flags.last_msg = PLNMSG_OBJ_GLOWS;
                        self.objects.get_mut(object).buc_known = true;
                        any = true;
                    }
                    self.uncurse(object);
                }
                if any {
                    self.update_inventory();
                }
            }
            5 => self.god_grants_power(),
            7 | 8
                if self.hero.alignment.record >= PIOUS
                    && self.hero.events.hand_of_elbereth == 0 =>
            {
                self.god_crowns_hero();
            }
            6..=8 => self.god_gives_spell(),
            _ => self.impossible("Confused deity!"),
        }
    }

    /// C: pray.c:pleased()
    fn god_repairs_weapon(&mut self) {
        let Some(weapon) = self.hero_extras.worn.weapon.filter(|&weapon| {
            self.welded(weapon) || self.objects.is_weapon(&self.catalog, Some(weapon))
        }) else {
            return;
        };
        let o = self.objects.get(weapon);
        let (eroded, cursed, blessed) = (o.erosion != 0 || o.corrosion != 0, o.cursed, o.blessed);
        let mut repair = if eroded {
            let are = self.objects.object_tense(&self.catalog, weapon, "are");
            format!(" and {are} now as good as new")
        } else {
            String::new()
        };
        let blind = self.hero.blind();
        if cursed || !blessed {
            if blind {
                let god = self.hero.god_name(&self.hero_extras);
                let name = self.your_object_name(weapon);
                let what = if cursed { "power" } else { "blessing" };
                self.you_feel(&format!("the {what} of {god} over {name}."));
            } else if cursed {
                self.object_glows(weapon, "amber", &repair);
                self.options.instance_flags.last_msg = PLNMSG_OBJ_GLOWS;
            } else {
                let (what, color) = self.in_call_order(
                    |g| g.your_object_with_verb_capitalized(weapon, Some("softly glow")),
                    |g| an(g.hero.hallucination_color(&mut g.rng, Some("light blue"))),
                );
                self.print_message(&format!("{what} with {color} aura{repair}."));
                self.options.instance_flags.last_msg = PLNMSG_OBJ_GLOWS;
            }
            if cursed {
                self.uncurse(weapon);
            } else {
                self.bless(weapon);
            }
            self.objects.get_mut(weapon).buc_known = true;
            repair.clear();
        }
        // Fix any rust/burn/rot damage, but don't protect against future
        // damage.
        if eroded {
            let o = self.objects.get_mut(weapon);
            o.erosion = 0;
            o.corrosion = 0;
            // Only give this message if we didn't just bless or uncurse (which
            // has already given a message).
            if !repair.is_empty() {
                let what = self.your_object_with_verb_capitalized(
                    weapon,
                    Some(if blind { "feel" } else { "look" }),
                );
                self.print_message(&format!("{what} as good as new!"));
            }
        }
        self.update_inventory();
    }

    /// C: pray.c:pleased()
    fn golden_glow(&mut self) {
        if !self.hero.blind() {
            let color = an(self.hero.hallucination_color(&mut self.rng, Some("golden")));
            self.you(&format!("are surrounded by {color} glow."));
        }
        // If any levels have been lost (and not yet regained), treat this
        // effect like blessed full healing.
        let polymorphed = self.hero.is_polymorphed();
        if self.hero.experience_level < self.hero.max_experience_level {
            self.hero.max_experience_level -= 1;
            self.gain_experience_level(false);
        } else {
            let hero = &mut self.hero;
            hero.max_hit_points += 5;
            hero.peak_hit_points = hero.peak_hit_points.max(hero.max_hit_points);
            if polymorphed {
                hero.polymorph_max_hit_points += 5;
            }
        }
        self.hero.hit_points = self.hero.max_hit_points;
        if polymorphed {
            self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
        }
        let most = self.hero.attribute_max.values[A_STR];
        if self.hero.attributes.values[A_STR] < most {
            self.hero.attributes.values[A_STR] = most;
            self.display.state.update_status = true; // Before potential message.
            self.encumbrance_message();
        }
        if self.hero.nutrition < 900 {
            self.init_hero_hunger();
        }
        // Luck couldn't have been negative at start of prayer because the
        // prayer would have failed, but might have been decremented due to a
        // timed event (delayed death of peaceful monster hit by hero-created
        // stinking cloud) during the praying interval.
        self.hero.luck = self.hero.luck.max(0);
        // Superfluous; if hero was blinded we'd be handling trouble rather than
        // issuing a pat-on-head.
        self.hero.creamed = 0;
        self.make_blinded(0, true);
        self.display.state.update_status = true;
    }

    /// C: pray.c:pleased()
    fn god_grants_power(&mut self) {
        let alignment = self.hero.alignment.kind;
        self.god_speaks(alignment, Some("Thou hast pleased me with thy progress,"));
        let powers = [
            (TELEPAT, "Telepathy"),
            (FAST, "Speed"),
            (STEALTH, "Stealth"),
        ];
        let lacking = powers
            .into_iter()
            .find(|&(property, _)| self.hero.properties[property].intrinsic & INTRINSIC == 0);
        let grants = |g: &mut Self, what: &str| {
            g.print_message(&format!("\"and thus I grant thee the gift of {what}!\""));
        };
        if let Some((property, what)) = lacking {
            self.hero.properties[property].intrinsic |= FROMOUTSIDE;
            grants(self, what);
            if property == TELEPAT && self.hero.blind() {
                self.see_monsters();
            }
        } else {
            if self.hero.properties[PROTECTION].intrinsic & INTRINSIC == 0 {
                self.hero.properties[PROTECTION].intrinsic |= FROMOUTSIDE;
                if self.hero.divine_protection == 0 {
                    self.hero.divine_protection = self.rng.range(3, 2);
                }
            } else {
                self.hero.divine_protection += 1;
            }
            grants(self, "my protection");
        }
        self.verbalize("Use it wisely in my name!");
    }

    /// Water on the altar where the hero is becomes holy (`blesses`) or
    /// unholy: whether there was any.
    /// C: pray.c:water_prayer()
    fn pray_over_water(&mut self, blesses: bool) -> bool {
        let hero = self.hero.position;
        let known = !self.hero.blind() && !self.hero.hallucination();
        let (mut changed, mut other) = (0, false);
        let pile = self.level.objects_at[cell_index(hero.x, hero.y)];
        for object in self.objects.next_here_chain(pile) {
            let o = self.objects.get_mut(object);
            let changes = if blesses { !o.blessed } else { !o.cursed };
            // Turn water into (un)holy water.
            if o.kind == POT_WATER && changes {
                o.blessed = blesses;
                o.cursed = !blesses;
                o.buc_known = known;
                changed += o.quantity;
            } else if o.class == POTION_CLASS {
                other = true;
            }
        }
        if !self.hero.blind() && changed != 0 {
            let which = match (other, changed > 1) {
                (true, true) => "Some of the",
                (true, false) => "One of the",
                _ => "The",
            };
            let plural = if other || changed > 1 { "s" } else { "" };
            let verb = if changed > 1 { "" } else { "s" };
            let color = if blesses { "light blue" } else { "black" };
            let color = self.hero.hallucination_color(&mut self.rng, Some(color));
            self.print_message(&format!(
                "{which} potion{plural} on the altar glow{verb} {color} for a moment."
            ));
        }
        changed > 0
    }

    /// The hero's god revives a pet whose remains lie on the altar.
    /// C: pray.c:pray_revive()
    fn god_revives_pet(&mut self) {
        let hero = self.hero.position;
        let pile = self.level.objects_at[cell_index(hero.x, hero.y)];
        let remains = self
            .objects
            .next_here_chain(pile)
            .into_iter()
            .find(|&object| {
                let o = self.objects.get(object);
                matches!(o.kind, CORPSE | STATUE)
                    && o.extensions
                        .as_ref()
                        .and_then(|e| e.monster.as_ref())
                        .is_some_and(|m| m.tameness != 0 && !m.is_minion)
            });
        match remains {
            Some(corpse) if self.objects.get(corpse).kind == CORPSE => {
                self.revive(corpse, true);
            }
            Some(statue) => {
                let _ = self.animate_statue(
                    statue,
                    hero,
                    crate::dungeon::statue_traps::AnimationCause::Spell,
                );
            }
            None => {}
        }
    }

    /// Sets up the prayer that the hero would say now, or does say if
    /// `praying`; whether they can pray, or if not `praying`, whether that
    /// would go well.
    /// C: pray.c:can_pray()
    pub(crate) fn hero_can_pray(&mut self, praying: bool) -> bool {
        let hero = self.hero.position;
        let at_altar = self.hero.is_at_altar(&self.level);
        let own = self.hero.alignment.kind;
        let god = if at_altar {
            self.level.altar_alignment_at(hero)
        } else {
            own
        };
        let trouble = self.worst_trouble();
        self.context.loop_state.prayer.alignment = god;
        self.context.loop_state.prayer.trouble = trouble;
        let t = self.creature_type(Creature::Hero);
        // C means to let a demon pray to a chaotic god or Moloch, but refuses
        // all but the neutral, whom it means to refuse (UB-055,
        // bug-compatible with C).
        if t.is_demon() && god != A_NEUTRAL {
            if praying {
                self.print_message_the("very idea of praying to a lawful god is repugnant to you.");
            }
            return false;
        }
        if praying {
            let name = self.hero_extras.alignment_god_name(god);
            self.you(&format!("begin praying to {name}."));
        }
        let record = self.hero.alignment.record;
        let alignment = if own != 0 && i32::from(own) == -i32::from(god) {
            -record // Opposite alignment altar.
        } else if own != god {
            record / 2 // Different alignment altar.
        } else {
            record
        };
        let patience = match trouble {
            Some(trouble) if trouble.is_major() => 200, // Big trouble.
            Some(_) => 100,                             // Minor difficulties.
            None => 0,                                  // Not in trouble.
        };
        let hell = self.hero.is_in_gehennom(&self.topology);
        let mut kind = if god == A_NONE {
            PrayerKind::ToMoloch
        } else if self.hero.prayer_timeout > patience {
            PrayerKind::TooSoon
        } else if self.luck() < 0 || self.hero.god_anger != 0 || alignment < 0 {
            PrayerKind::Naughty
        } else if at_altar && own != god {
            PrayerKind::AtForeignAltar
        } else {
            PrayerKind::Good
        };
        if t.is_undead()
            && !hell
            && (god == A_LAWFUL || (god == A_NEUTRAL && self.rng.below(10) == 0))
        {
            kind = PrayerKind::ByUndead;
        }
        // Note: when !praying, the random factor for neutrals makes the return
        // value a non-deterministic approximation for enlightenment.
        self.context.loop_state.prayer.kind = kind;
        praying || (kind == PrayerKind::Good && !hell)
    }

    /// The `#pray` command.
    /// C: pray.c:dopray()
    pub(crate) fn pray_command(&mut self) -> CommandResult {
        use crate::flags::{PARANOID_CONFIRM, PARANOID_PRAY};
        let confirms = self.flags.is_careful(PARANOID_PRAY);
        if confirms && !self.ask_if(PARANOID_CONFIRM, "Are you sure you want to pray?") {
            return CommandResult::OK;
        }
        self.turns_to_gods("rejected atheism with a prayer");
        // Set up the prayer.
        if !self.hero_can_pray(true) {
            return CommandResult::OK;
        }
        if self.options.wizard_mode
            && !matches!(
                self.context.loop_state.prayer.kind,
                PrayerKind::ToMoloch | PrayerKind::ByUndead
            )
            && self.ask_yes_no("Force the gods to be pleased?", "yn", b'n', !confirms) == b'y'
        {
            self.hero.prayer_timeout = 0;
            self.hero.luck = self.hero.luck.max(0);
            if self.hero.alignment.record <= 0 {
                self.hero.alignment.record = 1;
            }
            self.hero.god_anger = 0;
            let kind = &mut self.context.loop_state.prayer.kind;
            if matches!(kind, PrayerKind::TooSoon | PrayerKind::Naughty) {
                *kind = PrayerKind::Good;
            }
        }
        self.set_multi_turn(-3);
        self.context.loop_state.multi_reason = Some("praying".to_owned());
        self.context.loop_state.can_move_message = Some("You finish your prayer.".to_owned());
        self.context.loop_state.after_move = Some(crate::game_loop::AfterMove::FinishPrayer);
        if self.context.loop_state.prayer.kind == PrayerKind::Good
            && !self.hero.is_in_gehennom(&self.topology)
        {
            // If you've been true to your god you can't die while you pray.
            if !self.hero.blind() {
                self.you("are surrounded by a shimmering light.");
            }
            self.hero.invulnerable = true;
        }
        CommandResult::TIME
    }

    /// The hero's prayer ends.
    /// C: pray.c:prayer_done()
    pub(super) fn finish_prayer(&mut self) {
        let Prayer {
            alignment, kind, ..
        } = self.context.loop_state.prayer;
        let hell = self.hero.is_in_gehennom(&self.topology);
        self.hero.invulnerable = false;
        if kind == PrayerKind::ToMoloch {
            // Praying at an unaligned altar, not necessarily in Gehennom.
            let how = if self.hero.deaf() { "intuit" } else { "hear" };
            self.you(&format!("{how} diabolical laughter all around you..."));
            self.wake_nearby_monsters(false);
            self.adjust_alignment(-2);
            self.exercise(A_WIS, false);
            if !hell {
                // Hero's god[dess] seems to be keeping his/her head down.
                self.print_message("Nothing else happens."); // Not actually true...
                return;
            } // Else use regular Inhell result below.
        } else if kind == PrayerKind::ByUndead {
            // Praying while poly'd into an undead creature while non-chaotic.
            self.god_speaks(
                alignment,
                Some(if alignment == A_LAWFUL {
                    "Vile creature, thou durst call upon me?"
                } else {
                    "Walk no more, perversion of nature!"
                }),
            );
            self.you_feel("like you are falling apart.");
            // Gods have mastery over unchanging.
            self.return_to_own_form();
            // No Half_physical_damage adjustment here.
            let damage = self.rng.roll(20);
            self.lose_hit_points(damage, "residual undead turning effect");
            self.exercise(A_CON, false);
            return;
        }
        let own = self.hero.alignment.kind;
        if hell {
            let name = self.hero_extras.alignment_god_name(alignment);
            self.print_message(&format!(
                "Since you are in Gehennom, {name} can't help you."
            ));
            // Haltingly aligned is least likely to anger.
            let record = self.hero.alignment.record;
            let luck = self.luck();
            if record <= 0 || self.rng.luck_adjusted(record, luck) != 0 {
                self.god_punishes(own);
            }
            return;
        }
        let foreign = self.hero.is_at_altar(&self.level) && own != alignment;
        match kind {
            PrayerKind::TooSoon => {
                if foreign {
                    self.pray_over_water(false);
                }
                self.god_is_bothered();
            }
            PrayerKind::Naughty => {
                if foreign {
                    self.pray_over_water(false);
                }
                self.god_punishes(own);
            }
            PrayerKind::AtForeignAltar => {
                if self.pray_over_water(false) {
                    // Attempted water prayer on a non-coaligned altar.
                    self.god_is_bothered();
                } else {
                    self.god_is_pleased(alignment);
                }
            }
            _ => {
                // Coaligned.
                if self.hero.is_at_altar(&self.level) {
                    self.god_revives_pet();
                    self.pray_over_water(true);
                }
                self.god_is_pleased(alignment); // Nice.
            }
        }
    }

    /// C: pray.c:prayer_done()
    fn god_is_bothered(&mut self) {
        self.hero.prayer_timeout += self.hero.random_around(&mut self.rng, 250);
        self.hero.change_luck(-3);
        self.upset_god(self.hero.alignment.kind);
    }

    /// The hero desecrates the altar at (`x`, `y`) by sitting or vomiting on
    /// it, or writing there.
    /// C: pray.c:altar_wrath()
    pub(crate) fn altar_wrath(&mut self, x: i16, y: i16) {
        let alignment = self.level.altar_alignment_at(Coord { x, y });
        if self.hero.alignment.kind == alignment && self.hero.alignment.record > -self.rng.below(4)
        {
            self.god_speaks(alignment, Some("How darest thou desecrate my altar!"));
            self.adjust_attribute(A_WIS, -1, 0);
            self.hero.alignment.record -= 1;
            return;
        }
        let god = self.hero_extras.alignment_god_name(alignment);
        self.print_message(&if self.hero.deaf() {
            format!("Despite your deafness, you seem to hear {god} say:")
        } else {
            format!("A voice (could it be {god}?) whispers:")
        });
        self.verbalize("Thou shalt pay, infidel!");
        // Higher luck is more likely to be reduced; as it approaches -5 the
        // chance to lose another point drops down, eventually reaching 0.
        let luck = self.luck();
        if luck > -5 && self.rng.below(luck + 6) != 0 {
            let loss = if self.rng.below(20) != 0 { -1 } else { -2 };
            self.hero.change_luck(loss);
        }
    }

    /// An altar of `alignment` (a high one if `high`) is destroyed or insulted.
    /// C: pray.c:desecrate_altar()
    pub(crate) fn desecrate_altar(&mut self, high: bool, alignment: i8) {
        // If you did this to your own altar, your god will hold a grudge...
        if alignment == self.hero.alignment.kind {
            self.adjust_alignment(-20);
            self.hero.god_anger += 5;
        }
        self.you_feel("the air around you grow charged...");
        let god = self.hero_extras.alignment_god_name(alignment);
        self.print_message(&format!(
            "Suddenly, you realize that {god} has noticed you..."
        ));
        let what = if high { "High Temple" } else { "altar" };
        self.god_speaks(
            alignment,
            Some(&format!("So, mortal!  You dare desecrate my {what}!")),
        );
        // Throw everything we have at the player.
        self.god_strikes_hero(alignment);
    }
}

impl Hero {
    /// The hero's god.
    /// C: pray.c:u_gname()
    fn god_name(&self, hero_extras: &HeroExtras) -> &'static str {
        hero_extras.alignment_god_name(self.alignment.kind)
    }
}

impl Level {
    /// The altar's flags where the hero is.
    fn altar_flags(&self, hero: &Hero) -> u8 {
        let hero = hero.position;
        self.door_flags_at(hero.x, hero.y)
    }
}

impl Hero {
    /// Whether the hero is at an altar.
    /// C macro: pray.c:on_altar()
    fn is_at_altar(&self, level: &Level) -> bool {
        let hero = self.position;
        level.terrain_at(hero.x, hero.y) == Terrain::Altar
    }

    /// Whether the altar where the hero is belongs to a temple.
    /// C macro: pray.c:on_shrine()
    fn is_at_shrine(&self, level: &Level) -> bool {
        level.altar_flags(self) & AM_SHRINE != 0
    }
}

impl ObjectStore {
    /// Whether `object` is a weapon or a tool used as one.
    /// C macro: pray.c:ok_wep()
    fn is_weapon(&self, catalog: &Catalog, object: Option<ObjectId>) -> bool {
        object.is_some_and(|object| {
            self.get(object).class == WEAPON_CLASS || self.is_weapon_tool(catalog, object)
        })
    }
}

impl Hero {
    /// Whether the hero's god is angry.
    /// C macro: pray.c:ugod_is_angry()
    fn god_is_angry(&self) -> bool {
        self.alignment.record < 0
    }

    /// `n` scaled by a random factor.
    /// C: rnd.c:rnz()
    pub(crate) fn random_around(&self, rng: &mut GameRng, n: i32) -> i32 {
        rng.rnz_distribution(n, self.experience_level)
    }
}

impl ObjectStore {
    /// Whether `object` is a cursed one of `kind`.
    /// C macro: pray.c:Cursed_obj()
    fn is_cursed_kind(&self, object: Option<ObjectId>, kind: ObjectTypeId) -> bool {
        object.is_some_and(|object| {
            let o = self.get(object);
            o.kind == kind && o.cursed
        })
    }
}

impl Level {
    /// Whose the altar at `at` is.
    /// C macro: pray.c:a_align()
    fn altar_alignment_at(&self, at: Coord) -> i8 {
        let Coord { x, y } = at;
        crate::monster::priest::altar_alignment(self.door_flags_at(x, y))
    }
}

impl HeroExtras {
    /// The ring that `object` is, if any, glows.
    fn ring_glow(&self, object: Option<ObjectId>) -> Option<&'static str> {
        if object.is_none() {
            None
        } else if object == self.worn.left_ring {
            Some("Your left ring softly glows")
        } else if object == self.worn.right_ring {
            Some("Your right ring softly glows")
        } else {
            None
        }
    }

    /// The name of the god of `alignment`, or of any god if `hallucinate`.
    /// C: pray.c:halu_gname()
    pub(crate) fn god_name_perhaps_hallucinated(
        &self,
        rng: &mut GameRng,
        alignment: i8,
        hallucinate: bool,
    ) -> String {
        const IMAGINED_GODS: [&str; 14] = [
            "the Flying Spaghetti Monster",
            "Eris",
            "the Martians",
            "Xom",
            "AnDoR dRaKoN",
            "the Central Bank of Yendor",
            "Tooth Fairy",
            "Om",
            "Yawgmoth",
            "Morgoth",
            "Cthulhu",
            "the Ori",
            "destiny",
            "your Friend the Computer",
        ];
        if !hallucinate {
            return self.alignment_god_name(alignment).to_owned();
        }
        // Priests don't have a pantheon of their own, so keep trying until we
        // get a role which does have one.
        let role = loop {
            let which = crate::hero::role::random_role(rng, true) as usize;
            let role = &nethack_data::tables::ROLES[which];
            if role.lawful_god.is_some() {
                break role;
            }
        };
        let god = match rng.below_on_display_rng(9) {
            0 | 1 => role.lawful_god,
            2 | 3 => role.neutral_god,
            4 | 5 => role.chaotic_god,
            6 | 7 => {
                let count = IMAGINED_GODS.len() as i32;
                Some(IMAGINED_GODS[rng.below_on_display_rng(count) as usize])
            }
            _ => Some("Moloch"),
        }
        .unwrap_or("your Friend the Computer");
        god.strip_prefix('_').unwrap_or(god).to_owned()
    }
}

// Sacrificing.
impl Game {
    /// Uses up sacrifice `object`, from the floor or the inventory.
    fn use_up_offering(&mut self, object: ObjectId) {
        if self.objects.carried(object) {
            self.use_up(object);
        } else {
            self.use_up_count(object, 1);
        }
    }

    /// The hero's god takes `offering`.
    /// C: pray.c:consume_offering()
    fn consume_offering(&mut self, offering: ObjectId) {
        let alignment = self.hero.alignment.kind;
        if self.hero.hallucination() {
            let how = match self.rng.below(3) {
                0 => "sprouts wings and a propeller and roars away!",
                1 => "puffs up, swelling bigger and bigger, and pops!",
                _ => "collapses into a cloud of dancing particles and fades away!",
            };
            self.your(&format!("sacrifice {how}"));
        } else if self.hero.blind() && alignment == A_LAWFUL {
            self.your("sacrifice disappears!");
        } else {
            let how = match alignment {
                A_LAWFUL => "flash of light",
                A_NEUTRAL => "plume of smoke",
                _ => "burst of flame",
            };
            self.your(&format!("sacrifice is consumed in a {how}!"));
        }
        self.use_up_offering(offering);
        self.exercise(A_WIS, true);
    }

    /// The hero offers the Amulet before getting to the Astral Plane, at an
    /// altar of `alignment`.
    /// C: pray.c:offer_too_soon()
    fn offer_too_soon(&mut self, alignment: i8) {
        if alignment == A_NONE && self.hero.is_in_gehennom(&self.topology) {
            // Hero has left Moloch's Sanctum so is in the process of getting
            // away with the Amulet (outside of Gehennom, fall through to the
            // "ashamed" feedback).
            self.upset_god(A_NONE);
            return;
        }
        let how = if self.hero.hallucination() {
            "homesick"
        } else if alignment == self.hero.alignment.kind {
            // If on track, give a big hint.
            "an urge to return to the surface"
        } else {
            // Else headed towards celestial disgrace.
            "ashamed"
        };
        self.you_feel(&format!("{how}."));
    }

    /// C: pray.c:offer_negative_valued()
    fn offering_offends(&mut self, high: bool, alignment: i8) {
        if high && alignment != self.hero.alignment.kind {
            self.desecrate_altar(high, alignment);
        } else {
            self.upset_god(alignment);
        }
    }

    /// C: pray.c:offer_fake_amulet()
    fn offer_fake_amulet(&mut self, amulet: ObjectId, high: bool, alignment: i8) {
        let known = self.objects.get(amulet).known;
        if !high && !known {
            self.offer_too_soon(alignment);
            return;
        }
        self.you_hear("a nearby thunderclap.");
        if known {
            // Don't you dare try to fool the gods.
            if self.hero.deaf() {
                self.print_message("Oh, no."); // Didn't hear thunderclap.
            }
            self.hero.change_luck(-3);
            self.adjust_alignment(-1);
            self.hero.god_anger += 3;
            self.offering_offends(high, alignment);
        } else {
            let what = if self.hero.hallucination() {
                "boo-boo"
            } else {
                "mistake"
            };
            self.you(&format!("realize you have made a {what}."));
            self.objects.get_mut(amulet).known = true;
            self.hero.change_luck(-1);
        }
    }

    /// The final Test. Did the hero win?
    /// C: pray.c:offer_real_amulet()
    fn offer_real_amulet(&mut self, amulet: ObjectId, alignment: i8) {
        if self.hero_extras.worn.amulet == Some(amulet) {
            self.amulet_off();
        }
        self.use_up_offering(amulet); // Well, it's gone now.
        let altar_god = self.altar_god_name();
        self.you(&format!("offer the Amulet of Yendor to {altar_god}..."));
        let god = self.hero.god_name(&self.hero_extras);
        if alignment == A_NONE {
            // Moloch's high altar at the bottom of Gehennom.
            self.hero.alignment.record = self.hero.alignment.record.min(-99);
            self.print_message("An invisible choir chants, and you are bathed in darkness...");
            self.print_message(&format!("Moloch shrugs and retains dominion over {god},"));
            self.print_message("then mercilessly snuffs out your life.");
            self.hero_dies(Death::Died, Killer::By("Moloch's indifference"));
            // Life-saved (or declined to die in wizard/explore mode).
            self.print_message("Moloch snarls and tries again...");
            self.god_fries_hero(A_NONE, true); // Wrath of Moloch.
            // Declined to die in wizard or explore mode.
            let color = self.hero.hallucination_color(&mut self.rng, Some("black"));
            self.print_message(&format!("A cloud of {color} smoke surrounds you..."));
            self.end_game_alive(Death::Escaped);
        } else if self.hero.alignment.kind != alignment {
            // And the opposing team picks you up and carries you off on their
            // shoulders.
            self.adjust_alignment(-99);
            self.print_message(&format!(
                "{altar_god} accepts your gift, and gains dominion over {god}..."
            ));
            self.print_message(&format!("{god} is enraged..."));
            self.print_message(&format!("Fortunately, {altar_god} permits you to live..."));
            let color = self.hero.hallucination_color(&mut self.rng, Some("orange"));
            self.print_message(&format!("A cloud of {color} smoke surrounds you..."));
            self.end_game_alive(Death::Escaped);
        } else {
            // You've won the game! Feedback-wise, it's a bit of a let down.
            self.hero.events.ascended = true;
            self.adjust_alignment(10);
            self.print_message("An invisible choir sings, and you are bathed in radiance...");
            self.god_speaks(alignment, Some("Mortal, thou hast done well!"));
            self.show_messages();
            self.verbalize("In return for thy service, I grant thee the gift of Immortality!");
            let dess = if self.flags.female { "dess" } else { "" };
            self.you(&format!("ascend to the status of Demigod{dess}..."));
            self.end_game_alive(Death::Ascended);
        }
    }

    /// The `#offer` command.
    /// C: pray.c:dosacrifice()
    pub(crate) fn offer_command(&mut self) -> CommandResult {
        if !self.hero.is_at_altar(&self.level) || self.hero.swallowed {
            let place = if self.hero.levitation() || self.flying() {
                "over"
            } else {
                "on"
            };
            self.you(&format!("are not {place} an altar."));
            return CommandResult::OK;
        }
        if self.hero.confusion() || self.hero.stunned() {
            self.you("are too impaired to perform the rite.");
            return CommandResult::OK;
        }
        let hero = self.hero.position;
        let alignment = self.level.altar_alignment_at(hero);
        let high = self.level.altar_flags(&self.hero) & AM_SANCTUM != 0;
        let Some(offering) = self.floor_food("sacrifice") else {
            return CommandResult::OK;
        };
        match self.objects.get(offering).kind {
            AMULET_OF_YENDOR if high => self.offer_real_amulet(offering, alignment),
            AMULET_OF_YENDOR => self.offer_too_soon(alignment),
            FAKE_AMULET_OF_YENDOR => self.offer_fake_amulet(offering, high, alignment),
            CORPSE => self.offer_corpse(offering, high, alignment),
            _ => self.print_message("Nothing happens."),
        }
        CommandResult::TIME
    }

    /// What corpse `offering` is worth as a sacrifice.
    /// C: pray.c:sacrifice_value()
    fn sacrifice_value(&self, offering: ObjectId) -> i32 {
        let o = self.objects.get(offering);
        if o.corpse_species != i32::from(PM_ACID_BLOB.0)
            && self.clock.moves > self.objects.peek_at_iced_corpse_age(&self.clock, offering) + 50
        {
            return 0;
        }
        let value = i32::from(self.catalog.monster_types[o.corpse_species as usize].difficulty) + 1;
        if o.nutrition_left != 0 {
            self.objects.eaten_portion(&self.catalog, value, offering)
        } else {
            value
        }
    }

    /// What corpse `offering` is worth at an altar of `altar`; -1 if it is an
    /// insult.
    /// C: pray.c:eval_offering()
    fn evaluate_offering(&mut self, offering: ObjectId, altar: i8) -> i32 {
        let value = self.sacrifice_value(offering);
        if value == 0 {
            return 0;
        }
        let species = self.objects.get(offering).corpse_species as usize;
        let t = self.catalog.monster_types[species];
        let own = self.hero.alignment.kind;
        if t.is_undead() {
            // Not demons--no demon corpses. Reaching the second part means
            // hero is chaotic.
            let bonus = own != A_CHAOTIC
                || (species as i16 == PM_WRAITH.0 && self.hero.conduct.unvegetarian != 0);
            return value + i32::from(bonus);
        }
        if !t.is_unicorn() {
            return value;
        }
        let unicorn = t.alignment.signum();
        if unicorn == altar {
            // When same as altar, always a very bad action.
            let what = match unicorn {
                A_CHAOTIC => "chaos",
                A_NEUTRAL => "balance",
                _ => "law",
            };
            self.print_message(&format!("Such an action is an insult to {what}!"));
            self.adjust_attribute(A_WIS, -1, 1);
            -1
        } else if own == altar {
            // When different from altar, and altar is same as yours, it's a
            // very good action.
            let limit = (10 + self.clock.moves / 200) as i32;
            if self.hero.alignment.record < limit {
                self.you_feel(&format!("appropriately {}.", alignment_text(own)));
            } else {
                self.you_feel("you are thoroughly on the right path.");
            }
            self.adjust_alignment(5);
            value + 3
        } else if unicorn == own {
            // When sacrificing unicorn of your alignment to altar not of your
            // alignment, your god gets angry and it's a conversion.
            self.hero.alignment.record = -1;
            1
        } else {
            // Otherwise, unicorn's alignment is different from yours and
            // different from the altar's. It's an ordinary (well, with a bonus)
            // sacrifice on a cross-aligned altar.
            value + 3
        }
    }

    /// The hero offers corpse `offering` at an altar of `altar`.
    /// C: pray.c:offer_corpse()
    fn offer_corpse(&mut self, offering: ObjectId, high: bool, altar: i8) {
        if self.hero.first_breach(|c| &mut c.gnostic) {
            let what = self
                .objects
                .corpse_name(&self.catalog, offering, None, CXN_ARTICLE);
            let god = self.altar_god_name();
            let text = format!("rejected atheism by offering {what} on an altar of {god}");
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        // Is this the right kind of corpse? Give feedback for touching one
        // that petrifies.
        self.touch_cockatrice(offering);
        if self.riders_corpse_revives(offering, false) {
            return;
        }
        let species = self.objects.get(offering).corpse_species as usize;
        if self.catalog.monster_types[species].your_race(self.hero_extras.race.self_mask) {
            self.sacrifice_own_race(offering, high, altar);
            return;
        }
        let own = self.hero.alignment.kind;
        let was_pet = self
            .objects
            .get(offering)
            .extensions
            .as_ref()
            .and_then(|e| e.monster.as_ref())
            .is_some_and(|m| m.tameness != 0);
        if was_pet {
            self.print_message("So this is how you repay loyalty?");
            self.adjust_alignment(-3);
            self.hero.properties[AGGRAVATE_MONSTER].intrinsic |= FROMOUTSIDE;
            self.offering_offends(high, altar);
            return;
        }
        let value = self.evaluate_offering(offering, altar);
        if value == 0 {
            // Too old; don't give undead or unicorn bonus or penalty.
            self.print_message("Nothing happens.");
            return;
        }
        if value < 0 {
            self.offering_offends(high, altar);
            return;
        }
        if altar != own {
            if high {
                self.desecrate_altar(high, altar);
            } else {
                // Sacrificing at an altar of a different alignment.
                self.offer_at_foreign_altar(offering, altar);
            }
            return;
        }
        self.consume_offering(offering);
        // OK, you get brownie points.
        let hallucinating = self.hero.hallucination();
        let chaotic = own == A_CHAOTIC;
        let god = self.hero.god_name(&self.hero_extras);
        if self.hero.god_anger != 0 {
            let before = self.hero.god_anger;
            let less = value * if chaotic { 2 } else { 3 } / MOST_VALUE;
            self.hero.god_anger = (before - less).max(0);
            if self.hero.god_anger == before {
                // Not satisfied yet.
                if hallucinating {
                    self.print_message_the("gods seem tall.");
                } else {
                    self.you("have a feeling of inadequacy.");
                }
            } else if self.hero.god_anger != 0 {
                let how = if hallucinating {
                    "groovy"
                } else {
                    "slightly mollified"
                };
                self.print_message(&format!("{god} seems {how}."));
                if self.hero.luck < 0 {
                    self.hero.change_luck(1);
                }
            } else {
                let how = if hallucinating {
                    "cosmic (not a new fact)"
                } else {
                    "mollified"
                };
                self.print_message(&format!("{god} seems {how}."));
                self.hero.luck = self.hero.luck.max(0);
            }
        } else if self.hero.god_is_angry() {
            let gain = value.min(MOST_VALUE).min(-self.hero.alignment.record);
            self.adjust_alignment(gain);
            self.you_feel("partially absolved.");
        } else if self.hero.prayer_timeout > 0 {
            let before = self.hero.prayer_timeout;
            let less = value * if chaotic { 500 } else { 300 } / MOST_VALUE;
            self.hero.prayer_timeout = (before - less).max(0);
            if self.hero.prayer_timeout == before {
                return;
            }
            if self.hero.prayer_timeout != 0 {
                self.you(if hallucinating {
                    "realize that the gods are not like you and I."
                } else {
                    "have a hopeful feeling."
                });
                if self.hero.luck < 0 {
                    self.hero.change_luck(1);
                }
            } else {
                if hallucinating {
                    self.print_message("Overall, there is a smell of fried onions.");
                } else {
                    self.you("have a feeling of reconciliation.");
                }
                self.hero.luck = self.hero.luck.max(0);
            }
        } else {
            self.offering_brings_luck(value);
        }
    }

    /// C: pray.c:offer_corpse()
    fn offering_brings_luck(&mut self, value: i32) {
        const LUCKMAX: i32 = 10;
        // You were already in pretty good standing. The player can gain an
        // artifact.
        if self.god_gives_artifact(value) {
            return;
        }
        let before = i32::from(self.hero.luck);
        // Sacrificing a corpse of a given value can't raise luck above it.
        let mut gain = value * LUCKMAX / (MOST_VALUE * 2);
        if before > value {
            gain = 0;
        } else if before + gain > value {
            gain = value - before;
        }
        self.hero.change_luck(gain as i8);
        self.hero.luck = self.hero.luck.max(0);
        if i32::from(self.hero.luck) == before {
            return;
        }
        let foot = self.hero.body_part(&self.catalog, FOOT);
        if self.hero.blind() {
            self.you(&format!("think something brushed your {foot}."));
        } else {
            let feet = plural(foot);
            self.you(&if self.hero.hallucination() {
                format!("see crabgrass at your {feet}.  A funny thing in a dungeon.")
            } else {
                format!("glimpse a four-leaf clover at your {feet}.")
            });
        }
    }

    /// The hero's god may give them an artifact for a sacrifice of `value`:
    /// whether it does.
    /// C: pray.c:bestow_artifact()
    fn god_gives_artifact(&mut self, value: i32) -> bool {
        let count = self.catalog.artifact_count();
        if self.hero.experience_level <= 2 || self.hero.luck < 0 {
            return false;
        }
        // The chance goes down as the number of artifacts goes up.
        let gives = if self.options.wizard_mode {
            self.ask_yes_or_no("Gift an artifact?") == b'y'
        } else {
            self.rng.below(6 + 2 * self.hero.gifts * count) == 0
        };
        if !gives {
            return false;
        }
        let hero = self.hero.position;
        let alignment = self.level.altar_alignment_at(hero);
        let Some(gift) = self.make_gift_artifact(alignment, value as u8) else {
            return false;
        };
        self.catalog
            .artifact_origin(&self.objects, gift, ONAME_GIFT | ONAME_KNOW_ARTI);
        let o = self.objects.get_mut(gift);
        o.special = o.special.max(0);
        if o.cursed {
            self.uncurse(gift);
        }
        self.objects.get_mut(gift).erosion_proof = true;
        let blind = self.hero.blind();
        let mut what = if self.hero.hallucination() {
            "a doodad".to_owned()
        } else if blind {
            "an object".to_owned()
        } else {
            self.a_simple_object_name(gift)
        };
        if !blind {
            let name = self.bare_artifact_name(gift);
            what = format!("{what} named {name}");
        }
        self.appears_at_feet(&capitalized(what));
        self.drop_free(gift, false);
        self.god_speaks(self.hero.alignment.kind, Some("Use my gift wisely!"));
        self.hero.gifts += 1;
        self.hero.prayer_timeout = self.hero.random_around(&mut self.rng, 300 + 50 * count);
        self.exercise(A_WIS, true);
        let artifact = usize::from(self.objects.get(gift).artifact as u8);
        let name = nethack_data::tables::ARTIFACTS[artifact]
            .name
            .expect("a god gives only artifacts, which have names");
        let god = self
            .hero_extras
            .alignment_god_name(self.hero.alignment.kind);
        self.live_log(
            crate::command::chronicle::LOG_DIVINE_GIFT | crate::command::chronicle::LOG_ARTIFACT,
            &format!("was bestowed with {name} by {god}"),
        );
        // Make sure we can use this weapon.
        let skill = self.objects.weapon_type(&self.catalog, Some(gift));
        self.hero.unrestrict_weapon_skill(skill);
        if !self.hero.hallucination() && !self.hero.blind() {
            self.observe_object(gift);
            let o = self.objects.get(gift);
            let (kind, artifact) = (o.kind, ArtifactNumber(i16::from(o.artifact)));
            self.make_known(kind);
            self.discover_artifact(artifact);
        }
        true
    }

    /// The hero offers corpse `offering` at an altar of another god, `altar`:
    /// to convert themself, or the altar.
    /// C: pray.c:offer_different_alignment_altar()
    fn offer_at_foreign_altar(&mut self, offering: ObjectId, altar: i8) {
        const ALIGNLIM_BASE: i64 = 10;
        let own = self.hero.alignment.kind;
        let hell = self.hero.is_in_gehennom(&self.topology);
        let god = self.hero.god_name(&self.hero_extras);
        let altar_god = self.altar_god_name();
        // Is this a conversion? An unaligned altar in Gehennom will always
        // elicit rejection.
        if self.hero.god_is_angry() || (altar == A_NONE && hell) {
            let [current, original] = self.hero.base_alignments;
            if current == original && altar != A_NONE {
                self.you(&format!("have a strong feeling that {god} is angry..."));
                self.consume_offering(offering);
                self.print_message(&format!("{altar_god} accepts your allegiance."));
                self.hero_converts(altar);
                // Beware, Conversion is costly.
                self.hero.change_luck(-3);
                self.hero.prayer_timeout += 300;
            } else {
                self.hero.god_anger += 3;
                self.adjust_alignment(-5);
                self.print_message(&format!("{altar_god} rejects your sacrifice!"));
                self.god_speaks(altar, Some("Suffer, infidel!"));
                self.hero.change_luck(-5);
                self.adjust_attribute(A_WIS, -2, 1);
                if !hell {
                    self.god_punishes(own);
                }
            }
            return;
        }
        self.consume_offering(offering);
        self.you(&format!("sense a conflict between {god} and {altar_god}."));
        let level = self.hero.experience_level;
        let limit = (ALIGNLIM_BASE + self.clock.moves / 200) as i32;
        // The altar's god may send help, if the hero has been very good.
        let minion_comes = |g: &mut Self, threshold: i32| {
            let luck = g.luck();
            let record = g.hero.alignment.record;
            g.rng.luck_adjusted(level, luck) > 6 && record > 0 && g.rng.roll(record) > threshold
        };
        if self.rng.below(8 + level) > 5 {
            self.you_feel(&format!("the power of {god} increase."));
            self.exercise(A_WIS, true);
            self.hero.change_luck(1);
            let shrine = self.level.altar_flags(&self.hero) & AM_SHRINE;
            let hero = self.hero.position;
            self.level
                .cell_mut(hero)
                .expect("the hero is on the map")
                .door_flags = crate::lua::des::alignment_to_mask(own) as u8 | shrine;
            self.update_location(hero.x, hero.y); // In case Invisible to self.
            if !self.hero.blind() {
                let color = self.hero.hallucination_color(
                    &mut self.rng,
                    Some(match own {
                        A_LAWFUL => "white",
                        A_NEUTRAL => "gray",
                        _ => "black",
                    }),
                );
                self.print_message_the(&format!("altar glows {color}."));
            }
            if minion_comes(self, 3 * limit / 4) {
                self.god_summons_minion(altar, true);
            }
            // Anger priest; test handles bones files.
            let room = self.level.temple_occupied(&self.hero.rooms);
            if self
                .find_priest(room)
                .is_some_and(|priest| !self.is_coaligned(priest))
            {
                self.anger_priest();
            }
        } else {
            self.print_message(&format!("Unluckily, you feel the power of {god} decrease."));
            self.hero.change_luck(-1);
            self.exercise(A_WIS, false);
            if minion_comes(self, 7 * limit / 8) {
                self.god_summons_minion(altar, true);
            }
        }
    }

    /// The hero offers the corpse of one of their own race, `offering`.
    /// C: pray.c:sacrifice_your_race()
    fn sacrifice_own_race(&mut self, offering: ObjectId, high: bool, altar: i8) {
        let own = self.hero.alignment.kind;
        let Coord { x, y } = self.hero.position;
        if self.creature_type(Creature::Hero).is_demon() {
            self.you("find the idea very satisfying.");
            self.exercise(A_WIS, true);
        } else if own != A_CHAOTIC {
            self.print_message("You'll regret this infamous offense!");
            self.exercise(A_WIS, false);
        }
        if high && (altar != A_CHAOTIC || own != A_CHAOTIC) {
            self.desecrate_altar(high, altar);
            return;
        }
        if altar != A_CHAOTIC && altar != A_NONE {
            // Curse the lawful/neutral altar.
            let race = self.hero_extras.race.adjective.unwrap_or_default();
            self.print_message_the(&format!("altar is stained with {race} blood."));
            self.level
                .cell_mut(Coord { x, y })
                .expect("the altar is under the hero, on the map")
                .door_flags = crate::lua::des::alignment_to_mask(A_CHAOTIC) as u8;
            self.update_location(x, y); // In case Invisible to self.
            self.anger_priest();
        } else {
            // Human sacrifice on a chaotic or unaligned altar is equivalent to
            // demon summoning.
            let nothing_comes = if altar == A_CHAOTIC && own != A_CHAOTIC {
                let color = an(self.hero.hallucination_color(&mut self.rng, Some("black")));
                self.print_message(&format!(
                    "The blood floods the altar, which vanishes in {color} cloud!"
                ));
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("the altar is under the hero, on the map");
                cell.terrain = Terrain::Room;
                cell.door_flags = 0;
                self.update_location(x, y);
                self.anger_priest();
                "cloud dissipates"
            } else {
                // Either you're chaotic or altar is Moloch's or both.
                self.print_message_the("blood covers the altar!");
                self.hero.change_luck(if altar == A_NONE { -2 } else { 2 });
                "blood coagulates"
            };
            let demon = self
                .random_demon_lord(altar)
                .and_then(|species| self.make_monster(Some(species), Coord { x, y }, MM_NOMSG));
            if let Some(demon) = demon {
                let mut name = self.a_monster_name(demon);
                if name.eq_ignore_ascii_case("it") {
                    name = "something dreadful".to_owned();
                } else {
                    self.monsters.get_mut(demon).strategy &= !STRAT_APPEARMSG;
                }
                self.you(&format!("have summoned {name}!"));
                if own.signum()
                    == self
                        .monsters
                        .monster_type_of(&self.catalog, demon)
                        .alignment
                        .signum()
                {
                    self.monsters.get_mut(demon).peaceful = true;
                }
                self.you("are terrified, and unable to move.");
                self.set_multi_turn(-3);
                self.context.loop_state.multi_reason =
                    Some("being terrified of a demon".to_owned());
                self.context.loop_state.can_move_message = None;
            } else {
                self.print_message_the(&format!("{nothing_comes}."));
            }
        }
        if own == A_CHAOTIC {
            self.adjust_alignment(5);
        } else {
            self.adjust_alignment(-5);
            self.hero.god_anger += 3;
            self.adjust_attribute(A_WIS, -1, 1);
            if !self.hero.is_in_gehennom(&self.topology) {
                self.god_punishes(own);
            }
            self.hero.change_luck(-5);
        }
        self.use_up_offering(offering);
    }
}

// Turning the undead.
impl Game {
    /// The `#turn` command.
    /// C: pray.c:doturn()
    pub(crate) fn turn_undead_command(&mut self) -> CommandResult {
        const BOLT_LIM: i32 = 8;
        // Knights & Priest(esse)s only please.
        if !matches!(self.hero_extras.role.species, PM_CLERIC | PM_KNIGHT) {
            // Try to use the "turn undead" spell. C takes a forgotten one for
            // known.
            if self.hero_extras.spell_knowledge(SPE_TURN_UNDEAD) != SpellKnowledge::Unknown {
                return self.spell_effects(SPE_TURN_UNDEAD, false);
            }
            self.you("don't know how to turn undead!");
            return CommandResult::OK;
        }
        self.turns_to_gods("rejected atheism by turning undead");
        let own = self.hero.alignment.kind;
        let hallucinating = self.hero.hallucination();
        let god = self
            .hero_extras
            .god_name_perhaps_hallucinated(&mut self.rng, own, hallucinating);
        if !self.can_chant(Creature::Hero) {
            // "evilness": "demons and undead" is too verbose and too precise.
            let how = if self.hero.properties[STRANGLED].intrinsic != 0 {
                "not able to call"
            } else {
                "incapable of calling"
            };
            self.you(&format!("are {how} upon {god} to turn aside evilness."));
            // Violating agnosticism conduct takes a turn.
            return if self.hero.conduct.gnostic == 1 {
                CommandResult::TIME
            } else {
                CommandResult::OK
            };
        }
        let t = self.creature_type(Creature::Hero);
        // "Die, mortal!"
        if (own != A_CHAOTIC
            && (t.is_demon() || t.is_undead() || self.hero.is_shifted_vampire(&self.catalog)))
            || self.hero.god_anger > 6
        {
            self.print_message(&format!("For some reason, {god} seems to ignore you."));
            self.aggravate();
            self.exercise(A_WIS, false);
            return CommandResult::TIME;
        }
        if self.hero.is_in_gehennom(&self.topology) {
            let how = if god == "Moloch" { "won't" } else { "can't" };
            self.print_message(&format!("Since you are in Gehennom, {god} {how} help you."));
            self.aggravate();
            return CommandResult::TIME;
        }
        self.print_message(&format!("Calling upon {god}, you chant an arcane formula."));
        self.exercise(A_WIS, true);
        // Note: does not perform unturn_dead() on victims' inventories.
        let range = BOLT_LIM + self.hero.experience_level / 5; // 8 to 14.
        let mut faltered = false;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if self.monsters.contains(monster) && !self.monsters.get(monster).is_dead() {
                self.turn_monster(monster, range * range, &mut faltered);
            }
        }
        // -5 .. -1.
        self.set_multi_turn(-(5 - (self.hero.experience_level - 1) / 6));
        self.context.loop_state.multi_reason = Some("trying to turn the monsters".to_owned());
        self.context.loop_state.can_move_message = Some("You can move again.".to_owned());
        CommandResult::TIME
    }

    /// The hero turns `monster`, if it is near enough (`range` is squared) and
    /// undead or a demon; tells that the hero has `faltered` once.
    /// C: pray.c:maybe_turn_mon_iter()
    fn turn_monster(&mut self, monster: MonsterId, range: i32, faltered: &mut bool) {
        let m = self.monsters.get(monster);
        // 3.6.3: used to use cansee() here but the purpose is to prevent #turn
        // operating through walls, not to require that the hero be able to see
        // the target location.
        if !self.display.vision.could_see(m.position.x, m.position.y)
            || self.hero.distance_to(m.position.x, m.position.y) > range
        {
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let level = self.hero.experience_level;
        if m.peaceful
            || !(t.is_undead() || m.is_vampire_shapeshifter() || (t.is_demon() && level > 30 / 2))
        {
            return;
        }
        let m = self.monsters.get_mut(monster);
        m.sleeping = false;
        if self.hero.confusion() {
            if !*faltered {
                self.print_message("Unfortunately, your voice falters.");
            }
            *faltered = true;
            let m = self.monsters.get_mut(monster);
            m.fleeing = false;
            m.frozen_timeout = 0;
            m.can_move = true;
            return;
        }
        if self.monster_resists(monster, 0, 0, true) {
            return;
        }
        // The level needed to destroy it.
        let needed = match t.symbol {
            S_ZOMBIE => Some(6),
            S_MUMMY => Some(8),
            S_WRAITH => Some(10),
            S_VAMPIRE => Some(12),
            S_GHOST => Some(14),
            S_LICH => Some(16),
            _ => None,
        };
        if needed.is_some_and(|needed| level >= needed)
            && !self.monster_resists(monster, 0, 0, false)
        {
            if self.hero.alignment.kind == A_CHAOTIC {
                self.monsters.get_mut(monster).peaceful = true;
                self.set_malign(monster);
            } else {
                // Damn them.
                self.hero_killed(monster);
            }
            return;
        }
        self.monster_flees(monster, 0, false, true);
    }
}

impl HeroExtras {
    /// The name of the god of `alignment` in the hero's pantheon.
    /// C: pray.c:align_gname()
    pub(crate) fn alignment_god_name(&self, alignment: i8) -> &'static str {
        let name = match alignment {
            -128 => Some("Moloch"),
            1 => self.role.lawful_god,
            0 => self.role.neutral_god,
            -1 => self.role.chaotic_god,
            _ => unreachable!(
                "unknown alignment.: alignments are -128 or -1 to 1; C reports others with impossible()"
            ),
        }
        .unwrap_or_default();
        name.strip_prefix('_').unwrap_or(name)
    }
}

impl Hero {
    /// Whether the hero is about to die for lack of hit points; not while
    /// uninjured with `only_if_injured`.
    /// C: pray.c:critically_low_hp()
    pub(crate) fn hit_points_are_critical(&self, only_if_injured: bool) -> bool {
        let current = self.current_hit_points();
        let most = if self.is_polymorphed() {
            self.polymorph_max_hit_points
        } else {
            self.max_hit_points
        };
        if only_if_injured && current >= most {
            return false;
        }
        // If maxhp is extremely high, use lower threshold for the division test
        // (golden glow cuts off at 11+5*lvl, nurse interaction at 25*lvl; this
        // ought to use monster hit dice--and a smaller multiplier--rather than
        // ulevel when polymorphed, but polyself doesn't maintain that).
        let level = self.experience_level;
        let most = most.min(15 * level);
        let divisor = match crate::interface::status_line::level_to_rank(level) {
            0 | 1 => 5, // Experience level 1 to 5.
            2 | 3 => 6, // 6 to 13.
            4 | 5 => 7, // 14 to 21.
            6 | 7 => 8, // 22 to 29.
            _ => 9,     // 30+.
        };
        // 5 is a magic number in the fix for it.
        current <= 5 || current * divisor <= most
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::tables::ROLES;

    /// C's align_gname() in pray.c: the pantheon's god for the alignment,
    /// without the leading `_` that marks a goddess, and Moloch for none.
    #[test]
    fn gods_are_named_from_the_pantheon() {
        const CAVE_DWELLER: usize = 2;
        const TOURIST: usize = 10;
        let caveman = HeroExtras {
            role: ROLES[CAVE_DWELLER],
            ..HeroExtras::default()
        };
        assert_eq!(caveman.alignment_god_name(1), "Anu");
        assert_eq!(caveman.alignment_god_name(0), "Ishtar");
        assert_eq!(caveman.alignment_god_name(-1), "Anshar");
        assert_eq!(caveman.alignment_god_name(-128), "Moloch");
        let tourist = HeroExtras {
            role: ROLES[TOURIST],
            ..HeroExtras::default()
        };
        assert_eq!(tourist.alignment_god_name(0), "The Lady");
    }

    /// C's critically_low_hp() in pray.c: 5 or fewer hit points, or a
    /// fraction of the maximum (held to 15 per level) that shrinks as the
    /// level's rank rises.
    #[test]
    fn low_hit_points_are_critical_by_rank() {
        // (level, hit points, maximum, only if injured, expected)
        for (level, hit_points, max_hit_points, only_if_injured, expected) in [
            (1, 5, 20, false, true),
            // The maximum is held to 15: 6 * 5 > 15.
            (1, 6, 20, false, false),
            (1, 3, 15, false, true),
            (10, 20, 150, false, true),
            (10, 26, 150, false, false),
            (14, 20, 200, false, true),
            (14, 29, 200, false, false),
            (30, 50, 500, false, true),
            (30, 51, 500, false, false),
            (5, 5, 5, true, false),
            (5, 5, 5, false, true),
            (5, 4, 5, true, true),
        ] {
            let hero = Hero {
                experience_level: level,
                hit_points,
                max_hit_points,
                ..Hero::default()
            };
            assert_eq!(
                hero.hit_points_are_critical(only_if_injured),
                expected,
                "{level} {hit_points}/{max_hit_points} {only_if_injured}"
            );
        }
    }

    /// C's critically_low_hp() in pray.c reads the form's hit points when
    /// the hero is polymorphed.
    #[test]
    fn a_polymorphed_hero_counts_the_form_s_hit_points() {
        let hero = Hero {
            experience_level: 10,
            original_species: PM_HUMAN,
            current_species: PM_JACKAL,
            hit_points: 1,
            max_hit_points: 100,
            polymorph_hit_points: 30,
            polymorph_max_hit_points: 40,
            ..Hero::default()
        };
        assert!(!hero.hit_points_are_critical(true));
        let hero = Hero {
            polymorph_hit_points: 6,
            ..hero
        };
        assert!(hero.hit_points_are_critical(true));
    }
}

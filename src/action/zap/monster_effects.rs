// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, mkobj.c, insight.c, uhitm.c,
// mon.c, pager.c, trap.c and teleport.c. The Git history records each change
// and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2024.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! What wands and spells do to the monsters they hit: the monster half of
//! C's `bhitm()`, with cancelling, probing and flashes of light.
//!
//! C: zap.c

use crate::combat::monster_missiles::exclamation;
use crate::dungeon::teleport::RLOC_MSG;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::monster::death::{XKILL_GIVEMSG, XKILL_NOCORPSE};
use crate::monster::movement::TrapResult;
use crate::monster::traits::Creature;
use crate::monster::trap_effects::FORCETRAP;
use crate::object::names::grammar::{an, capitalized};
use crate::object::worn::{MFAST, MSLOW};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What a zap did to a monster, beyond its own effect.
#[derive(Clone, Copy, Debug)]
struct ZapOutcome {
    /// The monster wakes, and is angry unless `helpful`.
    wakes: bool,
    helpful: bool,
    /// An unseen monster's place is now known.
    reveals: bool,
    /// The hero sees what the wand does.
    learns: bool,
    /// The beam stops here.
    stops: bool,
}

/// How to describe a hidden monster.
/// C: MHID_PREFIX, MHID_ARTICLE, MHID_ALTMON, MHID_REGION
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HiddenDescription {
    /// With ", mimicking" and the like.
    pub(crate) prefix: bool,
    pub(crate) article: bool,
    /// Also one that poses as another monster.
    pub(crate) other_monsters: bool,
    /// The gas cloud it is in, even from afar.
    pub(crate) region: bool,
}

/// Map symbol `symbol` shows furniture made of stone.
/// C: mkobj.c:stone_furniture_type()
#[allow(non_upper_case_globals)] // C's S_* names in the patterns
fn is_stone_furniture(symbol: u32) -> bool {
    matches!(
        symbol,
        S_upstair | S_dnstair | S_brupstair | S_brdnstair | S_altar | S_throne | S_sink
    ) || (S_vwall..=S_trwall).contains(&symbol)
}

/// Object type `kind` is made of stone, for a mimic posing as it.
/// C: mkobj.c:stone_object_type()
fn is_stone_object(kind: u32) -> bool {
    [BOULDER, STATUE, FIGURINE].contains(&ObjectTypeId(kind as i16))
}

/// C: insight.c:size_str()
fn size_name(size: u8) -> &'static str {
    match size {
        MZ_TINY => "tiny",
        MZ_SMALL => "small",
        MZ_MEDIUM => "medium",
        MZ_LARGE => "large",
        MZ_HUGE => "huge",
        _ => "gigantic",
    }
}

impl Game {
    /// `monster` is hit by the effect of the hero's wand or spell `zapped`;
    /// true if that stops the beam.
    /// C: zap.c:bhitm()
    /// C: uhitm.c:disguised_as_mon()
    pub(crate) fn zap_hits_monster(&mut self, monster: MonsterId, zapped: ObjectId) -> bool {
        let at = self.context.projectile_position;
        let m = self.monsters.get(monster);
        self.context.not_on_head = m.position != (Coord { x: at.x, y: at.y });
        let z = self.objects.get(zapped);
        let (kind, class, blessed) = (z.kind, z.class, z.blessed);
        // zap_command() tracks the wand being zapped through current_wand.
        let tracked = self.context.loop_state.current_wand == Some(zapped);
        let creature = Creature::Monster(monster);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let disguised_mimic = t.symbol == S_MIMIC
            && self.monsters.get(monster).appearance_kind() != APPEARANCE_NOTHING;
        let doubled =
            self.hero_extras.role.species == PM_KNIGHT && self.hero.special_items.quest_artifact;
        let mut out = ZapOutcome {
            wakes: true, // Most 'zaps' should wake monster.
            helpful: false,
            reveals: false,
            learns: false,
            stops: false,
        };
        match kind {
            WAN_STRIKING | SPE_FORCE_BOLT => {
                out.reveals = true;
                out.learns = self.display.vision.can_see_location(at.x, at.y);
                let what = if kind == WAN_STRIKING {
                    "wand"
                } else {
                    "spell"
                };
                if self.resists_magic(creature) {
                    // Match effect on player.
                    let m = self.monsters.get(monster);
                    let (x, y, kind) = (m.position.x, m.position.y, m.appearance_kind());
                    if disguised_mimic && kind != APPEARANCE_MONSTER {
                        self.reveal_mimic(monster);
                    }
                    self.shield_effect(x, y);
                    self.print_message("Boing!");
                } else if self.hero.swallowed
                    || self.rng.roll(20) < 10 + self.monster_armor_class(monster)
                {
                    if disguised_mimic {
                        self.reveal_mimic(monster);
                    }
                    let mut damage = self.rng.dice(2, 12);
                    if doubled {
                        damage *= 2;
                    }
                    if kind == SPE_FORCE_BOLT {
                        damage = self.spell_damage_with_bonus(damage);
                    }
                    self.report_missile(what, monster, "hit", exclamation(damage));
                    self.monster_resists(monster, class, damage, true);
                } else {
                    if !disguised_mimic {
                        self.report_missile(what, monster, "miss", ".");
                    }
                    out.learns = false;
                }
            }
            WAN_SLOW_MONSTER | SPE_SLOW_MONSTER => {
                if !self.monster_resists(monster, class, 0, false) {
                    if disguised_mimic {
                        self.reveal_mimic(monster);
                    }
                    self.monster_changes_speed(monster, -1, Some(zapped), false);
                    self.monsters.check_gear_next_turn(monster); // Might want speed boots.
                    if self.hero.is_engulfed_by(monster) && t.is_whirly() {
                        let name = self.monster_name(monster);
                        self.you(&format!("disrupt {name}!"));
                        self.print_message("A huge hole opens up...");
                        self.expel_hero(monster, true);
                    }
                }
            }
            WAN_SPEED_MONSTER => {
                if !self.monster_resists(monster, class, 0, false) {
                    if disguised_mimic {
                        self.reveal_mimic(monster);
                    }
                    self.monster_changes_speed(monster, 1, Some(zapped), false);
                    self.monsters.check_gear_next_turn(monster); // Might want speed boots.
                }
                // Wake but don't anger a peaceful target.
                out.helpful = true;
            }
            WAN_UNDEAD_TURNING | SPE_TURN_UNDEAD => {
                out.wakes = self.unturn_dead(Some(monster)) != 0;
                if t.is_undead() || self.monsters.get(monster).is_vampire_shapeshifter() {
                    out.reveals = true;
                    out.wakes = true;
                    let mut damage = self.rng.roll(8);
                    if doubled {
                        damage *= 2;
                    }
                    if kind == SPE_TURN_UNDEAD {
                        damage = self.spell_damage_with_bonus(damage);
                    }
                    self.context.action.bypasses = true; // For make_corpse().
                    if !self.monster_resists(monster, class, damage, false)
                        && !self.monsters.get(monster).is_dead()
                    {
                        self.monster_flees(monster, 0, false, true);
                    }
                }
            }
            WAN_POLYMORPH | SPE_POLYMORPH | POT_POLYMORPH => {
                out.learns = self.zap_polymorphs_monster(monster, kind, class);
            }
            WAN_CANCELLATION | SPE_CANCELLATION => {
                if disguised_mimic {
                    self.reveal_mimic(monster);
                }
                self.cancel_monster(monster, class, Some(true));
            }
            WAN_TELEPORTATION | SPE_TELEPORT_AWAY => {
                if disguised_mimic {
                    self.reveal_mimic(monster);
                }
                out.reveals = !self.hero_teleports_monster(monster, true);
                out.learns = self.can_spot_monster(monster);
            }
            WAN_MAKE_INVISIBLE => {
                let invisible = self.monsters.get(monster).invisible;
                let seen = self.can_see_monster(monster);
                if disguised_mimic {
                    self.reveal_mimic(monster);
                }
                // Format monster's name before altering its visibility.
                let name = self.monster_name_upper(monster);
                self.make_monster_invisible(monster, false);
                if !invisible && self.known_invisible(monster) {
                    self.print_message(&format!("{name} turns transparent!"));
                    out.reveals = true;
                    out.learns = true;
                } else if seen && !self.can_see_monster(monster) {
                    // Keep the immediate effects of make invisible and
                    // teleportation ambiguous.
                    self.print_message(&format!("{name} vanishes!"));
                }
            }
            WAN_LOCKING | SPE_WIZARD_LOCK => {
                if disguised_mimic && self.monsters.poses_with_lock(monster) {
                    self.report_mimic(monster, true);
                    self.reveal_mimic(monster);
                }
                out.wakes = self.holding_trap_closes(monster, &mut out.learns);
            }
            WAN_PROBING => {
                out.wakes = false;
                out.reveals = true;
                self.probing_shows_monster(monster);
                out.learns = true;
            }
            WAN_OPENING | SPE_KNOCK => {
                if disguised_mimic && self.monsters.poses_with_lock(monster) {
                    self.report_mimic(monster, true);
                    self.reveal_mimic(monster);
                }
                out.wakes = false; // Don't want immediate counterattack.
                self.zap_opens_monster(monster, kind, &mut out);
            }
            SPE_HEALING | SPE_EXTRA_HEALING => {
                self.zap_heals_monster(monster, kind, class, blessed, disguised_mimic, &mut out);
            }
            WAN_LIGHT => {
                // Broken wand.
                if self.flash_hits_monster(monster, zapped) {
                    out.learns = true;
                    out.reveals = true;
                }
            }
            WAN_SLEEP => {
                // Broken wand. Waking doesn't rouse victims of temporary sleep.
                out.reveals = true;
                let special = i32::from(self.objects.get(zapped).special);
                let turns = self.rng.dice(1 + special, 12);
                if self.put_monster_to_sleep(monster, turns, Some(WAND_CLASS)) {
                    self.sleeper_lets_go(monster);
                }
                if !self.hero.blind() {
                    out.learns = true;
                }
            }
            SPE_STONE_TO_FLESH => {
                let m = self.monsters.get(monster);
                let (x, y, species) = (m.position.x, m.position.y, m.species);
                let stone = match m.appearance_kind() {
                    APPEARANCE_FURNITURE => is_stone_furniture(m.appearance),
                    APPEARANCE_OBJECT => is_stone_object(m.appearance),
                    _ => false,
                };
                if t.symbol == S_GOLEM {
                    let name = self.monster_name_upper(monster);
                    // Turn stone golem into flesh golem.
                    let what = if species == PM_STONE_GOLEM
                        && self.change_shape(monster, Some(PM_FLESH_GOLEM), false, false)
                    {
                        "turns to flesh!"
                    } else if self.monsters.get(monster).species == PM_FLESH_GOLEM {
                        "seems fleshier..."
                    } else {
                        "looks rather fleshy for a moment."
                    };
                    if self.can_see_monster(monster) {
                        self.print_message(&format!("{name} {what}"));
                    }
                } else if t.symbol == S_MIMIC && stone {
                    // Waking it below reveals the mimic otherwise.
                    if self.display.vision.can_see_location(x, y) {
                        self.interface.set_message_location(x, y);
                        self.report_mimic(monster, false);
                        self.reveal_mimic(monster);
                    }
                } else {
                    out.wakes = false;
                }
            }
            SPE_DRAIN_LIFE => {
                if disguised_mimic {
                    self.reveal_mimic(monster);
                }
                let mut damage = self.monster_level_hit_points(creature);
                if doubled {
                    damage *= 2;
                }
                let damage = self.spell_damage_with_bonus(damage);
                if self.resists_level_drain(creature) {
                    self.shield_monster(monster);
                } else if !self.monster_resists(monster, class, damage, false)
                    && !self.monsters.get(monster).is_dead()
                {
                    let m = self.monsters.get_mut(monster);
                    m.hit_points -= damage;
                    m.max_hit_points -= damage;
                    // Die if already level 0, regardless of hit points.
                    if m.is_dead() || m.max_hit_points <= 0 || m.level < 1 {
                        self.hero_killed(monster);
                    } else {
                        m.level -= 1;
                        if self.can_see_monster(monster) {
                            let name = self.monster_name_upper(monster);
                            self.print_message(&format!("{name} suddenly seems weaker!"));
                        }
                    }
                }
            }
            WAN_NOTHING => out.wakes = false,
            _ => self.impossible(&format!("What an interesting effect ({})", kind.0)),
        }
        if out.wakes && !self.monsters.get(monster).is_dead() {
            self.wake_up(monster, !out.helpful);
            self.monster_responds(monster);
            if self.monsters.get(monster).is_shopkeeper && self.hero.shops[0] == 0 {
                self.shopkeeper_pursues(monster);
            }
        }
        // Angering a temple priest brings down his god's lightning, which
        // might have destroyed the wand.
        if tracked && self.context.loop_state.current_wand.is_none() {
            out.learns = false;
        }
        if out.reveals
            && !self.monsters.get(monster).is_dead()
            && self.display.vision.can_see_location(at.x, at.y)
            && !self.can_spot_monster(monster)
        {
            self.map_invisible(at.x, at.y);
        }
        // If effect was observable then discover the wand type.
        if out.learns {
            self.learn_wand(zapped);
        }
        out.stops
    }

    /// A wand, spell or potion of polymorph, `kind`, changes `monster`, if it
    /// doesn't resist; true if the hero sees that.
    /// C: zap.c:bhitm()
    fn zap_polymorphs_monster(
        &mut self,
        monster: MonsterId,
        kind: ObjectTypeId,
        class: i8,
    ) -> bool {
        let m = self.monsters.get(monster);
        let just_made = m.species == PM_LONG_WORM
            && m.extensions
                .as_ref()
                .is_some_and(|x| x.corpse_species != i32::from(NON_PM.0));
        if just_made {
            // It became a long worm by the current zap, and shouldn't be
            // affected if its tail is hit.
            return false;
        }
        if self.resists_magic(Creature::Monster(monster)) {
            // Magic resistance protects from polymorph traps, so make it
            // guard against involuntary polymorph attacks too.
            self.shield_monster(monster);
            return false;
        }
        if self.monster_resists(monster, class, 0, false) {
            return false;
        }
        let by_zap = kind != POT_POLYMORPH;
        let sees = |g: &Self| g.can_see_monster(monster) || g.hero.is_engulfed_by(monster);
        let tells = !self.hero.hallucination() && sees(self);
        let mut learns = false;
        // Dropped inventory won't be hit by this zap.
        if by_zap {
            let inventory = self.monsters.get(monster).inventory;
            for object in self.objects.object_chain(inventory) {
                self.objects.bypass_object(&mut self.context, object);
            }
        }
        // Natural shapechangers aren't affected by system shock.
        if self.monsters.get(monster).shapeshifter_species == NON_PM && self.rng.below(25) == 0 {
            if self.can_see_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} shudders!"));
                learns = true;
            }
            // No corpse after system shock.
            self.hero_kills_monster(monster, XKILL_GIVEMSG | XKILL_NOCORPSE);
        } else {
            let mut changed = self.change_shape(monster, None, tells, by_zap);
            if !changed {
                // Try reverting to original form.
                let own = self.monsters.get(monster).shapeshifter_species;
                changed = (LOW_PM.0..NUMMONS).contains(&own.0)
                    && self.change_shape(monster, Some(own), tells, by_zap);
            }
            if changed
                && tells
                && (self.can_spot_monster(monster) || self.hero.is_engulfed_by(monster))
            {
                learns = true;
            }
        }
        // Do this even if the change failed.
        let m = self.monsters.get_mut(monster);
        if !m.is_dead() && m.species == PM_LONG_WORM {
            m.extensions.get_or_insert_default().corpse_species = i32::from(PM_LONG_WORM.0);
            // The cleanup of bypassed objects also clears this.
            self.context.action.bypasses = true;
        }
        learns
    }

    /// Magic of opening `kind` frees `monster` from what holds it, or the hero
    /// from its hold, or knocks it back.
    /// C: zap.c:bhitm()
    fn zap_opens_monster(&mut self, monster: MonsterId, kind: ObjectTypeId, out: &mut ZapOutcome) {
        if self.hero.stuck_to == Some(monster) {
            // This releases hero from holder's grasp or holdee from hero's.
            self.release_hold();
            out.learns = true;
        } else if self.holding_trap_opens(monster, &mut out.learns)
            || self.falling_trap_opens(monster, &mut out.learns)
        {
            // It might now be on its way to another level.
        } else if kind == SPE_KNOCK {
            out.wakes = true;
            out.stops = true;
            let size = self.monsters.monster_type_of(&self.catalog, monster).size;
            let creature = Creature::Monster(monster);
            let seen = self.can_see_monster(monster);
            if size < MZ_HUMAN && !self.is_steadfast(creature) {
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} is knocked back!"));
                }
                let m = self.monsters.get(monster);
                let hero = self.hero.position;
                let (dx, dy) = (
                    i32::from(m.position.x - hero.x),
                    i32::from(m.position.y - hero.y),
                );
                let range = self.rng.roll(2);
                self.monster_hurtles(monster, dx, dy, range);
            } else if seen {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} doesn't budge."));
            }
            if !self.monsters.get(monster).is_dead() {
                let angry = !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .mindless();
                self.wake_up(monster, angry);
                self.abuse_pet(monster);
            }
        } else if let Some(saddle) = self.monsters.which_armor(&self.objects, monster, W_SADDLE) {
            let name = self.monster_name_upper(monster);
            let whose = crate::object::names::grammar::possessive(&name);
            let what = self.distant_name(saddle, Game::object_name);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if self.display.vision.can_see_location(x, y) {
                let what = if self.can_spot_monster(monster) {
                    format!("{whose} {what}")
                } else {
                    capitalized(an(&self.distant_name(saddle, Game::object_name)))
                };
                let surface = self.surface(x, y);
                self.print_message(&format!("{what} falls to the {surface}."));
            } else if self.can_spot_monster(monster) {
                self.print_message(&format!("{whose} {what} falls off."));
            }
            self.monster_drops(monster, saddle, false);
        }
    }

    /// A healing spell of `kind` helps `monster`.
    /// C: zap.c:bhitm()
    /// C: mon.c:mimic_hit_msg()
    fn zap_heals_monster(
        &mut self,
        monster: MonsterId,
        kind: ObjectTypeId,
        class: i8,
        skilled: bool,
        disguised_mimic: bool,
        out: &mut ZapOutcome,
    ) {
        let extra = kind == SPE_EXTRA_HEALING;
        let amount = self.rng.dice(6, if extra { 8 } else { 4 });
        out.reveals = true;
        let m = self.monsters.get(monster);
        if m.species == PM_PESTILENCE {
            // Pestilence will always resist; damage is half of (amount / 2).
            self.monster_resists(monster, class, amount / 2, true);
            return;
        }
        let missing = m.max_hit_points - m.hit_points;
        out.wakes = false; // Waking it makes the target angry.
        self.monsters.heal_monster(monster, amount, 0);
        let seen = self.can_see_monster(monster);
        // Plain healing must be blessed to cure blindness.
        if skilled || extra {
            self.cure_monster_blindness(monster, seen);
        }
        if seen {
            let m = self.monsters.get(monster);
            let (x, y, pose, appearance) = (
                m.position.x,
                m.position.y,
                m.appearance_kind(),
                m.appearance,
            );
            if !disguised_mimic {
                let name = self.monster_name_upper(monster);
                let much = if extra { " much" } else { "" };
                self.print_message(&format!("{name} looks{much} better."));
            } else if pose == APPEARANCE_OBJECT {
                if appearance == STRANGE_OBJECT.0 as u32 {
                    // It can do better now.
                    self.set_mimic_appearance(monster);
                    self.update_location(x, y);
                } else {
                    let what = self
                        .catalog
                        .simple_type_name(&self.hero_extras, ObjectTypeId(appearance as i16));
                    let what = self.catalog.the_upper(&mut self.program, &what);
                    let color = self.catalog.object_types.types[appearance as usize].color;
                    let color = crate::action::apply::OBJ_COLORS[color as usize];
                    self.print_monster_message(
                        Some(monster),
                        &format!("{what} seems a more vivid {color} than before."),
                    );
                }
            }
        }
        let healer = self.hero_extras.role.species == PM_HEALER;
        let m = self.monsters.get(monster);
        let (tame, peaceful) = (m.tameness != 0, m.peaceful);
        if tame && healer && missing > 0 {
            self.more_experienced(missing.min(amount), 0);
            self.check_new_experience_level();
        }
        if tame || peaceful {
            self.adjust_alignment(if healer {
                1
            } else {
                i32::from(self.hero.alignment.kind.signum())
            });
        }
    }

    /// `monster` is cancelled by something of `class`, unless it resists. `kills` tells who gets to kill a cancelled clay
    /// golem: the hero (true), a monster (false), or the caller (`None`).
    /// C: zap.c:cancel_monst()
    pub(crate) fn cancel_monster(
        &mut self,
        monster: MonsterId,
        class: i8,
        kills: Option<bool>,
    ) -> bool {
        if self.monster_resists(monster, class, 0, false) {
            return false;
        }
        self.monsters.get_mut(monster).cancelled = true;
        // Force shapeshifter into its base form or mimic to unhide.
        self.revert_to_natural_shape(monster);
        if self.monsters.get(monster).species == PM_CLAY_GOLEM {
            if self.can_see_monster(monster) {
                let whose = crate::object::names::grammar::possessive(&self.monster_name(monster));
                self.print_message(&format!("Some writing vanishes from {whose} head!"));
            }
            match kills {
                Some(true) => self.hero_killed(monster),
                Some(false) => self.monster_killed(monster, Some(""), i32::from(AD_SPEL.0)),
                None => {}
            }
        }
        true
    }

    /// Shows the hero what `monster` is like and carries.
    /// C: zap.c:probe_monster()
    pub(crate) fn probing_shows_monster(&mut self, monster: MonsterId) {
        self.report_monster_status(monster);
        if self.context.not_on_head {
            return; // Not for a long worm's tail.
        }
        let inventory = self.monsters.get(monster).inventory;
        let objects = self.objects.object_chain(inventory);
        if objects.is_empty() {
            let name = self.monster_name_never_it_upper(monster);
            let besides = if self.hero.is_engulfed_by(monster) {
                " besides you"
            } else {
                ""
            };
            self.print_message(&format!("{name} is not carrying anything{besides}."));
            return;
        }
        self.probing_shows_objects(&objects);
        self.show_monster_inventory(monster);
    }

    /// Probing shows what `objects` are, and that what holds things is known.
    /// C: zap.c:probe_objchain()
    pub(super) fn probing_shows_objects(&mut self, objects: &[ObjectId]) {
        for &object in objects {
            self.observe_object(object); // Treat as "seen".
            let kind = self.objects.get(object).kind;
            let quantum = self.objects.is_schroedingers_box(object);
            let o = self.objects.get_mut(object);
            if (LARGE_BOX..=BAG_OF_TRICKS).contains(&kind) || kind == STATUE {
                o.lock_known = true;
                if !quantum {
                    o.contents_known = true;
                }
            } else if kind == TIN || kind == EGG {
                o.known = true;
            }
        }
    }

    /// The line about `monster` that a stethoscope and probing show.
    /// C: insight.c:mstatusline()
    pub(in crate::action) fn report_monster_status(&mut self, monster: MonsterId) {
        let at = self.context.projectile_position;
        let m = self.monsters.get(monster).clone();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let mut info = String::new();
        let mut add = |yes: bool, what: &str| {
            if yes {
                info.push_str(", ");
                info.push_str(what);
            }
        };
        add(m.tameness != 0, "tame");
        if m.tameness != 0 && self.options.wizard_mode {
            let pet = m.extensions.as_ref().and_then(|x| x.pet.as_ref());
            let wants = pet
                .filter(|_| !m.is_minion)
                .map(|pet| format!("; hungry {}; apport {}", pet.hungry_time, pet.training));
            info.push_str(&format!(" ({}{})", m.tameness, wants.unwrap_or_default()));
        }
        let mut add = |yes: bool, what: &str| {
            if yes {
                info.push_str(", ");
                info.push_str(what);
            }
        };
        add(m.tameness == 0 && m.peaceful, "peaceful");
        if m.species == PM_LONG_WORM {
            // The head counts as a segment for the player.
            let count = self.monsters.count_worm_segments(&self.level, monster);
            if count == 0 {
                add(true, "single segment");
            } else {
                let which = self.monsters.worm_segment_at(&self.level, monster, at);
                let ordinal = nethack_data::support::util::ordinal_suffix(which);
                add(true, &format!("{which}{ordinal} of {} segments", count + 1));
            }
        }
        // Don't reveal the innate form.
        add(
            (LOW_PM.0..NUMMONS).contains(&m.shapeshifter_species.0)
                && m.species != m.shapeshifter_species,
            "shapechanger",
        );
        // Pets eating mimic corpses mimic while eating, so this comes first.
        add(m.eating_timeout != 0, "eating");
        if m.undetected
            || m.appearance_kind() != APPEARANCE_NOTHING
            || self.level.visible_region_at(at.x, at.y).is_some()
        {
            let how = HiddenDescription {
                prefix: true,
                article: true,
                other_monsters: true,
                region: true,
            };
            info.push_str(&self.describe_hidden_monster(monster, how));
        }
        let mut add = |yes: bool, what: &str| {
            if yes {
                info.push_str(", ");
                info.push_str(what);
            }
        };
        add(m.cancelled, "cancelled");
        add(m.confused, "confused");
        add(m.blinded_timeout != 0 || !m.can_see, "blind");
        add(m.stunned, "stunned");
        if m.sleeping {
            add(true, "asleep");
        } else if m.frozen_timeout != 0 || !m.can_move {
            add(true, "can't move");
        } else {
            // Arbitrary reason why it isn't moving.
            add(m.strategy.intersects(STRAT_WAITMASK), "meditating");
        }
        add(m.fleeing, "scared");
        add(m.trapped, "trapped");
        add(m.speed == MFAST, "fast");
        add(m.speed == MSLOW, "slow");
        add(m.invisible, "invisible");
        if self.hero.stuck_to == Some(monster) {
            let you_hold = self.creature_type(Creature::Hero).sticks();
            add(
                true,
                if self.hero.swallowed {
                    if t.digests() {
                        "digesting you"
                    } else if t.is_animal() && !t.enfolds() {
                        "swallowing you"
                    } else {
                        "engulfing you"
                    }
                } else if you_hold {
                    "held by you"
                } else {
                    "holding you"
                },
            );
        }
        if self.hero.steed == Some(monster) {
            add(true, "carrying you");
            if self.hero.has_property(WOUNDED_LEGS) {
                // Both apply to steed instead of hero when mounted.
                let legs = self.hero.properties[WOUNDED_LEGS].extrinsic & (W_RINGL | W_RINGR);
                let leg = self.monsters.monster_body_part(
                    &self.catalog,
                    monster,
                    crate::monster::body_parts::LEG,
                );
                let leg = if legs == W_RINGL | W_RINGR {
                    crate::object::names::grammar::plural(leg)
                } else {
                    leg.to_owned()
                };
                add(true, &format!("injured {leg}"));
            }
        }
        add(m.leashed, "leashed");
        // Avoid "Status of the invisible newt ..., invisible", and use
        // "saddled" even if it has a name.
        let name = self.monster_name_with(
            monster,
            crate::monster::names::Article::Your,
            None,
            crate::monster::names::SUPPRESS_IT | crate::monster::names::SUPPRESS_INVISIBLE,
            false,
        );
        let alignment = crate::hero::role::alignment_text(self.catalog.alignment_type_of(&m));
        let size = size_name(t.size);
        let armor_class = self.monster_armor_class(monster);
        self.print_message(&format!(
            "Status of {name} ({alignment}, {size}):  Level {}  HP {}({})  AC {armor_class}{info}.",
            m.level, m.hit_points, m.max_hit_points
        ));
    }

    /// What hidden `monster` hides as or where, and the gas cloud it is in.
    /// C: pager.c:mhidden_description()
    pub(crate) fn describe_hidden_monster(
        &mut self,
        monster: MonsterId,
        how: HiddenDescription,
    ) -> String {
        let m = self.monsters.get(monster).clone();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let (x, y) = (m.position.x, m.position.y);
        // The remembered glyph, not what is shown, which is the monster.
        let glyph = if self.level.hero_memory {
            self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph
        } else {
            self.glyph_at(x, y)
        };
        let mut text = String::new();
        match m.appearance_kind() {
            kind @ (APPEARANCE_FURNITURE | APPEARANCE_OBJECT) => {
                if how.prefix {
                    text.push_str(", mimicking ");
                }
                if kind == APPEARANCE_FURNITURE {
                    let what = nethack_data::tables::DEFSYMS[m.appearance as usize]
                        .explanation
                        .unwrap_or_default();
                    if how.article {
                        text.push_str(&an(what));
                    } else {
                        text.push_str(what);
                    }
                } else {
                    text.push_str(&self.shown_object_name(Coord { x, y }, glyph, how.article));
                }
            }
            APPEARANCE_MONSTER => {
                if how.other_monsters {
                    let shown = &self.catalog.monster_types[m.appearance as usize];
                    let name = crate::monster::names::species_name(shown, m.female);
                    if how.prefix {
                        text.push_str(", masquerading as ");
                        text.push_str(&an(name));
                    } else {
                        text.push_str(name);
                    }
                }
            }
            _ if m.undetected => {
                text.push_str(", hiding");
                if t.hides_under() {
                    text.push_str(" under ");
                    text.push_str(&self.shown_object_name(Coord { x, y }, glyph, how.article));
                } else if t.is_hider() {
                    let place = if t.ceiling_hider() {
                        "ceiling"
                    } else {
                        self.surface(x, y) // Trapper.
                    };
                    text.push_str(&format!(" on the {place}"));
                } else if t.symbol == S_EEL && self.is_pool(x, y) {
                    text.push_str(" in murky water");
                }
            }
            _ => {}
        }
        if let Some(region) = self.level.visible_region_at(x, y) {
            // At present, the hero must be next to the monster.
            let r = self.hero.xray_range.max(1);
            if how.region || self.hero.distance_to(x, y) <= r * (r + 1) {
                let poison =
                    self.level.regions[region].glyph == crate::dungeon::region::GLYPH_POISONCLOUD;
                let gas = if poison { "poison gas" } else { "vapor" };
                text.push_str(&format!(", in a cloud of {gas}"));
            }
        }
        text
    }

    /// The hero is freed from the monster that holds or has swallowed them, or
    /// releases the one they hold.
    /// C: zap.c:release_hold()
    pub(in crate::action) fn release_hold(&mut self) {
        let Some(monster) = self.hero.stuck_to else {
            self.impossible("release_hold when not held?");
            return;
        };
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.hero.swallowed {
            if t.digests() {
                if self.hero.blind() {
                    self.you_feel("a sudden rush of air!");
                } else {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} opens its mouth!"));
                }
            }
            self.expel_hero(monster, true);
        } else if self.creature_type(Creature::Hero).sticks() {
            self.hero.set_stuck_to(&mut self.display, None);
            let name = self.monster_name(monster);
            self.you(&format!("release {name}."));
        } else {
            // Held but not swallowed.
            self.unstick_monster(monster);
            let name = self.monster_name(monster);
            let how = if t.has_no_hands() {
                format!("by {name}")
            } else {
                format!(
                    "from {} grasp",
                    crate::object::names::grammar::possessive(&name)
                )
            };
            self.you(&format!("are released {how}."));
        }
    }

    /// A bear trap or web opens for `monster`, if it is in one; sets `noticed`
    /// if the hero notices.
    /// C: trap.c:openholdingtrap(), for a monster
    pub(in crate::action) fn holding_trap_opens(
        &mut self,
        monster: MonsterId,
        noticed: &mut bool,
    ) -> bool {
        if self.hero.steed == Some(monster) {
            let opens = self.holding_trap_frees_hero();
            *noticed |= opens;
            return opens;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let Some(trap) = self.level.trap_at(Coord { x, y }) else {
            return false;
        };
        let t = &self.level.traps[trap];
        let (kind, seen, own) = (t.kind, t.seen, t.made_by_hero);
        if !matches!(i32::from(kind), BEAR_TRAP | WEB) {
            return false;
        }
        let what = self.trap_name(kind, false);
        if !self.monsters.get(monster).trapped {
            return false;
        }
        let what = match (seen, own) {
            (true, true) => format!("your {what}"),
            (true, false) => format!("the {what}"),
            _ if what.starts_with(['a', 'e', 'i', 'o', 'u']) => format!("an {what}"),
            _ => format!("a {what}"),
        };
        self.monsters.get_mut(monster).trapped = false;
        if self.can_spot_monster(monster) {
            *noticed = true;
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} is released from {what}."));
        } else if self.display.vision.can_see_location(x, y) && seen {
            *noticed = true;
            self.print_message(&if i32::from(kind) == WEB {
                format!("Something is released from {what}.")
            } else {
                format!("{} opens.", capitalized(what))
            });
        }
        // Might pacify monster if adjacent.
        if self.rng.below(2) != 0 && self.hero.distance_to(x, y) <= 2 {
            self.reward_untrapping(trap, monster);
        }
        true
    }

    /// `monster`, freed from `trap` by the hero, may be grateful.
    /// C: trap.c:reward_untrap()
    pub(in crate::action) fn reward_untrapping(&mut self, trap: usize, monster: MonsterId) {
        if self.level.traps[trap].made_by_hero {
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let luck = self.luck();
        if self.rng.luck_adjusted(10, luck) < 8 {
            let m = self.monsters.get(monster);
            let unique = t.generation_flags.intersects(G_UNIQ);
            if !m.peaceful
                && !m.is_helpless()
                && m.frozen_timeout == 0
                && !t.mindless()
                && !unique
                && t.symbol != S_HUMAN
            {
                self.monsters.get_mut(monster).peaceful = true;
                self.set_malign(monster);
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} is grateful."));
            }
        }
        // Helping someone out of a trap is a nice thing to do. A lawful may
        // be rewarded, but not too often.
        if self.rng.below(3) == 0
            && self.rng.luck_adjusted(8, luck) == 0
            && self.hero.alignment.kind == 1
        {
            self.adjust_alignment(1);
            self.you_feel("that you did the right thing.");
        }
    }

    /// The hole, trap door or pit where `monster` is takes it, which makes it
    /// angry; here only a trap door, or the one a falling rock comes from.
    /// C: trap.c:openfallingtrap(), for a monster
    pub(in crate::action) fn falling_trap_opens(
        &mut self,
        monster: MonsterId,
        noticed: &mut bool,
    ) -> bool {
        if self.hero.steed == Some(monster) {
            return self.falling_trap_opens_under_hero(true, noticed);
        }
        self.trap_springs(monster, [TRAPDOOR, ROCKTRAP], true, noticed)
    }

    /// A bear trap or web closes around `monster`.
    /// C: trap.c:closeholdingtrap(), for a monster
    fn holding_trap_closes(&mut self, monster: MonsterId, noticed: &mut bool) -> bool {
        if self.hero.steed == Some(monster) {
            return self.holding_trap_closes_on_hero(noticed);
        }
        self.trap_springs(monster, [BEAR_TRAP, WEB], false, noticed)
    }

    /// The trap where `monster` is goes off if it is one of `kinds`.
    fn trap_springs(
        &mut self,
        monster: MonsterId,
        kinds: [i32; 2],
        wakes: bool,
        noticed: &mut bool,
    ) -> bool {
        let m = self.monsters.get(monster);
        let at = m.position;
        let trapped = m.trapped;
        let Some(trap) = self.level.trap_at(at) else {
            return false;
        };
        if !kinds.contains(&i32::from(self.level.traps[trap].kind)) || trapped {
            return false;
        }
        // The hero notices if they see the trap close, tremble or whatever,
        // or sense the monster who becomes trapped.
        *noticed =
            self.display.vision.can_see_location(at.x, at.y) || self.can_spot_monster(monster);
        if wakes {
            self.wake_up(monster, true);
        }
        self.trigger_monster_trap(monster, FORCETRAP) != TrapResult::Finished
    }

    /// The hero sends `monster` elsewhere on the level, with messages if
    /// `verbosely`; false if it stays.
    /// C: teleport.c:u_teleport_mon()
    pub(crate) fn hero_teleports_monster(&mut self, monster: MonsterId, verbosely: bool) -> bool {
        let m = self.monsters.get(monster);
        let (x, y, is_priest) = (m.position.x, m.position.y, m.is_priest);
        let temple = Some(crate::dungeon::level::RoomKind::Temple);
        if self.level.stasis_until >= self.clock.moves {
            if verbosely {
                let name = self.monster_name(monster);
                self.print_message(&format!(
                    "A mysterious force prevents you teleporting {name}!"
                ));
            }
            return false;
        }
        if is_priest && !self.level.in_rooms(x, y, temple).is_empty() {
            if verbosely {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} resists your magic!"));
            }
            return false;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.hero.is_engulfed_by(monster) && self.no_teleport_level(monster) {
            if verbosely {
                let name = self.monster_name(monster);
                self.you(&format!("are no longer inside {name}!"));
            }
            self.unstick_monster(monster);
            if !self.relocate_monster_with(monster, RLOC_MSG) {
                self.monster_into_limbo(monster);
            }
            return true;
        }
        if (t.is_rider() || t.control_teleport()) && self.rng.below(13) != 0 {
            let hero = self.hero.position;
            if let Some(at) = self.nearby_position(hero, Species(t.index as i16)) {
                self.relocate_monster_to(monster, at);
                return true;
            }
        }
        self.relocate_monster_with(monster, RLOC_MSG)
    }

    /// The flash of `source`, a camera or wand of light, hits `monster`; true
    /// if the hero notices.
    /// C: uhitm.c:flash_hits_mon()
    pub(in crate::action) fn flash_hits_monster(
        &mut self,
        monster: MonsterId,
        source: ObjectId,
    ) -> bool {
        if self.context.not_on_head {
            return false;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let seen = self.can_see_monster(monster);
        let mut noticed = false;
        let mut told = false;
        if m.appearance_kind() != APPEARANCE_NOTHING {
            let glyph = self.glyph_at(x, y);
            let how = HiddenDescription {
                other_monsters: true,
                ..Default::default()
            };
            let what = self.describe_hidden_monster(monster, how);
            self.wake_up(monster, false);
            // If glyph has changed then hero saw something happen.
            if self.glyph_at(x, y) != glyph {
                let tame = self.monsters.get(monster).tameness != 0;
                let (article, end) = if tame {
                    (crate::monster::names::Article::Your, '.')
                } else {
                    (crate::monster::names::Article::A, '!')
                };
                let name = self.monster_name_with(
                    monster,
                    article,
                    None,
                    crate::monster::names::NameSuppression::empty(),
                    false,
                );
                self.print_message(&format!("That {what} is really {name}{end}"));
                noticed = true;
            }
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let creature = Creature::Monster(monster);
        if self.monsters.get(monster).sleeping && t.has_eyes() {
            self.monsters.get_mut(monster).sleeping = false;
            if seen {
                let name = self.monster_name(monster);
                self.print_message_the(&format!("flash awakens {name}."));
                noticed = true;
            }
        } else if t.symbol != S_LIGHT {
            if !self.resists_blinding(creature) {
                let s = self.objects.get(source);
                let (kind, special) = (s.kind, i32::from(s.special));
                let distance =
                    nethack_data::support::util::distance_squared(s.position, Coord { x, y });
                if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} is blinded by the flash!"));
                    noticed = true;
                }
                if Species(t.index as i16) == PM_GREMLIN {
                    // Rule #1: Keep them out of the light.
                    let damage = if kind == WAN_LIGHT {
                        self.rng.dice(1 + special, 4)
                    } else {
                        let hit_points = self.monsters.get(monster).hit_points;
                        self.rng.roll(hit_points.min(4))
                    };
                    self.light_burns_gremlin(monster, damage);
                }
                if !self.monsters.get(monster).is_dead() {
                    if !self.context.action.monster_moving {
                        self.make_monster_angry(monster, true);
                    }
                    if distance < 9
                        && !self.monsters.get(monster).is_shopkeeper
                        && self.rng.below(4) != 0
                    {
                        let turns = if self.rng.below(4) != 0 {
                            self.rng.roll(100)
                        } else {
                            0
                        };
                        self.monster_flees(monster, turns, false, true);
                    }
                    let blinded = if distance < 3 {
                        0
                    } else {
                        self.rng.roll(1 + 50 / distance)
                    };
                    let m = self.monsters.get_mut(monster);
                    m.can_see = false;
                    m.blinded_timeout = blinded as _;
                }
            } else if seen {
                if self.resists_blinding_by_artifact(creature) {
                    self.shield_effect(x, y);
                }
                if self.flags.verbose {
                    let lit = self.level.cell(Coord { x, y }).is_ok_and(|c| c.lit);
                    if lit {
                        let name = self.monster_name(monster);
                        self.print_message(&format!("The flash of light shines on {name}."));
                    } else {
                        let name = self.monster_name_upper(monster);
                        self.print_message(&format!("{name} is illuminated."));
                    }
                    told = true;
                }
            }
        }
        let lit = self.level.cell(Coord { x, y }).is_ok_and(|c| c.lit);
        if (noticed || told) && !lit {
            let messages = self.interface.windows.message;
            self.window.display_window(messages, true);
        }
        noticed && !told
    }

    /// Light does `damage` to gremlin `monster`.
    /// C: uhitm.c:light_hits_gremlin()
    pub(in crate::action) fn light_burns_gremlin(&mut self, monster: MonsterId, damage: i32) {
        let m = self.monsters.get(monster);
        let (x, y, hit_points) = (m.position.x, m.position.y, m.hit_points);
        if !self.hero.deaf() && self.hero.distance_to(x, y) <= 90 {
            // Its cry can be heard somewhat farther than the waking radius.
            let how = if damage > hit_points / 2 {
                "wails in agony"
            } else {
                "cries out in pain"
            };
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} {how}!"));
        } else if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} recoils from the light!"));
        }
        self.monsters.get_mut(monster).hit_points -= damage;
        self.wake_monsters_near(x, y, 30);
        if self.monsters.get(monster).is_dead() {
            if self.context.action.monster_moving {
                self.monster_killed(monster, None, i32::from(AD_BLND.0));
            } else {
                self.hero_killed(monster);
            }
        } else if self.display.vision.can_see_location(x, y) && !self.can_spot_monster(monster) {
            self.map_invisible(x, y);
        }
    }
}

impl MonsterStore {
    /// `monster` is a mimic that poses as a box or door, which have locks.
    /// C macro: zap.c:box_or_door()
    fn poses_with_lock(&self, monster: MonsterId) -> bool {
        let m = self.get(monster);
        match m.appearance_kind() {
            APPEARANCE_OBJECT => [CHEST, LARGE_BOX].contains(&ObjectTypeId(m.appearance as i16)),
            APPEARANCE_FURNITURE => (S_vodoor..=S_hcdoor).contains(&m.appearance),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's size_str() in insight.c: the six sizes by name.
    #[test]
    fn monster_sizes_have_names() {
        for (size, name) in [
            (MZ_TINY, "tiny"),
            (MZ_SMALL, "small"),
            (MZ_MEDIUM, "medium"),
            (MZ_LARGE, "large"),
            (MZ_HUGE, "huge"),
            (MZ_GIGANTIC, "gigantic"),
        ] {
            assert_eq!(size_name(size), name, "{size}");
        }
    }

    /// C's stone_furniture_type() in mkobj.c: stairs, branch stairs, altars,
    /// thrones, sinks and walls are stone; doors, ladders, fountains, trees
    /// and the rest are not.
    #[test]
    fn stairs_altars_thrones_sinks_and_walls_are_stone() {
        for (symbol, stone) in [
            (S_upstair, true),
            (S_dnstair, true),
            (S_brupstair, true),
            (S_brdnstair, true),
            (S_altar, true),
            (S_throne, true),
            (S_sink, true),
            (S_vwall, true),
            (S_hwall, true),
            (S_crwall, true),
            (S_trwall, true),
            (S_stone, false),
            (S_ndoor, false),
            (S_vcdoor, false),
            (S_upladder, false),
            (S_fountain, false),
            (S_grave, false),
            (S_tree, false),
            (S_room, false),
        ] {
            assert_eq!(is_stone_furniture(symbol), stone, "{symbol}");
        }
    }

    /// C's stone_object_type() in mkobj.c: only boulders, statues and
    /// figurines count, not rocks or gray stones.
    #[test]
    fn boulders_statues_and_figurines_are_stone_objects() {
        for (kind, stone) in [
            (BOULDER, true),
            (STATUE, true),
            (FIGURINE, true),
            (ROCK, false),
            (LUCKSTONE, false),
            (DAGGER, false),
        ] {
            assert_eq!(is_stone_object(kind.0 as u32), stone, "{kind:?}");
        }
    }
}

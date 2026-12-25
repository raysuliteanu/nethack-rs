// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mon.c, quest.c, exper.c and trap.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright 1991, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2007.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! How monsters die (`mon.c`): life saving, vampires rising again, corpses,
//! stoning, and what killing one means for the hero.
//!
//! C: mon.c

use crate::display::Display;
use crate::dungeon::level::ROWNO;
use crate::dungeon::level::{D_NODOOR, D_TRAPPED, Level};
use crate::game::Hero;
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Clock, Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::names::{
    AUGMENT_IT, Article, NameSuppression, SUPPRESS_HALLUCINATION, SUPPRESS_INVISIBLE, SUPPRESS_IT,
    SUPPRESS_NAME, SUPPRESS_SADDLE, species_name,
};
use crate::monster::traits::Creature;
use crate::object::names::grammar::possessive;
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// How the hero kills a monster: bits for [`Game::hero_kills_monster`].
/// C: XKILL_GIVEMSG
pub(crate) const XKILL_GIVEMSG: u32 = 0;
pub(crate) const XKILL_NOMSG: u32 = 1;
pub(crate) const XKILL_NOCORPSE: u32 = 2;
pub(crate) const XKILL_NOCONDUCT: u32 = 4;

/// The age when a corpse becomes tainted.
/// C: TAINT_AGE
const TAINT_AGE: i64 = 100;

/// What killing monsters keeps in C globals for the length of a call.
#[derive(Clone, Debug, Default)]
pub(crate) struct DeathState {
    /// The victim leaves no body: digested, disintegrated or burnt up.
    /// C: gd.disintegested
    pub(crate) body_destroyed: bool,
    /// The victim is being turned to stone.
    /// C: gs.stoned
    pub(crate) stoned: bool,
    /// The hero was told that a vampire rose again.
    /// C: gv.vamp_rise_msg
    pub(crate) vampire_rise_message: bool,
    /// The monster that swallowed an exploding one.
    /// C: gm.mswallower
    pub(crate) swallower: Option<Creature>,
}

impl Game {
    /// Whether monsters of type `species` leave no corpse on this level.
    /// C macro: mon.c:LEVEL_SPECIFIC_NOCORPSE()
    fn level_prevents_corpse(&mut self, species: Species) -> bool {
        self.topology.is_named(self.hero.level, "rogue")
            || !self.level.death_drops
            || (self.level.graveyard
                && self.catalog.monster_types[species.index()].is_undead()
                && self.rng.below(3) != 0)
    }

    /// Whether a corpse of monster `monster` remembers whose it is.
    /// C macro: mon.c:KEEPTRAITS()
    fn corpse_keeps_traits(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let t = &self.catalog.monster_types[m.species.index()];
        m.is_shopkeeper
            || m.tameness != 0
            || t.unique_corpse_statue()
            || t.is_reviver()
            // Normally quest leader will be unique, but he or she might have
            // been polymorphed.
            || m.id == self.hero_extras.quest_status.leader_id
            // Special cancellation handling for these.
            || t.has_damage_type(AD_SEDU)
            || t.has_damage_type(AD_SSEX)
    }

    /// Makes `count` objects of the type `kind` picks, where `monster` died.
    fn make_remains(
        &mut self,
        x: i16,
        y: i16,
        count: i32,
        mut kind: impl FnMut(&mut Game) -> ObjectTypeId,
    ) -> Option<ObjectId> {
        let mut last = None;
        for _ in 0..count {
            let object_type = kind(self);
            last = Some(self.make_object_at(object_type, x, y, true, false));
        }
        last
    }

    /// Makes the corpse of dead monster `monster`, or what it leaves in its
    /// place, with `CORPSTAT_*` flags.
    /// C: mon.c:make_corpse()
    fn make_monster_corpse(&mut self, monster: MonsterId, flags: i8) -> Option<ObjectId> {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        let buried = flags & CORPSTAT_BURIED != 0;
        let mut flags = flags;
        if m.female {
            flags |= CORPSTAT_FEMALE;
        } else if !t.is_neuter() {
            flags |= CORPSTAT_MALE;
        }
        let mut object = None;
        let mut ordinary = false;
        match species {
            _ if (PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&species) => {
                // Make dragon scales. This assumes that the order of the
                // dragons is the same as the order of the scales.
                if self.rng.below(if m.revived { 20 } else { 3 }) == 0 {
                    let scales =
                        ObjectTypeId(GRAY_DRAGON_SCALES.0 + (species.0 - PM_GRAY_DRAGON.0));
                    let made = self.make_object_at(scales, x, y, false, false);
                    let o = self.objects.get_mut(made);
                    o.special = 0;
                    o.cursed = false;
                    o.blessed = false;
                    object = Some(made);
                }
                ordinary = true;
            }
            PM_WHITE_UNICORN | PM_GRAY_UNICORN | PM_BLACK_UNICORN => {
                if m.revived && self.rng.below(2) != 0 {
                    if self.can_see_monster(monster) {
                        let name = possessive(&self.monster_name_upper(monster));
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} recently regrown horn crumbles to dust."),
                        );
                    }
                } else {
                    let horn = self.make_object_at(UNICORN_HORN, x, y, true, false);
                    if m.revived {
                        // C `degraded_horn`, which shares `lock_broken`.
                        self.objects.get_mut(horn).lock_broken = true;
                    }
                    object = Some(horn);
                }
                ordinary = true;
            }
            PM_LONG_WORM => {
                self.make_object_at(WORM_TOOTH, x, y, true, false);
                ordinary = true;
            }
            PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_KOBOLD_MUMMY | PM_DWARF_MUMMY | PM_GNOME_MUMMY
            | PM_ORC_MUMMY | PM_ELF_MUMMY | PM_HUMAN_MUMMY | PM_GIANT_MUMMY | PM_ETTIN_MUMMY
            | PM_KOBOLD_ZOMBIE | PM_DWARF_ZOMBIE | PM_GNOME_ZOMBIE | PM_ORC_ZOMBIE
            | PM_ELF_ZOMBIE | PM_HUMAN_ZOMBIE | PM_GIANT_ZOMBIE | PM_ETTIN_ZOMBIE => {
                // The undead leave an old corpse of what they were.
                let living =
                    Species(crate::object::creation::undead_to_corpse(i32::from(species.0)) as i16);
                flags |= CORPSTAT_INIT;
                let corpse = self.make_corpse_of(monster, true, living, x, y, flags);
                self.objects.get_mut(corpse).age -= TAINT_AGE + 1;
                object = Some(corpse);
            }
            PM_IRON_GOLEM => {
                let count = self.rng.dice(2, 6);
                object = self.make_remains(x, y, count, |_| IRON_CHAIN);
                self.monsters.remove_monster_given_name(monster);
            }
            PM_GLASS_GOLEM => {
                let count = self.rng.dice(2, 4);
                object = self.make_remains(x, y, count, |g| {
                    ObjectTypeId(
                        FIRST_GLASS_GEM.0
                            + g.rng
                                .below(i32::from(LAST_GLASS_GEM.0 - FIRST_GLASS_GEM.0 + 1))
                                as i16,
                    )
                });
                self.monsters.remove_monster_given_name(monster);
            }
            PM_CLAY_GOLEM => {
                let rocks = self.make_object_at(ROCK, x, y, false, false);
                let quantity = i64::from(self.rng.below(20) + 50);
                self.objects.get_mut(rocks).quantity = quantity;
                let weight = self.objects.weight(&self.catalog, rocks) as u32;
                self.objects.get_mut(rocks).weight = weight;
                object = Some(rocks);
                self.monsters.remove_monster_given_name(monster);
            }
            PM_STONE_GOLEM => {
                flags &= !CORPSTAT_INIT;
                object = Some(self.make_corpse_or_statue(STATUE, Some(species), x, y, flags));
            }
            PM_WOOD_GOLEM => {
                let count = self.rng.dice(2, 4);
                object = self.make_remains(x, y, count, |g| {
                    if g.rng.below(2) != 0 {
                        QUARTERSTAFF
                    } else if g.rng.below(3) != 0 {
                        SMALL_SHIELD
                    } else if g.rng.below(3) != 0 {
                        CLUB
                    } else if g.rng.below(3) != 0 {
                        ELVEN_SPEAR
                    } else {
                        BOOMERANG
                    }
                });
                self.monsters.remove_monster_given_name(monster);
            }
            PM_ROPE_GOLEM => {
                let count = self.rng.below(3);
                object = self.make_remains(x, y, count, |g| {
                    if g.rng.below(2) != 0 {
                        LEASH
                    } else if g.rng.below(3) != 0 {
                        BULLWHIP
                    } else {
                        GRAPPLING_HOOK
                    }
                });
                self.monsters.remove_monster_given_name(monster);
            }
            PM_LEATHER_GOLEM => {
                let count = self.rng.dice(2, 4);
                object = self.make_remains(x, y, count, |g| {
                    if g.rng.below(4) != 0 {
                        LEATHER_ARMOR
                    } else if g.rng.below(3) != 0 {
                        LEATHER_CLOAK
                    } else {
                        SADDLE
                    }
                });
                self.monsters.remove_monster_given_name(monster);
            }
            PM_GOLD_GOLEM => {
                // Good luck gives more coins.
                let luck = self.luck();
                let amount = i64::from(200 - self.rng.luck_adjusted(101, luck));
                object = Some(self.make_gold(amount, x, y));
                self.monsters.remove_monster_given_name(monster);
            }
            PM_PAPER_GOLEM => {
                let count = self.rng.roll(4);
                object = self.make_remains(x, y, count, |_| SCR_BLANK_PAPER);
                self.monsters.remove_monster_given_name(monster);
            }
            PM_GRAY_OOZE | PM_BROWN_PUDDING | PM_GREEN_SLIME | PM_BLACK_PUDDING => {
                // Expired puddings will congeal into a large blob, merging
                // with any like it nearby.
                let kind = ObjectTypeId(GLOB_OF_BLACK_PUDDING.0 - (PM_BLACK_PUDDING.0 - species.0));

                let glob = self.make_object_at(kind, x, y, true, false);
                let glob = self.merge_globs_nearby(glob);
                self.monsters.remove_monster_given_name(monster);
                self.update_location(x, y);
                return Some(glob);
            }
            _ => ordinary = true,
        }
        if ordinary {
            if self.catalog.monster_vitals[species.index()]
                .flags
                .intersects(STATUS_NO_CORPSE)
            {
                return None;
            }
            flags |= CORPSTAT_INIT;
            let keeps_traits = self.corpse_keeps_traits(monster);
            let corpse = self.make_corpse_of(monster, keeps_traits, species, x, y, flags);
            if buried {
                let gone = self.bury_an_object(corpse);
                self.update_location(x, y);
                return (!gone).then_some(corpse);
            }
            object = Some(corpse);
        }
        // All special cases should precede the G_NOCORPSE check.
        let mut object = object?;
        // If polymorph or undead turning has killed this monster, prevent
        // the same attack beam from hitting its corpse.
        if self.context.action.bypasses {
            self.objects.bypass_object(&mut self.context, object);
        }
        if let Some(name) = self.monsters.monster_given_name(monster).map(str::to_owned) {
            object = self.name_object(object, &name, u32::from(ONAME_NO_FLAGS as u16));
        }
        // Avoid "It was hidden under a green mold corpse!" during Blind
        // combat.
        if self.hero.blind() && !self.senses_monster(monster) {
            self.objects.clear_description_known(&self.catalog, object);
        }
        let object = self.stack_object(object);
        self.update_location(x, y);
        if let Some(o) = self
            .objects
            .contains(object)
            .then(|| self.objects.get(object))
        {
            // Might be different from (x, y) for a pile that merged.
            let (object_x, object_y) = (o.position.x, o.position.y);
            if (object_x, object_y) != (x, y) {
                self.update_location(object_x, object_y);
            }
        }
        Some(object)
    }

    /// The worn amulet that would save monster `monster`'s life.
    /// C: mon.c:mlifesaver()
    pub(crate) fn monster_life_saver(&self, monster: MonsterId) -> Option<ObjectId> {
        let m = self.monsters.get(monster);
        if self.catalog.monster_types[m.species.index()].nonliving() && !m.is_vampire_shapeshifter()
        {
            return None;
        }
        self.monsters
            .which_armor(&self.objects, monster, W_AMUL)
            .filter(|&a| self.objects.get(a).kind == AMULET_OF_LIFE_SAVING)
    }

    /// An amulet of life saving may bring dead monster `monster` back.
    /// C: mon.c:lifesaved_monster()
    fn save_monster_life(&mut self, monster: MonsterId) {
        let Some(amulet) = self.monster_life_saver(monster) else {
            return;
        };
        let m = self.monsters.get(monster);
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        // Not canseemon; amulets are on the head, so you don't want to show
        // this for a long worm with only a tail visible.
        if self.display.vision.can_see_location(x, y) {
            self.print_message("But wait...");
            let name = possessive(&self.monster_name_upper(monster));
            self.print_message(&format!("{name} medallion begins to glow!"));
            self.make_known(AMULET_OF_LIFE_SAVING);
            // The amulet is visible, but the monster might not be.
            if self.can_see_monster(monster) {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                let how = if t.has_attack_type(AT_EXPL) || t.has_attack_type(AT_BOOM) {
                    "reconstitutes!"
                } else {
                    "looks much better!"
                };
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} {how}"));
            }
            self.print_message_the("medallion crumbles to dust!");
        }
        self.monster_uses_up(monster, amulet);
        // The amulet is gone; it may want another.
        self.monsters.check_gear_next_turn(monster);
        let survives = !self.catalog.monster_vitals[species.index()]
            .flags
            .intersects(G_GENOD);
        let m = self.monsters.get_mut(monster);
        m.can_move = true;
        m.frozen_timeout = 0;
        if m.tameness != 0 && !m.is_minion {
            self.make_pet_wary(monster, !survives);
        }
        self.monsters.restore_monster_hit_points(monster, 10);
        if !survives {
            // Genocided monster can't be life-saved.
            if self.display.vision.can_see_location(x, y) {
                let name = self.monster_name(monster);
                self.print_message(&format!("Unfortunately, {name} is still genocided..."));
            }
            self.monsters.get_mut(monster).hit_points = 0;
        }
    }

    /// A vampire killed in another shape rises in its own; true if it does.
    /// C: mon.c:vamprises()
    fn vampire_rises(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let own_species = m.shapeshifter_species;
        let (x, y) = (m.position.x, m.position.y);
        if own_species < LOW_PM
            || own_species == m.species
            || self.catalog.monster_vitals[own_species.index()]
                .flags
                .intersects(G_GENOD)
        {
            return false;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // This only happens if shapeshifted.
        let insubstantial = t.noncorporeal() || t.amorphous();
        let special_death = self.context.death_state.body_destroyed || insubstantial;
        let adjective = (!(t.nonliving() || insubstantial)).then_some("seemingly dead");
        let unaware = self.hero.unaware(&self.context);
        // Construct a format string before transformation; "is/are" not
        // needed.
        let name = self.monster_name_with(
            monster,
            Article::The,
            adjective,
            SUPPRESS_INVISIBLE | AUGMENT_IT,
            false,
        );
        let action = format!(
            "{}{name} {}{} and rises as",
            if unaware { "you dream that " } else { "" },
            if unaware { "" } else { "suddenly " },
            if special_death {
                "reconstitutes"
            } else {
                "transforms"
            },
        );
        self.monsters.restore_monster_hit_points(monster, 10);
        // This can happen if previously a fog cloud.
        if self.hero.stuck_to == Some(monster) {
            if self.hero.swallowed {
                self.expel_hero(monster, false);
            } else {
                self.release_held_monster();
            }
        }
        if !self.change_shape(monster, Some(own_species), false, false) {
            return !self.monsters.get(monster).is_dead();
        }
        let m = self.monsters.get_mut(monster);
        m.shapeshifter_species = if m.species == own_species {
            NON_PM
        } else {
            own_species
        };
        if self.can_spot_monster(monster) {
            // "The seemingly dead bat suddenly transforms and rises as a
            // vampire!"
            let what = self.monster_name_with(
                monster,
                Article::A,
                None,
                SUPPRESS_NAME | SUPPRESS_IT | SUPPRESS_INVISIBLE,
                false,
            );
            let action = capitalized(action);
            self.print_monster_message(Some(monster), &format!("{action} {what}!"));
            self.context.death_state.vampire_rise_message = true;
        }
        // Changing while under a closed door breaks it.
        if self.level.closed_door(x, y) {
            let trapped = self.level.door_flags_at(x, y) & D_TRAPPED != 0;
            let seen = self.display.vision.can_see_location(x, y);
            self.interface.set_message_location(x, y);
            if !seen {
                self.you_hear(if trapped {
                    "an explosion."
                } else {
                    "a door being smashed."
                });
            } else if !self.can_spot_monster(monster) {
                self.you_see(if trapped {
                    "a door exploding."
                } else {
                    "a door being smashed."
                });
            } else if !unaware {
                let how = if trapped { " and it explodes!" } else { "." };
                self.print_message_the(&format!("door is smashed{how}"));
            }
            self.interface.set_message_location(0, 0);
            self.level.set_door_flags(x, y, |_| D_NODOOR);
            self.recalculate_block_point(x, y);
            if trapped {
                // Suppress the door's own message.
                let verbose = std::mem::replace(&mut self.flags.verbose, false);
                let killed = self.door_explodes_on(monster, seen);
                self.flags.verbose = verbose;
                if killed && self.can_spot_monster(monster) && !unaware {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} is destroyed!"));
                }
            }
        }
        self.update_location(x, y);
        true
    }

    /// Monster `monster` dies, dropping what it carries, unless its life is
    /// saved: callers check [`crate::monster::Monster::is_dead`] afterwards.
    /// C: mon.c:mondead()
    pub(crate) fn kill_monster(&mut self, monster: MonsterId) {
        // Potential pet message; always clear global flag.
        let be_sad = std::mem::replace(&mut self.options.instance_flags.sad_feeling, false);
        self.monsters.get_mut(monster).hit_points = 0;
        self.save_monster_life(monster);
        if !self.monsters.get(monster).is_dead() {
            return;
        }
        if self.monsters.get(monster).is_vampire_shapeshifter() && self.vampire_rises(monster) {
            return;
        }
        if be_sad {
            self.you("have a sad feeling for a moment, then it passes.");
        }
        let m = self.monsters.get(monster);
        let (x, y, is_guard) = (m.position.x, m.position.y, m.is_guard);
        if m.species == PM_STEAM_VORTEX {
            let size = self.rng.below(10) + 5;
            self.create_gas_cloud(x, y, size, 0);
        }
        // Dead vault guard is actually kept at coordinate <0,0> until his
        // temporary corridor to/from the vault has been removed.
        if is_guard && !self.guard_dies(monster) {
            return;
        }
        // Save this for m_detach().
        let old_type = self.monsters.monster_type_of(&self.catalog, monster);
        // Restore chameleon, lycanthropes to true form at death.
        let m = self.monsters.get(monster);
        let true_form = if m.shapeshifter_species >= LOW_PM {
            Some(m.shapeshifter_species)
        } else {
            match m.species {
                PM_WEREJACKAL => Some(PM_HUMAN_WEREJACKAL),
                PM_WEREWOLF => Some(PM_HUMAN_WEREWOLF),
                PM_WERERAT => Some(PM_HUMAN_WERERAT),
                _ => None,
            }
        };
        if let Some(species) = true_form {
            let m = self.monsters.get_mut(monster);
            if m.shapeshifter_species >= LOW_PM {
                m.shapeshifter_species = NON_PM;
            }
            m.set_monster_species(&self.catalog.monster_types, species);
        }
        // If it's a mimic or similar, its type counts as killed; `died` stops
        // at 255, which is used by extinction.
        let m = self.monsters.get(monster);
        let (species, id) = (m.species, m.id);
        let vitals = &mut self.catalog.monster_vitals[species.index()];
        vitals.died = vitals.died.saturating_add(1);
        if id == self.hero_extras.quest_status.leader_id {
            self.hero_extras.quest_status.leader_is_dead = true;
        }
        if self.catalog.monster_types[species.index()].symbol == S_KOP {
            // Dead Kops may come back.
            let stairs = self
                .level
                .stairs
                .iter()
                .find(|s| !s.is_ladder && !s.up)
                .map(|s| s.position);
            match (self.rng.roll(5), stairs) {
                (1, Some(at)) => {
                    // Returns near the stairs.
                    self.make_monster(Some(species), at, NO_MM_FLAGS);
                }
                (1 | 2, _) => {
                    // Randomly.
                    self.make_monster(Some(species), Coord { x: 0, y: 0 }, NO_MM_FLAGS);
                }
                _ => {}
            }
        }
        // Dead monsters have "achieved" something in the log.
        self.log_monster_death(monster, species);
        let remembered = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
        if crate::display::glyph_is_invisible(remembered) {
            self.unmap_object(x, y);
        }
        self.detach_monster(monster, &old_type, true);
    }

    /// Whether dead monster `monster` leaves a corpse: it may crumble, or
    /// explode, perhaps inside its `killer` if `was_swallowed`.
    /// C: mon.c:corpse_chance()
    pub(crate) fn leaves_corpse(
        &mut self,
        monster: MonsterId,
        killer: Option<Creature>,
        was_swallowed: bool,
    ) -> bool {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let (mut killer, mut was_swallowed) = (killer, was_swallowed);
        if killer.is_none()
            && let Some(swallower) = self.context.death_state.swallower
            && self.creature_type(swallower).has_attack_type(AT_ENGL)
        {
            // Gulped, but the caller did not know.
            killer = Some(swallower);
            was_swallowed = true;
        }
        if m.species == PM_VLAD_THE_IMPALER || t.symbol == S_LICH {
            if self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
                && !was_swallowed
            {
                let name = possessive(&self.monster_name_upper(monster));
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} body crumbles into dust."),
                );
            }
            return false;
        }
        // Gas spores always explode upon death.
        for attack in &t.attacks {
            if attack.kind != AT_BOOM {
                continue;
            }
            let sides = i32::from(attack.dice_sides);
            let damage = if attack.dice_count != 0 {
                self.rng.dice(i32::from(attack.dice_count), sides)
            } else if sides != 0 {
                self.rng.dice(i32::from(t.level) + 1, sides)
            } else {
                0
            };
            match killer.filter(|_| was_swallowed) {
                Some(Creature::Hero) => {
                    let stomach = self
                        .hero
                        .body_part(&self.catalog, crate::monster::body_parts::STOMACH);
                    self.there(&format!("is an explosion in your {stomach}!"));
                    let what = species_name(&t, m.female);
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, &format!("{} explosion", possessive(what)));
                }
                Some(Creature::Monster(killer)) => {
                    self.you_hear("an explosion.");
                    self.monsters.get_mut(killer).hit_points -= damage;
                    if self.monsters.get(killer).is_dead() {
                        self.monster_dies(killer);
                    }
                    if self.monsters.get(killer).is_dead() {
                        // Maybe lifesaved.
                        if self.can_spot_monster(killer) {
                            let name = self.monster_name_upper(killer);
                            self.print_monster_message(Some(killer), &format!("{name} rips open!"));
                        }
                    } else if self.can_see_monster(killer) {
                        let name = self.monster_name_upper(killer);
                        self.print_monster_message(
                            Some(killer),
                            &format!("{name} seems to have indigestion."),
                        );
                    }
                }
                None => self.monster_explodes(monster, attack),
            }
            return false;
        }
        // Must duplicate this below check in xkilled() since it results in
        // creating no objects as well as no corpse.
        if self.level_prevents_corpse(m.species) {
            return false;
        }
        if ((t.is_big() || m.species == PM_LIZARD) && !m.cloned)
            || t.is_golem()
            || t.is_player_monster()
            || t.is_rider()
            || m.is_shopkeeper
        {
            return true;
        }
        let odds = 2 + i32::from(t.generation_flags.frequency() < 2) + i32::from(t.is_very_small());
        self.rng.below(odds) == 0
    }

    /// Monster `monster` dies and may leave a corpse.
    /// C: mon.c:mondied()
    pub(crate) fn monster_dies(&mut self, monster: MonsterId) {
        self.kill_monster(monster);
        if !self.monsters.get(monster).is_dead() {
            return; // Lifesaved.
        }
        if self.leaves_corpse(monster, None, false) {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if self.level.accessible(x, y) || self.is_pool(x, y) {
                self.make_monster_corpse(monster, CORPSTAT_NONE);
            }
        }
    }

    /// Monster `monster` turns into a statue that holds what it carried.
    /// C: mon.c:monstone()
    pub(crate) fn monster_turns_to_stone(&mut self, monster: MonsterId) {
        // Vampshifter reverts to vampire; chameleons and the like may too.
        if !self.stoning_kills_monster(monster) {
            return;
        }
        // We have to make the statue before calling kill_monster(), to be
        // able to put inventory in it, and we have to check for life saving
        // before making the statue.
        self.monsters.get_mut(monster).hit_points = 0;
        self.save_monster_life(monster);
        if !self.monsters.get(monster).is_dead() {
            return;
        }
        // (See m_detach().)
        self.monsters.get_mut(monster).trapped = false;
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let (x, y) = (m.position.x, m.position.y);
        // Tiny monsters may leave only a rock.
        let makes_statue = t.size > MZ_TINY
            || self
                .rng
                .below(2 + i32::from(t.generation_flags.frequency() > 2))
                == 0;
        let mut remains = if makes_statue {
            // Some objects may end up outside the statue.
            let mut kept = Vec::new();
            while let Some(object) = self.monsters.get(monster).inventory {
                self.extract_from_monster_inventory(monster, object, true);
                if self.objects.get(object).kind == BOULDER
                    || self
                        .objects
                        .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
                {
                    if !self.floor_effects_with(object, x, y, "fall") {
                        self.place_object(object, x, y);
                    }
                } else {
                    if self.objects.get(object).lit {
                        self.end_burn(object, true);
                    }
                    kept.push(object);
                }
            }
            // Defer statue creation until after inventory removal so that
            // saved monster traits won't retain any stale item-conferred
            // attributes.
            let mut flags = CORPSTAT_NONE;
            if m.female {
                flags |= CORPSTAT_FEMALE;
            } else if !t.is_neuter() {
                flags |= CORPSTAT_MALE;
            }
            // Archeologists should not break unique statues.
            if t.generation_flags.intersects(G_UNIQ) {
                flags |= CORPSTAT_HISTORIC;
            }
            let mut statue = self.make_statue_of(monster, m.species, x, y, flags);
            if let Some(name) = self.monsters.monster_given_name(monster).map(str::to_owned) {
                statue = self.name_object(statue, &name, u32::from(ONAME_NO_FLAGS as u16));
            }
            // C keeps them in a list that it built backwards.
            while let Some(object) = kept.pop() {
                self.add_to_container(statue, object);
            }
            let weight = self.objects.weight(&self.catalog, statue) as u32;
            self.objects.get_mut(statue).weight = weight;
            statue
        } else {
            self.make_object_at(ROCK, x, y, true, false)
        };
        remains = self.stack_object(remains);
        // Mondead() already does this, but we must do it before the newsym.
        let remembered = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
        if crate::display::glyph_is_invisible(remembered) {
            self.unmap_object(x, y);
        }
        if self.display.vision.can_see_location(x, y) {
            self.update_location(x, y);
        }
        // We don't currently trap the hero in the statue in this case but we
        // could.
        let was_inside = self.hero.is_engulfing_hero(monster);
        // Stoned monster's data are still needed below.
        self.kill_monster(monster);
        if was_inside && t.digests() {
            let jump = self.hero_locomotion("jump");
            let what = self.object_name(remains);
            self.you(&format!("{jump} through an opening in the new {what}."));
        }
    }

    /// Another monster has killed monster `monster`, with damage of type
    /// `how`, and with `weapon` naming what did it unless it is not worth a
    /// message. `how` is a damage type's value, or `-AD_RBRE` for
    /// disintegration, as in C; so it stays an `i32`.
    /// C: mon.c:monkilled()
    pub(crate) fn monster_killed(&mut self, monster: MonsterId, weapon: Option<&str>, how: i32) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let seen = if m.worm_number != 0 {
            self.worm_known(monster)
        } else {
            self.display
                .vision
                .can_see_location(m.position.x, m.position.y)
        };
        if let Some(weapon) = weapon.filter(|_| seen) {
            let verb = if t.nonliving() { "destroyed" } else { "killed" };
            let believed_y = if weapon.is_empty() {
                String::new()
            } else {
                format!(" by the {weapon}")
            };
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} is {verb}{believed_y}!"));
        } else {
            // Sad feeling is deferred until after potential life saving.
            self.options.instance_flags.sad_feeling = self.monsters.get(monster).tameness != 0;
        }
        // No corpse if digested, disintegrated or flammable golem burnt up;
        // negative adtyp means "disintegration" rather than real damage.
        self.context.death_state.body_destroyed = how == i32::from(AD_DGST.0)
            || how == -i32::from(AD_RBRE.0)
            || (how == i32::from(AD_FIRE.0) && t.completely_burns());
        if self.context.death_state.body_destroyed {
            self.kill_monster(monster);
        } else {
            self.monster_dies(monster);
        }
        if !self.monsters.get(monster).is_dead() {
            return; // Life-saved.
        }
        // Extra message if pet golem is completely destroyed.
        if self.monsters.get(monster).tameness != 0 {
            let how = if how == i32::from(AD_FIRE.0) && t.completely_burns() {
                "roast"
            } else if how == i32::from(AD_RUST.0) && t.completely_rusts() {
                "rust"
            } else if how == i32::from(AD_DCAY.0) && t.completely_rots() {
                "rot"
            } else {
                return;
            };
            let name = self.monster_name_never_it(monster);
            self.print_message(&format!("May {name} {how} in peace."));
        }
    }

    /// Takes dead or removed monster `monster`, of type `old_type` until just
    /// now, off the level; it stays in the monster list until the turn ends.
    /// C: mon.c:m_detach()
    /// C: quest.c:leaddead()
    pub(super) fn detach_monster(
        &mut self,
        monster: MonsterId,
        old_type: &nethack_data::tables::MonsterType,
        due_to_death: bool,
    ) {
        use crate::monster::{MON_DETACH, MON_ENDGAME_FREE};
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if m.leashed {
            self.unleash_monster(monster, false);
        }
        if x > 0 && old_type.emits_light() != 0 {
            self.delete_light_source(
                crate::display::light::LS_MONSTER,
                crate::display::light::LightId::Monster(monster),
            );
        }
        // Take it off the map.
        self.monster_leaving_level(monster);
        self.monsters.get_mut(monster).hit_points = 0; // Simplify some tests.
        if self.monsters.get(monster).is_wizard {
            self.hero
                .wizard_dead_or_gone(&mut self.context, &mut self.rng);
        }
        if due_to_death {
            // Dead quest nemesis or leader.
            let sound = self.monsters.monster_type_of(&self.catalog, monster).sound;
            if sound == MS_NEMESIS {
                self.quest_nemesis_dies(x, y);
            }
            if sound == MS_LEADER {
                self.hero_extras.quest_status.killed_leader = true;
            }
            // Release (drop onto map) all objects carried by the monster.
            self.monster_drops_all(monster, true, false);
        }
        let m = self.monsters.get(monster);
        if m.id == self.context.loop_state.thief_id {
            self.context.thief_is_dead();
        }
        if self.monsters.get(monster).is_shopkeeper {
            self.shopkeeper_gone(monster);
        }
        if self.monsters.get(monster).worm_number != 0 {
            self.worm_gone(monster);
        }
        self.monsters.get_mut(monster).state &= !crate::monster::TERRAIN_FALLOUT_MASK;
        if self.topology.in_endgame(self.hero.level) {
            self.monsters.get_mut(monster).state |= MON_ENDGAME_FREE;
        }
        if self.monsters.get(monster).state & MON_DETACH != 0 {
            self.impossible("m_detach: monster is already detached?");
        } else {
            self.monsters.get_mut(monster).state |= MON_DETACH;
            self.options.instance_flags.monsters_to_purge += 1;
        }
        // Hero is thrown from his steed when it disappears.
        if self.hero.steed == Some(monster) {
            self.dismount(DismountReason::Generic);
        }
    }

    /// The hero's nemesis is dead, at (`x`, `y`).
    /// C: quest.c:nemdead()
    fn quest_nemesis_dies(&mut self, x: i16, y: i16) {
        if !self.hero_extras.quest_status.killed_nemesis {
            self.hero_extras.quest_status.killed_nemesis = true;
            self.show_role_text("killed_nemesis");
        }
        // Some quest texts describe the nemesis's body creating noxious fumes
        // when killed.
        if self.nemesis_stinks() {
            // The hero is not responsible for the cloud.
            let moving = std::mem::replace(&mut self.context.action.monster_moving, true);
            self.create_gas_cloud(x, y, 5, 8);
            self.context.action.monster_moving = moving;
        }
    }

    /// Monster `monster` and the hero come apart, if they were together.
    /// C: mon.c:unstuck()
    pub(crate) fn unstick_monster(&mut self, monster: MonsterId) {
        if self.hero.stuck_to != Some(monster) {
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let was_swallowed = self.hero.swallowed;
        self.hero.set_hero_stuck_to(&mut self.display, None);
        if was_swallowed {
            self.context.death_state.swallower = None;
            let m = self.monsters.get(monster);
            self.hero.position = m.position;
            if self
                .hero_extras
                .worn
                .chain
                .is_some_and(|chain| self.objects.get(chain).location != crate::object::OBJ_FLOOR)
            {
                self.place_ball_and_chain();
            }
            self.display.vision.full_recalc = true;
            self.redraw_screen();
        }
        // Prevent holder/engulfer from immediately re-holding/re-engulfing.
        if self.monsters.get(monster).special_attack_timeout == 0
            && (t.has_damage_type(AD_STCK)
                || t.has_attack_type(AT_ENGL)
                || t.has_attack_type(AT_HUGS))
        {
            let delay = self.rng.roll(2);
            self.monsters.get_mut(monster).special_attack_timeout = delay;
        }
    }

    /// The hero has killed monster `monster`.
    /// C: mon.c:killed()
    pub(crate) fn hero_killed(&mut self, monster: MonsterId) {
        self.hero_kills_monster(monster, XKILL_GIVEMSG);
    }

    /// The hero kills monster `monster`, as `flags` (`XKILL_*`) say: what it
    /// leaves, and what it means for the hero's experience, luck and
    /// alignment.
    /// C: mon.c:xkilled()
    pub(crate) fn hero_kills_monster(&mut self, monster: MonsterId, flags: u32) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let was_inside = self.hero.is_engulfing_hero(monster);
        let mut bury_corpse = false;
        let no_message = flags & XKILL_NOMSG != 0;
        let mut no_corpse = flags & XKILL_NOCORPSE != 0;
        // Potential pet message; always clear global flag.
        let be_sad = std::mem::replace(&mut self.options.instance_flags.sad_feeling, false);
        self.monsters.get_mut(monster).hit_points = 0; // Caller may not have.
        // KMH, conduct.
        if flags & XKILL_NOCONDUCT == 0 && self.hero.first_breach(|c| &mut c.kills) {
            self.live_log(
                crate::command::chronicle::LOG_CONDUCT,
                "killed for the first time",
            );
        }
        if !no_message {
            let verb = if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .nonliving()
            {
                "destroy"
            } else {
                "kill"
            };
            let name = if !(was_inside || self.can_spot_monster(monster)) {
                "it".to_owned()
            } else if self.monsters.get(monster).tameness == 0 {
                self.monster_name(monster)
            } else {
                let named =
                    self.monsters.monster_has_given_name(monster) && !self.hero.hallucination();
                let (article, suppress) = if named {
                    (Article::None, SUPPRESS_SADDLE)
                } else {
                    (Article::The, NameSuppression::empty())
                };
                self.monster_name_with(monster, article, Some("poor"), suppress, false)
            };
            self.you(&format!("{verb} {name}!"));
        }
        let in_pit = self.monsters.get(monster).trapped
            && self
                .level
                .trap_at(Coord { x, y })
                .is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
        if in_pit {
            if self.level.object_kind_at(&self.objects, BOULDER, x, y) {
                // Prevent corpses/treasure being created "on top" of the
                // boulder that is about to fall in.
                no_corpse = true;
            }
            if self
                .monsters
                .monster_carries(&self.objects, monster, BOULDER)
                .is_some()
            {
                bury_corpse = true;
            }
        }
        // Your pet knows who just killed it...watch out.
        if let Some(pet) = self.monsters.tame_pet_memory_mut(monster) {
            pet.killed_by_hero = true;
        }
        // Dispose of a missile thrown from inside.
        if was_inside
            && let Some(thrown) = self.context.loop_state.thrown_object
            && Some(thrown) != self.hero_extras.worn.ball
            && self.objects.get(thrown).class != POTION_CLASS
            && self.context.loop_state.returning_missile != Some(thrown)
        {
            self.monster_pick_up(monster, thrown);
            self.context.loop_state.thrown_object = None;
        }
        self.context.death_state.vampire_rise_message = false;
        // No corpse: the body is destroyed, for vampires' messages.
        self.context.death_state.body_destroyed = no_corpse;
        // Dispose of monster and make cadaver.
        if self.context.death_state.stoned {
            self.monster_turns_to_stone(monster);
        } else {
            self.kill_monster(monster);
        }
        self.context.death_state.body_destroyed = false;
        if !self.monsters.get(monster).is_dead() {
            // Monster lifesaved.
            self.context.death_state.stoned = false;
            if !self.display.vision.can_see_location(x, y)
                && !self.context.death_state.vampire_rise_message
            {
                self.print_message("Maybe not...");
            }
            return;
        }
        if be_sad {
            self.you("have a sad feeling for a moment, then it passes.");
        }
        // Its type may have changed back to its true form.
        let species = self.monsters.get(monster).species;
        let stoned = std::mem::replace(&mut self.context.death_state.stoned, false);
        if !stoned && !no_corpse && !self.level_prevents_corpse(species) {
            self.leave_remains_for_hero(monster, (x, y), was_inside, bury_corpse, no_message);
            // If monster was engulfing the hero, the hero is now at its spot.
            if was_inside {
                // Spoteffects() can end up clobbering the monster's data.
                let museum = self.monsters.get(monster).clone();
                self.spot_effects(true);
                self.update_location(x, y);
                return self.after_hero_kill(&museum);
            }
            self.update_location(x, y);
        }
        let dead = self.monsters.get(monster).clone();
        self.after_hero_kill(&dead);
    }

    /// A random object and the corpse that the hero's victim may leave.
    /// C: mon.c:xkilled()
    fn leave_remains_for_hero(
        &mut self,
        monster: MonsterId,
        position: (i16, i16),
        was_inside: bool,
        bury_corpse: bool,
        no_message: bool,
    ) {
        let (x, y) = position;
        if !(self.level.accessible(x, y) || self.is_pool(x, y)) {
            return;
        }
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        // Might be here after swallowed; might be here after a boulder.
        if self.rng.below(6) == 0
            && !self.catalog.monster_vitals[m.species.index()].flags.intersects(STATUS_NO_CORPSE)
            // No extra item from swallower or steed.
            && !self.hero.hero_at(x, y)
            // No extra item from kops -- too easy to abuse.
            && t.symbol != S_KOP
            // No items from cloned monsters.
            && !m.cloned
        {
            let object = self.make_random_object(crate::object::creation::RANDOM_CLASS, true);
            let o = self.objects.get(object);
            let (class, kind, artifact, weight) = (o.class, o.kind, o.artifact, o.weight);
            let big = self.catalog.object_types.types[kind.index()].big;
            // Don't create large objects from small monsters.
            if class == FOOD_CLASS && !t.flags2.intersects(M2_COLLECT) && artifact == 0 {
                self.destroy_object(object);
            } else if t.size < MZ_HUMAN && kind != FIGURINE && (weight > 30 || big) {
                if artifact != 0 {
                    // Un-create.
                    let name = self
                        .objects
                        .get(object)
                        .given_name()
                        .unwrap_or_default()
                        .to_owned();
                    self.objects.artifact_exists(
                        &mut self.catalog,
                        object,
                        &name,
                        false,
                        ONAME_NO_FLAGS,
                    );
                }
                self.destroy_object(object);
            } else if !self.floor_effects_with(object, x, y, if no_message { "" } else { "fall" }) {
                self.place_object(object, x, y);
                self.stack_object(object);
            }
        }
        // Corpse--none if hero was inside the monster.
        if was_inside || !self.leaves_corpse(monster, None, false) {
            return;
        }
        self.context.zombify = self.context.loop_state.thrown_object.is_none()
            && self.hero_extras.worn.weapon.is_none()
            && self.makes_zombies(Creature::Hero)
            && crate::object::creation::zombie_form(&t) != i32::from(NON_PM.0);
        let flags = if bury_corpse {
            CORPSTAT_BURIED
        } else {
            CORPSTAT_NONE
        };
        let corpse = self.make_monster_corpse(monster, flags);
        self.context.zombify = false;
        if bury_corpse
            && let Some(corpse) = corpse
            && self.display.vision.can_see_location(x, y)
            && !m.invisible
            && self.objects.get(corpse).location == crate::object::OBJ_BURIED
            && !no_message
        {
            let name = possessive(&self.monster_name_upper(monster));
            self.print_message(&format!("{name} corpse ends up buried."));
        }
    }

    /// What killing monster `dead` does to the hero's luck, experience and
    /// alignment.
    /// C: mon.c:xkilled()
    fn after_hero_kill(&mut self, dead: &crate::monster::Monster) {
        let species = dead.species;
        let t = self.catalog.monster_types[species.index()];
        // Punish bad behaviour.
        if t.is_human()
            && !t.always_hostile()
            && dead.alignment <= 0
            && !(PM_ARCHEOLOGIST..=PM_WIZARD).contains(&species)
            && species != PM_HUMAN
            && self.hero.alignment.kind != -1
        {
            self.hero.properties[TELEPAT].intrinsic &= !INTRINSIC;
            self.hero.change_luck(-2);
            self.you("murderer!");
            if self.hero.blind() && !self.hero.blind_telepathy() {
                self.see_monsters(); // Can't sense monsters any more.
            }
        }
        if (dead.peaceful && self.rng.below(2) == 0) || dead.tameness != 0 {
            self.hero.change_luck(-1);
        }
        if t.is_unicorn()
            && i32::from(self.hero.alignment.kind).signum() == i32::from(t.alignment).signum()
        {
            self.hero.change_luck(-5);
            self.you_feel("guilty...");
        }
        // Give experience points.
        let died = i32::from(self.catalog.monster_vitals[species.index()].died);
        let experience = self.experience_for_kill(dead, died);
        self.more_experienced(experience, 0);
        self.check_new_experience_level();

        let limit = self.clock.alignment_limit();
        if dead.id == self.hero_extras.quest_status.leader_id {
            // REAL BAD!
            let change = -(self.hero.alignment.record + limit / 2);
            self.adjust_alignment(change);
            self.hero.god_anger += 7; // Instantly become "extremely" angry.
            self.hero.change_luck(-20);
            let probably = if self.hero.events.quest_completed {
                "probably "
            } else {
                ""
            };
            self.print_message(&format!("That was {probably}a bad idea..."));
            if !self.context.action.monster_moving {
                self.anger_quest_guardians();
            }
        } else if t.sound == MS_NEMESIS {
            // Real good!
            if !self.hero_extras.quest_status.killed_leader {
                self.adjust_alignment(limit / 4);
            }
        } else if t.sound == MS_GUARDIAN {
            // Bad.
            self.adjust_alignment(-(limit / 8));
            self.hero.god_anger += 1;
            self.hero.change_luck(-4);
            self.print_message(if !self.hero.hallucination() {
                "That was probably a bad idea..."
            } else {
                "Whoopsie-daisy!"
            });
        } else if dead.is_priest {
            let coaligned = self.hero.alignment.kind == self.catalog.alignment_type_of(dead);
            self.adjust_alignment(if coaligned { -2 } else { 2 });
            // Cancel divine protection for killing your priest.
            if coaligned {
                self.hero.divine_protection = 0;
            }
            if t.alignment == crate::game::A_NONE {
                self.adjust_alignment(limit / 4); // BIG bonus.
            }
        } else if dead.tameness != 0 {
            self.adjust_alignment(-15); // Bad!!
            // Your god is mightily displeased...
            if !self.hero.hallucination() {
                self.you_hear("the rumble of distant thunder...");
            } else {
                self.you_hear("the studio audience applaud!");
            }
            if !t.unique_corpse_statue() {
                let given = dead
                    .extensions
                    .as_ref()
                    .and_then(|x| x.given_name.as_ref())
                    .map(|name| format!("{name}, "));
                let text = format!(
                    "murdered {}{} faithful {}",
                    given.unwrap_or_default(),
                    self.flags.hero_his(),
                    crate::monster::names::species_name(&t, dead.female)
                );
                self.live_log(crate::command::chronicle::LOG_KILLED_PET, &text);
            }
        } else if dead.peaceful {
            self.adjust_alignment(-5);
        }
        // Malign was already adjusted for u.ualign.type and randomization.
        self.adjust_alignment(i32::from(dead.alignment));
    }

    /// The experience for killing `dead`, the `killed`th of its kind.
    /// C: exper.c:experience()
    pub(crate) fn experience_for_kill(&self, dead: &crate::monster::Monster, killed: i32) -> i32 {
        const NORMAL_SPEED: i32 = crate::game_loop::NORMAL_SPEED;
        let t = &self.catalog.monster_types[dead.species.index()];
        let level = i32::from(dead.level);
        let mut experience = 1 + level * level;
        // For higher ac values, give extra experience.
        let armor_class = self.objects.armor_class_of(&self.catalog, dead);
        if armor_class < 3 {
            experience += (7 - armor_class) * if armor_class < 0 { 2 } else { 1 };
        }
        // For very fast monsters, give extra experience.
        let speed = i32::from(t.speed);
        if speed > NORMAL_SPEED {
            experience += if speed > 3 * NORMAL_SPEED / 2 { 5 } else { 3 };
        }
        // For each "special" attack type give extra experience.
        for attack in &t.attacks {
            experience += match attack.kind {
                AT_WEAP => 5,
                AT_MAGC => 10,
                kind if kind > AT_BUTT => 3,
                _ => 0,
            };
        }
        // For each "special" damage type give extra experience.
        let amphibious = self.hero.hero_amphibious(&self.catalog);
        for attack in &t.attacks {
            let kind = attack.damage_type;
            experience += if kind > AD_PHYS && kind < AD_BLND {
                2 * level
            } else if matches!(kind, AD_DRLI | AD_STON | AD_SLIM) {
                50
            } else if kind != AD_PHYS {
                level
            } else {
                0
            };
            // Extra heavy damage bonus.
            if i32::from(attack.dice_sides) * i32::from(attack.dice_count) > 23 {
                experience += level;
            }
            if kind == AD_WRAP && t.symbol == S_EEL && !amphibious {
                experience += 1000;
            }
        }
        // For certain "extra nasty" monsters, give even more.
        if t.extra_nasty() {
            experience += 7 * level;
        }
        // For higher level monsters, an additional bonus is given.
        if level > 8 {
            experience += 50;
        }
        if dead.revived || dead.cloned {
            // Reduce experience awarded for repeated killings of "the same
            // monster": by half after 20 kills, again after 40, 80, 120, 180
            // and 240.
            let (mut killed, mut step, mut i) = (killed, 20, 0);
            while killed > step && experience > 1 {
                experience = (experience + 1) / 2;
                killed -= step;
                if i & 1 != 0 {
                    step += 20;
                }
                i += 1;
            }
        }
        experience
    }

    /// Golem `monster` hardens into a stone golem instead of a statue.
    /// C: mon.c:mon_to_stone()
    pub(crate) fn golem_turns_to_stone(&mut self, monster: MonsterId) {
        if self.monsters.monster_type_of(&self.catalog, monster).symbol != S_GOLEM {
            let name = self.a_monster_name(monster);
            self.impossible(&format!("Can't polystone {name}!"));
            return;
        }
        // It's a golem, and not a stone golem.
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} solidifies..."));
        }
        let changed = self.change_shape(monster, Some(PM_STONE_GOLEM), false, false);
        if self.can_see_monster(monster) {
            if changed {
                let what = an(self.monsters.monster_species_name(&self.catalog, monster));
                self.print_message(&format!("Now it's {what}."));
            } else {
                self.print_message("... and returns to normal.");
            }
        }
    }

    /// Whether being stoned kills monster `monster`: a vampire or other
    /// shapechanger may take its own form instead.
    /// C: mon.c:vamp_stone()
    fn stoning_kills_monster(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let own_species = m.shapeshifter_species;
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        if m.is_vampire_shapeshifter() {
            if own_species == species
                || self.catalog.monster_vitals[own_species.index()]
                    .flags
                    .intersects(G_GENOD)
            {
                return true;
            }
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            // This only happens if shapeshifted.
            let name = self.monster_name_with(
                monster,
                Article::None,
                None,
                SUPPRESS_SADDLE | SUPPRESS_HALLUCINATION | SUPPRESS_INVISIBLE | SUPPRESS_IT,
                false,
            );
            let how = if t.amorphous() {
                "coalesces on the"
            } else if t.is_flyer() {
                "drops to the"
            } else {
                "writhes on the"
            };
            let floor = self.surface(x, y);
            let message = format!("The lapidifying {name} {how} {floor}");
            self.monsters.restore_monster_hit_points(monster, 10);
            // This can happen if previously a fog cloud.
            if self.hero.is_engulfing_hero(monster) {
                self.expel_hero(monster, false);
            }
            if t.amorphous()
                && self.level.closed_door(x, y)
                && let Some(spot) = self.nearby_position(Coord { x, y }, own_species)
            {
                self.relocate_monster_to(monster, spot);
            }
            if self.can_spot_monster(monster) {
                self.print_monster_message(Some(monster), &format!("{message}!"));
                let messages = self.interface.windows.message;
                self.window.display_window(messages, false);
            }
            self.change_shape(monster, Some(own_species), false, false);
            let m = self.monsters.get_mut(monster);
            m.shapeshifter_species = if m.species == own_species {
                NON_PM
            } else {
                own_species
            };
            let (x, y) = (m.position.x, m.position.y);
            if self.can_spot_monster(monster) {
                let name = self.a_monster_name_upper(monster);
                let floor = self.surface(x, y);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} rises from the {floor} with renewed agility!"),
                );
            }
            self.update_location(x, y);
            return false; // Didn't petrify.
        }
        if own_species >= LOW_PM
            && self.catalog.monster_types[own_species.index()].species_resistance(MR_STONE)
        {
            // Sandestins are stoning-immune so if hit by stoning damage they
            // revert to innate shape rather than become a statue.
            self.monsters.restore_monster_hit_points(monster, 10);
            self.change_shape(monster, Some(own_species), true, false);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
            return false;
        }
        true
    }

    /// Monster `monster` turns to stone, at the hero's hands if `by_hero`.
    /// C: trap.c:minstapetrify()
    pub(crate) fn petrify_monster(&mut self, monster: MonsterId, by_hero: bool) {
        if self.resists_stoning(Creature::Monster(monster)) {
            return;
        }
        let genocided = self.catalog.monster_vitals[PM_STONE_GOLEM.index()]
            .flags
            .intersects(G_GENOD);
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .polymorphs_when_stoned(genocided)
        {
            self.golem_turns_to_stone(monster);
            return;
        }
        if !self.stoning_kills_monster(monster) {
            return;
        }
        // Give a "<mon> is slowing down" message and also remove intrinsic
        // speed (comparable to similar effect on the hero).
        self.monster_adjust_speed(monster, -3);
        let m = self.monsters.get(monster);
        if self
            .display
            .vision
            .can_see_location(m.position.x, m.position.y)
        {
            let name = self.monster_name_upper(monster);
            self.print_monster_message(Some(monster), &format!("{name} turns to stone."));
        }
        if by_hero {
            self.context.death_state.stoned = true;
            self.hero_kills_monster(monster, XKILL_NOMSG);
        } else {
            self.monster_turns_to_stone(monster);
        }
    }

    /// Monster `monster` touches the petrifying corpse it wields, after losing
    /// its gloves, say.
    /// C: trap.c:mselftouch()
    pub(crate) fn monster_self_touch(
        &mut self,
        monster: MonsterId,
        prefix: Option<&str>,
        by_hero: bool,
    ) {
        let creature = Creature::Monster(monster);
        let Some(corpse) = self.monsters.get(monster).weapon.filter(|&w| {
            let o = self.objects.get(w);
            o.kind == CORPSE
                && self.catalog.monster_types[o.corpse_species as usize].touch_petrifies()
        }) else {
            return;
        };
        if self.resists_stoning(creature) {
            return;
        }
        let m = self.monsters.get(monster);
        if self
            .display
            .vision
            .can_see_location(m.position.x, m.position.y)
        {
            const CXN_PFX_THE: u32 = 4;
            let name = if prefix.is_some() {
                self.monster_name(monster)
            } else {
                self.monster_name_upper(monster)
            };
            let what = self
                .objects
                .corpse_name(&self.catalog, corpse, None, CXN_PFX_THE);
            let prefix = prefix.unwrap_or_default();
            self.print_monster_message(Some(monster), &format!("{prefix}{name} touches {what}."));
        }
        self.petrify_monster(monster, by_hero);
        // If life-saved, might not be able to continue wielding.
        if !self.monsters.get(monster).is_dead()
            && self
                .monsters
                .which_armor(&self.objects, monster, W_ARMG)
                .is_none()
            && !self.resists_stoning(creature)
        {
            self.monster_stops_wielding(monster);
        }
    }
}

impl Hero {
    /// The hero is stuck to `monster`, or to nothing.
    /// C: mon.c:set_ustuck()
    pub(crate) fn set_hero_stuck_to(&mut self, display: &mut Display, monster: Option<MonsterId>) {
        display.state.update_status = true;
        self.stuck_to = monster;
        self.saved_stuck_to = None;
        if monster.is_none() {
            self.swallowed = false;
            self.swallow_turns = 0;
        }
    }
}

impl MonsterStore {
    /// Makes sure that a monster brought back has a fair maximum of hit
    /// points.
    /// C: mon.c:set_mon_min_mhpmax()
    fn restore_monster_hit_points(&mut self, monster: MonsterId, minimum: i32) {
        let m = self.get_mut(monster);
        m.max_hit_points = m.max_hit_points.max(i32::from(m.level) + 1).max(minimum);
        m.hit_points = m.max_hit_points;
        m.can_move = true;
        m.frozen_timeout = 0;
    }

    /// Monster `monster` should look at its gear on its next turn.
    /// C: mon.c:check_gear_next_turn()
    pub(crate) fn check_gear_next_turn(&mut self, monster: MonsterId) {
        self.get_mut(monster).worn_mask |= WornSlots::SPECIAL;
    }
}

impl Level {
    /// Whether any object lies at (`x`, `y`).
    /// C macro: rm.h:OBJ_AT()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn objects_lie_at(&self, x: i16, y: i16) -> bool {
        self.objects_at[x as usize * ROWNO + y as usize].is_some()
    }
}

impl Clock {
    /// How good the hero's alignment record can be.
    /// C macro: align.h:ALIGNLIM
    fn alignment_limit(&self) -> i32 {
        (10 + self.moves / 200) as i32
    }
}

/// Why the hero gets off a steed.
/// C: enum dismount_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DismountReason {
    Generic,
    Fell,
    Thrown,
    Knocked,
    Polymorph,
    Engulfed,
    Bones,
    ByChoice,
}

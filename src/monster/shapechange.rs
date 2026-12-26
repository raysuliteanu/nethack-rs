// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mon.c, wizard.c, were.c and worn.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Shapechangers taking a new form (`mon.c`), as far as making a monster
//! needs it: a new chameleon, doppelganger, sandestin or vampire picks its
//! first shape.
//!
//! C: mon.c

use crate::game::HeroExtras;
use crate::game::{Catalog, Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::names::{Article, NameSuppression, SUPPRESS_SADDLE};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::grammar::capitalized;
use crate::object::names::grammar::possessive;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::MonsterType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// C: nasties[]
const NASTIES: [Species; 44] = [
    PM_COCKATRICE,
    PM_ETTIN,
    PM_STALKER,
    PM_MINOTAUR,
    PM_OWLBEAR,
    PM_PURPLE_WORM,
    PM_XAN,
    PM_UMBER_HULK,
    PM_XORN,
    PM_ZRUTY,
    PM_LEOCROTTA,
    PM_BALUCHITHERIUM,
    PM_CARNIVOROUS_APE,
    PM_FIRE_ELEMENTAL,
    PM_JABBERWOCK,
    PM_IRON_GOLEM,
    PM_OCHRE_JELLY,
    PM_GREEN_SLIME,
    PM_DISPLACER_BEAST,
    PM_GENETIC_ENGINEER,
    PM_BLACK_DRAGON,
    PM_RED_DRAGON,
    PM_ARCH_LICH,
    PM_VAMPIRE_LEADER,
    PM_MASTER_MIND_FLAYER,
    PM_DISENCHANTER,
    PM_WINGED_GARGOYLE,
    PM_STORM_GIANT,
    PM_OLOG_HAI,
    PM_ELF_NOBLE,
    PM_ELVEN_MONARCH,
    PM_OGRE_TYRANT,
    PM_CAPTAIN,
    PM_GREMLIN,
    PM_SILVER_DRAGON,
    PM_ORANGE_DRAGON,
    PM_GREEN_DRAGON,
    PM_YELLOW_DRAGON,
    PM_GUARDIAN_NAGA,
    PM_FIRE_GIANT,
    PM_ALEAX,
    PM_COUATL,
    PM_HORNED_DEVIL,
    PM_BARBED_DEVIL,
];

/// The shapechanger type monster type `species` changes as, if any (C's
/// `NON_PM` is `None`).
/// C: mon.c:pm_to_cham()
pub(crate) fn shapeshifter_of(species: Species) -> Option<Species> {
    ((0..NUMMONS).contains(&species.0)
        && nethack_data::tables::MONSTERS[species.index()].is_shapeshifter())
    .then_some(species)
}

/// The dragon whose scales or mail armor of type `kind` is, if any.
/// C macro: obj.h:Dragon_scales_to_pm()
/// C macro: obj.h:Dragon_mail_to_pm()
pub(super) fn dragon_of_armor(kind: ObjectTypeId) -> Option<Species> {
    if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&kind) {
        Some(Species(PM_GRAY_DRAGON.0 + kind.0 - GRAY_DRAGON_SCALES.0))
    } else if (GRAY_DRAGON_SCALE_MAIL..=YELLOW_DRAGON_SCALE_MAIL).contains(&kind) {
        Some(Species(
            PM_GRAY_DRAGON.0 + kind.0 - GRAY_DRAGON_SCALE_MAIL.0,
        ))
    } else {
        None
    }
}

fn monster_symbol_upper(monster_type: &MonsterType) -> bool {
    (nethack_data::tables::DEF_MONSYMS[monster_type.symbol as usize].symbol as u8)
        .is_ascii_uppercase()
}

impl Game {
    /// A random nasty monster type, below difficulty `difficulty_cap` if possible.
    /// C: wizard.c:pick_nasty()
    pub(super) fn pick_nasty(&mut self, difficulty_cap: i32) -> Species {
        let mut result = NASTIES[self.rng.below(NASTIES.len() as i32) as usize];
        if self.hero.is_on_rogue_level(&self.topology)
            && !monster_symbol_upper(&self.catalog.monster_types[result.index()])
        {
            result = NASTIES[self.rng.below(NASTIES.len() as i32) as usize];
        }
        let m = &self.catalog.monster_types[result.index()];
        let wrong_place = m.generation_flags
            & if self.hero.is_in_gehennom(&self.topology) {
                G_NOHELL
            } else {
                G_HELL
            }
            != GenerationFlags::empty();
        let alt = if self.catalog.genocided(result)
            || (difficulty_cap > 0 && i32::from(m.difficulty) >= difficulty_cap)
            || wrong_place
        {
            Species(crate::monster::monster_type::big_to_little(i32::from(result.0)) as i16)
        } else {
            result
        };
        if alt != result && !self.catalog.genocided(alt) {
            let name = self.catalog.monster_types[alt.index()].names[2].unwrap_or_default();
            let last = name.rsplit_once(' ').map(|(_, l)| l);
            if !name.starts_with("baby ") && !matches!(last, Some("hatchling" | "pup" | "cub")) {
                result = alt;
            }
        }
        result
    }

    /// A random animal type.
    /// C: mon.c:pick_animal()
    /// C: mon.c:mon_animal_list()
    fn pick_animal(&mut self) -> Species {
        let animals: Vec<Species> = (LOW_PM.0..SPECIAL_PM.0)
            .map(Species)
            .filter(|&i| self.catalog.monster_types[i.index()].is_animal())
            .collect();
        let mut result = animals[self.rng.below(animals.len() as i32) as usize];
        if self.hero.is_on_rogue_level(&self.topology)
            && !monster_symbol_upper(&self.catalog.monster_types[result.index()])
        {
            result = animals[self.rng.below(animals.len() as i32) as usize];
        }
        result
    }

    /// A vampire's next shape: a bat, a fog cloud, a wolf (for lords and
    /// Vlad), or its own.
    /// C: mon.c:pickvampshape()
    fn pick_vampire_shape(&mut self, monster: MonsterId) -> Species {
        let m = self.monsters.get(monster);
        let shifter_species = m.shapeshifter_species;
        let in_own_form = m.species == shifter_species;
        let (monster_x, monster_y) = (m.position.x, m.position.y);
        let uppercase_only = self.hero.is_on_rogue_level(&self.topology);
        let mut wolf_chance = 10;
        let mut species = shifter_species;
        let mut stage = shifter_species;
        if stage == PM_VLAD_THE_IMPALER {
            if self
                .monsters
                .monster_has_special_item(&self.objects, monster)
            {
                stage = NON_PM;
            } else {
                wolf_chance = 3;
                stage = PM_VAMPIRE_LEADER;
            }
        }
        if stage == PM_VAMPIRE_LEADER {
            if self.rng.below(wolf_chance) == 0
                && !uppercase_only
                && !(self.is_pool(monster_x, monster_y) || self.level.is_lava(monster_x, monster_y))
            {
                species = PM_WOLF;
                stage = NON_PM;
            } else {
                stage = PM_VAMPIRE;
            }
        }
        if stage == PM_VAMPIRE {
            species = if self.rng.below(4) == 0 && !uppercase_only {
                PM_FOG_CLOUD
            } else {
                PM_VAMPIRE_BAT
            };
        }
        if self.catalog.genocided(species) || (!in_own_form && self.rng.below(4) == 0) {
            return shifter_species;
        }
        species
    }

    /// C: mon.c:validspecmon()
    fn valid_special_monster(&self, monster: MonsterId, species: Species) -> bool {
        if species == NON_PM {
            return true;
        }
        if self
            .monsters
            .accept_new_form(&self.catalog, monster, species)
            .is_none()
        {
            return false;
        }
        if self.monsters.is_special_monster(&self.hero_extras, monster) {
            let monster_type = &self.catalog.monster_types[species.index()];
            if monster_type.cant_pick_up() || !monster_type.has_head() {
                return false;
            }
        }
        true
    }

    /// The form shapechanger `monster` takes next, or `NON_PM`.
    ///
    /// C lets a wizard-mode player choose the form (`mon_polycontrol`).
    /// C: mon.c:select_newcham_form()
    fn select_new_form(&mut self, monster: MonsterId) -> Species {
        let mut species = NON_PM;
        match self.monsters.get(monster).shapeshifter_species {
            PM_SANDESTIN => {
                if self.rng.below(7) != 0 {
                    let cap =
                        i32::from(self.catalog.monster_types[PM_ARCHON.index()].difficulty) - 1;
                    species = self.pick_nasty(cap);
                }
            }
            PM_DOPPELGANGER => {
                if self.rng.below(7) == 0 {
                    let cap =
                        i32::from(self.catalog.monster_types[PM_JABBERWOCK.index()].difficulty) - 1;
                    species = self.pick_nasty(cap);
                } else if self.rng.below(3) != 0 {
                    species = self.doppelganger_form(monster);
                } else if self.rng.below(3) == 0 {
                    species = Species(self.rng.range(
                        i32::from(PM_APPRENTICE.0 - PM_STUDENT.0) + 1,
                        i32::from(PM_STUDENT.0),
                    ) as i16);
                    if species == self.hero_extras.role.guard_species {
                        species = NON_PM;
                    }
                } else {
                    let mut tries = 5;
                    loop {
                        species = Species(
                            self.rng
                                .range(i32::from(SPECIAL_PM.0 - LOW_PM.0), i32::from(LOW_PM.0))
                                as i16,
                        );
                        let m = &self.catalog.monster_types[species.index()];
                        if m.humanoid() && m.can_polymorph_into() {
                            break;
                        }
                        tries -= 1;
                        if tries == 0 {
                            break;
                        }
                    }
                    if tries == 0 {
                        species = NON_PM;
                    }
                }
            }
            PM_CHAMELEON => {
                if self.rng.below(3) == 0 {
                    species = self.pick_animal();
                }
            }
            PM_VLAD_THE_IMPALER | PM_VAMPIRE_LEADER | PM_VAMPIRE => {
                species = self.pick_vampire_shape(monster);
            }
            NON_PM => {
                if let Some(armor) = self.monsters.which_armor(&self.objects, monster, W_ARM) {
                    species = crate::hero::polymorph::armor_to_dragon(self.objects.get(armor).kind);
                }
            }
            _ => {}
        }
        if self.options.wizard_mode && self.options.instance_flags.monster_polymorph_control {
            species = self.ask_new_form(monster);
        }
        if species == NON_PM {
            let mut tries = 50;
            loop {
                species = Species(
                    self.rng
                        .range(i32::from(SPECIAL_PM.0 - LOW_PM.0), i32::from(LOW_PM.0))
                        as i16,
                );
                tries -= 1;
                let retry = tries > 0
                    && !self.valid_special_monster(monster, species)
                    && (tries > 40
                        && self.hero.is_on_rogue_level(&self.topology)
                        && !monster_symbol_upper(&self.catalog.monster_types[species.index()]));
                if !retry {
                    break;
                }
            }
        }
        species
    }

    /// The form closest to `species`, or else to `class`, that shapechanger
    /// `monster` can take: of a vampire, only a few.
    /// C: mon.c:validvamp()
    fn allowed_form(
        &self,
        monster: MonsterId,
        species: Species,
        class: Option<i8>,
    ) -> Option<Species> {
        let m = self.monsters.get(monster);
        let own = m.shapeshifter_species;
        if !m.is_vampire_shapeshifter() {
            return self
                .valid_special_monster(monster, species)
                .then_some(species);
        }
        if own == PM_VLAD_THE_IMPALER
            && self
                .monsters
                .monster_has_special_item(&self.objects, monster)
        {
            return Some(own);
        }
        if species >= LOW_PM && self.catalog.monster_types[species.index()].is_shapeshifter() {
            return Some(own);
        }
        match species {
            PM_WOLF => return (own != PM_VAMPIRE).then_some(species),
            PM_FOG_CLOUD | PM_VAMPIRE_BAT => return Some(species),
            _ => {}
        }
        match class {
            Some(S_VAMPIRE) => Some(own),
            Some(S_BAT) => Some(PM_VAMPIRE_BAT),
            Some(S_VORTEX) => Some(PM_FOG_CLOUD),
            Some(S_DOG) if own != PM_VAMPIRE => Some(PM_WOLF),
            _ => None,
        }
    }

    /// Asks the player for the form that `monster` takes, for wizard mode's
    /// option `monpolycontrol`; `NON_PM` for any.
    /// C: mon.c:wiz_force_cham_form()
    fn ask_new_form(&mut self, monster: MonsterId) -> Species {
        use crate::interface::pick_position::{GPCOORDS_MAP, GPCOORDS_NONE};
        use crate::interface::window_helpers::QBUFSZ;
        const TRIES: usize = 5;
        let name = self.monster_name_never_it(monster);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let mode = match self.options.instance_flags.position_coordinates as u8 {
            GPCOORDS_NONE => GPCOORDS_MAP,
            mode => mode,
        };
        let place = self.hero.coordinate_description(Coord { x, y }, mode);
        let end = format!(" @ {place} into what?");
        let mut query = format!("Change {name}");
        query.truncate(QBUFSZ - 1 - end.len());
        query.push_str(&end);
        let (mut species, mut class) = (NON_PM, None);
        for attempt in 0..TRIES {
            if attempt == 1 && query.len() + " kind of monster".len() < QBUFSZ {
                query.truncate(query.len() - 1);
                query.push_str(" kind of monster?");
            }
            class = None;
            let answer = self.ask_line(&query);
            let answer = nethack_data::support::util::collapse_spaces(answer.as_bytes());
            let answer = String::from_utf8_lossy(&answer).into_owned();
            if answer.starts_with('\x1b') {
                break;
            }
            if answer == "*" || answer.eq_ignore_ascii_case("random") {
                species = NON_PM;
                break;
            }
            species = crate::monster::monster_type::name_to_monster(&answer, None);
            if species == NON_PM {
                (class, species) = self.catalog.name_to_monster_class(&answer);
                if let Some(class) = class
                    && species == NON_PM
                {
                    species = self.random_form_of_class(class);
                }
            }
            if species != NON_PM {
                if let Some(allowed) = self.allowed_form(monster, species, class) {
                    species = allowed;
                    break;
                }
                species = NON_PM;
            }
            self.print_message("It can't become that.");
            if attempt + 1 == TRIES {
                self.print_message("That's enough tries!");
            }
        }
        if self.monsters.get(monster).is_vampire_shapeshifter() {
            return match self.allowed_form(monster, species, class) {
                Some(allowed) => allowed,
                None => self.pick_vampire_shape(monster),
            };
        }
        species
    }

    /// Gives monster `monster` the form `species`, or a random one it may take;
    /// true if it changed. Says so if `message`. `by_polymorph` is for a wand
    /// or spell, which must not then affect what the monster drops.
    /// C: mon.c:newcham()
    pub(crate) fn change_shape(
        &mut self,
        monster: MonsterId,
        species: Option<Species>,
        message: bool,
        by_polymorph: bool,
    ) -> bool {
        let mut message = message;
        let could_spot = self.can_spot_monster(monster);
        let old = self.monsters.monster_type_of(&self.catalog, monster);
        let old_species = self.monsters.get(monster).species;
        let protected = self.hero.protected_from_shape_changers();
        // Riders are immune to polymorph and green slime (but apparent Rider
        // might actually be a doppelganger).
        if self.monsters.get(monster).shapeshifter_species == NON_PM {
            // Nazgul and erinyes are immune too.
            if old.is_rider()
                || crate::monster::creation::birth_limit(old_species)
                    < crate::monster::creation::MAXMONNO
            {
                return false;
            }
            // Cancelled shapechangers become uncancelled prior to being given
            // a new shape.
            let m = self.monsters.get_mut(monster);
            if m.cancelled && !protected {
                m.shapeshifter_species = shapeshifter_of(old_species).unwrap_or(NON_PM);
                if m.shapeshifter_species != NON_PM {
                    m.cancelled = false;
                }
            }
        }
        let old_name = if message {
            // Like YMonnam() but never mention saddle.
            let article = if self.monsters.get(monster).tameness != 0 {
                Article::Your
            } else {
                Article::The
            };
            let name = self.monster_name_with(monster, article, None, SUPPRESS_SADDLE, false);
            capitalized(name)
        } else {
            String::new()
        };
        let saddle = if self.monsters.monster_given_name(monster).is_some() {
            SUPPRESS_SADDLE
        } else {
            NameSuppression::empty()
        };
        let engulfer_name = self.monster_name_with(monster, Article::The, None, saddle, false);

        let Some(new_species) = self.choose_new_form(monster, species) else {
            return false;
        };
        if new_species == old_species {
            return false; // Still the same monster.
        }
        self.monsters
            .gender_from_species(&self.catalog, &mut self.rng, monster, new_species);
        // An adventurer in the endgame, named "Foo the Bar", loses the title.
        if self.topology.in_endgame(self.hero.level)
            && old.is_player_monster()
            && let Some(name) = self
                .monsters
                .get_mut(monster)
                .extensions
                .as_mut()
                .and_then(|x| x.given_name.as_mut())
            && let Some(title) = name.find(" the ")
        {
            name.truncate(title);
        }
        if self.monsters.get(monster).worm_number != 0 {
            // Throw tail away.
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.worm_gone(monster); // Takes head off the map, too.
            // Put the head back; it will morph into the new form.
            self.monsters.place_monster(&mut self.level, monster, x, y);
        }
        let new = self.catalog.monster_types[new_species.index()];
        if self.monsters.get(monster).appearance_kind() != 0 && new.symbol != S_MIMIC {
            self.reveal_mimic(monster); // Revert to normal monster.
        }
        // Same fraction of maximum hit points as before.
        let m = self.monsters.get(monster);
        let (numerator, denominator) = (m.hit_points, m.max_hit_points);
        self.new_monster_hit_points(monster, new_species);
        let m = self.monsters.get_mut(monster);
        m.hit_points =
            (i64::from(numerator) * i64::from(m.hit_points) / i64::from(denominator)) as i32;
        if m.hit_points < 0 || m.hit_points > m.max_hit_points {
            m.hit_points = m.max_hit_points;
        }
        // A creature with 1HP that changes into a 0HD creature will require
        // this.
        if m.hit_points == 0 {
            m.hit_points = 1;
        }
        // Take on the new form...
        m.set_monster_species(&self.catalog.monster_types, new_species);
        if self.monsters.get(monster).leashed {
            if self.catalog.is_leashable_species(new_species) {
                self.update_inventory();
            } else {
                self.unleash_monster(monster, true);
            }
        }
        self.change_monster_light(monster, &old, &new);
        let m = self.monsters.get_mut(monster);
        if !m.permanently_invisible || old.species_invisible() {
            m.permanently_invisible = new.species_invisible();
        }
        m.invisible = !m.invisibility_blocked && m.permanently_invisible;
        if m.undetected {
            self.hide_under(monster);
        }
        if self.hero.stuck_to == Some(monster)
            && self.holder_changes_shape(monster, &old, &new, &engulfer_name)
        {
            message = false; // Message has been given.
        }
        if new_species == PM_LONG_WORM {
            let worm_number = self.level.free_worm_number();
            self.monsters.get_mut(monster).worm_number = worm_number;
            if worm_number != 0 {
                let segments = self.rng.below(5);
                self.level.init_worm(&self.monsters, monster, segments);
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.place_worm_tail_randomly(monster, Coord { x, y });
            }
        }
        // Never seen in present shape; newsym() may change it right back.
        let m = self.monsters.get_mut(monster);
        m.ever_seen = false;
        let (x, y) = (m.position.x, m.position.y);
        self.update_location(x, y);
        if message {
            self.report_new_shape(monster, could_spot, &old_name);
        }
        // When polymorph produces a vampire, turn it into a full-fledged
        // vampshifter unless shape-changing is blocked.
        let m = self.monsters.get_mut(monster);
        if m.shapeshifter_species == NON_PM && new.symbol == S_VAMPIRE && !protected {
            m.shapeshifter_species = shapeshifter_of(new_species).unwrap_or(NON_PM);
        }
        self.monster_may_unwield(monster, by_polymorph);
        self.monster_breaks_armor(monster, by_polymorph);
        if !self.monsters.get(monster).worn_mask.contains(W_ARMG) {
            let by_hero = !self.context.action.monster_moving;
            self.monster_self_touch(monster, Some("No longer petrify-resistant, "), by_hero);
        }
        // A wielded cockatrice corpse petrifies the new form outright.
        if self.monsters.get(monster).is_dead() {
            return true; // The polymorph itself succeeded.
        }
        self.maybe_set_terrain_effects(monster, Some(old));
        self.monsters.check_gear_next_turn(monster);
        if !new.throws_rocks() {
            self.monster_drops_boulders(monster, by_polymorph);
        }
        if self.hero.steed == Some(monster) {
            self.steed_changed_shape(monster, Species(old.index as i16));
        }
        // Give it a new chance to pinpoint hero's location.
        let m = self.monsters.get(monster);
        if self.context.action.monster_moving
            && !self
                .hero
                .is_at(m.believed_hero_position.x, m.believed_hero_position.y)
        {
            self.set_believed_hero_position(monster);
        }
        // Old form might not have been affected by Elbereth but perhaps the
        // new form is.
        self.flee_if_scared_after_change(monster);
        true
    }

    /// The form monster `monster` takes: `species` unless that is genocided,
    /// or a random one.
    /// C: mon.c:newcham()
    fn choose_new_form(&mut self, monster: MonsterId, species: Option<Species>) -> Option<Species> {
        if let Some(species) = species {
            return Some(species).filter(|&s| !self.catalog.genocided(s));
        }
        // select_new_form() loops when resorting to random but it doesn't
        // always pick that so we still retry here too.
        let rogue = self.hero.is_on_rogue_level(&self.topology);
        for tries_left in (1..=20).rev() {
            let candidate = self.select_new_form(monster);
            let form = self
                .monsters
                .accept_new_form(&self.catalog, monster, candidate);
            // For the first several tries we require upper-case on the rogue
            // level.
            let form = form.filter(|&f| {
                !(tries_left > 15
                    && rogue
                    && !monster_symbol_upper(&self.catalog.monster_types[f.index()]))
            });
            if form.is_some() {
                return form;
            }
        }
        None
    }

    /// Monster `monster`, once `old` and now `new`, may start or stop giving
    /// light, or give more or less.
    /// C: mon.c:newcham()
    fn change_monster_light(&mut self, monster: MonsterId, old: &MonsterType, new: &MonsterType) {
        use crate::display::light::{LS_MONSTER, LightId};
        let (old_light, new_light) = (old.emits_light(), new.emits_light());
        if old_light == new_light {
            return;
        }
        if old_light != 0 {
            self.delete_light_source(LS_MONSTER, LightId::Monster(monster));
        }
        if new_light != 0 {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            self.level_extras.new_light_source(
                &mut self.display,
                x,
                y,
                new_light as i16,
                LS_MONSTER,
                LightId::Monster(monster),
            );
        }
    }

    /// Monster `monster`, which holds or has engulfed the hero, changes from
    /// `old` to `new`; true if it said so.
    /// C: mon.c:newcham()
    fn holder_changes_shape(
        &mut self,
        monster: MonsterId,
        old: &MonsterType,
        new: &MonsterType,
        old_name: &str,
    ) -> bool {
        if !self.hero.swallowed {
            let sticky = self.creature_type(Creature::Hero).sticks();
            // Sticky hero can't continue to hold it if it has turned into a
            // non-solid creature.
            if (!new.sticks() && !sticky) || new.unsolid() {
                self.unstick_monster(monster);
            }
            return false;
        }
        if new.has_attack_type(AT_ENGL) {
            // Update swallow glyphs for new monster.
            self.swallowed(false);
            return false;
        }
        let solid =
            !new.noncorporeal() && !new.is_whirly() && !(new.amorphous() || new.symbol == S_LIGHT);
        if solid {
            let trail = if self.monsters.get(monster).is_vampire_shapeshifter() {
                let name = self.monster_name_without_given(monster, Article::None);
                format!(" which was a shapeshifted {name}")
            } else if new.digests() {
                "'s stomach".to_owned()
            } else {
                String::new()
            };
            let how = if old.amorphous() || old.is_whirly() {
                "emerge from"
            } else {
                "break out of"
            };
            // Do this even if there is to be no message.
            self.you(&format!("{how} {old_name}{trail}!"));
            self.monsters.get_mut(monster).hit_points = 1; // Almost dead.
        }
        self.expel_hero(monster, false);
        solid
    }

    /// Says that monster `monster`, once called `old_name` and spotted if
    /// `could_spot`, looks different now.
    /// C: mon.c:newcham()
    fn report_new_shape(&mut self, monster: MonsterId, could_spot: bool, old_name: &str) {
        let text = if !self.can_spot_monster(monster) {
            // Can't see or sense it now.
            if could_spot {
                self.print_monster_message(Some(monster), &format!("{old_name} disappears!"));
            }
            let species = self.monsters.get(monster).species;
            self.hero_smells_species(species);
            return;
        } else if could_spot {
            // "A <monster type>" even if it has a name assigned.
            let name = self.monster_name_without_given(monster, Article::A);
            format!("{old_name} turns into {name}!")
        } else {
            let article = if self.monsters.get(monster).tameness != 0 {
                Article::Your
            } else {
                Article::A
            };
            let name =
                self.monster_name_with(monster, article, None, NameSuppression::empty(), false);
            format!("{} appears!", capitalized(name))
        };
        self.print_monster_message(Some(monster), &text);
    }

    /// The hero smells a `species`, if they can and it smells of anything.
    /// C: mon.c:usmellmon()
    pub(crate) fn hero_smells_species(&mut self, species: Species) -> bool {
        let hero = self.creature_type(Creature::Hero);
        if !hero.olfaction() {
            return false;
        }
        let t = self.catalog.monster_types[species.index()];
        match species {
            PM_ROTHE | PM_MINOTAUR => self.you("notice a bovine smell."),
            PM_CAVE_DWELLER | PM_BARBARIAN | PM_NEANDERTHAL => self.you("smell body odor."),
            PM_HORNED_DEVIL | PM_BALROG | PM_ASMODEUS | PM_DISPATER | PM_YEENOGHU | PM_ORCUS => {
                return false;
            }
            PM_HUMAN_WEREJACKAL | PM_HUMAN_WERERAT | PM_HUMAN_WEREWOLF | PM_WEREJACKAL
            | PM_WERERAT | PM_WEREWOLF | PM_OWLBEAR => {
                self.you("detect an odor reminiscent of an animal's den.");
            }
            PM_STEAM_VORTEX => self.you("smell steam."),
            PM_GREEN_SLIME => self.print_message("Something stinks."),
            PM_VIOLET_FUNGUS | PM_SHRIEKER => self.you("smell mushrooms."),
            PM_WHITE_UNICORN | PM_GRAY_UNICORN | PM_BLACK_UNICORN | PM_JELLYFISH => return false,
            _ => match t.symbol {
                S_DOG => self.you("notice a dog smell."),
                S_DRAGON => self.you("smell a dragon!"),
                S_FUNGUS => self.print_message("Something smells moldy."),
                S_UNICORN => {
                    let how = if species == PM_PONY { "n" } else { " strong" };
                    self.you(&format!("detect a{how} odor reminiscent of a stable."));
                }
                S_ZOMBIE => self.you("smell rotting flesh."),
                S_EEL => self.you("smell fish."),
                S_ORC => {
                    if self.hero_counts_as(PM_ORC, nethack_data::tables::MonsterType::is_orc) {
                        self.you("notice an attractive smell.");
                    } else {
                        self.print_message("A foul stench makes you feel a little nauseated.");
                    }
                }
                _ => return false,
            },
        }
        true
    }

    /// Former giants can't continue carrying boulders.
    /// C: mon.c:newcham()
    fn monster_drops_boulders(&mut self, monster: MonsterId, by_polymorph: bool) {
        let inventory = self.monsters.get(monster).inventory;
        for object in self.objects.object_chain(inventory) {
            // It is possible for a boulder's fall to kill the monster.
            if self.monsters.get(monster).is_dead() {
                break;
            }
            if self.objects.get(object).kind != BOULDER {
                continue;
            }
            // This keeps it from being polymorphed in the same zap as the
            // monster that held it.
            if by_polymorph {
                self.objects.bypass_object(&mut self.context, object);
            }
            self.extract_object(object);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if !self.floor_effects_with(object, x, y, "") {
                self.place_object(object, x, y);
            }
        }
    }

    /// Monster `monster`, in a new form, may flee a square that scares it now.
    /// C: mon.c:newcham()
    /// C: were.c:new_were()
    pub(super) fn flee_if_scared_after_change(&mut self, monster: MonsterId) {
        if !self.context.action.monster_moving {
            return;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.believed_hero_position.x, m.believed_hero_position.y);
        if !m.peaceful
            && self.is_scary_square(x, y, monster)
            && self.monsters.is_near_monster(monster, Coord { x, y })
        {
            let turns = self.rng.range(9, 2); // 2..10 turns
            self.monster_flees(monster, turns, true, true);
        }
    }

    /// Shapechanger `monster` may take another form.
    /// C: mon.c:decide_to_shapeshift()
    pub(super) fn maybe_shift_shape(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster).clone();
        let was_female = m.female;
        let vampire = m.is_vampire_shapeshifter();
        let mut form = None;
        let mut change = false;
        let hidden = |g: &Self| {
            !g.can_see_monster(monster)
                || g.hero.distance_to(m.position.x, m.position.y) > BOLT_LIM * BOLT_LIM
        };
        if !vampire {
            // Regular shapeshifter.
            if m.special_attack_timeout == 0 && self.rng.below(6) == 0 {
                change = true;
                self.monsters.get_mut(monster).special_attack_timeout = 3 + self.rng.below(10);
            }
        } else if !m.strategy.intersects(STRAT_WAITFORU) {
            // The vampire has to be in good health to maintain its shifted
            // form. If we're shifted and getting low on hp, maybe shift back,
            // or if we're a fog cloud at full hp, maybe pick a different
            // shape. If we're not already shifted and in good health, maybe
            // shift.
            if self.monsters.monster_type_of(&self.catalog, monster).symbol != S_VAMPIRE {
                if m.hit_points <= (m.max_hit_points + 5) / 6
                    && self.rng.below(4) != 0
                    && (LOW_PM.0..NUMMONS).contains(&m.shapeshifter_species.0)
                {
                    form = Some(m.shapeshifter_species);
                    change = true;
                } else if m.species == PM_FOG_CLOUD
                    && m.hit_points == m.max_hit_points
                    && self.rng.below(4) == 0
                    && hidden(self)
                {
                    // If a fog cloud, maybe change to wolf or vampire bat.
                    let shape = self.pick_vampire_shape(monster);
                    if (LOW_PM.0..NUMMONS).contains(&shape.0) {
                        form = Some(shape);
                        change = shape != m.species;
                    }
                }
                if change
                    && self
                        .monsters
                        .monster_type_of(&self.catalog, monster)
                        .amorphous()
                    && self.level.closed_door(m.position.x, m.position.y)
                    && let Some(at) = self.nearby_position(
                        m.position,
                        form.expect("for a vampire, change is set only with a form"),
                    )
                {
                    self.relocate_monster_to(monster, at);
                }
            } else if m.hit_points >= 9 * m.max_hit_points / 10
                && self.rng.below(6) == 0
                && hidden(self)
            {
                change = true; // A random form.
            }
        }
        if change && self.change_shape(monster, form, true, false) {
            // For vampshift, override the 10% chance for sex change.
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            let m = self.monsters.get_mut(monster);
            if m.is_vampire_shapeshifter() && !t.is_male() && !t.is_female() && !t.is_neuter() {
                m.female = was_female;
            }
        }
    }

    /// Monster `monster` drops `armor`, which it wore.
    /// C: worn.c:m_lose_armor()
    fn monster_loses_armor(&mut self, monster: MonsterId, armor: ObjectId, by_polymorph: bool) {
        self.extract_from_monster_inventory(monster, armor, true);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.place_object(armor, x, y);
        if by_polymorph {
            self.objects.bypass_object(&mut self.context, armor);
        }
        self.update_location(x, y);
    }

    /// The cloak of monster `monster`, unless it is a mummy wrapping, which
    /// adapts to small and very big sizes.
    fn ill_fitting_cloak(&self, monster: MonsterId) -> Option<ObjectId> {
        let wrapping_allowed = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .wrapping_allowed();
        self.monsters
            .which_armor(&self.objects, monster, W_ARMC)
            .filter(|&o| self.objects.get(o).kind != MUMMY_WRAPPING || !wrapping_allowed)
    }

    /// Monster `monster`, in a new form, loses the armor that no longer fits.
    /// C: worn.c:mon_break_armor()
    pub(super) fn monster_breaks_armor(&mut self, monster: MonsterId, by_polymorph: bool) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let seen = self.display.vision.can_see_location(x, y);
        let no_hands = t.has_no_hands() || t.is_very_small();
        let him = self.monster_him(monster);
        let his = self.monster_his(monster);
        let say = |g: &mut Self, possessive_name: bool, text: &str| {
            let mut name = g.monster_name_upper(monster);
            if possessive_name {
                name = possessive(&name);
            }
            g.print_monster_message(Some(monster), &format!("{name} {text}"));
        };
        if t.breaks_armor() {
            if let Some(armor) = self.monsters.which_armor(&self.objects, monster, W_ARM) {
                let kind = self.objects.get(armor).kind;
                if dragon_of_armor(kind) == Some(Species(t.index as i16)) {
                    // No message here.
                } else if seen {
                    say(self, false, &format!("breaks out of {his} armor!"));
                } else {
                    self.you_hear("a cracking sound.");
                }
                self.monster_uses_up(monster, armor);
            }
            if let Some(cloak) = self.ill_fitting_cloak(monster) {
                let artifact = self.objects.get(cloak).artifact != 0;
                let what = self.armor_simple_name(cloak);
                if artifact {
                    if seen {
                        say(self, true, &format!("{what} falls off!"));
                    }
                    self.monster_loses_armor(monster, cloak, by_polymorph);
                } else {
                    if seen {
                        say(self, true, &format!("{what} tears apart!"));
                    } else {
                        self.you_hear("a ripping sound.");
                    }
                    self.monster_uses_up(monster, cloak);
                }
            }
            if let Some(shirt) = self.monsters.which_armor(&self.objects, monster, W_ARMU) {
                if seen {
                    say(self, true, "shirt rips to shreds!");
                } else {
                    self.you_hear("a ripping sound.");
                }
                self.monster_uses_up(monster, shirt);
            }
        } else if t.slips_out_of_armor() {
            // Whirly, noncorporeal, and small or under.
            if let Some(armor) = self.monsters.which_armor(&self.objects, monster, W_ARM) {
                if seen {
                    say(self, true, &format!("armor falls around {him}!"));
                } else {
                    self.you_hear("a thud.");
                }
                self.monster_loses_armor(monster, armor, by_polymorph);
            }
            if let Some(cloak) = self.ill_fitting_cloak(monster) {
                if seen {
                    let what = self.armor_simple_name(cloak);
                    if t.is_whirly() {
                        say(self, true, &format!("{what} falls, unsupported!"));
                    } else {
                        say(self, false, &format!("shrinks out of {his} {what}!"));
                    }
                }
                self.monster_loses_armor(monster, cloak, by_polymorph);
            }
            if let Some(shirt) = self.monsters.which_armor(&self.objects, monster, W_ARMU) {
                if seen {
                    let how = if t.size > MZ_SMALL {
                        "seeps right through"
                    } else {
                        "becomes much too small for"
                    };
                    say(self, false, &format!("{how} {his} shirt!"));
                }
                self.monster_loses_armor(monster, shirt, by_polymorph);
            }
        }
        if no_hands {
            // Caller needs to handle weapon checks.
            if let Some(gloves) = self.monsters.which_armor(&self.objects, monster, W_ARMG) {
                if seen {
                    let weapon = if self.monsters.get(monster).weapon.is_some() {
                        " and weapon"
                    } else {
                        ""
                    };
                    say(self, false, &format!("drops {his} gloves{weapon}!"));
                }
                self.monster_loses_armor(monster, gloves, by_polymorph);
            }
            if let Some(shield) = self.monsters.which_armor(&self.objects, monster, W_ARMS) {
                if seen {
                    say(self, false, &format!("can no longer hold {his} shield!"));
                } else {
                    self.you_hear("a clank.");
                }
                self.monster_loses_armor(monster, shield, by_polymorph);
            }
        }
        if (no_hands || t.has_horns())
            && let Some(helmet) = self.monsters.which_armor(&self.objects, monster, W_ARMH)
            // Flimsy test for horns matches polyself handling.
            && (no_hands || !self.objects.is_flimsy(&self.catalog, helmet))
        {
            if seen {
                let surface = self.surface(x, y);
                say(self, true, &format!("helmet falls to the {surface}!"));
            } else {
                self.you_hear("a clank.");
            }
            self.monster_loses_armor(monster, helmet, by_polymorph);
        }
        if (no_hands || t.slithy() || t.symbol == S_CENTAUR)
            && let Some(boots) = self.monsters.which_armor(&self.objects, monster, W_ARMF)
        {
            if seen {
                if t.is_whirly() {
                    say(self, true, "boots fall away!");
                } else {
                    let how = if t.is_very_small() {
                        "slide"
                    } else {
                        "are pushed"
                    };
                    say(self, true, &format!("boots {how} off {his} feet!"));
                }
            }
            self.monster_loses_armor(monster, boots, by_polymorph);
        }
        if !self.monsters.can_saddle(&self.catalog, monster)
            && let Some(saddle) = self.monsters.which_armor(&self.objects, monster, W_SADDLE)
        {
            self.monster_loses_armor(monster, saddle, by_polymorph);
            if seen {
                say(self, true, "saddle falls off.");
            }
        }
        if self.hero.steed == Some(monster)
            && (!self.monsters.can_saddle(&self.catalog, monster) || !self.can_ride(monster))
        {
            let name = self.monster_name(monster);
            self.you(&format!("can no longer ride {name}."));
            if self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .touch_petrifies()
                && !self.resists_stoning(crate::monster::traits::Creature::Hero)
            {
                let luck = self.luck();
                if self.rng.luck_adjusted(3, luck) != 0 {
                    let name = self.monster_name(monster);
                    self.you(&format!("touch {name}."));
                    let species = self.monsters.monster_species_name(&self.catalog, monster);
                    let cause =
                        format!("falling off {}", crate::object::names::grammar::an(species));
                    self.petrify_hero(&cause);
                }
            }
            self.dismount(crate::monster::death::DismountReason::Fell);
        }
    }
}

impl MonsterStore {
    /// C: mon.c:isspecmon()
    fn is_special_monster(&self, hero_extras: &HeroExtras, monster: MonsterId) -> bool {
        let m = self.get(monster);
        m.is_shopkeeper || m.is_priest || m.is_guard || m.id == hero_extras.quest_status.leader_id
    }

    /// Monster type `species` if shapechanger `monster` may take that form.
    /// C: mon.c:accept_newcham_form()
    fn accept_new_form(
        &self,
        catalog: &Catalog,
        monster: MonsterId,
        species: Species,
    ) -> Option<Species> {
        if species == NON_PM || catalog.genocided(species) {
            return None;
        }
        let monster_kind = &catalog.monster_types[species.index()];
        if monster_kind.is_placeholder() {
            return None;
        }
        if monster_kind.is_player_monster() {
            return Some(species);
        }
        let shifter_species = self.get(monster).shapeshifter_species;
        if monster_kind.is_shapeshifter()
            && (0..NUMMONS).contains(&shifter_species.0)
            && shifter_species == species
        {
            return Some(species);
        }
        monster_kind.can_polymorph_into().then_some(species)
    }

    /// Changes monster `monster`'s gender to suit form `monster_kind`, or sometimes at
    /// random.
    /// C: mon.c:mgender_from_permonst()
    fn gender_from_species(
        &mut self,
        catalog: &Catalog,
        rng: &mut GameRng,
        monster: MonsterId,
        monster_kind: Species,
    ) {
        let monster_type = catalog.monster_types[monster_kind.index()];
        let shifter_species = self.get(monster).shapeshifter_species;
        let vampshifter = matches!(
            shifter_species,
            PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER
        );
        if monster_type.is_male() {
            self.get_mut(monster).female = false;
        } else if monster_type.is_female() {
            self.get_mut(monster).female = true;
        } else if !monster_type.is_neuter()
            && rng.below(10) == 0
            && !(monster_type.is_vampire() || vampshifter)
        {
            let m = self.get_mut(monster);
            m.female = !m.female;
        }
    }

    /// Whether monster `monster` carries an item of the endgame quest.
    /// C: wizard.c:mon_has_special()
    pub(super) fn monster_has_special_item(
        &self,
        objects: &ObjectStore,
        monster: MonsterId,
    ) -> bool {
        objects
            .object_chain(self.get(monster).inventory)
            .into_iter()
            .any(|o| {
                let o = objects.get(o);
                matches!(
                    o.kind,
                    AMULET_OF_YENDOR
                        | BELL_OF_OPENING
                        | CANDELABRUM_OF_INVOCATION
                        | SPE_BOOK_OF_THE_DEAD
                ) || ArtifactNumber(i16::from(o.artifact)) >= ART_ORB_OF_DETECTION
            })
    }
}

impl Catalog {
    pub(crate) fn genocided(&self, species: Species) -> bool {
        self.monster_vitals[species.index()]
            .flags
            .intersects(G_GENOD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's pm_to_cham() in mon.c: the types flagged M2_SHAPESHIFTER are
    /// their own shapechanger, anything else (or no type) is NON_PM.
    #[test]
    fn only_shapeshifters_change_shape() {
        for species in [
            PM_CHAMELEON,
            PM_DOPPELGANGER,
            PM_SANDESTIN,
            PM_VAMPIRE,
            PM_VAMPIRE_LEADER,
            PM_VLAD_THE_IMPALER,
        ] {
            assert_eq!(shapeshifter_of(species), Some(species), "{species:?}");
        }
        for species in [
            PM_NEWT,
            PM_VAMPIRE_BAT,
            PM_GIANT_MIMIC,
            NON_PM,
            Species(NUMMONS),
        ] {
            assert_eq!(shapeshifter_of(species), None, "{species:?}");
        }
    }
}
